use tiny_skia::Pixmap;
use x11rb::{
    connection::{Connection, RequestConnection},
    protocol::{
        render::{ConnectionExt as _, Directformat, PictType},
        shape::{ConnectionExt as _, SK, SO},
        xproto::{
            self, ClipOrdering, ColormapAlloc, ConnectionExt as _, CreateGCAux, CreateWindowAux,
            ImageFormat, ImageOrder, Rectangle, VisualClass, Visualid, WindowClass,
        },
    },
    rust_connection::RustConnection,
};

use super::{super::advertised_gamescope_display, connect_gamescope_root, tag_external_overlay};

const ARGB_DEPTH: u8 = 32;

pub(crate) struct FocusArrow {
    // X11 destroys the window and its resources when this connection closes.
    _connection: RustConnection,
}

impl FocusArrow {
    /// Draw at the advertised display's pixel size and place the returned art at bottom center.
    pub(crate) fn show(draw: fn(u32, u32) -> Pixmap) -> Result<Self, String> {
        Self::open(draw).map_err(|error| format!("Cannot show the Gamescope focus arrow: {error}"))
    }

    fn open(draw: fn(u32, u32) -> Pixmap) -> Result<Self, Box<dyn std::error::Error>> {
        let display = advertised_gamescope_display(|key| std::env::var_os(key))
            .ok_or("The Gamescope session did not advertise its root XWayland display.")?;
        let (conn, screen_index) = connect_gamescope_root(&display)?;
        let screen = &conn.setup().roots[screen_index];
        let (width, height) = (screen.width_in_pixels, screen.height_in_pixels);
        let visual = argb_visual(&conn, screen_index)?;

        // Gamescope paints external overlays at the output origin. The background
        // pixmap keeps the full surface painted across exposures without an event loop.
        let background = conn.generate_id()?;
        conn.create_pixmap(ARGB_DEPTH, background, screen.root, width, height)?
            .check()?;
        paint_background(
            &conn,
            background,
            width,
            height,
            draw(width.into(), height.into()),
        )?;

        let colormap = conn.generate_id()?;
        conn.create_colormap(ColormapAlloc::NONE, colormap, screen.root, visual)?
            .check()?;
        let window = conn.generate_id()?;
        conn.create_window(
            ARGB_DEPTH,
            window,
            screen.root,
            0,
            0,
            width,
            height,
            0,
            WindowClass::INPUT_OUTPUT,
            visual,
            &CreateWindowAux::new()
                .background_pixmap(background)
                .border_pixel(0)
                .colormap(colormap)
                .override_redirect(1),
        )?
        .check()?;
        conn.free_pixmap(background)?.check()?;
        tag_external_overlay(&conn, window)?;
        conn.shape_rectangles(
            SO::SET,
            SK::INPUT,
            ClipOrdering::UNSORTED,
            window,
            0,
            0,
            &[],
        )?
        .check()?;
        conn.map_window(window)?.check()?;
        Ok(Self { _connection: conn })
    }
}

fn paint_background(
    conn: &RustConnection,
    background: xproto::Pixmap,
    width: u16,
    height: u16,
    arrow: Pixmap,
) -> Result<(), Box<dyn std::error::Error>> {
    let (arrow_width, arrow_height) = (
        u16::try_from(arrow.width())?,
        u16::try_from(arrow.height())?,
    );
    if arrow_width > width || arrow_height > height {
        return Err("The focus arrow is larger than the Gamescope display.".into());
    }
    let x = i16::try_from((width - arrow_width) / 2)?;
    let y = height - arrow_height;
    let gc = conn.generate_id()?;
    conn.create_gc(gc, background, &CreateGCAux::new().foreground(0))?
        .check()?;
    conn.poly_fill_rectangle(
        background,
        gc,
        &[Rectangle {
            x: 0,
            y: 0,
            width,
            height,
        }],
    )?
    .check()?;

    let mut pixels = arrow.take();
    let byte_order = conn.setup().image_byte_order;
    for pixel in pixels.chunks_exact_mut(4) {
        match byte_order {
            ImageOrder::LSB_FIRST => pixel.swap(0, 2),
            ImageOrder::MSB_FIRST => pixel.rotate_right(1),
            _ => return Err("The XWayland image byte order is unsupported.".into()),
        }
    }
    let stride = usize::from(arrow_width) * 4;
    // PutImage uses a 24-byte header plus 4 bytes for a BIG-REQUESTS length.
    let rows = conn.maximum_request_bytes().saturating_sub(28) / stride;
    if rows == 0 {
        return Err("The XWayland request limit is too small for a row of the focus arrow.".into());
    }
    for (band, pixels) in pixels.chunks(rows * stride).enumerate() {
        conn.put_image(
            ImageFormat::Z_PIXMAP,
            background,
            gc,
            arrow_width,
            u16::try_from(pixels.len() / stride)?,
            x,
            i16::try_from(usize::from(y) + band * rows)?,
            0,
            ARGB_DEPTH,
            pixels,
        )?
        .check()?;
    }
    conn.free_gc(gc)?.check()?;
    Ok(())
}

fn argb_visual(
    conn: &RustConnection,
    screen: usize,
) -> Result<Visualid, Box<dyn std::error::Error>> {
    let setup = conn.setup();
    let unsupported = "The Gamescope display has no ARGB32 visual.";
    if !setup.pixmap_formats.iter().any(|format| {
        format.depth == ARGB_DEPTH && format.bits_per_pixel == 32 && format.scanline_pad == 32
    }) {
        return Err(unsupported.into());
    }
    let depth = setup.roots[screen]
        .allowed_depths
        .iter()
        .find(|depth| depth.depth == ARGB_DEPTH)
        .ok_or(unsupported)?;
    let formats = conn.render_query_pict_formats()?.reply()?;
    formats
        .screens
        .get(screen)
        .into_iter()
        .flat_map(|screen| &screen.depths)
        .filter(|depth| depth.depth == ARGB_DEPTH)
        .flat_map(|depth| &depth.visuals)
        .find(|visual| {
            depth.visuals.iter().any(|info| {
                info.visual_id == visual.visual && info.class == VisualClass::TRUE_COLOR
            }) && formats.formats.iter().any(|format| {
                format.id == visual.format
                    && format.type_ == PictType::DIRECT
                    && matches!(
                        format.direct,
                        Directformat {
                            red_shift: 16,
                            red_mask: 255,
                            green_shift: 8,
                            green_mask: 255,
                            blue_shift: 0,
                            blue_mask: 255,
                            alpha_shift: 24,
                            alpha_mask: 255,
                        }
                    )
            })
        })
        .map(|visual| visual.visual)
        .ok_or_else(|| unsupported.into())
}
