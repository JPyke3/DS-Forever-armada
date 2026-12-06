use std::io;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

use iced::keyboard::{self, Key, key::Named};
use iced::widget::{button, canvas, column, container, row, scrollable, stack, text};
use iced::{
    Alignment, Element, Fill, Point, Rectangle, Renderer, Size, Subscription, Task, Theme, event,
    window,
};

use crate::appearance::{Appearance, Presentation};
use crate::loading::{LoadingScene, Screen};
use crate::localization::tr;
use crate::{platform, skin};

use super::{Action, Message, WINDOW_SIZE};

pub(crate) const LOWER_CHOOSER_ARG: &str = "--lower-mode-chooser";
const LOCAL_EXIT: i32 = 10;

pub(super) enum Selection {
    Local,
    Closed,
    Unavailable,
}

// Winit uses one Wayland connection per event loop. On Gamescope the two
// displays use different sockets, so the lower window runs in its own process.
pub(super) struct LowerWindow(Child);

impl LowerWindow {
    pub(super) fn open(pack: Option<&Path>) -> Option<Self> {
        let socket = platform::bottom_display()?;
        match Self::spawn(&socket, pack) {
            Ok(window) => Some(window),
            Err(error) => {
                eprintln!("Could not open the lower-screen chooser: {error}");
                None
            }
        }
    }

    fn spawn(socket: &Path, pack: Option<&Path>) -> io::Result<Self> {
        let mut command = Command::new(std::env::current_exe()?);
        command.arg(LOWER_CHOOSER_ARG).env_remove("DISPLAY");
        platform::bottom_environment(&mut command, socket);
        if let Some(pack) = pack {
            command.env("DSF_ART_DIR", pack);
        }
        let parent = std::process::id() as libc::pid_t;
        // Close the lower window even when the launcher is killed by Steam.
        unsafe {
            command.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0) == -1 {
                    return Err(io::Error::last_os_error());
                }
                if libc::getppid() != parent {
                    return Err(io::Error::from_raw_os_error(libc::ESRCH));
                }
                Ok(())
            });
        }
        command.spawn().map(Self)
    }

    pub(super) fn poll(&mut self) -> Option<Selection> {
        match self.0.try_wait() {
            Ok(None) => None,
            Ok(Some(status)) => Some(match status.code() {
                Some(LOCAL_EXIT) => Selection::Local,
                Some(0) => Selection::Closed,
                _ => Selection::Unavailable,
            }),
            Err(error) => {
                eprintln!("Could not wait for the lower-screen chooser: {error}");
                Some(Selection::Unavailable)
            }
        }
    }
}

impl Drop for LowerWindow {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(Some(_))) {
            return;
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct LowerChooser {
    appearance: Presentation,
    scene: LoadingScene,
}

impl LowerChooser {
    fn view(&self, _: window::Id) -> Element<'_, Message> {
        render(&self.scene, self.appearance.art_light, Screen::Bottom)
    }
}

pub(crate) fn run_lower_chooser(assets: PathBuf) -> Result<(), String> {
    platform::require_bottom_display().map_err(|error| error.to_string())?;
    platform::pause_bottom_shell().map_err(|error| error.to_string())?;
    let pack = std::env::var_os("DSF_ART_DIR").map(PathBuf::from);
    let mut scene = LoadingScene::new(&assets);
    scene.set_art(pack.as_deref());
    let appearance = Appearance::read().presentation();
    let size = platform::wayland_output_size().unwrap_or(WINDOW_SIZE);
    iced::daemon(
        "DS Forever Armada",
        |chooser: &mut LowerChooser, message: Message| match message {
            Message::Action(Action::Local) => std::process::exit(LOCAL_EXIT),
            Message::CloseRequested => iced::exit(),
            Message::WindowOpened(id) => platform::place(id, "gaming-mode").discard(),
            Message::Animate => {
                chooser.scene.advance();
                Task::none()
            }
            _ => Task::none(),
        },
        LowerChooser::view,
    )
    .theme(|view: &LowerChooser, _| view.appearance.theme.clone())
    .subscription(|chooser: &LowerChooser| {
        let input = event::listen_with(|event, status, _| match event {
            iced::Event::Window(window::Event::CloseRequested) => Some(Message::CloseRequested),
            iced::Event::Keyboard(keyboard::Event::KeyReleased { key, .. })
                if status == event::Status::Ignored =>
            {
                match key {
                    Key::Named(Named::Enter | Named::Space) => Some(Message::Action(Action::Local)),
                    Key::Named(Named::Escape) => Some(Message::CloseRequested),
                    _ => None,
                }
            }
            _ => None,
        });
        Subscription::batch([input, chooser.scene.frames().map(|_| Message::Animate)])
    })
    .run_with(move || {
        let (_, open) = window::open(window::Settings {
            size,
            decorations: false,
            exit_on_close_request: false,
            platform_specific: window::settings::PlatformSpecific {
                application_id: "io.github.JPyke3.DSForeverArmada".into(),
                ..Default::default()
            },
            ..window::Settings::default()
        });
        (
            LowerChooser { appearance, scene },
            skin::load_fonts(pack.as_deref()).chain(open.map(Message::WindowOpened)),
        )
    })
    .map_err(|error| error.to_string())
}

