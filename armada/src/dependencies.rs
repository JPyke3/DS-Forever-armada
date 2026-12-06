use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::sleep;
use std::time::Duration;

use regex::Regex;
use sha2::{Digest, Sha256};
use unicode_casefold::UnicodeCaseFold;
use zip::ZipArchive;

struct Addon {
    folders: &'static [&'static str],
    url: &'static str,
    size: u64,
    sha256: &'static str,
}

const QUESTIEDB: Addon = Addon {
    folders: &["QuestieDB"],
    url: "https://github.com/Questie/QuestieDB/releases/download/v1.1.10/QuestieDB-1.1.10-Forever.zip",
    size: 8_328_821,
    sha256: "b10b30cc5f93c74abaffc14cb1c2cd16f1201fc9232b02cb2d8421b9507e1ff4",
};

const POLESTAR: Addon = Addon {
    folders: &["Polestar", "Polestar_Nav"],
    url: "https://github.com/fitzforge/polestar/releases/download/v0.4.4.2/Polestar-0.4.4.2.zip",
    size: 96_185_201,
    sha256: "def673c031fddb5f36ef5943f252b413b8376e4a2375759114ad10c421aab9ec",
};

const SMART_GRAPHICS: Addon = Addon {
    folders: &["ForeverSmartGraphics"],
    url: "https://github.com/racha/forever-smart-graphics/releases/download/v1.1.0/ForeverSmartGraphics-v1.1.0.zip",
    size: 220_654,
    sha256: "c92a8a374c94d78d7aec61e018351fe27a5bfc626b2bb37bbd55984c1a8d7d7e",
};

const MAX_ARCHIVE_ENTRIES: usize = 16_000;
const MAX_UNPACKED_BYTES: u64 = 512 << 20;

pub fn install_dependencies(
    flavor: &Path,
    polestar: bool,
    smart_graphics: bool,
    cancel: &AtomicBool,
    progress: impl Fn(&str),
) -> Result<(), String> {
    let interface = flavor.join("Interface");
    let addons_dir = interface.join("AddOns");
    if interface.is_symlink() || addons_dir.is_symlink() || !addons_dir.is_dir() {
        return Ok(());
    }

    let requested = [
        Some(&QUESTIEDB),
        polestar.then_some(&POLESTAR),
        smart_graphics.then_some(&SMART_GRAPHICS),
    ];
    let mut first_error = None;
    for addon in requested.into_iter().flatten() {
        check_cancel(cancel).map_err(|error| error.to_string())?;
        if addon_present(addon, &addons_dir) {
            continue;
        }
        progress(&format!("Downloading {}…", addon.folders[0]));
        if let Err(error) = install(addon, &addons_dir, cancel) {
            if error.kind() == io::ErrorKind::Interrupted {
                return Err(error.to_string());
            }
            first_error.get_or_insert_with(|| format!("{}: {error}", addon.folders[0]));
        }
    }
    first_error.map_or(Ok(()), Err)
}

fn addon_present(addon: &Addon, directory: &Path) -> bool {
    addon.folders.iter().any(|folder| {
        let path = directory.join(folder);
        path.exists() || path.is_symlink()
    })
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

fn install(addon: &Addon, directory: &Path, cancel: &AtomicBool) -> io::Result<()> {
    let stage = tempfile::Builder::new()
        .prefix(".dsf-dependency-")
        .tempdir_in(directory)?;
    let archive = stage.path().join("download.zip");
    download(addon, &archive, cancel)?;
    unpack(addon, &archive, stage.path(), cancel)?;
    check_cancel(cancel)?;
    if addon_present(addon, directory) {
        return Ok(());
    }

    for (index, folder) in addon.folders.iter().enumerate() {
        if let Err(error) =
            rename_without_replacing(&stage.path().join(folder), &directory.join(folder))
        {
            for installed in &addon.folders[..index] {
                rename_without_replacing(
                    &directory.join(installed),
                    &stage.path().join(installed),
                )?;
            }
            return Err(error);
        }
    }
    Ok(())
}

fn rename_without_replacing(source: &Path, destination: &Path) -> io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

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

fn download(addon: &Addon, destination: &Path, cancel: &AtomicBool) -> io::Result<()> {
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

fn unpack(addon: &Addon, archive: &Path, stage: &Path, cancel: &AtomicBool) -> io::Result<()> {
    let mut archive = ZipArchive::new(File::open(archive)?)?;
    if archive.len() > MAX_ARCHIVE_ENTRIES {
        return Err(invalid("Add-on archive has too many entries"));
    }

    let mut seen = HashSet::new();
    let mut remaining = MAX_UNPACKED_BYTES;
    for index in 0..archive.len() {
        check_cancel(cancel)?;
        let mut entry = archive.by_index(index)?;
        remaining = remaining
            .checked_sub(entry.size())
            .ok_or_else(|| invalid("Add-on archive is too large"))?;
        let name = entry.name().trim_end_matches('/');
        let parts: Vec<_> = name.split('/').collect();
        let kind = entry.unix_mode().unwrap_or(0) & libc::S_IFMT;
        if parts.iter().any(|part| matches!(*part, "" | "." | ".."))
            || name
                .bytes()
                .any(|byte| matches!(byte, b'\\' | b':' | 0..=31))
            || !matches!(kind, 0 | libc::S_IFDIR | libc::S_IFREG)
        {
            return Err(invalid("Invalid path or file type in add-on archive"));
        }
        if entry.is_dir() || !addon.folders.contains(&parts[0]) {
            continue;
        }
        if parts.len() < 2 || !seen.insert(name.case_fold().collect::<String>()) {
            return Err(invalid("Invalid or duplicate add-on path"));
        }
        let path = stage.join(name);
        fs::create_dir_all(path.parent().expect("validated archive path"))?;
        let mut out = OpenOptions::new().write(true).create_new(true).open(path)?;
        let size = entry.size();
        if io::copy(&mut entry.by_ref().take(size + 1), &mut out)? != size {
            return Err(invalid("Add-on archive entry size mismatch"));
        }
    }
    for folder in addon.folders {
        let mut has_manifest = false;
        for entry in fs::read_dir(stage.join(folder))? {
            if entry?.path().extension().is_some_and(|ext| ext == "toc") {
                has_manifest = true;
                break;
            }
        }
        if !has_manifest {
            return Err(invalid(format!("Missing {folder} add-on manifest")));
        }
    }
    if addon.folders == QUESTIEDB.folders {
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
            (
                contract(r"\bminSupportedContract\s*=\s*(\d+)"),
                contract(r"\bcontractVersion\s*=\s*(\d+)")
            ),
            (Some(lower), Some(upper)) if lower <= 1 && 1 <= upper
        ) {
            return Err(invalid("QuestieDB does not advertise contract 1"));
        }
    }
    Ok(())
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}
