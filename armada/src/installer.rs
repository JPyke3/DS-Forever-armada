mod http;
mod managed;
mod tact;

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::fs::File;
use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use http::{Cdn, Curl, Transport};
use managed::{BuildRecord, Destination, Root};
use tact::Entry;

const BUFFER: usize = 64 * 1024;
const SMALL: usize = 64 * 1024 * 1024;
const INDEX_MAX: u64 = 256 * 1024 * 1024;
const METADATA_MAX: usize = 1024 * 1024;
const REGIONS: [&str; 5] = ["us", "eu", "kr", "tw", "cn"];

type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
enum Error {
    Cancelled,
    Invalid(String),
    Io(io::Error),
}

fn invalid(message: impl Into<String>) -> Error {
    Error::Invalid(message.into())
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => out.write_str("Setup cancelled."),
            Self::Invalid(message) => out.write_str(message),
            Self::Io(error) => write!(out, "{error}"),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
struct Key([u8; 16]);

impl Key {
    fn parse(value: &str, label: &str) -> Result<Self> {
        let mut bytes = [0; 16];
        if value.len() != 32 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(invalid(format!("Invalid {label} in Blizzard metadata")));
        }
        for (index, byte) in bytes.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&value[index * 2..index * 2 + 2], 16).unwrap();
        }
        Ok(Self(bytes))
    }

    fn digest(data: &[u8]) -> Self {
        Self(md5::compute(data).0)
    }
}

impl fmt::Display for Key {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(out, "{byte:02x}")?;
        }
        Ok(())
    }
}

struct Cancellation<'a> {
    requested: &'a AtomicBool,
    deadline: Option<Instant>,
    aborted: AtomicBool,
}

impl Cancellation<'_> {
    fn new(requested: &AtomicBool) -> Cancellation<'_> {
        Cancellation {
            requested,
            deadline: None,
            aborted: AtomicBool::new(false),
        }
    }

    fn check(&self) -> Result<()> {
        if self.requested.load(Ordering::Relaxed)
            || self.aborted.load(Ordering::Relaxed)
            || self
                .deadline
                .is_some_and(|deadline| Instant::now() >= deadline)
        {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }
}

type Config<'a> = HashMap<&'a str, Vec<&'a str>>;

fn utf8(data: &[u8]) -> Result<&str> {
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    std::str::from_utf8(data)
        .map_err(|error| invalid(format!("Blizzard metadata is invalid UTF-8: {error}")))
}

fn config(data: &[u8]) -> Result<Config<'_>> {
    Ok(utf8(data)?
        .lines()
        .filter_map(|line| {
            let (field, values) = line.split_once('=')?;
            let field = field.trim();
            (!field.starts_with('#')).then(|| (field, values.split_whitespace().collect()))
        })
        .collect())
}

fn key_pair(config: &Config<'_>, field: &str) -> Result<(Key, Key)> {
    match config.get(field).map(Vec::as_slice) {
        Some([content, encoding]) => {
            Ok((Key::parse(content, field)?, Key::parse(encoding, field)?))
        }
        _ => Err(invalid(format!("Build config has no {field} key pair"))),
    }
}

struct ConfigFile {
    key: Key,
    data: Vec<u8>,
    cached: bool,
}

impl ConfigFile {
    fn fetch(root: &Root, cdn: &Cdn<'_>, key: Key) -> Result<Self> {
        let path = root.config_path(key, false)?;
        if let Some(data) = managed::read_file(&path, SMALL)?
            && Key::digest(&data) == key
        {
            return Ok(Self {
                key,
                data,
                cached: true,
            });
        }
        let data = cdn.bytes("config", &key.to_string(), SMALL as u64, None, |source| {
            let mut digest = md5::Context::new();
            let mut buffer = [0; BUFFER];
            loop {
                cdn.cancel.check()?;
                let size = source.read(&mut buffer)?;
                if size == 0 {
                    break;
                }
                digest.consume(&buffer[..size]);
            }
            if Key(digest.finalize().0) != key {
                return Err(invalid("CDN config checksum mismatch"));
            }
            Ok(())
        })?;
        Ok(Self {
            key,
            data,
            cached: false,
        })
    }

