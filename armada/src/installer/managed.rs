use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};

use serde::de::{MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use tempfile::{NamedTempFile, TempDir, TempPath};

use super::http::{Build, version_number};
use super::tact::Entry;
use super::{BUFFER, Cancellation, Key, METADATA_MAX, Pending, REGIONS, Result, invalid};

const JOURNAL: &str = ".dsf-update";
const FLAVOR: &str = "_forever_";
const MARKER: &str = ".build.info";
const STREAMED: &str = ".ds-streamed";
const HEADER: &str = concat!(
    "Branch!STRING:0|Active!DEC:1|Build Key!HEX:16|CDN Key!HEX:16|Install Key!HEX:16|",
    "IM Size!DEC:4|CDN Path!STRING:0|CDN Hosts!STRING:0|CDN Servers!STRING:0|Tags!STRING:0|",
    "Armadillo!STRING:0|Last Activated!STRING:0|Version!STRING:0|KeyRing!HEX:16|Product!STRING:0"
);
const PROTECTED: [&str; 8] = [
    "data",
    "interface",
    "addons",
    "wtf",
    "screenshots",
    "cache",
    "logs",
    "errors",
];

fn fold(name: &str) -> String {
    use unicode_casefold::UnicodeCaseFold;
    name.case_fold().collect()
}

#[derive(Debug)]
pub(super) struct ClientPath {
    name: String,
    pub folded: Vec<String>,
}

impl ClientPath {
    pub fn parse(name: &str) -> Result<Self> {
        let mut folded = Vec::new();
        for part in name.split('/') {
            let key = fold(part);
            if part.is_empty()
                || matches!(part, "." | "..")
                || part.ends_with(['.', ' '])
                || part
                    .bytes()
                    .any(|byte| byte < 32 || b"\\:<>\"|?*".contains(&byte))
                || PROTECTED.contains(&key.as_str())
            {
                return Err(invalid(format!("Unsafe or protected client path {name:?}")));
            }
            folded.push(key);
        }
        Ok(Self {
            name: name.to_owned(),
            folded,
        })
    }

    pub fn canonical_case(self, known: &mut BTreeMap<Vec<String>, String>) -> Self {
        let mut parts: Vec<_> = self.name.split('/').map(str::to_owned).collect();
        let depth = parts.len().saturating_sub(1);
        for (index, part) in parts.iter_mut().take(depth).enumerate() {
            *part = known
                .entry(self.folded[..=index].to_vec())
                .or_insert_with(|| part.clone())
                .clone();
        }
        Self {
            name: parts.join("/"),
            folded: self.folded,
        }
    }
}

impl fmt::Display for ClientPath {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(&self.name)
    }
}

fn tags(region: &str) -> String {
    let tag = format!("Windows arm64 {}? enUS", region.to_ascii_uppercase());
    format!("{tag} speech?:{tag} text?")
}

pub(super) struct BuildRecord {
    pub build: Key,
    cdn: Key,
    pub manifest: Key,
    pub region: String,
    version: String,
    numeric_version: [u64; 4],
    pub bytes: Vec<u8>,
}

impl BuildRecord {
    pub fn new(build: &Build, manifest: Key, size: usize) -> Result<Self> {
        let row = [
            build.region.clone(),
            "1".to_owned(),
            build.build.to_string(),
            build.cdn.to_string(),
            manifest.to_string(),
            size.to_string(),
            build.path.clone(),
            build.hosts.clone(),
            build.servers.clone(),
            tags(&build.region),
            String::new(),
            String::new(),
            build.version.clone(),
            build
                .keyring
                .map_or_else(String::new, |key| key.to_string()),
            "wowf".to_owned(),
        ];
        Self::parse(format!("{HEADER}\n{}\n", row.join("|")).into_bytes())
    }

