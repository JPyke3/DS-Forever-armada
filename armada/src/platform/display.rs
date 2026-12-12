use iced::{Size, Task, window, window::raw_window_handle::RawWindowHandle};
use std::{env, os::unix::net::UnixStream, path::PathBuf};
use wayland_client::{
    Connection, Dispatch, QueueHandle, WEnum,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{wl_output, wl_registry},
};
use x11rb::{
    connection::Connection as _,
    errors::ReplyError,
    protocol::{
        randr::ConnectionExt as _,
        xproto::{
            AtomEnum, ClientMessageEvent, ConfigureWindowAux, ConnectionExt as _, EventMask,
            Rectangle, Window,
        },
    },
    rust_connection::RustConnection,
};

pub(crate) fn monitor_count() -> u32 {
    if uses_wayland() {
        return wayland_monitor_count().unwrap_or(1);
    }
    x11_monitor_positions().map_or(1, |positions| positions.len().max(1) as u32)
}

/// A split launcher requires two distinct outputs that it can place windows on.
pub(crate) fn can_split_setup() -> bool {
    !uses_wayland() && monitor_count() > 1
}

pub(crate) fn place(id: window::Id, display: &str) -> Task<()> {
    if display == "gaming-mode" {
        // The caller already connected this process to Gamescope's secondary socket.
        return window::change_mode(id, window::Mode::Fullscreen);
    }

    let overlay = display == "game-overlay";
    let target = match display {
        "upper" | "game-overlay" => Some(OutputEdge::Upper),
        "lower" => Some(OutputEdge::Lower),
        _ => None,
    };
    window::run_with_handle(id, move |handle| {
        let raw = handle.as_raw();
        let Some(window) = x11_window(raw) else {
            // Iced can fullscreen only to the window's current output on Wayland.
            let fullscreen = matches!(raw, RawWindowHandle::Wayland(_))
                && target.is_some()
                && !overlay
                && wayland_monitor_count().unwrap_or(1) > 1;
            return Some(if fullscreen {
                window::Mode::Fullscreen
            } else {
                window::Mode::Windowed
            });
        };
        if let Err(error) = request_x11_placement(window, target, overlay) {
            eprintln!("Could not place the Armada X11 window: {error}");
        }
        None
    })
    .then(move |mode| match mode {
        Some(mode) => window::change_mode(id, mode),
        None => Task::none(),
    })
}

pub(crate) fn place_lower_setup(id: window::Id) -> Task<bool> {
    window::run_with_handle(id, |handle| {
        x11_window(handle.as_raw()).is_some_and(|window| {
            request_x11_placement(window, Some(OutputEdge::Lower), false).unwrap_or_else(|error| {
                eprintln!("Could not place the lower-screen status window: {error}");
                false
            })
        })
    })
}

/// Gamescope presents native Wayland windows on the startup-validated secondary socket
/// even when it reports them as windowed.
pub(crate) fn gamescope_bottom_window(id: window::Id) -> Task<bool> {
    window::run_with_handle(id, |handle| {
        matches!(handle.as_raw(), RawWindowHandle::Wayland(_))
    })
}

/// The companion can hide WoW's HUD only when its lower desktop output is confirmed.
pub(crate) fn lower_fullscreen(id: window::Id) -> Task<Option<UpperOutput>> {
    window::run_with_handle(id, |handle| {
        x11_window(handle.as_raw()).and_then(x11_lower_fullscreen)
    })
}

pub(super) fn x11_window(handle: RawWindowHandle) -> Option<Window> {
    match handle {
        RawWindowHandle::Xlib(handle) => Some(handle.window as Window),
        RawWindowHandle::Xcb(handle) => Some(handle.window.get()),
        _ => None,
    }
}