    fn save(&self, root: &Root) -> Result<()> {
        if !self.cached {
            managed::put(&root.config_path(self.key, true)?, &self.data, true)?;
        }
        Ok(())
    }
}

fn parallel<T: Sync, U: Send>(
    cancel: &Cancellation<'_>,
    items: &[T],
    workers: usize,
    fetch: impl Fn(&T) -> Result<U> + Sync,
    mut done: impl FnMut(usize, U) -> Result<()>,
) -> Result<()> {
    cancel.check()?;
    let next = AtomicUsize::new(0);
    thread::scope(|scope| {
        let (sender, receiver) = mpsc::channel();
        for _ in 0..workers.min(items.len()) {
            let sender = sender.clone();
            let fetch = &fetch;
            let next = &next;
            scope.spawn(move || {
                while cancel.check().is_ok() {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(item) = items.get(index) else {
                        break;
                    };
                    let result = fetch(item);
                    let failed = result.is_err();
                    if sender.send((index, result)).is_err() || failed {
                        break;
                    }
                }
            });
        }
        drop(sender);
        for (index, result) in receiver {
            if let Err(error) = result.and_then(|value| {
                cancel.check()?;
                done(index, value)
            }) {
                cancel.aborted.store(true, Ordering::Relaxed);
                return Err(error);
            }
        }
        cancel.check()
    })
}

struct IndexSpec {
    kind: &'static str,
    key: Key,
    optional: bool,
}

fn indices(
    root: &Root,
    cdn: &Cdn<'_>,
    config: &Config<'_>,
    progress: &impl Fn(&str),
) -> Result<(PathBuf, Vec<Key>)> {
    let mut specs = BTreeMap::new();
    let mut archives = Vec::new();
    for (kind, prefix) in [("data", ""), ("patch", "patch-")] {
        for field in ["archives", "file-index", "archive-group"] {
            let optional = field == "archive-group";
            let field_name = format!("{prefix}{field}");
            for value in config.get(field_name.as_str()).into_iter().flatten() {
                let key = Key::parse(value, &field_name)?;
                if kind == "data" && field == "archives" {
                    archives.push(key);
                }
                let spec = IndexSpec {
                    kind,
                    key,
                    optional,
                };
                if optional {
                    specs.entry(key).or_insert(spec);
                } else {
                    specs.insert(key, spec);
                }
            }
        }
    }
    let dir = root.directory(Path::new("Data/indices"), true)?;
    let specs: Vec<_> = specs.into_values().collect();
    if specs.is_empty() {
        return Ok((dir, archives));
    }
    progress(&format!("Checking {} CDN indexes...", specs.len()));
    let mut completed = 0;
    parallel(
        cdn.cancel,
        &specs,
        8,
        |spec| {
            let name = format!("{}.index", spec.key);
            let path = managed::file_path(&dir, Path::new(&name))?;
            let verify =
                |source: &mut dyn http::Spool| tact::verify_index(source, spec.key, cdn.cancel);
            if let Some(mut cached) = managed::open_file(&path)? {
                match verify(&mut cached) {
                    Ok(()) => return Ok(true),
                    Err(Error::Invalid(_)) => {}
                    Err(error) => return Err(error),
                }
            }
            let mut temp = tempfile::NamedTempFile::new_in(&dir)?;
            match cdn.fetch(
                spec.kind,
                &name,
                temp.as_file_mut(),
                INDEX_MAX,
                None,
                spec.optional,
                verify,
            ) {
                Ok(false) => Ok(false),
                Ok(true) => {
                    cdn.cancel.check()?;
                    temp.as_file().sync_all()?;
                    temp.persist(path).map_err(|error| error.error)?;
                    Ok(true)
                }
                Err(Error::Invalid(_)) if spec.optional => Ok(false),
                Err(error) => Err(error),
            }
        },
        |index, available| {
            completed += 1;
            if !available {
                progress(&format!(
                    "Group index {} is unavailable; using individual indexes.",
                    specs[index].key
                ));
            }
            if completed == specs.len() || completed % 50 == 0 {
                progress(&format!(
                    "Checked CDN indexes ({completed}/{})...",
                    specs.len()
                ));
            }
            Ok(())
        },
    )?;
    Ok((dir, archives))
}

