use crate::core::image;
use crate::core::Size;
use crate::graphics;
use crate::graphics::image::image_rs;
use crate::image::atlas::{self, Atlas};

use rustc_hash::{FxHashMap, FxHashSet};

use std::collections::VecDeque;

const MAX_RECENT_IMAGES: usize = 64;
const MAX_RECENT_BYTES: u64 = 8 * 1024 * 1024;
const MAX_RECENT_IMAGE_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Debug)]
struct DeviceImage {
    entry: atlas::Entry,
    reusable: bool,
}

impl DeviceImage {
    fn new(handle: &image::Handle, entry: atlas::Entry) -> Self {
        Self {
            entry,
            reusable: !matches!(handle, image::Handle::Path(..)),
        }
    }

    fn bytes(&self) -> u64 {
        let size = self.entry.size();
        u64::from(size.width) * u64::from(size.height) * 4
    }
}

/// Entry in cache corresponding to an image handle
#[derive(Debug)]
enum Memory {
    /// Image data on host
    Host(image_rs::ImageBuffer<image_rs::Rgba<u8>, image::Bytes>),
    /// Storage entry
    Device(DeviceImage),
    /// Image not found
    NotFound,
    /// Invalid image data
    Invalid,
}

impl Memory {
    /// Width and height of image
    pub fn dimensions(&self) -> Size<u32> {
        match self {
            Memory::Host(image) => {
                let (width, height) = image.dimensions();

                Size::new(width, height)
            }
            Memory::Device(image) => image.entry.size(),
            Memory::NotFound => Size::new(1, 1),
            Memory::Invalid => Size::new(1, 1),
        }
    }
}

#[derive(Debug, Default)]
struct Recent {
    images: VecDeque<(image::Id, DeviceImage)>,
    bytes: u64,
}

impl Recent {
    fn take(&mut self, id: image::Id) -> Option<DeviceImage> {
        let index = self.images.iter().position(|(key, _)| *key == id)?;
        let (_, image) = self.images.remove(index).unwrap();
        self.bytes -= image.bytes();
        Some(image)
    }

    fn insert(
        &mut self,
        id: image::Id,
        image: DeviceImage,
        mut release: impl FnMut(&atlas::Entry),
    ) {
        let bytes = image.bytes();
        if !image.reusable || bytes > MAX_RECENT_IMAGE_BYTES {
            release(&image.entry);
            return;
        }

        while self.images.len() == MAX_RECENT_IMAGES
            || self.bytes + bytes > MAX_RECENT_BYTES
        {
            let (_, oldest) = self.images.pop_front().unwrap();
            self.bytes -= oldest.bytes();
            release(&oldest.entry);
        }

        self.bytes += bytes;
        self.images.push_back((id, image));
    }
}

/// Caches image raster data
#[derive(Debug, Default)]
pub struct Cache {
    map: FxHashMap<image::Id, Memory>,
    hits: FxHashSet<image::Id>,
    recent: Recent,
}

impl Cache {
    pub fn measure(&mut self, handle: &image::Handle) -> Size<u32> {
        self.load(handle).dimensions()
    }

    fn load(&mut self, handle: &image::Handle) -> &mut Memory {
        let id = handle.id();
        let _ = self.hits.insert(id);
        self.map.entry(id).or_insert_with(|| {
            if let Some(image) = self.recent.take(id) {
                return Memory::Device(image);
            }
            match graphics::image::load(handle) {
                Ok(image) => Memory::Host(image),
                Err(image_rs::error::ImageError::IoError(_)) => {
                    Memory::NotFound
                }
                Err(_) => Memory::Invalid,
            }
        })
    }

    /// Load image and upload raster data
    pub fn upload(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        handle: &image::Handle,
        atlas: &mut Atlas,
    ) -> Option<&atlas::Entry> {
        let memory = self.load(handle);

        if let Memory::Host(image) = memory {
            let (width, height) = image.dimensions();

            let entry = atlas.upload(device, encoder, width, height, image)?;

            *memory = Memory::Device(DeviceImage::new(handle, entry));
        }

        if let Memory::Device(image) = memory {
            Some(&image.entry)
        } else {
            None
        }
    }