    fn parse(bytes: Vec<u8>) -> Result<Self> {
        let text = std::str::from_utf8(&bytes)
            .map_err(|_| invalid("The managed .build.info is invalid UTF-8"))?;
        let row = text
            .strip_prefix(HEADER)
            .and_then(|rest| rest.strip_prefix('\n'))
            .and_then(|rest| rest.strip_suffix('\n'))
            .filter(|row| !row.contains('\n'))
            .ok_or_else(|| invalid("Expected one Respec-managed wowf row in .build.info"))?;
        let fields: Vec<_> = row.split('|').collect();
        let [
            region,
            active,
            build,
            cdn,
            manifest,
            size,
            _,
            _,
            _,
            selection,
            _,
            _,
            version,
            _,
            product,
        ] = fields.as_slice()
        else {
            return Err(invalid("Expected one Respec-managed wowf row in .build.info"));
        };
        let numeric_version = version_number(version);
        if !REGIONS.contains(region)
            || *active != "1"
            || *product != "wowf"
            || *selection != tags(region)
            || numeric_version.is_none()
            || !(1..=8).contains(&size.len())
            || !size.bytes().all(|b| b.is_ascii_digit())
        {
            return Err(invalid(
                "Expected an active Respec-managed WoW Forever ARM64 build in .build.info",
            ));
        }
        Ok(Self {
            build: Key::parse(build, "installed build key")?,
            cdn: Key::parse(cdn, "installed CDN key")?,
            manifest: Key::parse(manifest, "installed manifest key")?,
            version: (*version).to_owned(),
            numeric_version: numeric_version.unwrap(),
            region: (*region).to_owned(),
            bytes,
        })
    }

    pub fn same_build(&self, target: &Build) -> bool {
        self.version == target.version && self.build == target.build && self.cdn == target.cdn
    }

    pub fn has_update(&self, target: &Build) -> bool {
        !self.same_build(target)
            && version_number(&target.version).is_some_and(|remote| remote >= self.numeric_version)
    }
}

pub(super) struct Root {
    pub path: PathBuf,
    _lock: File,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Identity {
    device: u64,
    inode: u64,
    size: u64,
    mtime: i64,
    mtime_ns: i64,
}

impl Identity {
    fn of(metadata: &Metadata) -> Self {
        Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            size: metadata.len(),
            mtime: metadata.mtime(),
            mtime_ns: metadata.mtime_nsec(),
        }
    }

    fn inode_matches(&self, metadata: &Metadata) -> bool {
        self.device == metadata.dev() && self.inode == metadata.ino()
    }
}

pub(super) struct Destination {
    path: PathBuf,
    pub previous: Option<Identity>,
}

