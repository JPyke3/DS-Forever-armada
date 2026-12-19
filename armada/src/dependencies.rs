mod archive;
mod catalog;
mod storage;
#[cfg(test)]
mod tests;
mod updates;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::sleep;
use std::time::Duration;

use regex::Regex;
use sha2::{Digest, Sha256};

#[cfg(test)]
use crate::launch::game_at;
use crate::launch::{Game, OptionalAddon, Settings};

pub(crate) use archive::Manifest;
use archive::{Archive, MAX_IMPORT_BYTES, MAX_IMPORT_ENTRIES, MAX_UNPACKED_BYTES};
#[cfg(test)]
pub(crate) use catalog::{LEVELSMITH, MANNERS, QUESTTRAIL, SPARKLES};
pub(crate) use catalog::{PACKAGES, Package, PackageOption, SPOKEN, SPOKEN_MODULES};
use catalog::{POLESTAR, QUESTIEDB, SMART_GRAPHICS};
use storage::{Directory, Stage, fold, owns};
pub(crate) use updates::{Release, fetch_release};
#[cfg(test)]
pub(crate) use updates::{pick_release, version_compare};

const IMPORT_OWNER: &str = "imported";

#[derive(Debug)]
pub(crate) struct Imported {
    pub name: String,
    pub manifest: Manifest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PackageState {
    Missing,
    Owned,
    Partial { repairable: bool, removable: bool },
    External { complete: bool, removable: bool },
}

#[derive(Debug, Default)]
pub(crate) struct Inventory {
    pub imports: Vec<Imported>,
    packages: BTreeMap<&'static str, PackageState>,
    parked: BTreeSet<String>,
}

/// Per-add-on settings (the player's own choices, one key per add-on option). Lives beside the
/// companion settings so both stay under the config directory's lock discipline.
#[derive(Debug, Default)]
pub(crate) struct Options(BTreeMap<String, bool>);

impl Options {
    pub(crate) fn read(path: &Path) -> io::Result<Self> {
        match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(Self)
                .map_err(|error| io::Error::other(error)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn write(&self, path: &Path) -> io::Result<()> {
        let directory = path.parent().expect("add-on options path has a directory");
        fs::create_dir_all(directory)?;
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension("lock"))?;
        lock.lock()?;
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        serde_json::to_writer(&mut file, &self.0).map_err(|error| io::Error::other(error))?;
        file.write_all(b"\n")?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    }

    pub(crate) fn get(&self, package: &Package, option: &PackageOption) -> bool {
        self.0
            .get(&Self::key(package, option))
            .copied()
            .unwrap_or(option.default)
    }

    pub(crate) fn set(&mut self, package: &Package, option: &PackageOption, value: bool) {
        self.0.insert(Self::key(package, option), value);
    }

    fn key(package: &Package, option: &PackageOption) -> String {
        format!("{}.{}", package.folders[0].to_ascii_lowercase(), option.key)
    }
}

impl Inventory {
    pub(crate) fn read(game: &Game) -> io::Result<Self> {
        let mut inventory = Self {
            parked: Directory::parked_names(game.flavor())?,
            ..Self::default()
        };
        let Some(directory) = open_existing(game.flavor())? else {
            return Ok(inventory);
        };
        let index = directory.index()?;
        for (key, names) in &index {
            if names.len() != 1 {
                continue;
            }
            let name = &names[0];
            let path = directory.path().join(name);
            if !protected(key) && owns(&path, IMPORT_OWNER) {
                let manifest =
                    archive::installed_manifest(&path, name).unwrap_or_else(|_| Manifest {
                        title: name.clone(),
                        version: String::new(),
                        compatible: false,
                    });
                inventory.imports.push(Imported {
                    name: name.clone(),
                    manifest,
                });
            }
        }
        for package in PACKAGES.into_iter().chain(SPOKEN_MODULES) {
            let installed = Installed::read(package, &directory, &index);
            inventory
                .packages
                .insert(package.folders[0], installed.state(package));
        }
        Ok(inventory)
    }

    pub(crate) fn package(&self, package: &Package) -> PackageState {
        self.packages
            .get(package.folders[0])
            .copied()
            .unwrap_or(PackageState::Missing)
    }

