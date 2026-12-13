use glib::{Checksum, ChecksumType, compute_checksum_for_data};
use std::env;
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub(crate) mod casc;
pub(crate) mod db2;
pub(crate) mod dungeons;
mod kit;
pub(crate) mod live_cache;
pub(crate) mod pixels;
pub(crate) mod tga;

const RECIPE: &[u8] = include_bytes!("../harvest/kit.json");
const MAX_BUILD_INFO: u64 = 1 << 20;
const HARVEST_TIMEOUT: Duration = Duration::from_secs(75);

pub fn cached_art(game_root: &Path) -> Option<PathBuf> {
    ready_pack(art_override().or_else(|| cached_art_path(game_root))?)
}

pub(crate) fn cached_art_path(game_root: &Path) -> Option<PathBuf> {
    cache_location(&read_build_info(game_root).ok()?)
}

/// Prepare the optional local art pack using the Respec resource root.
pub(crate) fn prepare_art_cancellable(
    game_root: &Path,
    assets: &Path,
    cancelled: &AtomicBool,
    progress: impl Fn(&str),
) -> Result<Option<PathBuf>, String> {
    if let Some(override_dir) = art_override() {
        return Ok(ready_pack(override_dir));
    }
    let helper = assets.join("harvest/respec-casc-read");
    let build = read_build_info(game_root).map_err(|err| format!("Read .build.info: {err}"))?;
    let Some(pack) = cache_location(&build) else {
        return Ok(None);
    };
    if let Some(pack) = ready_pack(pack.clone()) {
        return Ok(Some(pack));
    }
    if !helper.is_file() {
        return Ok(None);
    }

    let root = game_root.canonicalize().map_err(|err| err.to_string())?;
    let parent = pack.parent().expect("cache location has a parent");
    let canonical_parent = private_cache_parent(parent, &root)?;

    progress("Preparing the game’s local art…");
    let control = HarvestControl {
        deadline: Instant::now() + HARVEST_TIMEOUT,
        cancelled,
    };
    control.check()?;
    let source = kit::source(&root, &build)?;
    let stage = Stage::new(&canonical_parent)?;
    let mut reader = casc::Reader::open(&helper, &root, None, &control)?;
    kit::harvest(&stage.0, &mut reader, source)?;
    reader.finish()?;
    if read_build_info(&root).map_err(|err| err.to_string())? != build {
        return Err(".build.info changed while preparing local game art".into());
    }
    control.check()?;
    let target = canonical_parent.join(pack.file_name().expect("cache location has a name"));
    if let Err(err) = fs::rename(&stage.0, &target) {
        if let Some(pack) = ready_pack(target) {
            return Ok(Some(pack));
        }
        return Err(format!("Publish local game art: {err}"));
    }
    progress("Local game art is ready");
    Ok(Some(target))
}

fn private_cache_parent(parent: &Path, game: &Path) -> Result<PathBuf, String> {
    let outside_game_and_repo = |path: &Path| {
        !path.starts_with(game) && !path.ancestors().any(|dir| dir.join(".git").exists())
    };
    let resolved = parent
        .ancestors()
        .find_map(|ancestor| {
            ancestor.canonicalize().ok().map(|base| {
                parent
                    .strip_prefix(ancestor)
                    .expect("path relative to ancestor")
                    .components()
                    .fold(base, |mut path, component| {
                        if component == std::path::Component::ParentDir {
                            path.pop();
                        } else {
                            path.push(component);
                        }
                        path
                    })
            })
        })
        .ok_or("Cannot resolve the game art cache directory")?;
    let outside_error = "The game art cache must be outside the game install and source tree";
    if !outside_game_and_repo(&resolved) {
        return Err(outside_error.into());
    }
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&resolved)
        .map_err(|err| format!("Create game art cache: {err}"))?;
    let resolved = resolved.canonicalize().map_err(|err| err.to_string())?;
    if !outside_game_and_repo(&resolved) {
        return Err(outside_error.into());
    }
    Ok(resolved)
}

fn ready_pack(pack: PathBuf) -> Option<PathBuf> {
    pack_ready(&pack).then_some(pack)
}

pub(crate) fn pack_ready(pack: &Path) -> bool {
    pack.join("manifest.json").is_file()
}

fn art_override() -> Option<PathBuf> {
    let value = env::var_os("DSF_ART_DIR").filter(|value| !value.is_empty())?;
    let path = PathBuf::from(value);
    let path = match path.strip_prefix("~") {
        Ok(suffix) => env::var_os("HOME")
            .map(|home| PathBuf::from(home).join(suffix))
            .unwrap_or(path),
        Err(_) => path,
    };
    Some(path.canonicalize().unwrap_or(path))
}

fn read_build_info(root: &Path) -> io::Result<Vec<u8>> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(root.join(".build.info"))?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "missing .build.info",
        ));
    }
    let mut build = Vec::new();
    file.take(MAX_BUILD_INFO + 1).read_to_end(&mut build)?;
    if build.len() as u64 > MAX_BUILD_INFO {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "oversized .build.info",
        ));
    }
    Ok(build)
}

pub(crate) fn cache_root() -> Option<PathBuf> {
    let cache = env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|root| root.is_absolute())
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))?;
    Some(cache.join("ds-forever-armada"))
}

fn cache_location(build: &[u8]) -> Option<PathBuf> {
    let mut recipe = Checksum::new(ChecksumType::Sha256)?;
    recipe.update(RECIPE);
    let mut pack = Checksum::new(ChecksumType::Sha256)?;
    pack.update(build);
    pack.update(&recipe.digest());
    let key = pack.string()?;
    Some(cache_root()?.join("art").join(&key[..24]))
}

fn sha256(data: &[u8]) -> String {
    compute_checksum_for_data(ChecksumType::Sha256, data)
        .expect("GLib supports SHA-256")
        .into()
}

pub(crate) struct HarvestControl<'a> {
    pub deadline: Instant,
    pub cancelled: &'a AtomicBool,
}

impl HarvestControl<'_> {
    pub(crate) fn check(&self) -> Result<(), &'static str> {
        if self.cancelled.load(Ordering::Relaxed) {
            return Err("Setup cancelled");
        }
        if Instant::now() >= self.deadline {
            return Err("Local game art preparation timed out");
        }
        Ok(())
    }
}

struct Stage(PathBuf);

impl Stage {
    fn new(parent: &Path) -> Result<Self, String> {
        use std::os::unix::ffi::{OsStrExt, OsStringExt};

        let pattern = parent.join(".dsf-art-XXXXXX");
        let mut name = pattern.as_os_str().as_bytes().to_vec();
        name.push(0);
        // mkdtemp atomically creates a 0700 directory and mutates its filename in place.
        if unsafe { libc::mkdtemp(name.as_mut_ptr().cast()) }.is_null() {
            return Err(format!(
                "Stage local game art: {}",
                io::Error::last_os_error()
            ));
        }
        name.pop();
        Ok(Self(PathBuf::from(std::ffi::OsString::from_vec(name))))
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