struct Pending {
    entry: Entry,
    destination: Destination,
}

fn stage_files(
    cdn: &Cdn<'_>,
    scratch: &Path,
    pending: &[Pending],
    positions: &[usize],
    keys: &HashMap<Key, Key>,
    locations: Option<&HashMap<Key, tact::Location>>,
    progress: &impl Fn(&str),
) -> Result<Vec<usize>> {
    if positions.is_empty() {
        return Ok(Vec::new());
    }
    let label = if locations.is_some() {
        "client files from archives"
    } else {
        "client files"
    };
    progress(&format!("Downloading {} {label}...", positions.len()));
    let mut missing = Vec::new();
    let mut completed = 0;
    parallel(
        cdn.cancel,
        positions,
        4,
        |&position| {
            let entry = &pending[position].entry;
            let encoding = keys.get(&entry.content).copied().ok_or_else(|| {
                invalid(format!(
                    "{} is missing from the TACT encoding table",
                    entry.path
                ))
            })?;
            let limit = entry.size * 2 + (1 << 20);
            let (key, span) = if let Some(locations) = locations {
                let location = locations.get(&encoding).ok_or_else(|| {
                    invalid(format!(
                        "{} is missing from the CDN and its archives",
                        entry.path
                    ))
                })?;
                if location.span.length == 0 || location.span.length > limit {
                    return Err(invalid("Invalid client file size in archive index"));
                }
                (location.archive, Some(location.span))
            } else {
                (encoding, None)
            };
            let mut encoded = tempfile::tempfile_in(scratch)?;
            let mut staged = File::options()
                .read(true)
                .write(true)
                .create(true)
                .truncate(true)
                .open(scratch.join(format!("new-{position}")))?;
            let verify = |source: &mut dyn http::Spool| {
                staged.set_len(0)?;
                staged.seek(SeekFrom::Start(0))?;
                tact::decode(
                    source,
                    &mut staged,
                    entry.content,
                    encoding,
                    entry.size,
                    Some(entry.size),
                    cdn.cancel,
                )
            };
            let found = cdn
                .fetch(
                    "data",
                    &key.to_string(),
                    &mut encoded,
                    limit,
                    span,
                    span.is_none(),
                    verify,
                )
                .map_err(|error| match error {
                    Error::Cancelled => error,
                    _ => invalid(format!("{}: {error}", entry.path)),
                })?;
            if found {
                staged.sync_all()?;
            }
            Ok(found)
        },
        |index, found| {
            let position = positions[index];
            if !found {
                missing.push(position);
            }
            completed += 1;
            progress(&format!(
                "Checked {label} ({completed}/{}): {}",
                positions.len(),
                pending[position].entry.path
            ));
            Ok(())
        },
    )?;
    Ok(missing)
}

pub fn install(
    root: &Path,
    region: &str,
    update: bool,
    cancel: &AtomicBool,
    progress: impl Fn(&str),
) -> std::result::Result<(), String> {
    run(root, region, update, cancel, &progress, &Curl).map_err(|error| error.to_string())
}

pub(crate) struct CheckedBuild {
    root: PathBuf,
    region: String,
    build_info: Vec<u8>,
    checked: Instant,
}

pub(crate) enum UpdateCheck {
    Current(CheckedBuild),
    Available(String),
    Unavailable(String),
}

pub(crate) fn validate_managed_install(root: &Path) -> std::result::Result<(), String> {
    Root::open(root, true)
        .and_then(|root| root.installed_build())
        .map(|_| ())
        .map_err(|error| error.to_string())
}

