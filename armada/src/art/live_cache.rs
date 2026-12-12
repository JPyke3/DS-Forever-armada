use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const MAX_BYTES: u64 = 128 << 20;
const MAX_ENTRIES: usize = 1024;
const MAX_ASSET_FILE: u64 = (8 << 20) + DIGEST_SIZE as u64;
const DIGEST_SIZE: usize = 32;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Build([u8; DIGEST_SIZE]);

impl Build {
    pub(crate) fn read(game: &Path) -> Option<Self> {
        let bytes = super::read_build_info(game).ok()?;
        (!bytes.is_empty()).then(|| Self(Sha256::digest(&bytes).into()))
    }

    pub(crate) fn key(&self, name: &[u8]) -> [u8; DIGEST_SIZE] {
        let mut digest = Sha256::new();
        digest.update(self.0);
        digest.update(name);
        digest.finalize().into()
    }
}

pub(crate) struct Cache {
    dir: PathBuf,
    writer: Option<Writer>,
    max_file: u64,
}

struct Writer {
    _lock: File,
    entries: VecDeque<(PathBuf, u64)>,
    used: u64,
}

impl Cache {
    pub(crate) fn open(root: &Path, game: &Path) -> Option<Self> {
        Self::open_namespace(root, game, "live-assets-v1", MAX_ASSET_FILE)
    }

    pub(crate) fn open_interiors(root: &Path, game: &Path) -> Option<Self> {
        Self::open_namespace(root, game, "interiors-v1", (48 << 20) + DIGEST_SIZE as u64)
    }

    fn open_namespace(root: &Path, game: &Path, namespace: &str, max_file: u64) -> Option<Self> {
        let game = game.canonicalize().ok()?;
        let parent = super::private_cache_parent(root, &game).ok()?;
        let target = parent.join(namespace);
        let dir = super::private_cache_parent(&target, &game).ok()?;
        if dir != target {
            return None;
        }
        let metadata = dir.metadata().ok()?;
        let private = metadata.uid() == unsafe { libc::geteuid() } && metadata.mode() & 0o077 == 0;
        (metadata.is_dir() && private).then_some(Self {
            dir,
            writer: None,
            max_file,
        })
    }

    pub(crate) fn read(&self, build: &Build, fid: u32) -> Option<Vec<u8>> {
        self.read_key(&build.key(&fid.to_le_bytes()))
    }

    pub(crate) fn read_key(&self, key: &[u8; DIGEST_SIZE]) -> Option<Vec<u8>> {
        let mut file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(self.dir.join(hex::encode(key)))
            .ok()?;
        let metadata = file.metadata().ok()?;
        if !metadata.is_file()
            || !(DIGEST_SIZE as u64 + 1..=self.max_file).contains(&metadata.len())
        {
            return None;
        }
        let mut expected = [0; DIGEST_SIZE];
        file.read_exact(&mut expected).ok()?;
        let mut data = Vec::with_capacity(metadata.len() as usize - DIGEST_SIZE);
        file.take(self.max_file + 1 - DIGEST_SIZE as u64)
            .read_to_end(&mut data)
            .ok()?;
        if data.len() + DIGEST_SIZE != metadata.len() as usize || checksum(key, &data) != expected {
            return None;
        }
        Some(data)
    }

    pub(crate) fn store(&mut self, build: &Build, fid: u32, data: &[u8]) -> io::Result<()> {
        self.store_key(&build.key(&fid.to_le_bytes()), data)
    }

    pub(crate) fn store_key(&mut self, key: &[u8; DIGEST_SIZE], data: &[u8]) -> io::Result<()> {
        let size = data.len() as u64 + DIGEST_SIZE as u64;
        if data.is_empty() || size > self.max_file {
            return Ok(());
        }
        let writer = match &mut self.writer {
            Some(writer) => writer,
            None => self.writer.insert(Writer::open(&self.dir)?),
        };
        let stage = self.dir.join(".stage");
        let target = self.dir.join(hex::encode(key));
        writer.make_room(&target, size)?;
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&stage)?;
        let result = file
            .write_all(&checksum(key, data))
            .and_then(|()| file.write_all(data))
            .and_then(|()| fs::rename(&stage, &target));
        if result.is_ok() {
            if let Some(index) = writer.entries.iter().position(|(path, _)| *path == target) {
                writer.used -= writer.entries.remove(index).unwrap().1;
            }
            writer.entries.push_back((target, size));
            writer.used += size;
        } else {
            let _ = fs::remove_file(stage);
        }
        result
    }
}

