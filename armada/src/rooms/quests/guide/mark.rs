use crate::companion::paint;
use iced::widget::canvas;
use iced::{Color, Point, Rectangle, Renderer, Theme};

pub(crate) struct Mark(&'static str, Color);

pub(crate) fn mark<M>(shape: &'static str, tint: Color, size: f32) -> canvas::Canvas<Mark, M> {
    canvas(Mark(shape, tint)).width(size).height(size)
}

impl<M> canvas::Program<M> for Mark {
    type State = ();
    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: iced::mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut f = paint::frame(renderer, bounds);
        f.scale(bounds.width / 24.);
        let pen = canvas::Stroke::default()
            .with_width(1.65)
            .with_color(self.1)
            .with_line_cap(canvas::LineCap::Round)
            .with_line_join(canvas::LineJoin::Round);
        let circles: &[(f32, f32, f32)] = match self.0 {
            "star" | "done" | "fold" | "goal" | "check" => &[(12., 12., 9.)],
            "gear" => &[(12., 12., 7.), (12., 12., 3.)],
            "pin" => &[(12., 9., 2.5)],
            "search" => &[(10., 10., 7.)],
            "more" => &[(5., 12., 1.), (12., 12., 1.), (19., 12., 1.)],
            "sliders" => &[(8., 6., 2.), (16., 12., 2.), (8., 18., 2.)],
            _ => &[],
        };
        for &(x, y, r) in circles {
            f.stroke(&canvas::Path::circle(Point::new(x, y), r), pen);
        }
        let lines: &[&[u8]] = match self.0 {
            "star" => &[
                &[
                    12, 1, 14, 10, 22, 12, 14, 14, 12, 23, 10, 14, 2, 12, 10, 10, 12, 1,
                ],
                &[12, 2, 12, 22],
            ],
            "map" => &[
                &[2, 5, 9, 2, 16, 5, 22, 2, 22, 19, 16, 22, 9, 19, 2, 22, 2, 5],
                &[9, 2, 9, 19],
                &[16, 5, 16, 22],
            ],
            "layers" => &[
                &[2, 7, 12, 2, 22, 7, 12, 12, 2, 7],
                &[2, 12, 12, 17, 22, 12],
                &[2, 17, 12, 22, 22, 17],
            ],
            "book" => &[&[
                12, 6, 7, 4, 2, 4, 2, 19, 7, 19, 12, 21, 17, 19, 22, 19, 22, 4, 17, 4, 12, 6, 12,
                21,
            ]],
            "sliders" => &[
                &[2, 6, 6, 6],
                &[10, 6, 22, 6],
                &[2, 12, 14, 12],
                &[18, 12, 22, 12],
                &[2, 18, 6, 18],
                &[10, 18, 22, 18],
            ],
            "arrow" | "tracked" => &[&[3, 11, 21, 3, 14, 21, 10, 14, 3, 11]],
            "package" => &[
                &[
                    3, 7, 12, 2, 21, 7, 21, 17, 12, 22, 3, 17, 3, 7, 12, 12, 21, 7,
                ],
                &[12, 12, 12, 22],
                &[8, 5, 16, 10],
            ],
            "swords" => &[
                &[4, 20, 20, 4, 16, 5, 8, 13],
                &[20, 20, 4, 4, 5, 8, 12, 15],
                &[3, 14, 10, 21],
                &[14, 21, 21, 14],
            ],
            "check" | "done" | "fold" => &[&[7, 12, 11, 16, 17, 9]],
            "gear" => &[
                &[12, 2, 12, 5],
                &[12, 19, 12, 22],
                &[2, 12, 5, 12],
                &[19, 12, 22, 12],
                &[5, 5, 7, 7],
                &[17, 17, 19, 19],
                &[5, 19, 7, 17],
                &[17, 7, 19, 5],
            ],
            "pin" => &[&[
                12, 22, 5, 13, 4, 9, 5, 5, 8, 2, 16, 2, 19, 5, 20, 9, 19, 13, 12, 22,
            ]],
            "pause" => &[&[7, 4, 7, 20], &[17, 4, 17, 20]],
            "play" => &[&[6, 3, 20, 12, 6, 21, 6, 3]],
            "skip" => &[&[4, 4, 16, 12, 4, 20, 4, 4], &[20, 4, 20, 20]],
            "search" => &[&[15, 15, 22, 22]],
            "plus" => &[&[2, 12, 22, 12], &[12, 2, 12, 22]],
            "back" | "reset" => &[
                &[9, 3, 3, 9, 9, 15],
                &[3, 9, 17, 9, 21, 13, 21, 16, 17, 20, 10, 20],
            ],
            "route" => &[
                &[12, 1, 12, 5],
                &[4, 5, 18, 5, 22, 10, 18, 15, 4, 15, 4, 5],
                &[12, 15, 12, 23],
            ],
            "list" | "note" => &[
                &[4, 3, 19, 3, 19, 21, 4, 21, 4, 3],
                &[8, 8, 15, 8],
                &[8, 12, 15, 12],
                &[8, 16, 12, 16],
            ],
            _ => &[],
        };
        let path = canvas::Path::new(|p| {
            for line in lines {
                for (i, xy) in line.chunks_exact(2).enumerate() {
                    let at = Point::new(xy[0] as f32, xy[1] as f32);
                    if i == 0 {
                        p.move_to(at);
                    } else {
                        p.line_to(at);
                    }
                }
            }
        });
        f.stroke(&path, pen);
        vec![f.into_geometry()]
    }
}