pub(crate) fn update_available(
    root: &Path,
    region: &str,
    cancel: &AtomicBool,
    previous: Option<CheckedBuild>,
    checking: impl FnOnce(),
) -> std::result::Result<UpdateCheck, String> {
    check_update(root, region, cancel, &Curl, previous, checking).map_err(|error| error.to_string())
}

fn check_update(
    root: &Path,
    region: &str,
    requested: &AtomicBool,
    transport: &dyn Transport,
    previous: Option<CheckedBuild>,
    checking: impl FnOnce(),
) -> Result<UpdateCheck> {
    let region = region_name(region)?;
    let cancel = Cancellation::new(requested);
    cancel.check()?;
    let root = Root::open(root, true)?;
    let before = root.installed_build()?;
    if before.region != region {
        return Ok(UpdateCheck::Unavailable(format!(
            "This WoW Forever install is managed for {}; updates cannot switch regions.",
            before.region.to_ascii_uppercase()
        )));
    }
    if let Some(previous) = previous
        && previous.root == root.path
        && previous.region == region
        && previous.build_info == before.bytes
        && previous.checked.elapsed() < Duration::from_secs(120)
    {
        return Ok(UpdateCheck::Current(previous));
    }
    checking();
    let target = match http::target(transport, &region, &cancel) {
        Ok(target) => target,
        Err(Error::Cancelled) => return Err(Error::Cancelled),
        Err(error) => return Ok(UpdateCheck::Unavailable(error.to_string())),
    };
    Ok(if before.has_update(&target) {
        UpdateCheck::Available(target.version)
    } else {
        UpdateCheck::Current(CheckedBuild {
            root: root.path,
            region,
            build_info: before.bytes,
            checked: Instant::now(),
        })
    })
}

fn region_name(region: &str) -> Result<String> {
    let region = region.trim().to_ascii_lowercase();
    if !REGIONS.contains(&region.as_str()) {
        return Err(invalid(format!(
            "Unsupported WoW region {region:?}; use us, eu, kr, tw, or cn"
        )));
    }
    Ok(region)
}

