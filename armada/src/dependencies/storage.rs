use std::collections::{BTreeMap, BTreeSet};
use std::ffi::CString;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use tempfile::TempDir;
use unicode_casefold::UnicodeCaseFold;

const PARKED_ADDONS: &str = ".dsf-disabled-addons";
const OWNER_FILE: &str = ".dsf-addon-owner";
/// The newest this many backups stay per add-on; older ones are deleted once they are a day old.
const BACKUP_KEEP: usize = 2;
const BACKUP_YOUNG: u64 = 24 * 3600;

pub(super) fn fold(name: &str) -> String {
    name.case_fold().collect()
}

fn open_directory(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
        .open(path)
}

fn fd_path(file: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

#[derive(Debug)]
pub(super) struct Directory(File);

impl Directory {
    pub(super) fn open(flavor: &Path, create: bool) -> io::Result<Self> {
        let flavor = open_directory(flavor)?;
        let interface = Self::child(&flavor, "Interface", create)?;
        Self::child(&interface, "AddOns", create).map(Self)
    }

    fn child(parent: &File, name: &str, create: bool) -> io::Result<File> {
        let path = fd_path(parent).join(name);
        if create {
            match fs::create_dir(&path) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
        open_directory(&path)
    }

    pub(super) fn path(&self) -> PathBuf {
        fd_path(&self.0)
    }

    pub(super) fn lock(&self) -> io::Result<()> {
        self.0.lock()
    }

    pub(super) fn parked_names(flavor: &Path) -> io::Result<BTreeSet<String>> {
        let flavor = open_directory(flavor)?;
        let Some(interface) = optional_directory(Self::child(&flavor, "Interface", false))? else {
            return Ok(BTreeSet::new());
        };
        optional_directory(Self::child(&interface, PARKED_ADDONS, false))?.map_or_else(
            || Ok(BTreeSet::new()),
            |parked| Ok(Self(parked).index()?.into_keys().collect()),
        )
    }

    pub(super) fn reconcile_launch_addons(
        flavor: &Path,
        bundled: &BTreeMap<String, &str>,
        owners: &BTreeMap<String, String>,
        enabled: bool,
    ) -> io::Result<()> {
        let flavor_fd = open_directory(flavor)?;
        let Some(interface) = optional_directory(Self::child(&flavor_fd, "Interface", false))?
        else {
            return Ok(());
        };
        let active = match optional_directory(Self::child(&interface, "AddOns", false))? {
            Some(active) => Self(active),
            None => {
                if optional_directory(Self::child(&interface, PARKED_ADDONS, false))?.is_none() {
                    return Ok(());
                }
                Self(Self::child(&interface, "AddOns", true)?)
            }
        };
        active.lock()?;
        let parked = optional_directory(Self::child(&interface, PARKED_ADDONS, false))?.map(Self);
        if enabled && parked.is_none() {
            return Ok(());
        }
        let active_index = active.index()?;
        let parked_index = parked
            .as_ref()
            .map(Self::index)
            .transpose()?
            .unwrap_or_default();
        let interface_path = flavor.join("Interface");
        let mut park = Vec::new();
        if !enabled {
            for (key, names) in &active_index {
                if bundled.contains_key(key) {
                    for name in names {
                        validate_bundled_folder(&active.path().join(name), name)?;
                        park.push((name.as_str(), name.as_str()));
                    }
                }
            }
        }
        let mut restore = Vec::new();
        if let Some(parked) = &parked {
            for (key, names) in &parked_index {
                for name in names {
                    let path = parked.path().join(name);
                    if let Some(&canonical) = bundled.get(key) {
                        if enabled {
                            validate_bundled_folder(&path, name)?;
                            restore.push((name.as_str(), canonical));
                        }
                    } else if owners.get(key).is_some_and(|owner| owns(&path, owner)) {
                        restore.push((name.as_str(), name.as_str()));
                    }
                }
            }
        }
        let parking_path = interface_path.join(PARKED_ADDONS);
        let active_path = interface_path.join("AddOns");
        check_moves(&park, &parked_index, &parking_path)?;
        check_moves(&restore, &active_index, &active_path)?;
        if park.is_empty() && restore.is_empty() {
            return Ok(());
        }

        let parked = match parked {
            Some(parked) => parked,
            None => {
                let path = fd_path(&interface).join(PARKED_ADDONS);
                DirBuilder::new().mode(0o700).create(&path)?;
                Self(open_directory(&path)?)
            }
        };
        for (moves, source, target, destination) in [
            (park, &active, &parked, &parking_path),
            (restore, &parked, &active, &active_path),
        ] {
            for (source_name, name) in moves {
                rename_new(&source.path().join(source_name), &target.path().join(name)).map_err(|error| {
                    io::Error::other(format!(
                        "Could not move {name} to {}. {error}. Check that both add-on directories are on the same filesystem and try again.",
                        destination.display()
                    ))
                })?;
            }
        }
        Ok(())
    }

    /// Keep the newest [BACKUP_KEEP] backups per add-on folder; delete the rest once they are
    /// at least [BACKUP_YOUNG] seconds old. Never touches anything but Respec's own
    /// `.dsf-backup-<folder>-<stamp>` directories. Returns the deleted names.
    pub(super) fn cap_backups(&self) -> io::Result<Vec<String>> {
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let mut groups: BTreeMap<String, Vec<(String, u64)>> = BTreeMap::new();
        for entry in self.path().read_dir()? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(rest) = name.strip_prefix(".dsf-backup-") else {
                continue;
            };
            let file_type = entry.file_type()?;
            if !file_type.is_dir() || file_type.is_symlink() {
                continue;
            }
            let Some(cut) = rest.rfind('-') else {
                continue;
            };
            let folder = &rest[..cut];
            let Ok(stamp) = rest[cut + 1..].parse::<u64>() else {
                continue;
            };
            if folder.is_empty() {
                continue;
            }
            groups.entry(fold(folder)).or_default().push((name, stamp));
        }
        let mut deleted = Vec::new();
        for backups in groups.values_mut() {
            backups.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            for (name, stamp) in backups.iter().skip(BACKUP_KEEP) {
                if now.saturating_sub(*stamp) < BACKUP_YOUNG {
                    continue;
                }
                let removed = fs::remove_dir_all(self.path().join(name));
                if removed.is_ok() {
                    deleted.push(name.clone());
                }
            }
        }
        Ok(deleted)
    }

    pub(super) fn index(&self) -> io::Result<BTreeMap<String, Vec<String>>> {
        let mut index = BTreeMap::<_, Vec<_>>::new();
        for entry in self.path().read_dir()? {
            if let Ok(name) = entry?.file_name().into_string() {
                index.entry(fold(&name)).or_default().push(name);
            }
        }
        Ok(index)
    }

    pub(super) fn stage(self) -> io::Result<Stage> {
        Ok(Stage {
            temporary: tempfile::Builder::new()
                .prefix(".dsf-addon-stage-")
                .tempdir_in(self.path())?,
            directory: self,
        })
    }

    pub(super) fn backup(&self, removals: &BTreeMap<String, String>) -> io::Result<String> {
        for (name, owner) in removals {
            if !owns(&self.path().join(name), owner) {
                return Err(io::Error::other(format!(
                    "{name} was kept because Respec does not own it."
                )));
            }
        }
        let backup = tempfile::Builder::new()
            .prefix(".dsf-backup-")
            .tempdir_in(self.path())?;
        let moves: Vec<_> = removals
            .keys()
            .map(|name| (self.path().join(name), backup.path().join(name)))
            .collect();
        match move_all(&moves) {
            Ok(()) => {
                let kept = backup.keep();
                let renamed = self.path().join(backup_name(
                    removals.keys().next().expect("a removal has a folder"),
                    SystemTime::now(),
                ));
                let path = match rename_new(&kept, &renamed) {
                    Ok(()) => renamed,
                    Err(_) => kept,
                };
                Ok(path.file_name().unwrap().to_string_lossy().into_owned())
            }
            Err(error) => {
                if error.rollback.is_some() {
                    return Err(error.retained(backup.keep()));
                }
                Err(error.cause)
            }
        }
    }
}

#[derive(Debug)]
pub(super) struct Stage {
    temporary: TempDir,
    directory: Directory,
}

impl Stage {
    pub(super) fn path(&self) -> &Path {
        self.temporary.path()
    }

    pub(super) fn current(&self, flavor: &Path) -> io::Result<Directory> {
        let current = Directory::open(flavor, false)?;
        let original = self.directory.0.metadata()?;
        let now = current.0.metadata()?;
        if (original.dev(), original.ino()) != (now.dev(), now.ino()) {
            return Err(io::Error::other(
                "The game's AddOns folder changed. Try again.",
            ));
        }
        Ok(current)
    }

    pub(super) fn publish(
        &self,
        directory: &Directory,
        folders: &[(String, PathBuf)],
        owner: &str,
    ) -> io::Result<()> {
        let index = directory.index()?;
        let mut moves = Vec::with_capacity(folders.len());
        for (name, source) in folders {
            if index.contains_key(&fold(name)) {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!("An existing copy of {name} was kept. Review your selection again."),
                ));
            }
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(source.join(OWNER_FILE))?
                .write_all(owner.as_bytes())?;
            moves.push((source.clone(), directory.path().join(name)));
        }
        move_all(&moves).map_err(|error| {
            // A failed rollback leaves only newly installed files in AddOns.
            error.rollback.map_or(error.cause, |rollback| {
                io::Error::other(format!(
                    "Installation was interrupted while moving an add-on back to staging. {rollback}"
                ))
            })
        })
    }
}

