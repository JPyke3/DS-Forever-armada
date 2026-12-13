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
    inventory_rims: HashMap<u32, HashMap<[u8; 4], Handle>>,
}

impl IconCache {
    fn insert(&mut self, id: u32, image: Option<Handle>) {
        if self.images.len() == CACHE_LIMIT
            && let Some(i) = self
                .arrival_order
                .iter()
                .position(|id| !self.inventory_rims.contains_key(id))
            && let Some(oldest) = self.arrival_order.remove(i)
        {
            self.images.remove(&oldest);
        }
        self.images.insert(id, image);
        self.arrival_order.push_back(id);
    }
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

    pub(crate) fn inventory(&self, ids: BTreeSet<u32>, mut load: impl FnMut(u32)) {
        let mut cache = self.cache.borrow_mut();
        cache.inventory_rims.retain(|id, _| ids.contains(id));
        let mut new = Vec::new();
        for id in ids {
            if let std::collections::hash_map::Entry::Vacant(entry) = cache.inventory_rims.entry(id)
            {
                entry.insert(HashMap::new());
                new.push(id);
            }
        }
        drop(cache);
        for id in new {
            load(id);
        }
    }

    pub(crate) fn in_inventory(&self, id: u32) -> bool {
        self.cache.borrow().inventory_rims.contains_key(&id)
    }

    pub(crate) fn bag_icon(&self, id: u32, icon: Handle, rim: iced::Color) -> Handle {
        let render = || crate::skin::icon::tinted(icon, rim);
        let mut cache = self.cache.borrow_mut();
        match cache.inventory_rims.get_mut(&id) {
            Some(rims) => rims.entry(rim.into_rgba8()).or_insert_with(render).clone(),
            None => render(),
        }
    }

    pub(crate) fn poll(&self, worker: &TerrainWorker) {
        let mut cache = self.cache.borrow_mut();
        while let Some((id, texture)) = worker.take_icon() {
            cache.insert(id, texture.map(|image| image.handle()));
        }

        self.requested.borrow_mut().retain(|&id| {
            !cache.images.contains_key(&id)
                && !worker.request_icon(id)
                && cache.inventory_rims.contains_key(&id)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bag_icons_stay_resident_until_the_items_leave() {
        let icons = LiveIcons::new(true);
        let mut loaded = Vec::new();
        for _ in 0..2 {
            icons.inventory((1..=80).collect(), |id| loaded.push(id));
        }
        assert_eq!(loaded, (1..=80).collect::<Vec<_>>());
        let icon = Handle::from_rgba(1, 1, vec![0; 4]);
        icons.cache.borrow_mut().insert(80, Some(icon.clone()));
        let tile = icons.bag_icon(80, icon.clone(), iced::Color::WHITE);
        let preview = icons.bag_icon(80, icon.clone(), iced::Color::BLACK);
        assert_ne!(tile.id(), preview.id());
        for id in 81..=CACHE_LIMIT as u32 + 81 {
            icons.cache.borrow_mut().insert(id, None);
        }
        assert_eq!(icons.get(80).unwrap().id(), icon.id());
        icons.inventory([80].into(), |_| unreachable!());
        assert_eq!(
            icons.bag_icon(80, icon.clone(), iced::Color::WHITE).id(),
            tile.id()
        );
        assert_eq!(
            icons.bag_icon(80, icon, iced::Color::BLACK).id(),
            preview.id()
        );
        icons.inventory(BTreeSet::new(), |_| unreachable!());
        assert!(!icons.in_inventory(80));
        icons.cache.borrow_mut().insert(9999, None);
        assert!(icons.get(80).is_none());
    }
}