fn run(
    root: &Path,
    region: &str,
    update: bool,
    requested: &AtomicBool,
    progress: &impl Fn(&str),
    transport: &dyn Transport,
) -> Result<()> {
    let region = region_name(region)?;
    let cancel = Cancellation::new(requested);
    cancel.check()?;
    let root = Root::open(root, update)?;
    let before = root.existing(Some(&region), update)?;
    if update {
        root.recover()?;
    }

    progress(&format!(
        "Checking Blizzard's WoW Forever build for {}...",
        region.to_ascii_uppercase()
    ));
    let build = http::target(transport, &region, &cancel)?;
    if let Some(before) = &before {
        if update && !before.has_update(&build) {
            return Ok(());
        }
        if !update && !before.same_build(&build) {
            return Err(root.existing_conflict());
        }
    }
    let cdn = Cdn::new(transport, &build, &cancel);
    progress(&format!(
        "Fetching the Windows ARM64 manifest for {}...",
        build.version
    ));
    let build_config = ConfigFile::fetch(&root, &cdn, build.build)?;
    let cdn_config = ConfigFile::fetch(&root, &cdn, build.cdn)?;
    let bc = config(&build_config.data)?;
    let cc = config(&cdn_config.data)?;
    let (files, encoding, size) = tact::manifest(&cdn, &bc, &region)?;
    let after = BuildRecord::new(&build, encoding, size)?;
    if !update
        && let Some(before) = &before
        && before.bytes != after.bytes
    {
        return Err(root.existing_conflict());
    }

    let pending = root.pending(files, &cancel)?;
    let replaces = pending
        .iter()
        .any(|file| file.destination.previous.is_some());
    if replaces {
        let Some(before) = before
            .as_ref()
            .filter(|before| update && before.manifest != encoding)
        else {
            return Err(invalid(
                "Refusing to overwrite an unowned or locally modified client file. Choose an empty install folder.",
            ));
        };
        let old = managed::read_file(&root.config_path(before.build, false)?, SMALL)?
            .ok_or_else(|| invalid("Installed build config is missing"))?;
        if Key::digest(&old) != before.build {
            return Err(invalid("Installed build config checksum mismatch"));
        }
        let old = config(&old)?;
        if key_pair(&old, "install")?.1 != before.manifest {
            return Err(invalid(
                "Installed manifest key does not match the installed build config",
            ));
        }
        let (old_files, _, _) = tact::manifest(&cdn, &old, &region)?;
        root.verify_owned(&pending, old_files, &cancel)?;
    }
    cancel.check()?;
    build_config.save(&root)?;
    cdn_config.save(&root)?;
    let scratch = tempfile::Builder::new()
        .prefix(".dsf-install-")
        .tempdir_in(&root.path)?;
    let (keys, missing) = if pending.is_empty() {
        (HashMap::new(), Vec::new())
    } else {
        progress("Looking up Windows client files...");
        let (_, encoding) = key_pair(&bc, "encoding")?;
        let wanted = pending.iter().map(|file| file.entry.content).collect();
        let keys = tact::encoding_keys(&cdn, encoding, &wanted)?;
        let positions: Vec<_> = (0..pending.len()).collect();
        let missing = stage_files(
            &cdn,
            scratch.path(),
            &pending,
            &positions,
            &keys,
            None,
            progress,
        )?;
        (keys, missing)
    };
    let (index_dir, archives) = indices(&root, &cdn, &cc, progress)?;
    if !missing.is_empty() {
        progress("Looking up files stored in CDN archives...");
        let wanted: HashSet<_> = missing
            .iter()
            .map(|&position| keys[&pending[position].entry.content])
            .collect();
        let locations = tact::archive_locations(&index_dir, &archives, wanted, &cancel)?;
        stage_files(
            &cdn,
            scratch.path(),
            &pending,
            &missing,
            &keys,
            Some(&locations),
            progress,
        )?;
    }

    progress("Saving the WoW Forever client...");
    root.sync_cache(&build, &index_dir)?;
    cancel.check()?;
    if update {
        root.commit_update(scratch, &pending, before.as_ref().unwrap(), &after, &cancel)?;
    } else {
        root.commit_install(scratch.path(), &pending, before.as_ref(), &after, &cancel)?;
    }
    progress(&format!(
        "WoW Forever {} is ready. The game downloads world data as you play.",
        build.version
    ));
    Ok(())
}

const MAP_OBJECT_MAX: u64 = 16 << 20;

/// Restore a missing content-addressed object in the user's separate map cache.
pub(crate) fn cache_map_object(
    game: &Path,
    cache: &Path,
    key: &str,
    control: &crate::art::HarvestControl<'_>,
) -> bool {
    let cancel = Cancellation {
        deadline: Some(control.deadline),
        ..Cancellation::new(control.cancelled)
    };
    try_cache_map_object(game, cache, key, &cancel).unwrap_or(false)
}