impl Writer {
    fn open(dir: &Path) -> io::Result<Self> {
        // Keep the directory locked while the worker relies on its size accounting.
        let lock = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(dir)?;
        lock.try_lock().map_err(io::Error::other)?;
        let mut used = 0u64;
        let mut entries = Vec::new();
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name();
            if name == ".stage" {
                fs::remove_file(entry.path())?;
                continue;
            }
            let name = name.as_encoded_bytes();
            if name.len() != DIGEST_SIZE * 2 || !name.iter().all(u8::is_ascii_hexdigit) {
                continue;
            }
            let metadata = entry.metadata()?;
            if metadata.is_file() {
                used = used
                    .checked_add(metadata.len())
                    .ok_or(io::ErrorKind::InvalidData)?;
                entries.push((
                    metadata.modified().unwrap_or(UNIX_EPOCH),
                    metadata.len(),
                    entry.path(),
                ));
            }
        }
        entries.sort_unstable_by_key(|(modified, ..)| *modified);
        Ok(Self {
            _lock: lock,
            entries: entries
                .into_iter()
                .map(|(_, size, path)| (path, size))
                .collect(),
            used,
        })
    }

    fn make_room(&mut self, target: &Path, incoming: u64) -> io::Result<()> {
        let previous = self.entries.iter().find(|(path, _)| path == target);
        let replaces = usize::from(previous.is_some());
        let previous_size = previous.map_or(0, |(_, size)| *size);
        while self.used - previous_size > MAX_BYTES - incoming
            || self.entries.len() - replaces >= MAX_ENTRIES
        {
            let index = self
                .entries
                .iter()
                .position(|(path, _)| path != target)
                .unwrap();
            remove_entry(&self.entries[index].0)?;
            self.used -= self.entries.remove(index).unwrap().1;
        }
        Ok(())
    }
}

fn remove_entry(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

fn checksum(key: &[u8; DIGEST_SIZE], data: &[u8]) -> [u8; DIGEST_SIZE] {
    let mut digest = Sha256::new();
    digest.update(key);
    digest.update(data);
    digest.finalize().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_one_budget_across_builds_and_restarts() {
        let root = tempfile::tempdir().unwrap();
        let game = root.path().join("game");
        fs::create_dir(&game).unwrap();
        let mut cache = Cache::open(root.path(), &game).unwrap();
        let first = Build([1; DIGEST_SIZE]);
        let second = Build([2; DIGEST_SIZE]);
        for fid in 0..MAX_ENTRIES as u32 {
            cache.store(&first, fid, b"icon").unwrap();
        }
        cache.store(&second, 0, b"updated").unwrap();
        assert!(cache.read(&first, 0).is_none());
        assert!(cache.read(&first, 1).is_some());
        assert!(cache.read(&second, 0).is_some());
        let dir = cache.dir.clone();
        drop(cache);

        let oversized = dir.join(hex::encode(first.key(&1u32.to_le_bytes())));
        File::create(&oversized)
            .unwrap()
            .set_len(MAX_BYTES)
            .unwrap();
        let mut cache = Cache::open(root.path(), &game).unwrap();
        cache.store(&second, 1, b"another").unwrap();
        assert!(!oversized.exists());
        assert!(cache.read(&second, 1).is_some());
    }

    #[test]
    fn rejects_corrupt_or_misplaced_payloads() {
        let fixture = tempfile::tempdir().unwrap();
        let game = fixture.path().join("game");
        fs::create_dir(&game).unwrap();
        fs::write(game.join(".build.info"), b"build").unwrap();
        let mut cache = Cache::open(fixture.path(), &game).unwrap();
        let build = Build::read(&game).unwrap();
        let asset = b"verified asset";
        cache.store(&build, 42, asset).unwrap();
        assert_eq!(cache.read(&build, 42).as_deref(), Some(asset.as_slice()));

        let entry = cache.dir.join(hex::encode(build.key(&42u32.to_le_bytes())));
        let other = cache.dir.join(hex::encode(build.key(&43u32.to_le_bytes())));
        fs::copy(&entry, other).unwrap();
        assert!(cache.read(&build, 43).is_none());

        let mut bytes = fs::read(&entry).unwrap();
        bytes[DIGEST_SIZE] ^= 1;
        fs::write(entry, bytes).unwrap();
        assert!(cache.read(&build, 42).is_none());
    }
}
