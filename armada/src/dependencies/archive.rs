use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::sync::atomic::AtomicBool;

use regex::Regex;
use zip::{CompressionMethod, ZipArchive};

use super::storage::fold;
use super::{check_cancel, invalid};

pub(super) const MAX_IMPORT_BYTES: u64 = 256 << 20;
pub(super) const MAX_UNPACKED_BYTES: u64 = 512 << 20;
pub(super) const MAX_IMPORT_ENTRIES: usize = 20_000;
const MAX_TOC: u64 = 256 << 10;

#[derive(Debug)]
pub(crate) struct Manifest {
    pub title: String,
    pub version: String,
    pub compatible: bool,
}

impl Manifest {
    pub(super) fn from_file(path: &Path, name: &str) -> io::Result<Self> {
        Self::read(open_local(path)?, name)
    }

    fn read(reader: impl Read, name: &str) -> io::Result<Self> {
        let mut data = Vec::new();
        reader.take(MAX_TOC + 1).read_to_end(&mut data)?;
        if data.len() as u64 > MAX_TOC {
            return Err(invalid("Add-on manifest is too large."));
        }
        static STYLES: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\|c[0-9A-Fa-f]{8}|\|r|\|T[^|]*\|t|\|A[^|]*\|a").unwrap());
        let mut manifest = Self {
            title: name.to_owned(),
            version: String::new(),
            compatible: false,
        };
        for line in String::from_utf8_lossy(&data)
            .trim_start_matches('\u{feff}')
            .lines()
        {
            let Some((field, value)) = line.strip_prefix("##").and_then(|s| s.split_once(':'))
            else {
                continue;
            };
            let value: String = STYLES
                .replace_all(value, "")
                .trim()
                .chars()
                .filter(|c| !c.is_control())
                .take(200)
                .collect();
            match field.trim().to_ascii_lowercase().as_str() {
                "title" if !value.is_empty() => manifest.title = value,
                "version" => manifest.version = value,
                "interface" => {
                    manifest.compatible = value
                        .split(|c: char| !c.is_ascii_digit())
                        .any(|part| part == "16001");
                }
                _ => {}
            }
        }
        Ok(manifest)
    }
}

fn open_local(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(invalid("Choose a local file."));
    }
    Ok(file)
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Entry {
    index: usize,
    pub size: u64,
}

pub(super) struct Archive {
    zip: ZipArchive<File>,
    pub files: BTreeMap<PathBuf, Entry>,
    pub bytes: u64,
    pub entries: usize,
}

