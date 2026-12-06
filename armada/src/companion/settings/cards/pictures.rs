use std::f32::consts::TAU;

use iced::widget::canvas::{self, Frame, Path};
use iced::{Color, Font, Point, Rectangle, Renderer, Size, Theme, Vector, mouse};

use crate::companion::{controller::Kind, paint};

const INK: Color = rgb(14, 16, 15);
const RIM: Color = rgb(112, 96, 65);
const GOLD: Color = rgb(227, 185, 65);
const PAPER: Color = rgb(214, 195, 140);
const BLUE: Color = rgb(80, 143, 164);
const GREEN: Color = rgb(126, 160, 88);
const RED: Color = rgb(184, 72, 56);
const PURPLE: Color = rgb(140, 101, 185);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::companion) enum Picture {
    Theme,
    Display,
    Home,
    Rest,
    Swing,
    Clock,
    Xp,
    ResetHome,
    Map,
    Hud,
    Target,
    Party,
    Navigation,
    Windows,
    Buttons,
    Glyphs,
    SmartY,
    Hold,
    Wheel(Kind),
    Pet,
    Combat,
    Polestar,
    Spoken,
    Manners,
    Sparkles,
    Graphics,
    QuestTrail,
    Frames,
    Memory,
    VideoMemory,
}

impl canvas::Program<super::Message> for Picture {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = paint::frame(renderer, bounds);
        let well = Path::rounded_rectangle(Point::ORIGIN, bounds.size(), 5.0.into());
        frame.fill(
            &well,
            canvas::Gradient::Linear(
                canvas::gradient::Linear::new(Point::ORIGIN, Point::new(0.0, bounds.height))
                    .add_stop(0.0, rgb(39, 54, 54))
                    .add_stop(0.55, rgb(28, 37, 35))
                    .add_stop(1.0, INK),
            ),
        );
        let width = if matches!(self, Self::Theme | Self::SmartY) {
            432.0
        } else {
            216.0
        };
        let scale = (bounds.width / width).min(bounds.height / 108.0);
        frame.translate(Vector::new(
            (bounds.width - width * scale) / 2.0,
            (bounds.height - 108.0 * scale) / 2.0,
        ));
        frame.scale(scale);
        self.figure(&mut frame);
        vec![frame.into_geometry()]
    }
}

