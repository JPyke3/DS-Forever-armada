use iced::{Rectangle, Size, Task, window};
use x11rb::{
    connection::Connection,
    errors::ReplyError,
    protocol::{
        shape::{ConnectionExt as _, SK, SO},
        xproto::{self, AtomEnum, ClipOrdering, ConnectionExt as _, PropMode},
    },
    wrapper::ConnectionExt as _,
};

use super::display::x11_window;

pub(super) fn is_gamescope_root(display: &str) -> bool {
    let Ok((conn, screen)) = x11rb::connect(Some(&format!("unix/{display}"))) else {
        return false;
    };
    gamescope_server_id(&conn, conn.setup().roots[screen].root).ok() == Some(Some(0))
}

fn gamescope_server_id(conn: &impl Connection, root: u32) -> Result<Option<u32>, ReplyError> {
    let server = conn
        .intern_atom(false, b"GAMESCOPE_XWAYLAND_SERVER_ID")?
        .reply()?
        .atom;
    let id = conn
        .get_property(false, root, server, AtomEnum::CARDINAL, 0, 1)?
        .reply()?;
    Ok(id.value32().and_then(|mut words| words.next()))
}

pub(crate) fn size() -> Result<Size, String> {
    let (conn, screen) =
        x11rb::connect(None).map_err(|e| format!("Cannot open the game display: {e}"))?;
    let root = &conn.setup().roots[screen];
    Ok(Size::new(
        root.width_in_pixels.into(),
        root.height_in_pixels.into(),
    ))
}

#[derive(PartialEq, Clone)]
pub(crate) struct Regions {
    pub viewport: Size,
    pub input: Vec<Rectangle>,
    pub paint: Vec<Rectangle>,
    pub bars: Vec<Rectangle>,
}

impl Regions {
    pub(crate) fn apply(self, id: window::Id) -> Task<Result<(), String>> {
        window::run_with_handle(id, move |handle| {
            let window = x11_window(handle.as_raw())
                .ok_or("Single-screen play requires X11 or XWayland.")?;
            self.shape(window)
                .map_err(|e| format!("Cannot place the single-screen overlay: {e}"))
        })
    }

    fn shape(&self, window: u32) -> Result<(), Box<dyn std::error::Error>> {
        let (conn, screen) = x11rb::connect(None)?;
        let geometry = conn.get_geometry(window)?.reply()?;
        let scale = |r: &Rectangle| {
            let x = f32::from(geometry.width) / self.viewport.width;
            let y = f32::from(geometry.height) / self.viewport.height;
            xproto::Rectangle {
                x: (r.x * x).round() as i16,
                y: (r.y * y).round() as i16,
                width: (((r.x + r.width) * x).round() - (r.x * x).round()) as u16,
                height: (((r.y + r.height) * y).round() - (r.y * y).round()) as u16,
            }
        };
        let set = |op, kind, boxes: &[Rectangle]| -> Result<(), Box<dyn std::error::Error>> {
            let rects = boxes.iter().map(scale).collect::<Vec<_>>();
            conn.shape_rectangles(op, kind, ClipOrdering::UNSORTED, window, 0, 0, &rects)?
                .check()?;
            Ok(())
        };
        set(SO::SET, SK::INPUT, &self.input)?;
        if std::env::var_os("GAMESCOPE_WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty()) {
            // Only server zero contributes Gamescope's external overlay plane.
            let id = gamescope_server_id(&conn, geometry.root)?;
            if id.is_some_and(|id| id != 0) {
                return Err("The Gamescope overlay requires its root XWayland server.".into());
            }
            // External overlays leave the Steam shortcut and keyboard focus on WoW.
            let atom = conn
                .intern_atom(false, b"GAMESCOPE_EXTERNAL_OVERLAY")?
                .reply()?
                .atom;
            conn.change_property32(PropMode::REPLACE, window, atom, AtomEnum::CARDINAL, &[1])?
                .check()?;
            if id == Some(0) {
                return Ok(());
            }
        }
        let manager = conn
            .intern_atom(false, format!("_NET_WM_CM_S{screen}").as_bytes())?
            .reply()?
            .atom;
        if conn.get_selection_owner(manager)?.reply()?.owner == x11rb::NONE {
            // Non-compositing desktops ignore alpha, so cut real holes for the game.
            set(SO::SET, SK::BOUNDING, &self.paint)?;
            set(SO::SUBTRACT, SK::BOUNDING, &self.bars)?;
        }
        Ok(())
    }
}
