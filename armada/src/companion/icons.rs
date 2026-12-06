use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, VecDeque};

use iced::widget::image::Handle;

use crate::terrain::TerrainWorker;

const CACHE_LIMIT: usize = 2048;

pub(crate) struct LiveIcons {
    enabled: bool,
    requested: RefCell<BTreeSet<u32>>,
    cache: RefCell<IconCache>,
}

#[derive(Default)]
struct IconCache {
    images: HashMap<u32, Option<Handle>>,
    arrival_order: VecDeque<u32>,
}

impl LiveIcons {
    pub(crate) fn new(enabled: bool) -> Self {
        Self {
            enabled,
            requested: RefCell::default(),
            cache: RefCell::default(),
        }
    }

    pub(crate) fn get(&self, id: u32) -> Option<Handle> {
        if let Some(image) = self.cache.borrow().images.get(&id) {
            return image.clone();
        }
        if self.enabled && id != 0 {
            self.requested.borrow_mut().insert(id);
        }
        None
    }

    pub(super) fn poll(&self, worker: &TerrainWorker) {
        let mut cache = self.cache.borrow_mut();
        while let Some((id, texture)) = worker.take_icon() {
            if cache.images.len() == CACHE_LIMIT
                && let Some(oldest) = cache.arrival_order.pop_front()
            {
                cache.images.remove(&oldest);
            }
            cache.images.insert(id, texture.map(|image| image.handle()));
            cache.arrival_order.push_back(id);
        }

        for id in self.requested.take() {
            if !cache.images.contains_key(&id) {
                worker.request_icon(id);
            }
        }
    }
}