impl Picture {
    fn figure(self, f: &mut Frame) {
        match self {
            Self::Theme => {
                plate(f, [6., 9., 420., 90.], INK);
                words(f, "Settings", 49., 23., 11., GOLD);
                for x in [20., 68., 116., 164., 212., 260.] {
                    plate(f, [x, 33., 44., 10.], rgb(62, 48, 29));
                }
                for x in [20., 117., 214., 311.] {
                    plate(f, [x, 54., 93., 36.], rgb(38, 30, 18));
                    rect(f, [x + 5., 58., 83., 17.], rgb(37, 56, 55));
                    rect(f, [x + 6., 81., 36., 2.], PAPER);
                }
            }
            Self::Display => {
                plate(f, [33., 9., 115., 49.], rgb(89, 67, 40));
                f.with_save(|f| {
                    f.translate(Vector::new(33., 9.));
                    f.scale(0.47_f32);
                    map(f);
                });
                plate(f, [33., 63., 115., 36.], INK);
                rect(f, [39., 68., 51., 26.], rgb(59, 82, 53));
                for x in [103., 116., 129.] {
                    dot(f, x, 88., 4., BLUE);
                }
                line(f, (160., 34.), (181., 34.), PAPER, 2.);
                line(f, (181., 34.), (181., 76.), PAPER, 2.);
                arrow(f, 181., 79., PAPER);
            }
            Self::Home | Self::ResetHome => {
                plate(f, [25., 11., 166., 86.], INK);
                rect(f, [30., 47., 72., 38.], rgb(29, 38, 28));
                map_lines(f, 31., 49., 0.35);
                rect(f, [106., 47., 78., 13.], rgb(43, 42, 32));
                rect(f, [106., 65., 78., 20.], rgb(39, 32, 34));
                for x in (33..182).step_by(13) {
                    dot(f, x as f32, 91., 2.4, RIM);
                }
                if self == Self::ResetHome {
                    dot(f, 152., 35., 14., rgb(51, 38, 21));
                    words(f, "↺", 152., 35., 23., GOLD);
                } else {
                    rect(f, [52., 23., 72., 6.], BLUE);
                    rect(f, [52., 31., 50., 3.], GREEN);
                }
            }
            Self::Rest => {
                plate(f, [20., 16., 176., 76.], INK);
                dot(f, 134., 38., 21., rgb(77, 107, 72));
                for (x, y, color) in [
                    (134., 62., GOLD),
                    (118., 75., BLUE),
                    (150., 75., GREEN),
                    (134., 86., RED),
                ] {
                    f.fill(
                        &paint::polygon([
                            Point::new(x, y - 6.),
                            Point::new(x + 6., y),
                            Point::new(x, y + 6.),
                            Point::new(x - 6., y),
                        ]),
                        color,
                    );
                }
                rect(f, [32., 69., 57., 4.], RIM);
                rect(f, [32., 77., 42., 3.], RIM);
            }
            Self::Swing => {
                plate(f, [19., 20., 178., 67.], rgb(29, 21, 19));
                line(f, (22., 25.), (193., 25.), RED, 2.);
                bar(f, 36., 65., 144., 9., 0.63, GOLD);
                line(f, (36., 59.), (36., 75.), PAPER, 1.);
                line(f, (180., 59.), (180., 75.), PAPER, 1.);
            }
            Self::Clock => {
                words(f, "12:30", 108., 24., 20., PAPER);
                for (x, color) in [(43., PURPLE), (85., BLUE), (128., GOLD), (170., GREEN)] {
                    slot(f, x, 49., color);
                    rect(f, [x - 8., 75., 16., 3.], PAPER);
                }
            }
            Self::Xp => {
                bar(f, 15., 27., 186., 10., 0.62, PURPLE);
                for x in (35..201).step_by(20) {
                    rect(f, [x as f32, 27., 1., 10.], RIM);
                }
                for x in [54., 108., 162.] {
                    paint::outline(f, &Path::circle(Point::new(x, 68.), 13.), RIM, 1.);
                }
            }
            Self::Map | Self::Memory | Self::Navigation | Self::QuestTrail => {
                map(f);
                if matches!(self, Self::Map | Self::QuestTrail) {
                    paint::outline(
                        f,
                        &Path::rectangle(Point::new(86., 34.), Size::new(46., 38.)),
                        GOLD,
                        2.,
                    );
                }
            }
            Self::Hud => {
                bar(f, 33., 34., 150., 13., 0.78, GREEN);
                bar(f, 33., 52., 150., 7., 0.57, BLUE);
                bar(f, 70., 75., 96., 8., 0.81, GREEN);
                dot(f, 59., 79., 7., RIM);
                for x in [139., 157., 175.] {
                    dot(f, x, 23., 4., GOLD);
                }
            }
            Self::Target => {
                unit(f, 22., 39., 0.7, GREEN);
                unit(f, 116., 39., 0.4, RED);
                paint::outline(f, &Path::circle(Point::new(169., 46.), 11.), GOLD, 1.5);
            }
            Self::Party => {
                for (y, amount, shade) in [(18., 0.8, GREEN), (47., 0.5, BLUE), (76., 0.9, PURPLE)]
                {
                    unit(f, 34., y, amount, shade);
                    rect(f, [123., y + 7., 54., 4.], shade);
                }
            }
            Self::Windows => {
                for (x, y) in [(30., 18.), (79., 41.)] {
                    plate(f, [x, y, 105., 52.], rgb(56, 45, 29));
                    rect(f, [x + 5., y + 5., 95., 5.], BLUE);
                    for dy in [20., 28., 36.] {
                        rect(f, [x + 11., y + dy, 57., 2.], RIM);
                    }
                }
            }
            Self::Buttons | Self::Glyphs => {
                let shape = Path::rounded_rectangle(
                    Point::new(34., 15.),
                    Size::new(148., 78.),
                    36.0.into(),
                );
                f.fill(&shape, rgb(64, 65, 63));
                paint::outline(f, &shape, rgb(101, 105, 99), 1.5);
                if self == Self::Buttons {
                    rect(f, [60., 48., 29., 10.], INK);
                    rect(f, [69., 39., 10., 28.], INK);
                    for (x, y, label) in [
                        (143., 35., "X"),
                        (125., 53., "Y"),
                        (161., 53., "A"),
                        (143., 71., "B"),
                    ] {
                        glyph(f, x, y, label);
                    }
                } else {
                    for (x, label) in [(59., "A"), (91., "B"), (124., "X"), (156., "Y")] {
                        glyph(f, x, 54., label);
                    }
                }
            }
            Self::SmartY => {
                glyph(f, 53., 54., "Y");
                for (x, color) in [(113., PAPER), (170., BLUE), (228., GREEN), (285., PURPLE)] {
                    slot(f, x, 42., color);
                }
                line(f, (72., 54.), (101., 54.), RIM, 1.5);
            }
            Self::Hold => {
                dot(f, 57., 54., 25., BLUE);
                paint::outline(f, &Path::circle(Point::new(57., 54.), 26.), PAPER, 2.5);
                glyph(f, 73., 35., "A");
                bar(f, 98., 49., 89., 9., 0.67, GOLD);
                rect(f, [102., 65., 59., 3.], rgb(124, 124, 101));
            }
            Self::Wheel(kind) => wheel(f, kind),
            Self::Pet => {
                for (x, y) in [(78., 46.), (95., 32.), (118., 32.), (137., 46.)] {
                    dot(f, x, y, 9., PAPER);
                }
                dot(f, 108., 67., 21., PAPER);
                words(f, "B", 158., 76., 16., GOLD);
            }
            Self::Combat => {
                line(f, (69., 29.), (141., 78.), PAPER, 5.);
                line(f, (146., 29.), (74., 78.), BLUE, 5.);
                line(f, (75., 61.), (89., 80.), GOLD, 4.);
                line(f, (126., 80.), (140., 61.), GOLD, 4.);
            }
            Self::Polestar => {
                plate(f, [32., 14., 152., 22.], rgb(56, 47, 71));
                rect(f, [45., 21., 90., 3.], PAPER);
                rect(f, [45., 27., 46., 2.], RIM);
                arrow(f, 108., 55., PAPER);
            }
            Self::Spoken => {
                plate(f, [31., 15., 98., 78.], rgb(142, 107, 55));
                for y in [27., 38., 49., 60., 71., 82.] {
                    rect(
                        f,
                        [44., y, if y == 82. { 34. } else { 66. }, 2.],
                        rgb(83, 60, 33),
                    );
                }
                f.fill(
                    &paint::polygon([
                        Point::new(143., 45.),
                        Point::new(153., 45.),
                        Point::new(164., 35.),
                        Point::new(164., 73.),
                        Point::new(153., 63.),
                        Point::new(143., 63.),
                    ]),
                    GOLD,
                );
                for radius in [18., 26., 34.] {
                    let sound = Path::new(|p| {
                        p.move_to(Point::new(160. + radius * 0.7, 54. - radius * 0.7));
                        p.quadratic_curve_to(
                            Point::new(164. + radius * 1.3, 54.),
                            Point::new(160. + radius * 0.7, 54. + radius * 0.7),
                        );
                    });
                    paint::outline(f, &sound, GOLD, 1.8);
                }
            }
            Self::Manners => {
                for (x, color) in [(61., BLUE), (97., GREEN), (133., PURPLE)] {
                    slot(f, x, 24., color);
                }
                words(f, "♥", 104., 61., 22., RED);
                for (x, color) in [(43., RED), (78., GREEN), (114., BLUE), (150., GOLD)] {
                    rect(f, [x, 81., 23., 5.], color);
                }
            }
            Self::Sparkles => {
                dot(f, 108., 65., 21., rgb(104, 81, 35));
                dot(f, 108., 58., 16., rgb(171, 128, 50));
                for (x, y, size) in [
                    (56., 42., 6.),
                    (83., 27., 7.),
                    (111., 17., 9.),
                    (137., 35., 8.),
                    (162., 56., 6.),
                ] {
                    line(f, (x - size, y), (x + size, y), PAPER, 1.6);
                    line(f, (x, y - size), (x, y + size), PAPER, 1.6);
                }
            }
            Self::Graphics | Self::VideoMemory => {
                let color = if self == Self::Graphics { GOLD } else { BLUE };
                plate(f, [79., 26., 58., 55.], rgb(34, 38, 32));
                paint::outline(
                    f,
                    &Path::rectangle(Point::new(89., 36.), Size::new(38., 35.)),
                    color,
                    1.7,
                );
                for x in [90., 102., 114., 126.] {
                    line(f, (x, 16.), (x, 26.), color, 2.);
                    line(f, (x, 81.), (x, 91.), color, 2.);
                }
            }
            Self::Frames => {
                dot(f, 61., 25., 7., GOLD);
                bar(f, 29., 43., 162., 10., 0.86, GOLD);
                bar(f, 41., 72., 150., 8., 0.7, RED);
                for x in (36..180).step_by(6) {
                    line(f, (x as f32, 42.), (x as f32, 54.), INK, 1.);
                }
            }
        }
    }
}