pub(super) fn owns(folder: &Path, owner: &str) -> bool {
    let Ok(folder) = open_directory(folder) else {
        return false;
    };
    let marker = fd_path(&folder).join(OWNER_FILE);
    let Ok(file) = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(marker)
    else {
        return false;
    };
    let mut content = Vec::new();
    file.metadata().is_ok_and(|info| info.is_file())
        && file.take(256).read_to_end(&mut content).is_ok()
        && content == owner.as_bytes()
}

fn optional_directory(result: io::Result<File>) -> io::Result<Option<File>> {
    match result {
        Ok(directory) => Ok(Some(directory)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn check_moves(
    moves: &[(&str, &str)],
    index: &BTreeMap<String, Vec<String>>,
    destination: &Path,
) -> io::Result<()> {
    let mut planned = BTreeSet::new();
    for (_, name) in moves {
        let key = fold(name);
        if index.contains_key(&key) || !planned.insert(key) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!(
                    "Conflicting add-on folders for {name}. Move the conflicting copy out of {} and try again.",
                    destination.display()
                ),
            ));
        }
    }
    Ok(())
}

fn validate_bundled_folder(path: &Path, name: &str) -> io::Result<()> {
    let unknown = || {
        io::Error::other(format!(
            "Could not verify the bundled add-on {name}. Move that folder out of Interface/AddOns or Interface/{PARKED_ADDONS} and try again."
        ))
    };
    let directory = open_directory(path).map_err(|_| unknown())?;
    let toc = format!("{name}.toc");
    for entry in fd_path(&directory).read_dir()? {
        let entry = entry?;
        if !entry.file_name().eq_ignore_ascii_case(&toc) {
            continue;
        }
        if !entry.file_type()?.is_file() {
            return Err(unknown());
        }
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(entry.path())?;
        if !file.metadata()?.is_file() {
            return Err(unknown());
        }
        let mut bytes = Vec::new();
        file.take(64 * 1024).read_to_end(&mut bytes)?;
        if bytes.split(|&byte| byte == b'\n').any(|line| {
            line.trim_ascii()
                .eq_ignore_ascii_case(b"## Author: DS Forever")
        }) {
            return Ok(());
        }
    }
    Err(unknown())
}

