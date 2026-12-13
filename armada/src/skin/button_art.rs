use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

use iced::advanced::image::{Handle, Image, Renderer as _};
use iced::advanced::layout::{self, Limits, Node};
use iced::advanced::renderer::Style;
use iced::advanced::widget::{Tree, tree};
use iced::advanced::{Layout, Widget, mouse};
use iced::widget::{button, text};
use iced::{Element, Length, Padding, Rectangle, Renderer, Size, Theme};
use image::RgbaImage;
use image::imageops::{self, FilterType};

#[derive(Default)]
pub(crate) struct ButtonArt {
    button: Option<Rc<Plates>>,
    tabs: [Option<Rc<Plate>>; 2],
}

struct Plates {
    up: Option<Plate>,
    down: Option<Plate>,
    disabled: Option<Plate>,
}

impl Plates {
    fn get(&self, status: button::Status) -> Option<&Plate> {
        match status {
            button::Status::Active | button::Status::Hovered => &self.up,
            button::Status::Pressed => &self.down,
            button::Status::Disabled => &self.disabled,
        }
        .as_ref()
    }
}

#[derive(Clone)]
enum Artwork {
    Button(Rc<Plates>),
    Tab(Rc<Plate>),
}

impl Artwork {
    fn get(&self, status: button::Status) -> Option<&Plate> {
        match self {
            Self::Button(plates) => plates.get(status),
            Self::Tab(plate) => Some(plate),
        }
    }
}

impl ButtonArt {
    pub(crate) fn load(pack: Option<&Path>, raster_scale: f32) -> Self {
        let Some(pack) = pack else {
            return Self::default();
        };
        let kit = pack.join("ui/kit");
        let plates = Plates {
            up: Plate::read(&kit, "button_up", false, raster_scale),
            down: Plate::read(&kit, "button_down", false, raster_scale),
            disabled: Plate::read(&kit, "button_disabled", false, raster_scale),
        };
        let available = plates.up.is_some() || plates.down.is_some() || plates.disabled.is_some();
        Self {
            button: available.then(|| Rc::new(plates)),
            tabs: ["tab", "tab_on"]
                .map(|name| Plate::read(&kit, name, true, raster_scale).map(Rc::new)),
        }
    }

    pub(crate) fn button<'a, M: 'a>(
        &self,
        label: text::Text<'a>,
        padding: impl Into<Padding>,
        style: impl Fn(&Theme, button::Status) -> button::Style + 'a,
    ) -> button::Button<'a, M> {
        Self::with_art(
            self.button.clone().map(Artwork::Button),
            label,
            padding,
            style,
        )
    }

    pub(crate) fn tab<'a, M: 'a>(
        &self,
        label: impl Into<Element<'a, M>>,
        active: bool,
        style: impl Fn(&Theme, button::Status) -> button::Style + 'a,
    ) -> button::Button<'a, M> {
        Self::with_art(
            self.tabs[usize::from(active)].clone().map(Artwork::Tab),
            label,
            [4, 3],
            style,
        )
    }

    fn with_art<'a, M: 'a>(
        art: Option<Artwork>,
        label: impl Into<Element<'a, M>>,
        padding: impl Into<Padding>,
        style: impl Fn(&Theme, button::Status) -> button::Style + 'a,
    ) -> button::Button<'a, M> {
        let Some(art) = art else {
            return button(label).padding(padding).style(style);
        };
        let appearance = Rc::new(Cell::new((button::Status::Active, 0.0)));
        let content = PlateLabel {
            label: label.into(),
            padding: padding.into(),
            art: art.clone(),
            appearance: Rc::clone(&appearance),
        };
        // Iced resolves the native button's status immediately before drawing its content.
        button(Element::new(content))
            .padding(0)
            .style(move |theme, status| {
                let mut style = style(theme, status);
                if art.get(status).is_some() {
                    style.background = None;
                    if status != button::Status::Hovered && style.shadow.color.a == 0.0 {
                        style.border.width = 0.0;
                    }
                }
                appearance.set((status, style.border.width));
                style
            })
    }
}

struct PlateLabel<'a, M> {
    label: Element<'a, M>,
    padding: Padding,
    art: Artwork,
    appearance: Rc<Cell<(button::Status, f32)>>,
}

