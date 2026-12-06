use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gtk::gdk::prelude::GdkCairoContextExt;
use gtk::{cairo, gdk_pixbuf, glib, prelude::*};

use crate::terrain::{MapFrame, MapRequest, MapView, TerrainWorker};

pub struct TerrainView {
    worker: Rc<TerrainWorker>,
    view: MapView,
    current: Option<(MapFrame, gdk_pixbuf::Pixbuf)>,
}

impl TerrainView {
    pub fn new(worker: Rc<TerrainWorker>, view: MapView) -> Rc<RefCell<Self>> {
        Rc::new(RefCell::new(Self {
            worker,
            view,
            current: None,
        }))
    }

    pub fn connect(
        this: &Rc<RefCell<Self>>,
        canvas: &gtk::DrawingArea,
        unavailable: &gtk::Label,
        request: impl Fn(i32, i32) -> Option<MapRequest> + 'static,
    ) {
        let terrain = Rc::downgrade(this);
        let canvas = canvas.downgrade();
        let unavailable = unavailable.downgrade();
        glib::timeout_add_local(Duration::from_millis(150), move || {
            let (Some(terrain), Some(canvas)) = (terrain.upgrade(), canvas.upgrade()) else {
                return glib::ControlFlow::Break;
            };
            if !canvas.is_mapped() {
                return glib::ControlFlow::Continue;
            }
            let mut terrain = terrain.borrow_mut();
            let request = request(canvas.width(), canvas.height());
            if request.is_none() && terrain.current.take().is_some() {
                canvas.queue_draw();
            }
            if let Some(result) = terrain.worker.take_frame(terrain.view) {
                terrain.current = result
                    .ok()
                    .flatten()
                    .filter(|frame| request.is_some_and(|request| request.map_id() == frame.map_id))
                    .map(|frame| {
                        let image = frame.image.pixbuf();
                        (frame, image)
                    });
                canvas.queue_draw();
            }
            terrain.worker.request_frame(terrain.view, request);
            if let Some(unavailable) = unavailable.upgrade() {
                unavailable.set_visible(terrain.current.is_none());
            }
            glib::ControlFlow::Continue
        });
    }

    pub fn clear(&mut self) {
        self.worker.request_frame(self.view, None);
        self.current = None;
    }

    pub fn draw(&self, cr: &cairo::Context, width: f64, height: f64) -> bool {
        let Some((frame, image)) = &self.current else {
            return false;
        };
        let _ = cr.save();
        cr.scale(
            width / f64::from(frame.image.width()),
            height / f64::from(frame.image.height()),
        );
        cr.set_source_pixbuf(image, 0., 0.);
        let _ = cr.paint();
        let _ = cr.restore();
        true
    }

    pub fn project(
        &self,
        marker: Option<(f64, f64)>,
        width: f64,
        height: f64,
    ) -> Option<(f64, f64)> {
        let (frame, _) = self.current.as_ref()?;
        let (x, y) = match marker {
            Some((x, y)) => frame.marker_pixel(x, y)?,
            None => frame.player_pixel(),
        };
        Some((
            x * width / f64::from(frame.image.width()),
            y * height / f64::from(frame.image.height()),
        ))
    }
}
