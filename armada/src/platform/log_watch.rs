use std::{
    ffi::CString,
    fs::File,
    io::{self, Read},
    os::{fd::FromRawFd, unix::ffi::OsStrExt},
    path::{Path, PathBuf},
    time::Duration,
};

use iced::{
    Subscription,
    futures::{Stream, stream},
};
use tokio::io::{Interest, unix::AsyncFd};

const REFRESH_GAP: Duration = Duration::from_millis(33);
const WATCH_RETRY: Duration = Duration::from_secs(1);
const LOG_CHANGED: u32 = libc::IN_MODIFY | libc::IN_CREATE | libc::IN_MOVED_TO;
const WATCH_ENDED: u32 = libc::IN_MOVE_SELF | libc::IN_DELETE_SELF | libc::IN_IGNORED;

#[derive(Hash)]
struct LogPath(PathBuf);

pub(crate) fn log_changes(path: &Path) -> Subscription<()> {
    Subscription::run_with_id(LogPath(path.to_owned()), changes(path.to_owned()))
}

fn changes(path: PathBuf) -> impl Stream<Item = ()> {
    stream::unfold((path, None), |(path, mut watch)| async move {
        let directory = path.parent()?;
        let log_name = path.file_name()?.as_bytes();
        loop {
            let active = match watch.take() {
                Some(active) => {
                    tokio::time::sleep(REFRESH_GAP).await;
                    Ok(active)
                }
                None => watch_directory(directory),
            };
            if let Ok(active) = active
                && matches!(wait_for_change(&active, log_name).await, Ok(true))
            {
                return Some(((), (path, Some(active))));
            }
            tokio::time::sleep(WATCH_RETRY).await;
        }
    })
}

fn watch_directory(path: &Path) -> io::Result<AsyncFd<File>> {
    let path = CString::new(path.as_os_str().as_bytes())?;
    let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: inotify_init1 returned a new descriptor owned by this function.
    let file = unsafe { File::from_raw_fd(fd) };
    let mask = LOG_CHANGED | libc::IN_MOVE_SELF | libc::IN_DELETE_SELF | libc::IN_ONLYDIR;
    if unsafe { libc::inotify_add_watch(fd, path.as_ptr(), mask) } < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `file` owns the valid, nonblocking descriptor. It stays open and
    // refers to the same inotify instance until the `AsyncFd` is dropped.
    unsafe { AsyncFd::register_with_interest(file, Interest::READABLE) }.map_err(Into::into)
}

async fn wait_for_change(watch: &AsyncFd<File>, log_name: &[u8]) -> io::Result<bool> {
    let mut buffer = [0; 4096];
    loop {
        let count = watch
            .async_io(Interest::READABLE, |mut file| file.read(&mut buffer))
            .await?;
        let mut events = &buffer[..count];
        let mut changed = false;
        while let Some(header) = events.get(..size_of::<libc::inotify_event>()) {
            // SAFETY: inotify returns whole events, and `header` spans the full
            // integer-only header. `read_unaligned` permits the byte buffer's alignment.
            let event = unsafe {
                header
                    .as_ptr()
                    .cast::<libc::inotify_event>()
                    .read_unaligned()
            };
            let (name, remaining) = events[header.len()..].split_at(event.len as usize);
            events = remaining;
            if event.mask & WATCH_ENDED != 0 {
                return Ok(false);
            }
            changed |= event.mask & libc::IN_Q_OVERFLOW != 0
                || (event.mask & LOG_CHANGED != 0
                    && name
                        .strip_prefix(log_name)
                        .is_some_and(|tail| tail.first() == Some(&0)));
        }
        if changed {
            return Ok(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, io::Write, pin::pin};

    use iced::futures::{StreamExt, poll};
    use tokio::time::timeout;

    use super::*;

    #[test]
    fn live_log_wakes_on_appends_and_follows_rotation() {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let dir = tempfile::tempdir().unwrap();
                let path = dir.path().join("General.log");
                let mut events = pin!(changes(path.clone()));
                assert!(poll!(&mut events.next()).is_pending());

                let rotated = dir.path().join("General.log.old");
                fs::write(&rotated, "Unrelated log").unwrap();
                assert!(timeout(REFRESH_GAP * 2, events.next()).await.is_err());

                let mut old = fs::File::create(&path).unwrap();
                timeout(WATCH_RETRY, events.next()).await.unwrap().unwrap();

                old.write_all(b"Live log\n").unwrap();
                fs::write(&rotated, "More unrelated log").unwrap();
                old.write_all(b"Another live line\n").unwrap();
                assert!(poll!(&mut events.next()).is_pending());
                timeout(WATCH_RETRY, events.next()).await.unwrap().unwrap();
                assert!(timeout(REFRESH_GAP * 2, events.next()).await.is_err());

                let replacement = dir.path().join("General.log.new");
                let mut active = fs::File::create(&replacement).unwrap();
                fs::rename(&path, &rotated).unwrap();
                fs::rename(&replacement, &path).unwrap();
                timeout(WATCH_RETRY, events.next()).await.unwrap().unwrap();

                old.write_all(b"Rotated log\n").unwrap();
                assert!(timeout(REFRESH_GAP * 2, events.next()).await.is_err());
                active.write_all(b"New live log\n").unwrap();
                timeout(WATCH_RETRY, events.next()).await.unwrap().unwrap();
            });
    }
}
