use gtk::gdk_pixbuf::{Colorspace, InterpType, Pixbuf};
use gtk::glib::Bytes;

const MAX_SIDE: i32 = 8192;
const HEADER_SIZE: usize = 148;
const PALETTE_END: usize = HEADER_SIZE + 1024;

pub(crate) fn blp(data: &[u8]) -> Result<Pixbuf, &'static str> {
    if data.len() < HEADER_SIZE || &data[..8] != b"BLP2\x01\0\0\0" {
        return Err("Expected a BLP2 texture");
    }
    let width = u32_at(data, 12) as usize;
    let height = u32_at(data, 16) as usize;
    let offset = u32_at(data, 20) as usize;
    let size = u32_at(data, 84) as usize;
    if !(1..=MAX_SIDE as usize).contains(&width)
        || !(1..=MAX_SIDE as usize).contains(&height)
        || offset < HEADER_SIZE
    {
        return Err("Invalid BLP2 mip bounds");
    }
    let mip = data
        .get(offset..)
        .and_then(|rest| rest.get(..size))
        .ok_or("Truncated BLP2 mip")?;
    let count = width * height;
    let alpha = usize::from(data[9]);
    let pixels = match data[8] {
        3 if mip.len() == count * 4 => mip
            .chunks_exact(4)
            .map(|bytes| [bytes[2], bytes[1], bytes[0], bytes[3]])
            .collect(),
        1 if matches!(alpha, 0 | 1 | 4 | 8)
            && offset >= PALETTE_END
            && mip.len() == count + (count * alpha).div_ceil(8) =>
        {
            let palette = &data[HEADER_SIZE..PALETTE_END];
            mip[..count]
                .iter()
                .enumerate()
                .map(|(i, &index)| {
                    let index = usize::from(index) * 4;
                    let opacity = if alpha == 0 {
                        255
                    } else {
                        let shift = i * alpha;
                        let mask = (1 << alpha) - 1;
                        ((usize::from(mip[count + shift / 8]) >> (shift % 8)) & mask) * (255 / mask)
                    };
                    [
                        palette[index + 2],
                        palette[index + 1],
                        palette[index],
                        opacity as u8,
                    ]
                })
                .collect()
        }
        2 => dxt(mip, width, height, data[10], alpha != 0)?,
        _ => return Err("Unsupported BLP2 encoding or invalid mip size"),
    };
    Ok(pixbuf(pixels, width as i32, height as i32))
}

fn dxt(
    mip: &[u8],
    width: usize,
    height: usize,
    mode: u8,
    has_alpha: bool,
) -> Result<Vec<[u8; 4]>, &'static str> {
    let block_size = match mode {
        0 => 8,
        1 | 7 => 16,
        _ => return Err("Unsupported BLP2 DXT mode"),
    };
    let columns = width.div_ceil(4);
    if mip.len() != columns * height.div_ceil(4) * block_size {
        return Err("Invalid BLP2 DXT mip size");
    }
    let mut pixels = vec![[0; 4]; width * height];
    for (index, block) in mip.chunks_exact(block_size).enumerate() {
        let x = index % columns * 4;
        let y = index / columns * 4;
        let color = &block[block_size - 8..];
        let endpoints = [
            u16::from_le_bytes([color[0], color[1]]),
            u16::from_le_bytes([color[2], color[3]]),
        ];
        let a = rgb565(endpoints[0]);
        let b = rgb565(endpoints[1]);
        let colors = if mode != 0 || endpoints[0] > endpoints[1] {
            [a, b, mix(a, b, 2, 1, 3), mix(a, b, 1, 2, 3)]
        } else {
            [
                a,
                b,
                mix(a, b, 1, 1, 2),
                [0, 0, 0, if has_alpha { 0 } else { 255 }],
            ]
        };
        let selectors = u32_at(color, 4);
        let alpha_codes = if mode == 7 {
            let mut codes = [0; 8];
            codes[..6].copy_from_slice(&block[2..8]);
            u64::from_le_bytes(codes)
        } else {
            0
        };
        let alpha_table = if mode == 7 {
            let a = u16::from(block[0]);
            let b = u16::from(block[1]);
            std::array::from_fn(|i| match i {
                0 => a as u8,
                1 => b as u8,
                _ if a > b => (((8 - i) as u16 * a + (i - 1) as u16 * b) / 7) as u8,
                6 => 0,
                7 => 255,
                _ => (((6 - i) as u16 * a + (i - 1) as u16 * b) / 5) as u8,
            })
        } else {
            [0; 8]
        };
        for row in 0..(height - y).min(4) {
            for column in 0..(width - x).min(4) {
                let i = row * 4 + column;
                let mut pixel = colors[((selectors >> (i * 2)) & 3) as usize];
                match mode {
                    1 => pixel[3] = (block[i / 2] >> (i % 2 * 4) & 15) * 17,
                    7 => pixel[3] = alpha_table[(alpha_codes >> (i * 3) & 7) as usize],
                    _ => {}
                }
                pixels[(y + row) * width + x + column] = pixel;
            }
        }
    }
    Ok(pixels)
}

