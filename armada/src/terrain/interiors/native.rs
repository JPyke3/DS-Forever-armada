use crate::art::{
    HarvestControl,
    casc::{TimedPipe, wait_fd},
};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::{
    fd::{AsFd, AsRawFd},
    unix::process::CommandExt,
};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::thread;
use std::time::Duration;

const MAX_FILE: usize = 32 << 20;
pub(super) const MAX_BUNDLE: usize = 48 << 20;

struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        if self.0.try_wait().ok().flatten().is_none() {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

pub(super) fn run<const N: usize>(
    helper: &Path,
    args: [&str; N],
    control: &HarvestControl<'_>,
    mut read: impl FnMut(u32) -> Result<Option<Vec<u8>>, String>,
) -> Result<Vec<u8>, String> {
    control.check()?;
    let mut command = Command::new(helper);
    command
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    // Apply niceness in the child so baking yields CPU time to the game and the companion.
    unsafe {
        command.pre_exec(|| {
            libc::nice(10);
            Ok(())
        });
    }
    let mut process = Process(
        command
            .spawn()
            .map_err(|err| format!("Start dsf-interiors: {err}"))?,
    );
    let mut input = process.0.stdin.take().expect("piped input");
    let fd = input.as_raw_fd();
    if unsafe { libc::fcntl(fd, libc::F_SETFL, libc::O_NONBLOCK) } == -1 {
        return Err(io::Error::last_os_error().to_string());
    }
    let stdout = process.0.stdout.take().expect("piped output");
    let mut output = BufReader::new(TimedPipe::new(stdout, control));
    let result = |err: io::Error| format!("Interior file protocol: {err}");
    let mut line = String::new();
    let mut count = 0;
    let mut total = 0;
    loop {
        line.clear();
        (&mut output)
            .take(256)
            .read_line(&mut line)
            .map_err(result)?;
        let (verb, value) = line
            .trim_end_matches('\n')
            .split_once(' ')
            .ok_or("Interior helper exited without a result")?;
        if !line.ends_with('\n') {
            return Err("Incomplete interior helper response".into());
        }
        match verb {
            "read" => {
                count += 1;
                let fid = value
                    .parse::<u32>()
                    .ok()
                    .filter(|&id| id != 0 && count <= 512)
                    .ok_or("Invalid interior file request")?;
                let blob = read(fid)?;
                if let Some(data) = blob.filter(|b| !b.is_empty() && b.len() <= MAX_FILE) {
                    total += data.len();
                    if total > 192 << 20 {
                        return Err("Interior file budget exceeded".into());
                    }
                    write(
                        &mut input,
                        format!("ok {}\n", data.len()).as_bytes(),
                        control,
                    )
                    .map_err(result)?;
                    write(&mut input, &data, control).map_err(result)?;
                } else {
                    write(&mut input, b"missing\n", control).map_err(result)?;
                }
            }
            "done" => {
                let size = value
                    .parse::<usize>()
                    .ok()
                    .filter(|&len| (1..=MAX_BUNDLE).contains(&len))
                    .ok_or("Invalid interior result size")?;
                let mut payload = vec![0; size];
                output.read_exact(&mut payload).map_err(result)?;
                drop(input);
                loop {
                    control.check()?;
                    if let Some(status) = process.0.try_wait().map_err(result)? {
                        return if status.success() {
                            Ok(payload)
                        } else {
                            Err(format!("Interior helper exited with {status}"))
                        };
                    }
                    thread::sleep(Duration::from_millis(10));
                }
            }
            _ => return Err("Invalid interior helper response".into()),
        }
    }
}

fn write(input: &mut ChildStdin, mut data: &[u8], control: &HarvestControl<'_>) -> io::Result<()> {
    while !data.is_empty() {
        wait_fd(input.as_fd(), libc::POLLOUT, control)?;
        match input.write(data) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(n) => data = &data[n..],
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) => {}
            Err(err) => return Err(err),
        }
    }
    Ok(())
}
