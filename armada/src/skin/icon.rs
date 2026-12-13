//! Rounded artwork for both canvas slots and image widgets.
use iced::Color;
use iced::advanced::image::{Handle, Id};
use image::{Rgba, RgbaImage, imageops};
use std::cell::RefCell;
use std::collections::HashMap;

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
enum Rim {
    Square([u8; 3]),
    Portrait,
}

type Cache = HashMap<(Id, Rim), Handle>;

thread_local! {
    static ICONS: RefCell<Cache> = RefCell::new(HashMap::new());
}

pub(crate) fn framed(icon: Handle) -> Handle {
    decorate(icon, Rim::Square([202, 166, 110]))
}

pub(crate) fn tinted(icon: Handle, color: Color) -> Handle {
    let [r, g, b, _] = color.into_rgba8();
    decorate(icon, Rim::Square([r, g, b]))
}

pub(crate) fn portrait(icon: Handle) -> Handle {
    decorate(icon, Rim::Portrait)
}

fn decorate(icon: Handle, rim: Rim) -> Handle {
    let key = (icon.id(), rim);
    ICONS.with_borrow_mut(|cache| {
        if let Some(hit) = cache.get(&key) {
            return hit.clone();
        }
        let handle = render(&icon, rim).unwrap_or(icon);
        if cache.len() >= 384 {
            cache.clear();
        }
        cache.insert(key, handle.clone());
        handle
    })
}

fn render(icon: &Handle, rim: Rim) -> Option<Handle> {
    let src = match icon {
        Handle::Bytes(_, bytes) => image::load_from_memory(bytes).ok()?.into_rgba8(),
        Handle::Path(_, path) => image::open(path).ok()?.into_rgba8(),
        Handle::Rgba {
            width,
            height,
            pixels,
            ..
        } => RgbaImage::from_raw(*width, *height, pixels.to_vec())?,
    };
    const N: u32 = 96;
    let mut img = imageops::resize(&src, N, N, imageops::FilterType::Triangle);
    let (radius, metal) = match rim {
        Rim::Square(color) => (14., color),
        Rim::Portrait => (48., [209, 175, 123]),
    };
    let half = N as f32 * 0.5;
    for (x, y, pixel) in img.enumerate_pixels_mut() {
        let inset = |p: u32| half - (p as f32 + 0.5 - half).abs();
        let dx = radius - inset(x);
        let dy = radius - inset(y);
        let depth = radius - (dx.max(0.).hypot(dy.max(0.)) + dx.max(dy).min(0.));
        let shade = 1.15 - (x + 2 * y) as f32 / (N as f32 * 7.);
        let blend =
            |a: u8, b: u8, t: f32| (a as f32 + (b as f32 - a as f32) * t.clamp(0., 1.)) as u8;
        if depth < 5. {
            let mut rgb = [0; 3];
            for i in 0..3 {
                let edge = blend(12, (metal[i] as f32 * shade) as u8, depth - 0.65);
                let inner = blend(edge, 18, depth - 2.45);
                rgb[i] = blend(inner, pixel[i], depth - 3.65);
            }
            *pixel = Rgba([rgb[0], rgb[1], rgb[2], blend(0, 255, depth + 0.3)]);
        }
    }
    Some(Handle::from_rgba(N, N, img.into_raw()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rims_cut_the_corners_keep_the_art_and_reuse_the_texture() {
        let source = Handle::from_rgba(1, 1, vec![93, 64, 221, 255]);
        let icon = framed(source.clone());
        assert_eq!(icon.id(), framed(source.clone()).id());
        let circle = portrait(source.clone());
        for face in [&icon, &circle, &tinted(source, Color::WHITE)] {
            let Handle::Rgba {
                width,
                height,
                pixels,
                ..
            } = face
            else {
                panic!()
            };
            assert_eq!(pixels[3], 0);
            let center = ((height / 2 * width + width / 2) * 4) as usize;
            assert_eq!(&pixels[center..center + 4], &[93, 64, 221, 255]);
        }
    }
}