fn rgb565(color: u16) -> [u8; 4] {
    let r = (color >> 11) as u8;
    let g = ((color >> 5) & 63) as u8;
    let b = (color & 31) as u8;
    [
        (r << 3) | (r >> 2),
        (g << 2) | (g >> 4),
        (b << 3) | (b >> 2),
        255,
    ]
}

fn mix(a: [u8; 4], b: [u8; 4], left: u16, right: u16, divisor: u16) -> [u8; 4] {
    std::array::from_fn(|i| ((u16::from(a[i]) * left + u16::from(b[i]) * right) / divisor) as u8)
}

pub(super) fn crop(
    image: &Pixbuf,
    [left, top, right, bottom]: [i32; 4],
) -> Result<Pixbuf, &'static str> {
    let width = right.checked_sub(left).ok_or("Invalid crop width")?;
    let height = bottom.checked_sub(top).ok_or("Invalid crop height")?;
    check_dimensions(width, height)?;
    if left >= 0 && top >= 0 && right <= image.width() && bottom <= image.height() {
        return Ok(image.new_subpixbuf(left, top, width, height));
    }

    let dst = Pixbuf::new(Colorspace::Rgb, image.has_alpha(), 8, width, height)
        .ok_or("Cannot allocate crop")?;
    dst.fill(0);
    let x = left.max(0);
    let y = top.max(0);
    let end_x = right.min(image.width());
    let end_y = bottom.min(image.height());
    if x < end_x && y < end_y {
        image.copy_area(x, y, end_x - x, end_y - y, &dst, x - left, y - top);
    }
    Ok(dst)
}

pub(super) fn resize(image: &Pixbuf, width: i32, height: i32) -> Result<Pixbuf, &'static str> {
    check_dimensions(width, height)?;
    image
        .scale_simple(width, height, InterpType::Hyper)
        .ok_or("Cannot resize texture")
}

pub(super) fn scene(image: &Pixbuf, focus: f64) -> Result<Pixbuf, &'static str> {
    let view = crop(image, [0, 272, image.width(), 1412])?;
    let bytes = view.read_pixel_bytes();
    let mut pixels = Vec::with_capacity((view.width() * view.height()) as usize);
    for y in 0..view.height() {
        let row = y as usize * view.rowstride() as usize;
        pixels.extend(
            bytes[row..row + view.width() as usize * 4]
                .chunks_exact(4)
                .map(|p| [p[0], p[1], p[2], 255]),
        );
    }
    let painting = pixbuf(pixels, view.width(), view.height());
    let scaled = resize(&painting, painting.width() * 1080 / painting.height(), 1080)?;
    let x = (f64::from(scaled.width() - 1240) * focus) as i32;
    let mut frame = crop(&scaled, [x, 0, x + 1240, 1080])?;
    // PIL draws the scene onto opaque RGB, including padding for very narrow inputs.
    if x < 0 || x + 1240 > scaled.width() {
        let opaque =
            Pixbuf::new(Colorspace::Rgb, false, 8, 1240, 1080).ok_or("Cannot allocate scene")?;
        opaque.fill(0);
        frame.composite(
            &opaque,
            0,
            0,
            1240,
            1080,
            0.,
            0.,
            1.,
            1.,
            InterpType::Nearest,
            255,
        );
        frame = opaque;
    }
    Ok(frame)
}