fn rect(f: &mut Frame, [x, y, w, h]: [f32; 4], color: Color) {
    f.fill_rectangle(Point::new(x, y), Size::new(w, h), color);
}

fn plate(f: &mut Frame, [x, y, w, h]: [f32; 4], color: Color) {
    let path = Path::rounded_rectangle(Point::new(x, y), Size::new(w, h), 4.0.into());
    f.fill(&path, color);
    paint::outline(f, &path, RIM, 1.2);
}

fn line(f: &mut Frame, (x, y): (f32, f32), (r, b): (f32, f32), color: Color, width: f32) {
    paint::outline(
        f,
        &Path::line(Point::new(x, y), Point::new(r, b)),
        color,
        width,
    );
}

fn dot(f: &mut Frame, x: f32, y: f32, radius: f32, color: Color) {
    f.fill(&Path::circle(Point::new(x, y), radius), color);
}

fn words(f: &mut Frame, value: &str, x: f32, y: f32, size: f32, color: Color) {
    paint::label(f, value, Point::new(x, y), size, color, Font::DEFAULT);
}

fn glyph(f: &mut Frame, x: f32, y: f32, word: &str) {
    dot(f, x, y, 10., RIM);
    dot(f, x, y, 8.8, INK);
    words(f, word, x, y, 12., PAPER);
}

