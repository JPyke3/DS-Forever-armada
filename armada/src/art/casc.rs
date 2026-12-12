use super::HarvestControl;
use glib::{ChecksumType, compute_checksum_for_data};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const MAX_PAYLOAD: usize = 256 << 20;
const MAX_HEADER: u64 = 8192;

pub(crate) struct Blob {
    pub data: Vec<u8>,
    pub content_key: String,
}

pub(crate) struct Reader<'a> {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<TimedPipe<'a>>,
}

impl<'a> Reader<'a> {
    pub(crate) fn open(
        helper: &Path,
        root: &Path,
        loose_cache: Option<&Path>,
        control: &'a HarvestControl<'a>,
    ) -> Result<Self, String> {
        let helper = helper.canonicalize().map_err(|err| err.to_string())?;
        let mut child = Command::new(helper)
            .arg(root)
            .arg("2")
            .arg(loose_cache.unwrap_or_else(|| Path::new("")))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|err| format!("Start dsf-casc-read: {err}"))?;
        let input = child.stdin.take();
        let pipe = child.stdout.take().expect("piped stdout");
        let mut reader = Self {
            child,
            input,
            output: BufReader::new(TimedPipe::new(pipe, control)),
        };
        let status = reader.header()?;
        if status != "ready" {
            return Err(status.strip_prefix("error ").unwrap_or(&status).into());
        }
        Ok(reader)
    }

    /// A per-file CASC error leaves the stream usable. Protocol and I/O errors abort it.
    pub(crate) fn read(&mut self, fid: u32) -> Result<Result<Blob, String>, String> {
        self.check()?;
        let input = self.input.as_mut().expect("open CASC input");
        writeln!(input, "{fid}").map_err(|err| format!("Request CASC file {fid}: {err}"))?;
        let status = self.header()?;
        if let Some(missing) = status.strip_prefix("error ") {
            return Ok(Err(missing.into()));
        }
        let mut fields = status.split(' ');
        let invalid = || format!("Invalid CASC response for file {fid}");
        if fields.next() != Some("ok") {
            return Err(invalid());
        }
        let size = fields
            .next()
            .filter(|size| !size.is_empty() && size.bytes().all(|byte| byte.is_ascii_digit()))
            .and_then(|size| size.parse::<usize>().ok())
            .filter(|&size| (1..=MAX_PAYLOAD).contains(&size))
            .ok_or_else(invalid)?;
        let content_key = fields
            .next()
            .filter(|key| content_key(key))
            .ok_or_else(invalid)?;
        if fields.next().is_some() {
            return Err(invalid());
        }
        let mut data = vec![0; size];
        self.output
            .read_exact(&mut data)
            .map_err(|err| format!("Read CASC file {fid}: {err}"))?;
        let actual =
            compute_checksum_for_data(ChecksumType::Md5, &data).expect("GLib supports MD5");
        if actual.as_str() != content_key {
            return Err(format!("CASC content key mismatch for file {fid}"));
        }
        Ok(Ok(Blob {
            data,
            content_key: content_key.into(),
        }))
    }

    pub(super) fn check(&self) -> Result<(), &'static str> {
        self.output.get_ref().control.check()
    }

    fn header(&mut self) -> Result<String, String> {
        let mut header = Vec::new();
        (&mut self.output)
            .take(MAX_HEADER)
            .read_until(b'\n', &mut header)
            .map_err(|err| format!("Read dsf-casc-read response: {err}"))?;
        if header.pop() != Some(b'\n') {
            return Err("Incomplete dsf-casc-read response".into());
        }
        String::from_utf8(header).map_err(|_| "Invalid dsf-casc-read response".into())
    }

    pub(crate) fn finish(mut self) -> Result<(), String> {
        self.input.take();
        loop {
            if let Some(status) = self.child.try_wait().map_err(|err| err.to_string())? {
                return if status.success() {
                    Ok(())
                } else {
                    Err(format!("dsf-casc-read exited with {status}"))
                };
            }
            self.check()?;
            thread::sleep(Duration::from_millis(10));
        }
    }
}

pub(super) fn content_key(key: &str) -> bool {
    key.len() == 32
        && key
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

impl Drop for Reader<'_> {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

pub(crate) struct TimedPipe<'a> {
    pipe: ChildStdout,
    control: &'a HarvestControl<'a>,
}

impl<'a> TimedPipe<'a> {
    pub(crate) fn new(pipe: ChildStdout, control: &'a HarvestControl<'a>) -> Self {
        Self { pipe, control }
    }
}

impl Read for TimedPipe<'_> {
    fn read(&mut self, data: &mut [u8]) -> io::Result<usize> {
        wait_fd(self.pipe.as_fd(), libc::POLLIN, self.control)?;
        self.pipe.read(data)
    }
}

pub(crate) fn wait_fd(
    fd: BorrowedFd<'_>,
    events: i16,
    control: &HarvestControl<'_>,
) -> io::Result<()> {
    let mut descriptor = libc::pollfd {
        fd: fd.as_raw_fd(),
        events,
        revents: 0,
    };
    loop {
        control.check().map_err(io::Error::other)?;
        let remaining = control.deadline.saturating_duration_since(Instant::now());
        let millis = remaining.as_millis().clamp(1, 100) as i32;
        // BorrowedFd keeps the descriptor valid while polling.
        match unsafe { libc::poll(&mut descriptor, 1, millis) } {
            0 => continue,
            -1 => {
                let err = io::Error::last_os_error();
                if err.kind() != io::ErrorKind::Interrupted {
                    return Err(err);
                }
            }
            _ => return Ok(()),
        }
    }
}