impl<M> Widget<M, Theme, Renderer> for PlateLabel<'_, M> {
    fn tag(&self) -> tree::Tag {
        self.label.as_widget().tag()
    }

    fn state(&self) -> tree::State {
        self.label.as_widget().state()
    }

    fn children(&self) -> Vec<Tree> {
        self.label.as_widget().children()
    }

    fn diff(&self, tree: &mut Tree) {
        self.label.as_widget().diff(tree);
    }

    fn size(&self) -> Size<Length> {
        self.label.as_widget().size()
    }

    fn layout(&self, tree: &mut Tree, renderer: &Renderer, limits: &Limits) -> Node {
        let size = self.size();
        layout::padded(limits, size.width, size.height, self.padding, |limits| {
            self.label.as_widget().layout(tree, renderer, limits)
        })
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let (status, border) = self.appearance.get();
        if let Some(plate) = self.art.get(status) {
            let mut bounds = layout.bounds();
            if status == button::Status::Pressed {
                bounds = bounds.shrink([bounds.height * 0.03, bounds.width * 0.03]);
            }
            plate.draw(renderer, bounds.shrink(border));
        }
        self.label.as_widget().draw(
            tree,
            renderer,
            theme,
            style,
            layout.children().next().expect("button label"),
            cursor,
            viewport,
        );
    }
}

struct Plate {
    left: RgbaImage,
    center: RgbaImage,
    right: RgbaImage,
    raster_scale: f32,
    rendered: RefCell<HashMap<(u32, u32), Handle>>,
}

impl Plate {
    fn read(kit: &Path, name: &str, flip: bool, raster_scale: f32) -> Option<Self> {
        let read = |part| {
            let image = image::open(kit.join(format!("{name}_{part}.png")))
                .ok()?
                .into_rgba8();
            Some(if flip {
                imageops::flip_vertical(&image)
            } else {
                image
            })
        };
        Some(Self {
            left: read("left")?,
            center: read("center")?,
            right: read("right")?,
            raster_scale,
            rendered: RefCell::default(),
        })
    }

    fn draw(&self, renderer: &mut Renderer, bounds: Rectangle) {
        let scale = self.raster_scale;
        let size = (
            (bounds.width * scale).round() as u32,
            (bounds.height * scale).round() as u32,
        );
        if size.0 == 0 || size.1 == 0 {
            return;
        }
        let mut rendered = self.rendered.borrow_mut();
        if rendered.len() == 32 && !rendered.contains_key(&size) {
            rendered.clear();
        }
        let handle = rendered
            .entry(size)
            .or_insert_with(|| self.compose(size.0, size.1));
        // Tiny-Skia rounds placement in source pixels. Compose the slices at the
        // button's size so a stretched strip cannot open a gap between the caps.
        renderer.draw_image(
            Image::from(&*handle),
            Rectangle {
                x: (bounds.x * scale).round() / scale,
                y: (bounds.y * scale).round() / scale,
                width: size.0 as f32 / scale,
                height: size.1 as f32 / scale,
            },
        );
    }

    fn compose(&self, width: u32, height: u32) -> Handle {
        let scale = height as f32 / self.left.height() as f32;
        let natural_width = |source: &RgbaImage| (source.width() as f32 * scale).round() as u32;
        let left_width = natural_width(&self.left).min(width / 2);
        let right_width = natural_width(&self.right).max(1).min(width - left_width);
        let right_x = width - right_width;
        let mut pixels = RgbaImage::new(width, height);
        let mut draw = |source: &RgbaImage, left, used, x, target_width| {
            if target_width == 0 {
                return;
            }
            let source = imageops::crop_imm(source, left, 0, used, source.height());
            let scaled = imageops::resize(&*source, target_width, height, FilterType::Triangle);
            imageops::replace(&mut pixels, &scaled, i64::from(x), 0);
        };
        let visible = |width: u32, source: &RgbaImage| {
            if width >= natural_width(source) {
                source.width()
            } else {
                ((width as f32 / scale) as u32).clamp(1, source.width())
            }
        };
        let right_used = visible(right_width, &self.right);
        draw(
            &self.left,
            0,
            visible(left_width, &self.left),
            0,
            left_width,
        );
        draw(
            &self.center,
            0,
            self.center.width(),
            left_width,
            right_x - left_width,
        );
        draw(
            &self.right,
            self.right.width() - right_used,
            right_used,
            right_x,
            right_width,
        );
        Handle::from_rgba(width, height, pixels.into_raw())
    }
}