fn bar(f: &mut Frame, x: f32, y: f32, width: f32, height: f32, value: f32, color: Color) {
    plate(f, [x, y, width, height], INK);
    rect(
        f,
        [x + 2., y + 2., (width - 4.) * value, height - 4.],
        color,
    );
}

fn slot(f: &mut Frame, x: f32, y: f32, color: Color) {
    plate(f, [x - 10., y, 22., 22.], INK);
    dot(f, x + 1., y + 11., 6., color);
}

fn unit(f: &mut Frame, x: f32, y: f32, value: f32, color: Color) {
    slot(f, x + 10., y, color);
    bar(f, x + 22., y + 2., 68., 9., value, color);
    bar(f, x + 22., y + 14., 68., 6., 0.65, BLUE);
}

fn arrow(f: &mut Frame, x: f32, y: f32, color: Color) {
    f.fill(
        &paint::polygon([
            Point::new(x, y - 12.),
            Point::new(x - 10., y + 12.),
            Point::new(x, y + 7.),
            Point::new(x + 10., y + 12.),
        ]),
        color,
    );
}

fn map(f: &mut Frame) {
    plate(f, [16., 12., 184., 84.], rgb(66, 80, 49));
    dot(f, 50., 42., 24., rgb(83, 96, 58));
    dot(f, 151., 66., 25., rgb(49, 77, 62));
    map_lines(f, 17., 12., 1.);
    dot(f, 119., 50., 8., BLUE);
    arrow(f, 119., 49., PAPER);
}

fn map_lines(f: &mut Frame, x: f32, y: f32, scale: f32) {
    f.with_save(|f| {
        f.translate(Vector::new(x, y));
        f.scale(scale);
        let road = Path::new(|p| {
            p.move_to(Point::new(0., 28.));
            p.bezier_curve_to(
                Point::new(50., 15.),
                Point::new(105., 66.),
                Point::new(184., 37.),
            );
            p.move_to(Point::new(98., 0.));
            p.quadratic_curve_to(Point::new(82., 49.), Point::new(129., 84.));
        });
        paint::outline(f, &road, rgb(164, 145, 91), 2.2);
    });
}

fn wheel(f: &mut Frame, kind: Kind) {
    let colors = match kind {
        Kind::Pause => [GOLD, RED, BLUE, GREEN, GOLD, BLUE, GREEN, RED],
        Kind::Item => [BLUE, BLUE, GOLD, BLUE, BLUE, GOLD, BLUE, BLUE],
        Kind::Spell | Kind::Left | Kind::Right => {
            [PURPLE, GOLD, BLUE, RED, GREEN, PURPLE, BLUE, GOLD]
        }
    };
    dot(f, 108., 54., 43., RIM);
    dot(f, 108., 54., 41.5, INK);
    for (i, color) in colors.into_iter().enumerate() {
        let angle = i as f32 * TAU / 8.0;
        let (sin, cos) = angle.sin_cos();
        line(
            f,
            (108. + cos * 16., 54. + sin * 16.),
            (108. + cos * 40., 54. + sin * 40.),
            RIM,
            1.,
        );
        let (sin, cos) = (angle + TAU / 16.).sin_cos();
        dot(f, 108. + cos * 29., 54. + sin * 29., 5., color);
    }
    glyph(f, 108., 54., "A");
}

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::from_rgb(r as f32 / 255., g as f32 / 255., b as f32 / 255.)
}