fn try_cache_map_object(
    game: &Path,
    cache: &Path,
    key: &str,
    cancel: &Cancellation<'_>,
) -> Result<bool> {
    let key_value = Key::parse(key, "map object key")?;
    cancel.check()?;
    let marker = managed::file_path(game, Path::new(".build.info"))?;
    let info = managed::read_file(&marker, METADATA_MAX)?
        .ok_or_else(|| invalid("Missing .build.info for map data"))?;
    let mut lines = utf8(&info)?.lines();
    let columns: Vec<_> = lines
        .next()
        .unwrap_or_default()
        .split('|')
        .map(|column| column.split('!').next().unwrap_or_default())
        .collect();
    let index = |field| {
        columns
            .iter()
            .position(|column| *column == field)
            .ok_or_else(|| invalid(format!("Missing {field} in .build.info")))
    };
    let branch = index("Branch")?;
    let active = index("Active")?;
    let product = index("Product")?;
    let path = index("CDN Path")?;
    let cdn_key = index("CDN Key")?;
    let row = lines
        .map(|line| line.split('|').collect::<Vec<_>>())
        .find(|row| row.get(active) == Some(&"1") && row.get(product) == Some(&"wowf"))
        .ok_or_else(|| invalid("Missing active wowf build for map data"))?;
    let region = row
        .get(branch)
        .filter(|region| REGIONS.contains(region))
        .ok_or_else(|| invalid("Missing supported wowf region for map data"))?;
    let local_key = row
        .get(cdn_key)
        .ok_or_else(|| invalid("Missing installed CDN catalog key"))?;
    let local_key = Key::parse(local_key, "installed CDN catalog key")?.to_string();
    let catalog = format!(
        "Data/config/{}/{}/{local_key}",
        &local_key[..2],
        &local_key[2..4]
    );
    let catalog = managed::file_path(game, Path::new(&catalog))?;
    let bytes = managed::read_file(&catalog, 48 << 20)?
        .ok_or_else(|| invalid("Missing local CDN catalog"))?;
    if Key::digest(&bytes).to_string() != local_key {
        return Err(invalid("Invalid local CDN catalog checksum"));
    }

    let transport = Curl;
    let build = http::target(&transport, region, cancel)?;
    if row.get(path) != Some(&build.path.as_str()) {
        return Err(invalid("Installed and published content paths differ"));
    }
    let cdn = Cdn::new(&transport, &build, cancel);
    let mut out = Cursor::new(Vec::new());
    let verify = |source: &mut dyn http::Spool| verify_map_object(source, key_value);
    if !cdn.fetch("data", key, &mut out, MAP_OBJECT_MAX, None, true, verify)? {
        let archives = config(&bytes)?
            .get("archives")
            .into_iter()
            .flatten()
            .map(|archive| Key::parse(archive, "archives"))
            .collect::<Result<Vec<_>>>()?;
        let indices = managed::checked_path(game, Path::new("Data/indices"), true, false)?;
        let locations =
            tact::archive_locations(&indices, &archives, HashSet::from([key_value]), cancel)?;
        let Some(location) = locations
            .get(&key_value)
            .filter(|location| (1..=MAP_OBJECT_MAX).contains(&location.span.length))
        else {
            return Ok(false);
        };
        cdn.fetch(
            "data",
            &location.archive.to_string(),
            &mut out,
            location.span.length,
            Some(location.span),
            false,
            verify,
        )?;
    }

    cancel.check()?;
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(cache)?;
    let cache = cache.canonicalize()?;
    let path = format!("data/{}/{}/{key}", &key[..2], &key[2..4]);
    let destination = managed::checked_path(&cache, Path::new(&path), false, true)?;
    if !destination.exists() {
        managed::put(&destination, out.get_ref(), false)?;
    }
    Ok(true)
}

fn verify_map_object(source: &mut dyn http::Spool, key: Key) -> Result<()> {
    source.rewind()?;
    let mut header = [0_u8; 8];
    source.read_exact(&mut header)?;
    if &header[..4] != b"BLTE" {
        return Err(invalid("Map object is not BLTE"));
    }
    let size = u32::from_be_bytes(header[4..].try_into().unwrap()) as u64;
    if size != 0 && !(12..=MAP_OBJECT_MAX).contains(&size) {
        return Err(invalid("Invalid map object header size"));
    }
    source.rewind()?;
    let mut digest = md5::Context::new();
    let mut stream = source.take(if size == 0 { MAP_OBJECT_MAX } else { size });
    let mut remaining = size;
    let mut chunk = [0_u8; BUFFER];
    loop {
        let amount = stream.read(&mut chunk)?;
        if amount == 0 {
            break;
        }
        digest.consume(&chunk[..amount]);
        remaining = remaining.saturating_sub(amount as u64);
    }
    if remaining != 0 || Key(digest.finalize().0) != key {
        return Err(invalid("Map object encoding checksum mismatch"));
    }
    Ok(())
}
