use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

enum Stage {
    Recording,
    Stopping,
    Transcribing,
}

pub(super) struct Talk {
    dir: tempfile::TempDir,
    model: PathBuf,
    recognizer: PathBuf,
    child: Child,
    stage: Stage,
    deadline: Instant,
}

fn local(program: &Path) -> Command {
    let mut command = Command::new(program);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

impl Talk {
    pub(super) fn start() -> Result<Self, &'static str> {
        let model = std::env::var_os("DSF_WHISPER_MODEL")
            .map(PathBuf::from)
            .filter(|p| p.is_file())
            .ok_or("Set DSF_WHISPER_MODEL to a local Whisper model.")?;
        Self::record(Path::new("pw-record"), "whisper-cli".into(), model)
    }

    fn record(recorder: &Path, recognizer: PathBuf, model: PathBuf) -> Result<Self, &'static str> {
        let dir = tempfile::tempdir().map_err(|_| "Cannot create a private recording.")?;
        let child = local(recorder)
            .args(["--rate=16000", "--channels=1", "--format=s16"])
            .arg(dir.path().join("speech.wav"))
            .spawn()
            .map_err(|_| "Hold to Talk needs pw-record.")?;
        Ok(Self {
            dir,
            model,
            recognizer,
            child,
            stage: Stage::Recording,
            deadline: Instant::now() + Duration::from_secs(30),
        })
    }

    pub(super) fn recording(&self) -> bool {
        matches!(self.stage, Stage::Recording)
    }

    pub(super) fn release(&mut self) {
        if self.recording() {
            // PipeWire closes the WAV header on SIGINT.
            unsafe {
                libc::kill(self.child.id() as libc::pid_t, libc::SIGINT);
            }
            self.stage = Stage::Stopping;
            self.deadline = Instant::now() + Duration::from_secs(3);
        }
    }

    pub(super) fn poll(&mut self) -> Result<Option<String>, &'static str> {
        if Instant::now() >= self.deadline {
            return Err("Hold to Talk timed out.");
        }
        let Some(exit) = self
            .child
            .try_wait()
            .map_err(|_| "Could not read the recording.")?
        else {
            return Ok(None);
        };
        match self.stage {
            Stage::Recording => Err("The microphone is unavailable."),
            Stage::Stopping => {
                let path = self.dir.path();
                if !path.join("speech.wav").is_file() {
                    return Err("No audio recorded.");
                }
                self.child = local(&self.recognizer)
                    .current_dir(path)
                    .arg("-m")
                    .arg(&self.model)
                    .args([
                        "-l",
                        "auto",
                        "-f",
                        "speech.wav",
                        "-nt",
                        "-otxt",
                        "-of",
                        "draft",
                    ])
                    .spawn()
                    .map_err(|_| "Hold to Talk needs whisper-cli.")?;
                self.stage = Stage::Transcribing;
                self.deadline = Instant::now() + Duration::from_secs(60);
                Ok(None)
            }
            Stage::Transcribing if exit.success() => {
                let words = std::fs::read_to_string(self.dir.path().join("draft.txt"))
                    .map_err(|_| "Could not read the transcript.")?;
                let text = words.split_whitespace().collect::<Vec<_>>().join(" ");
                if text.is_empty() {
                    return Err("No speech detected.");
                }
                Ok(Some(text))
            }
            Stage::Transcribing => Err("Check the local Whisper model."),
        }
    }
}

impl Drop for Talk {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn synthetic_speech_stays_local_and_is_removed_on_release_or_cancel() {
        let temp = tempfile::tempdir().unwrap();
        let helper = |name: &str, script: &str| {
            let path = temp.path().join(name);
            fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
            path
        };
        let mic = helper(
            "recorder",
            "trap 'exit 0' INT\ntouch \"$4\"\nwhile :; do sleep .02; done",
        );
        let decoder = helper(
            "decoder",
            "test -f speech.wav && printf ' Meet\\nat the inn ' > draft.txt",
        );
        for cancel in [true, false] {
            let mut talk = Talk::record(&mic, decoder.clone(), "test.bin".into()).unwrap();
            let path = talk.dir.path().to_owned();
            let until = Instant::now() + Duration::from_secs(3);
            while !path.join("speech.wav").exists() {
                assert!(Instant::now() < until);
                std::thread::yield_now();
            }
            if !cancel {
                talk.release();
                loop {
                    assert!(Instant::now() < until);
                    if let Some(words) = talk.poll().unwrap() {
                        assert_eq!(words, "Meet at the inn");
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
            drop(talk);
            assert!(!path.exists());
        }
    }
}