impl Archive {
    pub(super) fn open(
        path: &Path,
        compressed_limit: u64,
        expanded_limit: u64,
        entry_limit: usize,
        cancel: &AtomicBool,
    ) -> io::Result<Self> {
        let mut file = open_local(path)?;
        let length = file.metadata()?.len();
        if length > compressed_limit {
            return Err(invalid("Add-on ZIP exceeds the compressed size limit."));
        }
        let entries = entry_count(&mut file, length)?;
        if entries > entry_limit {
            return Err(invalid("Add-on ZIP has too many entries."));
        }
        let mut zip = ZipArchive::new(file)?;
        // zip indexes by name and would otherwise hide repeated exact paths.
        if zip.len() != entries {
            return Err(invalid(
                "Duplicate paths or invalid entry count in add-on ZIP.",
            ));
        }

        let mut bytes = 0;
        let mut files = BTreeMap::new();
        let mut spellings = BTreeMap::new();
        let mut seen = BTreeSet::new();
        for index in 0..entries {
            check_cancel(cancel)?;
            let entry = zip.by_index_raw(index)?;
            let directory = entry.is_dir();
            let name = entry.name();
            let name = if directory {
                name.strip_suffix('/').unwrap_or(name)
            } else {
                name
            };
            let path = Path::new(name);
            let kind = entry.unix_mode().unwrap_or(0) & libc::S_IFMT;
            if name.len() > 1024
                || name.split('/').count() > 64
                || !name.split('/').all(valid_component)
                || (kind != 0
                    && kind
                        != if directory {
                            libc::S_IFDIR
                        } else {
                            libc::S_IFREG
                        })
            {
                return Err(invalid("Invalid path or file type in add-on ZIP."));
            }
            if entry.encrypted()
                || !matches!(
                    entry.compression(),
                    CompressionMethod::Stored | CompressionMethod::Deflated
                )
            {
                return Err(invalid(
                    "Unsupported compression or encryption in add-on ZIP.",
                ));
            }
            let size = entry.size();
            if size > (10 << 20).max(entry.compressed_size().saturating_mul(200)) {
                return Err(invalid("Add-on ZIP exceeds the compression ratio limit."));
            }
            if size > expanded_limit - bytes {
                return Err(invalid("Add-on ZIP exceeds the expanded size limit."));
            }
            bytes += size;
            if !seen.insert(fold(name)) {
                return Err(invalid("Duplicate add-on path."));
            }
            for ancestor in path
                .ancestors()
                .take_while(|part| !part.as_os_str().is_empty())
            {
                let spelling = ancestor.to_string_lossy();
                let previous = spellings
                    .entry(fold(&spelling))
                    .or_insert_with(|| ancestor.to_owned());
                if previous != ancestor {
                    return Err(invalid("Conflicting add-on path casing."));
                }
            }
            if !directory {
                files.insert(path.to_owned(), Entry { index, size });
            }
        }
        if spellings.values().any(|path| {
            path.ancestors()
                .skip(1)
                .any(|parent| files.contains_key(parent))
        }) {
            return Err(invalid("Add-on path is both a file and a folder."));
        }
        Ok(Self {
            zip,
            files,
            bytes,
            entries,
        })
    }

    pub(super) fn extract(&mut self, entry: Entry, target: &Path) -> io::Result<()> {
        fs::create_dir_all(target.parent().expect("ZIP output has a parent"))?;
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(target)?;
        let source = self.zip.by_index(entry.index)?;
        if io::copy(&mut source.take(entry.size + 1), &mut output)? != entry.size {
            return Err(invalid("Add-on ZIP entry size mismatch."));
        }
        Ok(())
    }

    pub(super) fn layout(&self) -> io::Result<BTreeMap<&Path, (String, &Path)>> {
        let mut by_directory = BTreeMap::<_, Vec<_>>::new();
        for path in self.files.keys().filter(|path| is_manifest(path)) {
            by_directory
                .entry(path.parent().unwrap())
                .or_default()
                .push(path.as_path());
        }
        let mut named = BTreeMap::new();
        for (&directory, tocs) in &by_directory {
            if let Some(name) = directory.file_name().and_then(|name| name.to_str()) {
                if let Some(toc) = preferred(
                    tocs.iter()
                        .copied()
                        .filter(|toc| fold(base(toc)) == fold(name)),
                ) {
                    named.insert(directory, (name.to_owned(), toc));
                }
            }
        }
        if !named.is_empty() {
            return Ok(named
                .iter()
                .filter(|(path, _)| {
                    !path
                        .ancestors()
                        .skip(1)
                        .any(|parent| named.contains_key(parent))
                })
                .map(|(&path, (name, toc))| (path, (name.clone(), *toc)))
                .collect());
        }

        let depth = by_directory
            .keys()
            .map(|p| p.components().count())
            .min()
            .ok_or_else(|| invalid("No add-on manifest found in this ZIP."))?;
        let mut layout = BTreeMap::new();
        for (root, tocs) in by_directory
            .into_iter()
            .filter(|(p, _)| p.components().count() == depth)
        {
            let toc = preferred(tocs.iter().copied()).expect("each directory has a manifest");
            let name = base(toc);
            if !valid_component(name) || tocs.iter().any(|toc| fold(base(toc)) != fold(name)) {
                return Err(invalid("Could not determine the add-on folder name."));
            }
            layout.insert(root, (name.to_owned(), toc));
        }
        Ok(layout)
    }

