use std::fs::{self, File, Metadata, OpenOptions};
use std::io;
use std::ops::Range;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileExt, MetadataExt, OpenOptionsExt};
use std::path::Path;

use super::{LOG_TIME, READ_BYTES, Revision};

pub(crate) fn open_session_log(path: &Path) -> Option<File> {
    let named = fs::symlink_metadata(path).ok()?;
    if !named.is_file() || named.nlink() != 1 || path.canonicalize().ok()? != path {
        return None;
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    same_log(&file.metadata().ok()?, Revision::from(&named).identity).then_some(file)
}

fn same_log(info: &Metadata, identity: (u64, u64)) -> bool {
    info.is_file() && info.nlink() == 1 && (info.dev(), info.ino()) == identity
}

pub(super) struct PaddingReclaim {
    file: File,
    identity: (u64, u64),
    next: u64,
    block: u64,
}

impl PaddingReclaim {
    pub(super) fn new(file: File) -> io::Result<Self> {
        let info = file.metadata()?;
        let revision = Revision::from(&info);
        if !same_log(&info, revision.identity) || !info.blksize().is_power_of_two() {
            return Err(io::Error::other("Invalid session log"));
        }
        Ok(Self {
            file,
            identity: revision.identity,
            next: revision.size,
            block: info.blksize(),
        })
    }

    pub(super) fn begin_at(&mut self, offset: u64) {
        self.next = self.next.max(offset);
    }

    pub(super) fn scan(
        &mut self,
        path: &Path,
        reader_info: &Metadata,
        limit: u64,
        mut punch: impl FnMut(&File, u64, u64) -> io::Result<()>,
    ) -> io::Result<()> {
        if !same_log(reader_info, self.identity) || reader_info.len() < self.next {
            return Err(io::Error::other("Session log changed"));
        }
        if limit.saturating_sub(self.next) < READ_BYTES as u64 {
            return Ok(());
        }

        let base = self.next.saturating_sub(1);
        let first = (self.next - base) as usize;
        let mut bytes = vec![0; READ_BYTES + first];
        self.file.read_exact_at(&mut bytes, base)?;
        let complete = bytes[first..]
            .iter()
            .rposition(|&byte| byte == b'\n')
            .map_or(first, |last| first + last + 1);
        let mut verified = Vec::new();
        for run in padding_runs(&bytes[..complete], first) {
            let start = (base + run.start as u64).next_multiple_of(self.block);
            // Leave the last newline so the next record remains on its own line.
            let end = (base + run.end as u64 - 1) / self.block * self.block;
            if start >= end {
                continue;
            }

            let before = self.file.metadata()?;
            let boundary = run.start.saturating_sub(1);
            let expected = &bytes[boundary..run.end];
            verified.resize(expected.len(), 0);
            self.file
                .read_exact_at(&mut verified, base + boundary as u64)?;
            let named = fs::symlink_metadata(path)?;
            if !same_log(&named, self.identity) || verified != expected {
                return Err(io::Error::other("Session log changed during reclamation"));
            }
            if (named.len(), named.ctime(), named.ctime_nsec())
                != (before.len(), before.ctime(), before.ctime_nsec())
            {
                if named.len() > before.len() {
                    return Ok(());
                }
                return Err(io::Error::other("Session log changed during reclamation"));
            }
            punch(&self.file, start, end - start)?;
        }
        // A line larger than one scan is ineligible. Advance through it and use
        // the preceding byte to discard its continuation on the next scan.
        self.next = base
            + if complete == first {
                bytes.len()
            } else {
                complete
            } as u64;
        Ok(())
    }
}

fn padding_runs(bytes: &[u8], first: usize) -> Vec<Range<usize>> {
    let mut runs = Vec::new();
    let mut start = None;
    let mut at = first;
    let mut boundary = first == 0 || bytes[first - 1] == b'\n';
    for line in bytes[first..].split_inclusive(|&byte| byte == b'\n') {
        if boundary && is_padding(line) {
            start.get_or_insert(at);
        } else if let Some(start) = start.take() {
            runs.push(start..at);
        }
        at += line.len();
        boundary = true;
    }
    if let Some(start) = start {
        runs.push(start..at);
    }
    runs
}

fn is_padding(line: &[u8]) -> bool {
    // Sink.lua sends precisely WCB1|pad| followed by 500 lowercase x bytes.
    let line = line
        .strip_suffix(b"\r\n")
        .or_else(|| line.strip_suffix(b"\n"));
    line.and_then(|line| line.strip_suffix(&[b'x'; 500]))
        .and_then(|prefix| prefix.strip_suffix(b"pad|"))
        .is_some_and(|prefix| {
            LOG_TIME
                .find(prefix)
                .is_some_and(|m| m.end() == prefix.len())
        })
}

pub(super) fn punch_hole(file: &File, offset: u64, len: u64) -> io::Result<()> {
    let as_offset = |n: u64| libc::off_t::try_from(n).map_err(io::Error::other);
    // The writable descriptor still names the verified inode if the path changes.
    let result = unsafe {
        libc::fallocate(
            file.as_raw_fd(),
            libc::FALLOC_FL_PUNCH_HOLE | libc::FALLOC_FL_KEEP_SIZE,
            as_offset(offset)?,
            as_offset(len)?,
        )
    };
    if result == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