fn x11_lower_fullscreen(window: Window) -> Option<UpperOutput> {
    let (connection, _) = x11rb::connect(None).ok()?;
    let state = connection.intern_atom(true, b"_NET_WM_STATE").ok()?;
    let fullscreen = connection
        .intern_atom(true, b"_NET_WM_STATE_FULLSCREEN")
        .ok()?;
    let hidden = connection.intern_atom(true, b"_NET_WM_STATE_HIDDEN").ok()?;
    let property = connection
        .get_property(
            false,
            window,
            state.reply().ok()?.atom,
            AtomEnum::ATOM,
            0,
            u32::MAX,
        )
        .ok()?;
    let fullscreen = fullscreen.reply().ok()?.atom;
    let hidden = hidden.reply().ok()?.atom;
    let reply = property.reply().ok()?;
    if !reply.value32()?.any(|atom| atom == fullscreen)
        || reply.value32()?.any(|atom| atom == hidden)
    {
        return None;
    }
    let root = connection.get_geometry(window).ok()?.reply().ok()?.root;
    let monitors = connection
        .randr_get_monitors(root, true)
        .ok()?
        .reply()
        .ok()?
        .monitors;
    let positions: Vec<_> = monitors.iter().map(|m| (m.x, m.y)).collect();
    let expected = positions[monitor_index(&positions, OutputEdge::Lower)?];
    let upper = &monitors[monitor_index(&positions, OutputEdge::Upper)?];
    let origin = connection
        .translate_coordinates(window, root, 0, 0)
        .ok()?
        .reply()
        .ok()?;
    ((origin.dst_x, origin.dst_y) == expected).then_some(UpperOutput {
        x: upper.x,
        y: upper.y,
        width: upper.width,
        height: upper.height,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct UpperOutput {
    x: i16,
    y: i16,
    pub width: u16,
    pub height: u16,
}

pub(crate) fn wings_handle(id: window::Id) -> Task<Option<Window>> {
    window::run_with_handle(id, |handle| x11_window(handle.as_raw()))
}

/// Shape both the input and visible regions before mapping. This also works
/// without a compositing manager, where alpha alone would cover the game.
pub(crate) struct WingsSurface {
    connection: RustConnection,
    window: Window,
    pub output: UpperOutput,
    shape: Vec<Rectangle>,
}

impl WingsSurface {
    pub fn new(window: Window, output: UpperOutput) -> Result<Self, Box<dyn std::error::Error>> {
        use x11rb::protocol::{
            shape::{ConnectionExt as _, SK, SO},
            xproto::{ClipOrdering, StackMode},
        };
        let (connection, _) = x11rb::connect(None)?;
        for kind in [SK::INPUT, SK::BOUNDING] {
            connection
                .shape_rectangles(SO::SET, kind, ClipOrdering::UNSORTED, window, 0, 0, &[])?
                .check()?;
        }
        connection
            .configure_window(
                window,
                &ConfigureWindowAux::new()
                    .x(i32::from(output.x))
                    .y(i32::from(output.y))
                    .width(u32::from(output.width))
                    .height(u32::from(output.height))
                    .stack_mode(StackMode::ABOVE),
            )?
            .check()?;
        Ok(Self {
            connection,
            window,
            output,
            shape: Vec::new(),
        })
    }

    pub fn show(&mut self, pieces: &[iced::Rectangle]) -> Result<(), Box<dyn std::error::Error>> {
        use x11rb::protocol::{
            shape::{ConnectionExt as _, SK, SO},
            xproto::{ClipOrdering, StackMode},
        };
        let screen = iced::Rectangle::with_size(Size::new(
            self.output.width.into(),
            self.output.height.into(),
        ));
        let shape: Vec<_> = pieces
            .iter()
            .filter_map(|piece| screen.intersection(piece))
            .map(|r| Rectangle {
                x: r.x.floor() as i16,
                y: r.y.floor() as i16,
                width: (r.x + r.width).ceil() as u16 - r.x.floor() as u16,
                height: (r.y + r.height).ceil() as u16 - r.y.floor() as u16,
            })
            .collect();
        let bounds = |rect: &Rectangle| (rect.x, rect.y, rect.width, rect.height);
        if self.shape.iter().map(bounds).eq(shape.iter().map(bounds)) {
            return Ok(());
        }
        if self.shape.is_empty() {
            self.connection
                .configure_window(
                    self.window,
                    &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE),
                )?
                .check()?;
        }
        self.connection
            .shape_rectangles(
                SO::SET,
                SK::BOUNDING,
                ClipOrdering::UNSORTED,
                self.window,
                0,
                0,
                &shape,
            )?
            .check()?;
        self.shape = shape;
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum OutputEdge {
    Upper,
    Lower,
}

fn monitor_index(positions: &[(i16, i16)], edge: OutputEdge) -> Option<usize> {
    let sorted = positions.iter().enumerate().map(|(i, &(x, y))| ((y, x), i));
    let (first, upper) = sorted.clone().min_by_key(|&(position, _)| position)?;
    let (last, lower) = sorted.max_by_key(|&(position, i)| (position, std::cmp::Reverse(i)))?;
    (first != last).then_some(match edge {
        OutputEdge::Upper => upper,
        OutputEdge::Lower => lower,
    })
}

fn x11_monitor_positions() -> Option<Vec<(i16, i16)>> {
    let (connection, screen) = x11rb::connect(None).ok()?;
    let root = connection.setup().roots[screen].root;
    x11_positions(&connection, root).ok()
}

fn x11_positions(connection: &RustConnection, root: Window) -> Result<Vec<(i16, i16)>, ReplyError> {
    let reply = connection.randr_get_monitors(root, true)?.reply()?;
    let mut positions: Vec<_> = reply
        .monitors
        .into_iter()
        .map(|monitor| (monitor.x, monitor.y))
        .collect();
    positions.sort_unstable();
    positions.dedup();
    Ok(positions)
}

fn request_x11_placement(
    window: Window,
    target: Option<OutputEdge>,
    overlay: bool,
) -> Result<bool, Box<dyn std::error::Error>> {
    let (connection, _) = x11rb::connect(None)?;
    let root = connection.get_geometry(window)?.reply()?.root;
    let position = target.and_then(|edge| {
        let positions = x11_positions(&connection, root).ok()?;
        Some(positions[monitor_index(&positions, edge)?])
    });

    let state = connection
        .intern_atom(false, b"_NET_WM_STATE")?
        .reply()?
        .atom;
    let fullscreen = connection
        .intern_atom(false, b"_NET_WM_STATE_FULLSCREEN")?
        .reply()?
        .atom;
    let above = connection
        .intern_atom(false, b"_NET_WM_STATE_ABOVE")?
        .reply()?
        .atom;
    let set_state = |atom, enabled| -> Result<(), ReplyError> {
        let event = ClientMessageEvent::new(32, window, state, [u32::from(enabled), atom, 0, 1, 0]);
        let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        connection.send_event(false, root, mask, event)?.check()
    };

    // Send the move and fullscreen requests in order on one connection. Iced
    // otherwise reads winit's previous monitor before the WM handles the move.
    // Request state through the WM without winit's fullscreen focus change.
    set_state(fullscreen, false)?;
    set_state(above, overlay)?;
    if let Some((x, y)) = position {
        connection
            .configure_window(
                window,
                &ConfigureWindowAux::new().x(i32::from(x)).y(i32::from(y)),
            )?
            .check()?;
        if !overlay {
            set_state(fullscreen, true)?;
        }
    }
    Ok(position.is_some())
}

fn uses_wayland() -> bool {
    ["WAYLAND_DISPLAY", "WAYLAND_SOCKET"]
        .into_iter()
        .any(|key| env::var(key).is_ok_and(|value| !value.is_empty()))
}

fn wayland_connection() -> Option<Connection> {
    // Use a separate connection. WAYLAND_SOCKET may be an inherited descriptor
    // reserved for the renderer, so this probe must not consume it.
    let socket = PathBuf::from(env::var_os("WAYLAND_DISPLAY")?);
    let socket = if socket.is_absolute() {
        socket
    } else {
        let runtime = PathBuf::from(env::var_os("XDG_RUNTIME_DIR")?);
        if !runtime.is_absolute() {
            return None;
        }
        runtime.join(socket)
    };
    Connection::from_socket(UnixStream::connect(socket).ok()?).ok()
}

pub(crate) fn wayland_output_size() -> Option<Size> {
    let connection = wayland_connection()?;
    let (globals, mut queue) = registry_queue_init(&connection).ok()?;
    let _output: wl_output::WlOutput = globals.bind(&queue.handle(), 2..=4, ()).ok()?;
    let mut output = OutputSize::default();
    queue.roundtrip(&mut output).ok()?;
    let pixels = output.pixels?;
    let scale = output.scale.max(1) as f32;
    Some(Size::new(pixels.width / scale, pixels.height / scale))
}

#[derive(Default)]
struct OutputSize {
    pixels: Option<Size>,
    scale: i32,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for OutputSize {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_output::WlOutput, ()> for OutputSize {
    fn event(
        state: &mut Self,
        _: &wl_output::WlOutput,
        event: wl_output::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_output::Event::Mode {
                flags: WEnum::Value(flags),
                width,
                height,
                ..
            } if flags.contains(wl_output::Mode::Current) && width > 0 && height > 0 => {
                state.pixels = Some(Size::new(width as f32, height as f32));
            }
            wl_output::Event::Scale { factor } => state.scale = factor,
            _ => {}
        }
    }
}

fn wayland_monitor_count() -> Option<u32> {
    let connection = wayland_connection()?;
    let mut queue = connection.new_event_queue();
    let _registry = connection.display().get_registry(&queue.handle(), ());
    let mut outputs = WaylandOutputs::default();
    queue.roundtrip(&mut outputs).ok()?;
    Some(outputs.0.len().max(1) as u32)
}

#[derive(Default)]
struct WaylandOutputs(Vec<u32>);

impl Dispatch<wl_registry::WlRegistry, ()> for WaylandOutputs {
    fn event(
        state: &mut Self,
        _: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name, interface, ..
            } if interface == "wl_output" => {
                state.0.push(name);
            }
            wl_registry::Event::GlobalRemove { name } => state.0.retain(|output| *output != name),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_selection_uses_vertical_then_horizontal_geometry() {
        let screens = [(400, -500), (0, 0), (-10, -500), (0, 0)];
        assert_eq!(monitor_index(&screens, OutputEdge::Upper), Some(2));
        assert_eq!(monitor_index(&screens, OutputEdge::Lower), Some(1));
        assert_eq!(monitor_index(&screens[..1], OutputEdge::Lower), None);
        assert_eq!(monitor_index(&[(0, 0), (0, 0)], OutputEdge::Upper), None);
    }
}