struct MoveError {
    cause: io::Error,
    rollback: Option<io::Error>,
}

impl MoveError {
    fn retained(self, path: PathBuf) -> io::Error {
        let name = path.file_name().unwrap().to_string_lossy();
        io::Error::other(format!(
            "{} Some add-ons remain in the backup at Interface/AddOns/{name}.",
            self.cause
        ))
    }
}

fn move_all(moves: &[(PathBuf, PathBuf)]) -> Result<(), MoveError> {
    for (index, (source, target)) in moves.iter().enumerate() {
        if let Err(cause) = rename_new(source, target) {
            let mut rollback = None;
            for (source, target) in moves[..index].iter().rev() {
                if let Err(error) = rename_new(target, source) {
                    rollback = Some(error);
                }
            }
            return Err(MoveError { cause, rollback });
        }
    }
    Ok(())
}

fn backup_name(primary: &str, now: SystemTime) -> String {
    let stamp = now
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    format!(".dsf-backup-{primary}-{stamp}")
}

fn rename_new(source: &Path, destination: &Path) -> io::Result<()> {
    let source = CString::new(source.as_os_str().as_bytes())?;
    let destination = CString::new(destination.as_os_str().as_bytes())?;
    // Both C strings live through the syscall. RENAME_NOREPLACE also protects symlinks.
    let result = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            source.as_ptr(),
            libc::AT_FDCWD,
            destination.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}