impl Root {
    pub fn open(path: &Path, update: bool) -> Result<Self> {
        if !update {
            fs::create_dir_all(path)?;
        }
        // The selected game folder may itself be an alias. Every path below it is checked.
        let path = fs::canonicalize(path)?;
        let lock = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(&path)?;
        // Hold the root directory descriptor exclusively for the operation.
        if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            let error = io::Error::last_os_error();
            return Err(if error.kind() == io::ErrorKind::WouldBlock {
                invalid(format!("Another installer is using {}", path.display()))
            } else {
                error.into()
            });
        }
        Ok(Self { path, _lock: lock })
    }

    pub fn existing_conflict(&self) -> super::Error {
        invalid(format!(
            "{} already contains a different .build.info or an unmanaged client. Choose an empty install folder.",
            self.path.display()
        ))
    }

    pub fn ensure_settled(&self) -> Result<()> {
        if metadata(&self.path.join(JOURNAL))?.is_some() {
            return Err(invalid(
                "A WoW Forever update was interrupted. Retry the update before launching the game.",
            ));
        }
        Ok(())
    }

    pub fn installed_build(&self) -> Result<BuildRecord> {
        self.ensure_settled()?;
        let record = self
            .existing(None, true)?
            .expect("an update requires an installed build record");
        self.require_executable()?;
        Ok(record)
    }

    pub fn require_executable(&self) -> Result<()> {
        let flavor = self.directory(Path::new(FLAVOR), false)?;
        let relative = ClientPath::parse("Wow-arm64.exe")?;
        if expected(&client_path(&flavor, &relative, false)?, false)?.is_none() {
            return Err(invalid("The managed install is missing its ARM64 client"));
        }
        Ok(())
    }

    pub fn existing(&self, region: Option<&str>, update: bool) -> Result<Option<BuildRecord>> {
        if !update {
            self.ensure_settled()?;
        }
        let streamed = expected(&self.path.join(STREAMED), false)?;
        if streamed.as_ref().is_some_and(|marker| marker.len() != 0) {
            return Err(self.existing_conflict());
        }
        let flavor = self.directory(Path::new(FLAVOR), false)?;
        let record = read_file(&self.path.join(MARKER), METADATA_MAX)?;
        match (&streamed, record) {
            (Some(_), Some(bytes)) => {
                let record = BuildRecord::parse(bytes)?;
                if region.is_some_and(|region| record.region != region) {
                    return Err(invalid(format!(
                        "This WoW Forever install is managed for {}; updates cannot switch regions.",
                        record.region.to_ascii_uppercase()
                    )));
                }
                if update && metadata(&flavor)?.is_none() {
                    return Err(invalid(
                        "The managed install is missing its _forever_ directory",
                    ));
                }
                Ok(Some(record))
            }
            (_, _) if update => Err(invalid(format!(
                "{} is missing its Respec-managed streaming markers",
                self.path.display()
            ))),
            (None, Some(_)) => Err(self.existing_conflict()),
            (_, None) => {
                // Retry can reuse verified ARM64 files left by an interrupted first run.
                // An unrelated WoW client in the selected root or flavor is a conflict.
                for name in [
                    "wow.exe",
                    "wow-64.exe",
                    "wow-arm64.exe",
                    "wowb-arm64.exe",
                    "_retail_",
                    "_classic_",
                    "_classic_beta_",
                    "_classic_era_",
                ] {
                    if case_child(&self.path, name)?.is_some() {
                        return Err(self.existing_conflict());
                    }
                }
                for name in ["wow.exe", "wow-64.exe"] {
                    if case_child(&flavor, name)?.is_some() {
                        return Err(self.existing_conflict());
                    }
                }
                Ok(None)
            }
        }
    }

    pub fn directory(&self, relative: &Path, create: bool) -> Result<PathBuf> {
        checked_path(&self.path, relative, true, create)
    }

    pub fn config_path(&self, key: Key, create: bool) -> Result<PathBuf> {
        let key = key.to_string();
        let path = format!("Data/config/{}/{}/{key}", &key[..2], &key[2..4]);
        checked_path(&self.path, Path::new(&path), false, create)
    }

    pub fn pending(&self, entries: Vec<Entry>, cancel: &Cancellation<'_>) -> Result<Vec<Pending>> {
        let flavor = self.directory(Path::new(FLAVOR), false)?;
        let mut pending = Vec::new();
        for entry in entries {
            cancel.check()?;
            let path = client_path(&flavor, &entry.path, false)?;
            let (previous, matches) = inspect(&path, &entry, cancel)?;
            if !matches {
                pending.push(Pending {
                    entry,
                    destination: Destination { path, previous },
                });
            }
        }
        Ok(pending)
    }

    pub fn verify_owned(
        &self,
        pending: &[Pending],
        old: Vec<Entry>,
        cancel: &Cancellation<'_>,
    ) -> Result<()> {
        let entries: HashMap<_, _> = old
            .iter()
            .map(|entry| (&entry.path.folded, entry))
            .collect();
        for file in pending
            .iter()
            .filter(|file| file.destination.previous.is_some())
        {
            let destination = &file.destination;
            let owned = if let Some(old) = entries.get(&file.entry.path.folded) {
                let (identity, matches) = inspect(&destination.path, old, cancel)?;
                matches && identity == destination.previous
            } else {
                false
            };
            if !owned {
                return Err(invalid(format!(
                    "Refusing to overwrite an unowned or locally modified client file: {}",
                    destination.path.display()
                )));
            }
        }
        Ok(())
    }

    pub fn sync_cache(&self, build: &Build, indices: &Path) -> Result<()> {
        let build_dir = self.config_path(build.build, false)?;
        let cdn_dir = self.config_path(build.cdn, false)?;
        sync_dirs(&self.path, [indices, parent(&build_dir), parent(&cdn_dir)])
    }

    pub fn commit_install(
        &self,
        scratch: &Path,
        pending: &[Pending],
        before: Option<&BuildRecord>,
        after: &BuildRecord,
        cancel: &Cancellation<'_>,
    ) -> Result<()> {
        self.require_marker(before)?;
        let flavor = self.directory(Path::new(FLAVOR), true)?;
        self.directory(Path::new("Data/data"), true)?;
        let paths = prepare_paths(&flavor, pending, cancel)?;
        cancel.check()?;
        for (number, path) in paths.iter().enumerate() {
            // Staged files were fsynced and verified. A raced file is never clobbered.
            TempPath::try_from_path(scratch.join(format!("new-{number}")))?
                .persist_noclobber(path)
                .map_err(|error| error.error)?;
        }
        sync_dirs(
            &self.path,
            paths
                .iter()
                .map(|path| parent(path))
                .chain([flavor.as_path(), &self.path.join("Data/data")]),
        )?;
        let streamed = self.path.join(STREAMED);
        if expected(&streamed, false)?.is_none() {
            put(&streamed, b"", false)?;
            sync_dirs(&self.path, [])?;
        }
        if before.is_none() {
            put(&self.path.join(MARKER), &after.bytes, false)?;
            sync_dirs(&self.path, [])?;
        }
        Ok(())
    }

    pub fn commit_update(
        &self,
        scratch: TempDir,
        pending: &[Pending],
        before: &BuildRecord,
        after: &BuildRecord,
        cancel: &Cancellation<'_>,
    ) -> Result<()> {
        self.require_marker(Some(before))?;
        let flavor = self.directory(Path::new(FLAVOR), false)?;
        let paths = prepare_paths(&flavor, pending, cancel)?;
        let mut moves = Moves(Vec::with_capacity(paths.len()));
        for (number, (path, file)) in paths.iter().zip(pending).enumerate() {
            cancel.check()?;
            let existed = file.destination.previous.is_some();
            if existed {
                fs::hard_link(path, scratch.path().join(format!("old-{number}")))?;
            }
            let relative = path
                .strip_prefix(&flavor)
                .unwrap()
                .to_str()
                .ok_or_else(|| invalid("Invalid UTF-8 in update destination"))?;
            moves.0.push((relative.to_owned(), existed));
        }
        let metadata = serde_json::to_vec(&moves)
            .map_err(|error| invalid(format!("Could not encode update file list: {error}")))?;
        if metadata.len() > METADATA_MAX {
            return Err(invalid("Oversized update file list"));
        }
        for (name, data) in [
            ("before", before.bytes.as_slice()),
            ("after", &after.bytes),
            ("paths", &metadata),
        ] {
            put(&scratch.path().join(name), data, false)?;
        }
        sync_dirs(
            &self.path,
            paths
                .iter()
                .map(|path| parent(path))
                .chain([scratch.path()]),
        )?;
        self.require_marker(Some(before))?;
        cancel.check()?;
        let journal = self.path.join(JOURNAL);
        if expected(&journal, true)?.is_some() {
            return Err(invalid(
                "An existing WoW Forever update journal must be recovered first",
            ));
        }
        fs::rename(scratch.path(), &journal)?;
        let _ = scratch.keep();

        // Once durable, the journal owns every swap. Recovery ignores cancellation
        // so that every caller can either launch safely or see the interrupted state.
        let commit = (|| {
            sync_dirs(&self.path, [])?;
            for (number, (path, file)) in paths.iter().zip(pending).enumerate() {
                cancel.check()?;
                recheck(
                    &flavor,
                    path,
                    &file.entry.path,
                    file.destination.previous.as_ref(),
                )?;
                replace_link(&journal.join(format!("new-{number}")), path, &journal)?;
            }
            sync_dirs(&self.path, paths.iter().map(|path| parent(path)))?;
            self.require_marker(Some(before))?;
            cancel.check()?;
            put(&self.path.join(MARKER), &after.bytes, true)?;
            Ok(())
        })();
        self.recover()?;
        commit
    }

    pub fn recover(&self) -> Result<()> {
        let journal = self.path.join(JOURNAL);
        if metadata(&journal)?.is_none() {
            return Ok(());
        }
        self.recover_journal(&journal).map_err(|error| {
            invalid(format!(
                "Could not recover the WoW Forever update: {error}. Retry before launching."
            ))
        })
    }

    fn recover_journal(&self, journal: &Path) -> Result<()> {
        expected(journal, true)?;
        let marker = require_file(&self.path.join(MARKER))?;
        let before = require_file(&journal.join("before"))?;
        let after = require_file(&journal.join("after"))?;
        if marker != after {
            if marker != before {
                return Err(invalid(".build.info changed during the update"));
            }
            let moves: Moves = serde_json::from_slice(&require_file(&journal.join("paths"))?)
                .map_err(|error| invalid(format!("Invalid update file list: {error}")))?;
            let flavor = self.directory(Path::new(FLAVOR), false)?;
            let mut destinations = HashSet::new();
            let mut restore = Vec::new();
            let mut directories = HashSet::new();
            for (number, (name, existed)) in moves.0.into_iter().enumerate() {
                let relative = ClientPath::parse(&name)?;
                if !destinations.insert(relative.folded.clone()) {
                    return Err(invalid("Duplicate Windows path in update file list"));
                }
                let path = client_path(&flavor, &relative, false)?;
                directories.insert(parent(&path).to_owned());
                let staged = require_identity(&journal.join(format!("new-{number}")))?;
                let backup = if existed {
                    let path = journal.join(format!("old-{number}"));
                    Some((require_identity(&path)?, path))
                } else {
                    None
                };
                if let Some(current) = expected(&path, false)? {
                    if backup
                        .as_ref()
                        .is_some_and(|(old, _)| old.inode_matches(&current))
                    {
                        continue;
                    }
                    if !staged.inode_matches(&current) {
                        return Err(invalid(format!(
                            "A client file changed during the update: {}",
                            path.display()
                        )));
                    }
                } else if backup.is_none() {
                    continue;
                }
                restore.push((path, backup.map(|(_, path)| path)));
            }
            for (path, backup) in restore {
                if let Some(backup) = backup {
                    replace_link(&backup, &path, journal)?;
                } else {
                    fs::remove_file(path)?;
                }
            }
            sync_dirs(&self.path, directories.iter().map(PathBuf::as_path))?;
        }
        sync_dirs(&self.path, [])?;
        let finished = tempfile::Builder::new()
            .prefix(".dsf-install-")
            .tempdir_in(&self.path)?;
        fs::rename(journal, finished.path())?;
        sync_dirs(&self.path, [])?;
        Ok(())
    }

    fn require_marker(&self, before: Option<&BuildRecord>) -> Result<()> {
        let marker = read_file(&self.path.join(MARKER), METADATA_MAX)?;
        if marker.as_deref() != before.map(|record| record.bytes.as_slice()) {
            return Err(invalid(".build.info changed during setup"));
        }
        Ok(())
    }
}