    pub(crate) fn is_parked(&self, package: &Package) -> bool {
        is_parked(package, &self.parked)
    }
}

fn is_parked(package: &Package, parked: &BTreeSet<String>) -> bool {
    package
        .folders
        .iter()
        .any(|name| parked.contains(&fold(name)))
        || (std::ptr::eq(package, &SPOKEN)
            && SPOKEN_MODULES
                .iter()
                .any(|module| is_parked(module, parked)))
}

fn check_parked(flavor: &Path, package: &Package) -> io::Result<()> {
    if is_parked(package, &Directory::parked_names(flavor)?) {
        return Err(io::Error::other(
            "Enable Respec enhancements in Settings and play once to restore the parked add-on folders.",
        ));
    }
    Ok(())
}

fn open_existing(flavor: &Path) -> io::Result<Option<Directory>> {
    match Directory::open(flavor, false) {
        Ok(directory) => Ok(Some(directory)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

pub(crate) fn reconcile_launch_addons(
    flavor: &Path,
    bundled: &BTreeSet<String>,
    enabled: bool,
) -> io::Result<()> {
    let owners = PACKAGES
        .into_iter()
        .chain(SPOKEN_MODULES)
        .chain([&QUESTIEDB])
        .flat_map(|package| {
            package
                .folders
                .iter()
                .map(move |name| (fold(name), package.owner()))
        })
        .collect();
    let bundled = bundled
        .iter()
        .map(|name| (fold(name), name.as_str()))
        .collect();
    Directory::reconcile_launch_addons(flavor, &bundled, &owners, enabled)
}

fn protected(key: &str) -> bool {
    if ["wowcompanion", "blizzard_", ".dsf-", "spoken"]
        .iter()
        .any(|prefix| key.starts_with(prefix))
    {
        return true;
    }
    [
        "questtrail",
        "questiedb",
        "polestar",
        "foreversmartgraphics",
        "foreverlootsparkles",
        "manners",
        "levelsmith",
    ]
    .iter()
    .any(|root| {
        key.strip_prefix(root)
            .is_some_and(|suffix| suffix.is_empty() || suffix.starts_with(['_', '-']))
    })
}

#[derive(Debug)]
pub(crate) struct Candidate {
    pub name: String,
    pub manifest: Manifest,
    pub size: u64,
    pub blocked: Option<&'static str>,
    source: PathBuf,
}

#[derive(Debug)]
pub(crate) struct Review {
    stage: Stage,
    pub candidates: Vec<Candidate>,
    pub errors: Vec<String>,
}

impl Review {
    pub(crate) fn read(game: &Game, paths: Vec<PathBuf>) -> io::Result<Self> {
        let directory = Directory::open(game.flavor(), true)?;
        let mut existing: BTreeSet<_> = directory.index()?.into_keys().collect();
        existing.extend(Directory::parked_names(game.flavor())?);
        let mut review = Self {
            stage: directory.stage()?,
            candidates: Vec::new(),
            errors: Vec::new(),
        };
        let mut bytes = MAX_UNPACKED_BYTES;
        let mut entries = MAX_IMPORT_ENTRIES;
        let cancel = AtomicBool::new(false);
        for (number, path) in paths.into_iter().enumerate() {
            let stage = review.stage.path().join(number.to_string());
            let result = Archive::open(&path, MAX_IMPORT_BYTES, bytes, entries, &cancel).and_then(
                |mut archive| {
                    let candidates = inspect(&mut archive, &stage, &existing)?;
                    bytes -= archive.bytes;
                    entries -= archive.entries;
                    Ok(candidates)
                },
            );
            match result {
                Ok(candidates) => {
                    existing.extend(
                        candidates
                            .iter()
                            .filter(|folder| folder.blocked.is_none())
                            .map(|folder| fold(&folder.name)),
                    );
                    review.candidates.extend(candidates);
                }
                Err(error) => {
                    match fs::remove_dir_all(&stage) {
                        Ok(()) => {}
                        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                        Err(error) => return Err(error),
                    }
                    review.errors.push(format!(
                        "{} · {error}",
                        path.file_name().unwrap_or_default().to_string_lossy()
                    ));
                }
            }
        }
        Ok(review)
    }

    pub(crate) fn install(&self, game: &Game) -> io::Result<()> {
        let folders: Vec<_> = self
            .candidates
            .iter()
            .filter(|folder| folder.blocked.is_none())
            .map(|folder| (folder.name.clone(), folder.source.clone()))
            .collect();
        let directory = self.stage.current(game.flavor())?;
        directory.lock()?;
        let parked = Directory::parked_names(game.flavor())?;
        if folders.iter().any(|(name, _)| parked.contains(&fold(name))) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "A reviewed add-on now conflicts with a parked folder. Review the ZIPs again.",
            ));
        }
        self.stage.publish(&directory, &folders, IMPORT_OWNER)
    }
}

fn inspect(
    archive: &mut Archive,
    stage: &Path,
    existing: &BTreeSet<String>,
) -> io::Result<Vec<Candidate>> {
    let layout: BTreeMap<_, _> = archive
        .layout()?
        .into_iter()
        .map(|(root, (name, toc))| (root.to_owned(), (name, archive.files[toc], Vec::new())))
        .collect();
    let mut layout = layout;
    for (path, &entry) in &archive.files {
        for root in path.ancestors().skip(1) {
            if let Some((_, _, files)) = layout.get_mut(root) {
                files.push((path.strip_prefix(root).unwrap().to_owned(), entry));
                break;
            }
        }
    }
    let mut candidates = Vec::with_capacity(layout.len());
    let mut names = BTreeSet::new();
    for (name, toc, files) in layout.into_values() {
        let key = fold(&name);
        if !names.insert(key.clone()) {
            return Err(invalid("Duplicate add-on folder name."));
        }
        let blocked = if protected(&key) {
            Some("Reserved add-on name")
        } else if existing.contains(&key) {
            Some("Existing folder will be kept")
        } else {
            None
        };
        let manifest = archive.manifest(toc, &name)?;
        let source = stage.join(&name);
        let size = files.iter().map(|(_, entry)| entry.size).sum();
        if blocked.is_none() {
            for (path, entry) in files {
                archive.extract(entry, &source.join(path))?;
            }
        }
        candidates.push(Candidate {
            name,
            manifest,
            size,
            blocked,
            source,
        });
    }
    Ok(candidates)
}

struct Installed {
    missing: Vec<&'static str>,
    owned: BTreeMap<String, String>,
    repairable: bool,
}

impl Installed {
    fn read(
        package: &Package,
        directory: &Directory,
        index: &BTreeMap<String, Vec<String>>,
    ) -> Self {
        let mut installed = Self {
            missing: Vec::new(),
            owned: BTreeMap::new(),
            repairable: package.repair,
        };
        let owner = package.owner();
        for &name in package.folders {
            match index.get(&fold(name)).map(Vec::as_slice) {
                None => installed.missing.push(name),
                Some([actual]) => {
                    let path = directory.path().join(actual);
                    if owns(&path, &owner) {
                        installed.owned.insert(actual.clone(), owner.clone());
                    }
                    if installed.repairable {
                        let toc = path.join(format!("{name}.toc"));
                        installed.repairable = !path.is_symlink()
                            && !toc.is_symlink()
                            && Manifest::from_file(&toc, name)
                                .is_ok_and(|manifest| manifest.version == package.version);
                    }
                }
                Some(_) => installed.repairable = false,
            }
        }
        installed
    }