    pub(super) fn manifest(&mut self, toc: Entry, name: &str) -> io::Result<Manifest> {
        Manifest::read(self.zip.by_index(toc.index)?, name)
    }
}

fn entry_count(file: &mut File, length: u64) -> io::Result<usize> {
    const FOOTER: usize = 22;
    let size = length.min((FOOTER + u16::MAX as usize) as u64) as usize;
    let mut tail = vec![0; size];
    file.seek(SeekFrom::End(-(size as i64)))?;
    file.read_exact(&mut tail)?;
    let (at, footer) = tail
        .windows(FOOTER)
        .enumerate()
        .rev()
        .find(|(at, footer)| {
            footer[..4] == *b"PK\x05\x06"
                && u16::from_le_bytes([footer[20], footer[21]]) as usize == size - at - FOOTER
        })
        .ok_or_else(|| invalid("This ZIP could not be read."))?;
    let count = u16::from_le_bytes([footer[10], footer[11]]);
    let end = length - size as u64 + at as u64;
    if end >= 20 {
        file.seek(SeekFrom::Start(end - 20))?;
        let mut locator = [0; 20];
        file.read_exact(&mut locator)?;
        if locator[..4] == *b"PK\x06\x07" {
            let offset = u64::from_le_bytes(locator[8..16].try_into().unwrap());
            if offset > end.saturating_sub(20 + 56) {
                return Err(invalid("Invalid ZIP64 directory."));
            }
            file.seek(SeekFrom::Start(offset))?;
            let mut record = [0; 56];
            file.read_exact(&mut record)?;
            if record[..4] != *b"PK\x06\x06" {
                return Err(invalid("Invalid ZIP64 directory."));
            }
            let entries = u64::from_le_bytes(record[32..40].try_into().unwrap());
            return usize::try_from(entries)
                .map_err(|_| invalid("Add-on ZIP has too many entries."));
        }
    }
    Ok(usize::from(count))
}

fn valid_component(name: &str) -> bool {
    if name.is_empty()
        || name.len() > 255
        || name.ends_with(['.', ' '])
        || name.chars().any(|c| {
            c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
        })
        || fold(name) == ".dsf-addon-owner"
    {
        return false;
    }
    let stem = name.split('.').next().unwrap().to_ascii_uppercase();
    !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        && !["COM", "LPT"].iter().any(|prefix| {
            stem.strip_prefix(prefix).is_some_and(|suffix| {
                matches!(
                    suffix,
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
        })
}

pub(super) fn is_manifest(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("toc"))
}

fn stem(path: &Path) -> &str {
    path.file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
}

fn base(path: &Path) -> &str {
    static FLAVOR: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)[_-](forever|camelot|classic|vanilla|mainline|tbc|bcc|wrath|wotlkc|cata|mists|mop)$").unwrap()
    });
    let stem = stem(path);
    FLAVOR
        .find(stem)
        .map_or(stem, |suffix| &stem[..suffix.start()])
}

fn preferred<'a>(tocs: impl Iterator<Item = &'a Path>) -> Option<&'a Path> {
    tocs.min_by_key(|toc| {
        let stem = stem(toc);
        let rank = if stem.to_ascii_lowercase().ends_with("_forever") {
            0
        } else if base(toc) == stem {
            1
        } else {
            2
        };
        (rank, *toc)
    })
}

pub(super) fn installed_manifest(folder: &Path, name: &str) -> io::Result<Manifest> {
    let tocs: Vec<_> = fs::read_dir(folder)?
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| entry.path())
        .filter(|path| is_manifest(path) && fold(base(path)) == fold(name))
        .collect();
    if let Some(path) = preferred(tocs.iter().map(PathBuf::as_path)) {
        Manifest::from_file(path, name)
    } else {
        Manifest::read(io::empty(), name)
    }
}