fn metadata(path: &Path) -> Result<Option<Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(Some(metadata)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn expected(path: &Path, directory: bool) -> Result<Option<Metadata>> {
    let metadata = metadata(path)?;
    if let Some(metadata) = &metadata {
        if metadata.is_symlink() {
            return Err(invalid(format!(
                "Refusing symlink in install folder: {}",
                path.display()
            )));
        }
        if (directory && !metadata.is_dir()) || (!directory && !metadata.is_file()) {
            let kind = if directory {
                "directory"
            } else {
                "regular file"
            };
            return Err(invalid(format!("Expected a {kind} at {}", path.display())));
        }
    }
    Ok(metadata)
}

fn ensure_directory(path: &Path, create: bool) -> Result<()> {
    if expected(path, true)?.is_none() && create {
        match fs::create_dir(path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                expected(path, true)?;
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

pub(super) fn checked_path(
    root: &Path,
    relative: &Path,
    directory: bool,
    create: bool,
) -> Result<PathBuf> {
    let mut path = root.to_owned();
    let mut components = relative.components().peekable();
    while let Some(component) = components.next() {
        let Component::Normal(part) = component else {
            return Err(invalid(format!(
                "Unsafe installer path: {}",
                relative.display()
            )));
        };
        path.push(part);
        if directory || components.peek().is_some() {
            ensure_directory(&path, create)?;
        } else {
            expected(&path, false)?;
        }
    }
    Ok(path)
}

pub(super) fn file_path(root: &Path, relative: &Path) -> Result<PathBuf> {
    checked_path(root, relative, false, false)
}

fn case_child(directory: &Path, folded: &str) -> Result<Option<PathBuf>> {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let mut found = None;
    for entry in entries {
        let entry = entry?;
        if entry
            .file_name()
            .to_str()
            .is_some_and(|name| fold(name) == folded)
            && found.replace(entry.path()).is_some()
        {
            return Err(invalid(format!(
                "Ambiguous Windows path at {}",
                directory.join(folded).display()
            )));
        }
    }
    Ok(found)
}

fn client_path(root: &Path, relative: &ClientPath, create: bool) -> Result<PathBuf> {
    let mut directory = root.to_owned();
    let count = relative.folded.len();
    for (index, (part, key)) in relative.name.split('/').zip(&relative.folded).enumerate() {
        let path = case_child(&directory, key)?.unwrap_or_else(|| directory.join(part));
        if index + 1 < count {
            ensure_directory(&path, create)?;
        } else {
            expected(&path, false)?;
        }
        directory = path;
    }
    Ok(directory)
}

fn inspect(
    path: &Path,
    entry: &Entry,
    cancel: &Cancellation<'_>,
) -> Result<(Option<Identity>, bool)> {
    let Some(mut file) = open_file(path)? else {
        return Ok((None, false));
    };
    let identity = Identity::of(&file.metadata()?);
    if identity.size != entry.size {
        return Ok((Some(identity), false));
    }
    let mut digest = md5::Context::new();
    let mut buffer = [0; BUFFER];
    let mut remaining = entry.size;
    loop {
        cancel.check()?;
        let length = (remaining + 1).min(BUFFER as u64) as usize;
        let size = file.read(&mut buffer[..length])?;
        if size == 0 {
            break;
        }
        if size as u64 > remaining {
            return Err(invalid(format!(
                "Client file changed while checking {}",
                path.display()
            )));
        }
        remaining -= size as u64;
        digest.consume(&buffer[..size]);
    }
    if Identity::of(&file.metadata()?) != identity || remaining != 0 {
        return Err(invalid(format!(
            "Client file changed while checking {}",
            path.display()
        )));
    }
    Ok((Some(identity), Key(digest.finalize().0) == entry.content))
}

fn recheck(
    flavor: &Path,
    path: &Path,
    relative: &ClientPath,
    previous: Option<&Identity>,
) -> Result<()> {
    ensure_directory(flavor, false)?;
    if client_path(flavor, relative, false)? != path
        || expected(path, false)?.as_ref().map(Identity::of).as_ref() != previous
    {
        return Err(invalid(format!(
            "Client file changed during setup: {}",
            path.display()
        )));
    }
    Ok(())
}

fn prepare_paths(
    flavor: &Path,
    pending: &[Pending],
    cancel: &Cancellation<'_>,
) -> Result<Vec<PathBuf>> {
    let mut paths = Vec::with_capacity(pending.len());
    for file in pending {
        cancel.check()?;
        let path = client_path(flavor, &file.entry.path, true)?;
        recheck(
            flavor,
            &file.destination.path,
            &file.entry.path,
            file.destination.previous.as_ref(),
        )?;
        paths.push(path);
    }
    Ok(paths)
}

pub(super) fn open_file(path: &Path) -> Result<Option<File>> {
    if expected(path, false)?.is_none() {
        return Ok(None);
    }
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(invalid(format!(
            "Expected a regular file at {}",
            path.display()
        )));
    }
    Ok(Some(file))
}

pub(super) fn read_file(path: &Path, limit: usize) -> Result<Option<Vec<u8>>> {
    let Some(file) = open_file(path)? else {
        return Ok(None);
    };
    let mut data = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut data)?;
    if data.len() > limit {
        return Err(invalid(format!(
            "Oversized installer metadata at {}",
            path.display()
        )));
    }
    Ok(Some(data))
}

fn require_file(path: &Path) -> Result<Vec<u8>> {
    read_file(path, METADATA_MAX)?.ok_or_else(|| {
        invalid(format!(
            "Update recovery file is missing: {}",
            path.display()
        ))
    })
}

fn require_identity(path: &Path) -> Result<Identity> {
    expected(path, false)?
        .as_ref()
        .map(Identity::of)
        .ok_or_else(|| {
            invalid(format!(
                "Update recovery file is missing: {}",
                path.display()
            ))
        })
}

pub(super) fn put(path: &Path, bytes: &[u8], replace: bool) -> Result<()> {
    let mut temp = NamedTempFile::new_in(parent(path))?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    if replace {
        temp.persist(path).map_err(|error| error.error)?;
    } else {
        temp.persist_noclobber(path).map_err(|error| error.error)?;
    }
    Ok(())
}

fn parent(path: &Path) -> &Path {
    path.parent().expect("installer file has a parent")
}

fn sync_dirs<'a>(root: &'a Path, paths: impl IntoIterator<Item = &'a Path>) -> Result<()> {
    let mut directories = HashSet::from([root]);
    for path in paths {
        for directory in path.ancestors().take_while(|directory| *directory != root) {
            directories.insert(directory);
        }
    }
    let mut directories: Vec<_> = directories.into_iter().collect();
    directories.sort_unstable_by_key(|directory| std::cmp::Reverse(directory.components().count()));
    for directory in directories {
        OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(directory)?
            .sync_all()?;
    }
    Ok(())
}

fn replace_link(source: &Path, destination: &Path, journal: &Path) -> Result<()> {
    let swap = journal.join("swap");
    match fs::remove_file(&swap) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    fs::hard_link(source, &swap)?;
    fs::rename(swap, destination)?;
    Ok(())
}

// Python numbered the staged files in JSON member order.
struct Moves(Vec<(String, bool)>);

impl Serialize for Moves {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (path, existed) in &self.0 {
            map.serialize_entry(path, existed)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for Moves {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct MoveVisitor;
        impl<'de> Visitor<'de> for MoveVisitor {
            type Value = Moves;

            fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
                out.write_str("an ordered map of update paths to whether they existed")
            }

            fn visit_map<M: MapAccess<'de>>(
                self,
                mut map: M,
            ) -> std::result::Result<Moves, M::Error> {
                let mut moves = Vec::new();
                while let Some(pair) = map.next_entry()? {
                    moves.push(pair);
                }
                Ok(Moves(moves))
            }
        }
        deserializer.deserialize_map(MoveVisitor)
    }
}