pub(super) fn render(scene: &LoadingScene, light: f32, screen: Screen) -> Element<'_, Message> {
    let content = if matches!(screen, Screen::Top) {
        container(
            column![
                skin::heading(tr("World of Warcraft: Forever"), 46)
                    .width(Fill)
                    .center(),
                text(tr("Choose how to play on the lower screen."))
                    .font(skin::body_font())
                    .size(23)
                    .width(Fill)
                    .center(),
            ]
            .spacing(14),
        )
        .padding([24, 36])
        .width(Fill)
        .max_width(660)
        .style(skin::panel)
    } else {
        container(
            column![
                skin::heading(tr("How do you want to play?"), 39)
                    .width(Fill)
                    .center(),
                row![
                    card(Mode::Local, "Local", "WoW Forever runs on this device."),
                    card(
                        Mode::Remote,
                        "Remote",
                        "Stream from a PC. Unavailable on Armada.",
                    ),
                ]
                .spacing(18),
            ]
            .spacing(28),
        )
        .width(Fill)
        .max_width(820)
    };
    stack![
        scene.view(screen, light),
        container(scrollable(container(content).center_x(Fill)))
            .padding(24)
            .center(Fill),
    ]
    .into()
}

#[derive(Clone, Copy)]
enum Mode {
    Local,
    Remote,
}

fn card(mode: Mode, title: &'static str, detail: &'static str) -> Element<'static, Message> {
    let local = matches!(mode, Mode::Local);
    button(
        column![
            text(tr(title))
                .font(skin::title_font())
                .size(32)
                .width(Fill)
                .center(),
            canvas(mode).width(112).height(94),
            text(tr(detail))
                .font(skin::body_font())
                .size(20)
                .width(Fill)
                .height(74)
                .center(),
        ]
        .spacing(15)
        .align_x(Alignment::Center),
    )
    .width(Fill)
    .padding([12, 18])
    .style(move |theme, status| {
        let (kind, width) = if local {
            (skin::Button::Selected, 2.0)
        } else {
            (skin::Button::Bronze, 1.0)
        };
        let mut style = skin::button_style(theme, kind, status);
        style.border.width = width;
        style.border.radius = 8.0.into();
        if !local {
            style.border.color = skin::colors(theme).edge_dim;
        }
        style
    })
    .on_press_maybe(local.then_some(Message::Action(Action::Local)))
    .into()
}

impl canvas::Program<Message> for Mode {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let colors = skin::colors(theme);
        let color = match self {
            Self::Local => colors.accent,
            Self::Remote => colors.muted,
        };
        let stroke = canvas::Stroke::default().with_color(color).with_width(2.5);
        let mut screen = |x, y, width, height| {
            let path = canvas::Path::rounded_rectangle(
                Point::new(x, y),
                Size::new(width, height),
                5.0.into(),
            );
            frame.stroke(&path, stroke);
        };
        match self {
            Self::Local => {
                screen(24.0, 8.0, 64.0, 35.0);
                screen(24.0, 49.0, 64.0, 35.0);
                frame.fill_rectangle(Point::new(35.0, 66.0), Size::new(12.0, 2.5), color);
                frame.fill_rectangle(Point::new(40.0, 61.0), Size::new(2.5, 12.0), color);
                frame.fill(&canvas::Path::circle(Point::new(72.0, 64.0), 2.5), color);
                frame.fill(&canvas::Path::circle(Point::new(77.0, 70.0), 2.5), color);
            }
            Self::Remote => {
                screen(16.0, 15.0, 80.0, 50.0);
                frame.fill_rectangle(Point::new(55.0, 65.0), Size::new(2.5, 14.0), color);
                frame.fill_rectangle(Point::new(39.0, 79.0), Size::new(34.0, 2.5), color);
            }
        }
        vec![frame.into_geometry()]
    }
}