    fn state(&self, package: &Package) -> PackageState {
        let present = package.folders.len() - self.missing.len();
        match (
            present,
            self.missing.is_empty(),
            self.owned.len() == present,
        ) {
            (0, _, _) => PackageState::Missing,
            (_, true, true) => PackageState::Owned,
            (_, true, false) => PackageState::External {
                complete: true,
                removable: !self.owned.is_empty(),
            },
            (_, false, false) if !self.repairable && self.owned.is_empty() => {
                PackageState::External {
                    complete: false,
                    removable: false,
                }
            }
            _ => PackageState::Partial {
                repairable: self.repairable,
                removable: !self.owned.is_empty(),
            },
        }
    }

    fn installable(&self, package: &Package) -> bool {
        !self.missing.is_empty() && (self.repairable || self.missing.len() == package.folders.len())
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Removal {
    Imported(String),
    Managed(&'static Package),
}

#[derive(Clone, Debug)]
pub(crate) struct AddonChange {
    pub message: String,
    pub preference: Option<(OptionalAddon, bool)>,
}

impl AddonChange {
    pub(crate) fn new(message: String) -> Self {
        Self {
            message,
            preference: None,
        }
    }

    fn remember(mut self, game: &Game, package: &Package, enabled: bool) -> Self {
        if let Some(preference) = package.preference {
            self.preference = Some((preference, enabled));
            if let Err(error) = Settings::remember_addon(game, preference, enabled) {
                self.message.push(' ');
                self.message.push_str(&error);
            }
        }
        self
    }
}

impl Removal {
    pub(crate) fn remove(&self, game: &Game) -> Result<AddonChange, String> {
        let directory = Directory::open(game.flavor(), false).map_err(|error| error.to_string())?;
        directory.lock().map_err(|error| error.to_string())?;
        let index = directory.index().map_err(|error| error.to_string())?;
        let removals = match self {
            Self::Imported(name) => {
                if protected(&fold(name))
                    || index.get(&fold(name)).map(Vec::as_slice) != Some(std::slice::from_ref(name))
                {
                    return Err("The add-on folder changed. Reopen Add-ons and try again.".into());
                }
                BTreeMap::from([(name.clone(), IMPORT_OWNER.to_owned())])
            }
            Self::Managed(package) => {
                check_parked(game.flavor(), package).map_err(|error| error.to_string())?;
                let mut owned = Installed::read(package, &directory, &index).owned;
                if !owned.is_empty() && std::ptr::eq(*package, &SPOKEN) {
                    for module in SPOKEN_MODULES {
                        owned.extend(Installed::read(module, &directory, &index).owned);
                    }
                }
                owned
            }
        };
        if removals.is_empty() {
            return Err("No Respec-owned add-on folders were found.".into());
        }
        let backup = directory
            .backup(&removals)
            .map_err(|error| error.to_string())?;
        let cap = directory.cap_backups().err().map(|error| error.to_string());
        drop(directory);
        let mut message = format!("Moved to Interface/AddOns/{backup}.");
        if let Some(error) = cap {
            message.push_str(&format!(" Backups not capped. {error}"));
        }
        let change = AddonChange::new(message);
        Ok(match self {
            Self::Managed(package) => change.remember(game, package, false),
            Self::Imported(_) => change,
        })
    }
}

pub fn install_dependencies(
    flavor: &Path,
    polestar: bool,
    smart_graphics: bool,
    cancel: &AtomicBool,
    progress: impl Fn(&str),
) -> Result<(), String> {
    if !open_existing(flavor).is_ok_and(|directory| directory.is_some()) {
        return Ok(());
    }

    let requested = [
        Some(&QUESTIEDB),
        polestar.then_some(&POLESTAR),
        smart_graphics.then_some(&SMART_GRAPHICS),
    ];
    let mut first_error = None;
    for package in requested.into_iter().flatten() {
        check_cancel(cancel).map_err(|error| error.to_string())?;
        if let Err(error) = install_package(flavor, package, cancel, &progress) {
            if error.kind() == io::ErrorKind::Interrupted {
                return Err(error.to_string());
            }
            first_error.get_or_insert_with(|| format!("{}: {error}", package.title));
        }
    }
    first_error.map_or(Ok(()), Err)
}

pub(crate) fn install_managed(
    game: &Game,
    package: &Package,
    cancel: &AtomicBool,
) -> Result<AddonChange, String> {
    if game.product != "wowf" {
        return Err("These packages are pinned for WoW Forever.".into());
    }
    match install_package(game.flavor(), package, cancel, &|_| {}) {
        Ok(true) => {
            Ok(AddonChange::new(format!("Installed {}.", package.title))
                .remember(game, package, true))
        }
        Ok(false) => Ok(AddonChange::new(format!(
            "Existing {} folders were kept.",
            package.title
        ))),
        Err(error) if error.kind() == io::ErrorKind::Interrupted => {
            Ok(AddonChange::new("Add-on installation cancelled.".into()))
        }
        Err(error) => Err(error.to_string()),
    }
}

fn install_package(
    flavor: &Path,
    package: &Package,
    cancel: &AtomicBool,
    progress: &impl Fn(&str),
) -> io::Result<bool> {
    check_parked(flavor, package)?;
    let directory = Directory::open(flavor, true)?;
    if !Installed::read(package, &directory, &directory.index()?).installable(package) {
        return Ok(false);
    }
    let stage = directory.stage()?;
    let archive = stage.path().join("download.zip");
    progress(&format!("Downloading {}…", package.title));
    download(package, &archive, cancel)?;
    progress(&format!("Preparing {}…", package.title));
    unpack(package, &archive, stage.path(), cancel)?;
    let directory = stage.current(flavor)?;
    directory.lock()?;
    check_cancel(cancel)?;
    check_parked(flavor, package)?;
    let installed = Installed::read(package, &directory, &directory.index()?);
    if !installed.installable(package) {
        return Ok(false);
    }
    let folders: Vec<_> = installed
        .missing
        .iter()
        .map(|&name| (name.to_owned(), stage.path().join(name)))
        .collect();
    stage.publish(&directory, &folders, &package.owner())?;
    let _ = directory.cap_backups();
    Ok(true)
}

fn unpack(package: &Package, path: &Path, stage: &Path, cancel: &AtomicBool) -> io::Result<()> {
    static NOTICE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(licen[cs]e|copying|third[_-]?party|notices?|credits)([._-].*)?$")
            .unwrap()
    });
    let limit = (package.size * 8).clamp(MAX_UNPACKED_BYTES, 4_000_000_000);
    let mut archive = Archive::open(path, package.size, limit, 40_000, cancel)?;
    let mut notices = Vec::new();
    let mut manifests = BTreeSet::new();
    for (path, entry) in std::mem::take(&mut archive.files) {
        check_cancel(cancel)?;
        let root = path.iter().next().unwrap().to_str().unwrap();
        let depth = path.iter().count();
        if depth == 1 && NOTICE.is_match(root) {
            archive.extract(entry, &stage.join(&path))?;
            notices.push(path);
        } else if depth > 1 && package.folders.contains(&root) {
            if depth == 2 && archive::is_manifest(&path) {
                manifests.insert(root.to_owned());
            }
            archive.extract(entry, &stage.join(path))?;
        }
    }
    for &folder in package.folders {
        if !manifests.contains(folder) {
            return Err(invalid(format!("Missing {folder} add-on manifest.")));
        }
        let directory = stage.join(folder);
        let names: BTreeSet<_> = directory
            .read_dir()?
            .filter_map(Result::ok)
            .map(|entry| fold(&entry.file_name().to_string_lossy()))
            .collect();
        for notice in &notices {
            if !names.contains(&fold(&notice.to_string_lossy())) {
                fs::copy(stage.join(notice), directory.join(notice))?;
            }
        }
    }
    if std::ptr::eq(package, &QUESTIEDB) {
        let config = fs::read_to_string(stage.join("QuestieDB/src/config.lua"))?;
        let contract = |pattern: &str| -> Option<u32> {
            Regex::new(pattern)
                .ok()?
                .captures(&config)?
                .get(1)?
                .as_str()
                .parse()
                .ok()
        };
        if !matches!(
            (contract(r"\bminSupportedContract\s*=\s*(\d+)"), contract(r"\bcontractVersion\s*=\s*(\d+)")),
            (Some(lower), Some(upper)) if lower <= 1 && 1 <= upper
        ) {
            return Err(invalid("QuestieDB does not advertise contract 1."));
        }
    }
    Ok(())
}

fn check_cancel(cancel: &AtomicBool) -> io::Result<()> {
    if cancel.load(Ordering::Relaxed) {
        Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "Add-on download cancelled",
        ))
    } else {
        Ok(())
    }
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}
fn download(addon: &Package, destination: &Path, cancel: &AtomicBool) -> io::Result<()> {
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)?;
    let mut curl = Command::new("curl")
        .args([
            "-q",
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--max-redirs",
            "5",
            "--connect-timeout",
            "12",
            "--speed-time",
            "12",
            "--speed-limit",
            "1",
            "--max-filesize",
        ])
        .arg(addon.size.to_string())
        .arg(addon.url)
        .stdout(Stdio::from(file))
        .spawn()?;
    let result = loop {
        match curl.try_wait() {
            Ok(Some(status)) if status.success() => break Ok(()),
            Ok(Some(status)) => break Err(io::Error::other(format!("Download failed ({status})"))),
            Ok(None) => {
                if let Err(error) = check_cancel(cancel) {
                    break Err(error);
                }
                sleep(Duration::from_millis(50));
            }
            Err(error) => break Err(error),
        }
    };
    if result.is_err() {
        let _ = curl.kill();
        let _ = curl.wait();
    }
    result?;
    let mut file = File::open(destination)?;
    if file.metadata()?.len() != addon.size {
        return Err(invalid("Add-on download size mismatch"));
    }
    let mut digest = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        check_cancel(cancel)?;
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
    }
    if format!("{:x}", digest.finalize()) != addon.sha256 {
        return Err(invalid("Add-on download checksum mismatch"));
    }
    Ok(())
}