    /// Keep current hits and a bounded set of recently used device allocations.
    pub fn trim(&mut self, mut release: impl FnMut(&atlas::Entry)) {
        for (id, memory) in self.map.extract_if(|id, _| !self.hits.contains(id))
        {
            if let Memory::Device(image) = memory {
                self.recent.insert(id, image, &mut release);
            }
        }
        self.hits.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add_device(cache: &mut Cache, handle: &image::Handle, size: Size<u32>) {
        let id = handle.id();
        let _ = cache.hits.insert(id);
        let _ = cache.map.insert(
            id,
            Memory::Device(DeviceImage::new(
                handle,
                atlas::Entry::Fragmented {
                    size,
                    fragments: Vec::new(),
                },
            )),
        );
    }

    fn leave(cache: &mut Cache) {
        cache.trim(|_| ());
        cache.trim(|_| ());
    }

    #[test]
    fn recent_device_images_are_reused_and_large_rasters_are_released() {
        let mut cache = Cache::default();
        let art = image::Handle::from_rgba(1, 1, vec![0; 4]);
        let terrain = image::Handle::from_rgba(1, 1, vec![0; 4]);
        let terrain_size = Size::new(1600, 1125);
        add_device(&mut cache, &art, Size::new(679, 678));
        add_device(&mut cache, &terrain, terrain_size);

        cache.trim(|_| panic!("current image was released"));
        cache.trim(|entry| assert_eq!(entry.size(), terrain_size));

        assert!(matches!(cache.load(&art), Memory::Device(_)));
        assert!(matches!(cache.load(&terrain), Memory::Host(_)));
    }

    #[test]
    fn idle_image_count_is_bounded_and_using_an_image_renews_it() {
        let mut cache = Cache::default();
        let handles: Vec<_> = (0..=MAX_RECENT_IMAGES)
            .map(|_| image::Handle::from_rgba(1, 1, vec![0; 4]))
            .collect();
        for handle in &handles[..MAX_RECENT_IMAGES] {
            add_device(&mut cache, handle, Size::new(1, 1));
            leave(&mut cache);
        }
        assert!(matches!(cache.load(&handles[0]), Memory::Device(_)));
        leave(&mut cache);
        add_device(&mut cache, &handles[MAX_RECENT_IMAGES], Size::new(1, 1));
        leave(&mut cache);

        assert_eq!(cache.recent.images.len(), MAX_RECENT_IMAGES);
        assert!(matches!(cache.load(&handles[0]), Memory::Device(_)));
        assert!(matches!(cache.load(&handles[1]), Memory::Host(_)));
    }

    #[test]
    fn idle_image_bytes_are_bounded_independently_of_count() {
        let mut cache = Cache::default();
        let handles: Vec<_> = (0..5)
            .map(|_| image::Handle::from_rgba(1, 1, vec![0; 4]))
            .collect();
        for handle in &handles[..4] {
            add_device(&mut cache, handle, Size::new(512, 1024));
            leave(&mut cache);
        }
        assert_eq!(cache.recent.bytes, MAX_RECENT_BYTES);

        add_device(&mut cache, &handles[4], Size::new(1, 1));
        cache.trim(|_| panic!("current image was released"));
        let mut released = Vec::new();
        cache.trim(|entry| released.push(entry.size()));
        assert_eq!(released, [Size::new(512, 1024)]);
        assert!(cache.recent.bytes <= MAX_RECENT_BYTES);
        assert!(matches!(cache.load(&handles[0]), Memory::Host(_)));
        assert!(matches!(cache.load(&handles[1]), Memory::Device(_)));
    }

    #[test]
    fn idle_paths_and_missing_files_are_not_retained() {
        let mut cache = Cache::default();
        let path = image::Handle::from_path("");
        assert!(matches!(cache.load(&path), Memory::NotFound));
        leave(&mut cache);
        assert!(!cache.map.contains_key(&path.id()));

        let size = Size::new(96, 96);
        add_device(&mut cache, &path, size);
        cache.trim(|_| panic!("active art was released"));
        let mut released = Vec::new();
        cache.trim(|entry| released.push(entry.size()));
        assert_eq!(released, [size]);
        assert!(matches!(cache.load(&path), Memory::NotFound));
    }
}