pub(super) fn trim(image: &Pixbuf) -> Result<Pixbuf, &'static str> {
    let bytes = image.read_pixel_bytes();
    let (mut left, mut top, mut right, mut bottom) = (image.width(), image.height(), 0, 0);
    for y in 0..image.height() {
        for x in 0..image.width() {
            if bytes[(y * image.rowstride() + x * 4 + 3) as usize] > 24 {
                left = left.min(x);
                top = top.min(y);
                right = right.max(x + 1);
                bottom = bottom.max(y + 1);
            }
        }
    }
    if right > left && bottom > top {
        crop(image, [left, top, right, bottom])
    } else {
        Ok(image.clone())
    }
}

pub(super) fn round_pin(icon: &Pixbuf, ring: &Pixbuf, size: i32) -> Result<Pixbuf, &'static str> {
    let big = size.checked_mul(4).ok_or("Invalid minimap pin size")?;
    let r_in = 15.5 * f64::from(big) / 50.;
    let r_out = 21. * f64::from(big) / 50.;
    let ring = resize(ring, big, big)?;
    let ring_bytes = ring.read_pixel_bytes();
    let diameter = (2. * (r_in + 8.)) as i32;
    let w = icon.width();
    let h = icon.height();
    let inner = crop(icon, [w * 8 / 100, h * 8 / 100, w * 92 / 100, h * 92 / 100])?;
    let inner = resize(&inner, diameter, diameter)?;
    let inside = inner.read_pixel_bytes();
    let offset = (big - diameter) / 2;
    let center = f64::from(big) / 2.;
    let radius = f64::from(diameter) / 2.;

    let mut pixels = Vec::with_capacity((big * big) as usize);
    for y in 0..big {
        for x in 0..big {
            let (ix, iy) = (x - offset, y - offset);
            let icon_pixel = if (0..diameter).contains(&ix)
                && (0..diameter).contains(&iy)
                && (f64::from(ix) + 0.5 - radius).powi(2) + (f64::from(iy) + 0.5 - radius).powi(2)
                    <= radius.powi(2)
            {
                pixel(&inside, inner.rowstride(), ix, iy)
            } else {
                [0; 4]
            };
            let mut ring_pixel = pixel(&ring_bytes, ring.rowstride(), x, y);
            if (f64::from(x) - center).powi(2) + (f64::from(y) - center).powi(2) <= r_in.powi(2) {
                ring_pixel[3] = 0;
            }
            pixels.push(over(icon_pixel, ring_pixel));
        }
    }
    let frame = pixbuf(pixels, big, big);
    let inset = (center - r_out - 4.) as i32;
    resize(
        &crop(&frame, [inset, inset, big - inset, big - inset])?,
        size,
        size,
    )
}

fn pixel(bytes: &[u8], stride: i32, x: i32, y: i32) -> [u8; 4] {
    let index = (y * stride + x * 4) as usize;
    bytes[index..index + 4].try_into().unwrap()
}

fn over(bottom: [u8; 4], top: [u8; 4]) -> [u8; 4] {
    let upper = u32::from(top[3]) * 255;
    let lower = u32::from(bottom[3]) * (255 - u32::from(top[3]));
    let alpha = upper + lower;
    if alpha == 0 {
        return [0; 4];
    }
    std::array::from_fn(|i| {
        if i == 3 {
            ((alpha + 127) / 255) as u8
        } else {
            ((u32::from(top[i]) * upper + u32::from(bottom[i]) * lower + alpha / 2) / alpha) as u8
        }
    })
}

fn pixbuf(pixels: Vec<[u8; 4]>, width: i32, height: i32) -> Pixbuf {
    Pixbuf::from_bytes(
        &Bytes::from_owned(pixels.into_flattened()),
        Colorspace::Rgb,
        true,
        8,
        width,
        height,
        width * 4,
    )
}

fn check_dimensions(width: i32, height: i32) -> Result<(), &'static str> {
    if !(1..=MAX_SIDE).contains(&width) || !(1..=MAX_SIDE).contains(&height) {
        return Err("Texture dimensions outside 1..8192");
    }
    Ok(())
}

fn u32_at(data: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(data[offset..offset + 4].try_into().unwrap())
}
