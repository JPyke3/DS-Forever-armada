use std::env;
use std::fs::{self, File, Metadata, Permissions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};

const REPO: &str = "JPyke3/DS-Forever-armada";
const ASSET: &str = "Respec-Forever-aarch64.AppImage";
const RESTART_DIRECTORY: &str = "DSF_APPIMAGE_RESTART_DIRECTORY";
const READY_FILE: &str = "ready";

fn tag_version(tag: &str) -> Option<Version> {
    Version::parse(tag.strip_prefix('v')?).ok()
}

pub(crate) fn package_version(assets: &Path) -> Option<Version> {
    tag_version(fs::read_to_string(assets.join("release-tag")).ok()?.trim())
}

pub(crate) struct AppImage {
    path: PathBuf,
    stamp: FileStamp,
    version: Version,
    extract_and_run: bool,
}

#[derive(PartialEq, Eq)]
struct FileStamp {
    device: u64,
    inode: u64,
    size: u64,
    modified: (i64, i64),
}

impl From<Metadata> for FileStamp {
    fn from(metadata: Metadata) -> Self {
        Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            size: metadata.len(),
            modified: (metadata.mtime(), metadata.mtime_nsec()),
        }
    }
}

impl AppImage {
    pub(crate) fn running(assets: &Path) -> Option<Self> {
        let version = package_version(assets)?;
        let appdir = PathBuf::from(env::var_os("APPDIR")?);
        if appdir.join("armada").canonicalize().ok()? != assets {
            return None;
        }
        let path = PathBuf::from(env::var_os("APPIMAGE")?)
            .canonicalize()
            .ok()?;
        let mut file = File::open(&path).ok()?;
        let metadata = file.metadata().ok()?;
        let mut header = [0; 11];
        if !metadata.is_file()
            || file.read_exact(&mut header).is_err()
            || &header[..4] != b"\x7fELF"
            || &header[8..] != b"AI\x02"
        {
            return None;
        }
        Some(Self {
            path,
            stamp: metadata.into(),
            version,
            // The runtime removes the --appimage-extract-and-run argument before AppRun.
            extract_and_run: appdir
                .file_name()
                .is_some_and(|name| name.as_encoded_bytes().starts_with(b"appimage_extracted_")),
        })
    }

    pub(crate) fn check(self) -> io::Result<Option<Update>> {
        let output = curl()
            .args(["--max-time", "10", "--max-filesize", "8388608"])
            .arg(format!(
                "https://api.github.com/repos/{REPO}/releases?per_page=100"
            ))
            .output()?;
        download_status(output.status)?;
        let releases: Vec<GitHubRelease> = serde_json::from_slice(&output.stdout)?;
        Ok(
            Release::newest(&self.version, releases).map(|release| Update {
                image: self,
                release,
            }),
        )
    }
}

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: String,
    draft: bool,
    assets: Vec<GitHubAsset>,
}

#[derive(Deserialize)]
struct GitHubAsset {
    state: String,
    name: String,
    size: u64,
    digest: Option<String>,
}

struct Release {
    version: Version,
    sha256: [u8; 32],
    size: u64,
}

impl Release {
    fn newest(installed: &Version, releases: Vec<GitHubRelease>) -> Option<Self> {
        releases
            .into_iter()
            .filter_map(Self::from_github)
            .filter(|release| release.version.cmp_precedence(installed).is_gt())
            .max_by(|a, b| a.version.cmp_precedence(&b.version))
    }

    fn from_github(release: GitHubRelease) -> Option<Self> {
        if release.draft {
            return None;
        }
        let version = tag_version(&release.tag_name)?;
        let asset = release.assets.into_iter().find(|asset| {
            asset.name == ASSET && asset.state == "uploaded" && (1..=1 << 30).contains(&asset.size)
        })?;
        let mut sha256 = [0; 32];
        hex::decode_to_slice(asset.digest?.strip_prefix("sha256:")?, &mut sha256).ok()?;
        Some(Self {
            version,
            sha256,
            size: asset.size,
        })
    }

    fn verify(&self, file: &mut File) -> io::Result<()> {
        if file.metadata()?.len() != self.size {
            return Err(io::Error::other(
                "The AppImage download has the wrong size.",
            ));
        }
        file.seek(SeekFrom::Start(0))?;
        let mut sha256 = Sha256::new();
        io::copy(file, &mut sha256)?;
        if sha256.finalize()[..] != self.sha256 {
            return Err(io::Error::other(
                "The AppImage download failed SHA-256 verification.",
            ));
        }
        Ok(())
    }
}

pub(crate) struct Update {
    image: AppImage,
    release: Release,
}

impl Update {
    pub(crate) fn current_version(&self) -> &Version {
        &self.image.version
    }

    pub(crate) fn version(&self) -> &Version {
        &self.release.version
    }

    pub(crate) fn install(self) -> io::Result<Child> {
        let mut command = Command::new(&self.image.path);
        command
            .args(env::args_os().skip(1))
            .env_remove("APPIMAGE")
            .env_remove("APPDIR")
            .env_remove("ARGV0")
            .env_remove("OWD")
            .env_remove("TARGET_APPIMAGE");
        if self.image.extract_and_run {
            command.env("APPIMAGE_EXTRACT_AND_RUN", "1");
        }
        self.install_with(
            |file| {
                let status = curl()
                    .args(["--max-time", "600", "--max-filesize"])
                    .arg(self.release.size.to_string())
                    .arg(format!(
                        "https://github.com/{REPO}/releases/download/v{}/{ASSET}",
                        self.release.version
                    ))
                    .stdout(Stdio::from(file.try_clone()?))
                    .status()?;
                download_status(status)
            },
            command,
            Duration::from_secs(45),
        )
    }

    fn install_with(
        &self,
        download: impl FnOnce(&mut File) -> io::Result<()>,
        mut command: Command,
        restart_timeout: Duration,
    ) -> io::Result<Child> {
        let path = &self.image.path;
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::other("The AppImage has no parent folder."))?;
        let staging = tempfile::Builder::new()
            .prefix(".respec-update-")
            .tempdir_in(parent)?;
        let next_path = staging.path().join("next");
        let mut next = File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&next_path)?;
        download(&mut next)?;
        self.release.verify(&mut next)?;

        let old = File::open(path)?;
        old.try_lock()?;
        ensure_unchanged(path, &self.image.stamp)?;
        if FileStamp::from(old.metadata()?) != self.image.stamp {
            return Err(image_changed());
        }
        next.set_permissions(Permissions::from_mode(old.metadata()?.mode() & 0o777))?;
        next.sync_all()?;
        let staged_stamp = FileStamp::from(next.metadata()?);
        drop(next);
        // Hold a read-only lock on the new inode so the runtime can execute it after the rename.
        let replacement = File::open(&next_path)?;
        replacement.try_lock()?;
        let backup = staging.path().join("previous.AppImage");
        if fs::hard_link(path, &backup).is_err() {
            fs::copy(path, &backup)?;
            File::open(&backup)?.sync_all()?;
        }
        let directory = File::open(parent)?;
        command
            .env(RESTART_DIRECTORY, staging.path())
            .process_group(0);

        ensure_unchanged(path, &self.image.stamp)?;
        fs::rename(&next_path, path)?;
        let restart = directory.sync_all().and_then(|()| {
            // A concurrent fork can briefly inherit the download's writable descriptor.
            let deadline = Instant::now() + Duration::from_secs(1);
            let child = loop {
                match command.spawn() {
                    Err(error)
                        if error.raw_os_error() == Some(libc::ETXTBSY)
                            && Instant::now() < deadline =>
                    {
                        thread::sleep(Duration::from_millis(50));
                        ensure_unchanged(path, &staged_stamp)?;
                    }
                    result => break result?,
                }
            };
            wait_for_ready(
                child,
                &staging.path().join(READY_FILE),
                &self.release.version,
                restart_timeout,
            )
        });
        match restart {
            Ok(child) => Ok(child),
            Err(error) => {
                if let Err(rollback) =
                    ensure_unchanged(path, &staged_stamp).and_then(|()| fs::rename(&backup, path))
                {
                    let backup = staging.keep().join("previous.AppImage");
                    return Err(io::Error::other(format!(
                        "{error} Could not restore the previous AppImage ({rollback}). It is saved at {}.",
                        backup.display(),
                    )));
                }
                if let Err(sync) = directory.sync_all() {
                    eprintln!("Could not sync the restored AppImage: {sync}");
                }
                Err(io::Error::other(format!(
                    "{error} Restored Respec {}.",
                    self.image.version
                )))
            }
        }
    }
}

fn ensure_unchanged(path: &Path, expected: &FileStamp) -> io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    if metadata.is_file() && FileStamp::from(metadata) == *expected {
        Ok(())
    } else {
        Err(image_changed())
    }
}

fn image_changed() -> io::Error {
    io::Error::other(
        "The AppImage changed while the update was pending. Reopen Respec to check again.",
    )
}

fn curl() -> Command {
    let mut command = Command::new("curl");
    command.args([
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
        "5",
        "--user-agent",
        env!("CARGO_PKG_NAME"),
    ]);
    command
}

fn download_status(status: std::process::ExitStatus) -> io::Result<()> {
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "GitHub download failed ({status})."
        )))
    }
}

fn wait_for_ready(
    mut child: Child,
    ready: &Path,
    expected: &Version,
    timeout: Duration,
) -> io::Result<Child> {
    let expected = expected.to_string();
    let deadline = Instant::now() + timeout;
    let error = loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return Err(io::Error::other(format!(
                    "Respec exited during restart ({status})."
                )));
            }
            Ok(None) => {}
            Err(error) => break error,
        }
        match fs::read_to_string(ready) {
            Ok(version) if version == expected => return Ok(child),
            Ok(_) => {
                break io::Error::other("The restarted AppImage reported a different version.");
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => break error,
        }
        if Instant::now() >= deadline {
            break io::Error::other("Respec did not open its launcher window after restarting.");
        }
        thread::sleep(Duration::from_millis(50));
    };
    // Include AppRun and the AppImage runtime's children if they are still starting.
    let _ = unsafe { libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL) };
    let _ = child.wait();
    Err(error)
}

pub(crate) struct RestartNotice(PathBuf);

impl RestartNotice {
    pub(crate) fn from_env() -> Option<Self> {
        env::var_os(RESTART_DIRECTORY).map(PathBuf::from).map(Self)
    }

    pub(crate) fn ready(self, assets: &Path) -> io::Result<()> {
        let version = package_version(assets)
            .ok_or_else(|| io::Error::other("The restarted AppImage has no release version."))?;
        let mut notice = tempfile::NamedTempFile::new_in(&self.0)?;
        write!(notice, "{version}")?;
        notice.persist_noclobber(self.0.join(READY_FILE))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use serde_json::{Value, json};

    fn github_release(tag: &str) -> Value {
        json!({
            "tag_name": tag,
            "draft": false,
            "prerelease": tag.contains("-preview."),
            "assets": [
                {"state": "uploaded", "name": "SHA256SUMS", "size": 42, "digest": format!("sha256:{}", "ab".repeat(32))},
                {"state": "uploaded", "name": "Respec-Forever-aarch64.AppImage", "size": 100, "digest": format!("sha256:{}", "cd".repeat(32))}
            ]
        })
    }

    fn offer(installed: &str, releases: Value) -> Option<Version> {
        let releases = serde_json::from_value(releases).unwrap();
        Release::newest(&Version::parse(installed).unwrap(), releases)
            .map(|release| release.version)
    }

    #[test]
    fn release_order_uses_semver_precedence() {
        for (installed, tags, expected) in [
            (
                "0.1.0-preview.4",
                vec!["v0.1.0-preview.5", "v0.1.0-preview.12"],
                Some("0.1.0-preview.12"),
            ),
            (
                "0.1.0-preview.12",
                vec!["v0.1.0", "v0.1.0-preview.13"],
                Some("0.1.0"),
            ),
            (
                "0.1.0+build.1",
                vec!["v0.1.0+build.2", "v0.1.0-preview.23", "v0.0.9"],
                None,
            ),
            (
                "0.1.0",
                vec!["v0.1.1-preview.1+build.2", "v0.1.0+build.3"],
                Some("0.1.1-preview.1+build.2"),
            ),
        ] {
            let actual = offer(
                installed,
                Value::Array(tags.into_iter().map(github_release).collect()),
            );
            assert_eq!(
                actual.as_ref().map(ToString::to_string).as_deref(),
                expected
            );
        }
    }

    #[test]
    fn offers_require_a_published_tag_and_the_exact_asset_with_a_digest() {
        let mut draft = github_release("v4.0.0");
        draft["draft"] = json!(true);
        let mut wrong_asset = github_release("v3.0.0");
        wrong_asset["assets"][1]["name"] = json!("Respec-Forever-x86_64.AppImage");
        let mut pending = github_release("v2.1.0");
        pending["assets"][1]["state"] = json!("starter");
        let mut no_digest = github_release("v2.0.0");
        no_digest["assets"][1]["digest"] = Value::Null;
        let mut invalid_digest = github_release("v1.0.0");
        invalid_digest["assets"][1]["digest"] = json!("sha256:f00");
        let actual = offer(
            "0.1.0-preview.4",
            json!([
                draft,
                wrong_asset,
                pending,
                no_digest,
                invalid_digest,
                github_release("v0.5"),
                github_release("v0.1.0-preview.5")
            ]),
        );
        assert_eq!(actual, Some(Version::parse("0.1.0-preview.5").unwrap()));
    }

    fn update(path: &Path, downloaded: &[u8]) -> Update {
        fs::write(path, "previous AppImage").unwrap();
        fs::set_permissions(path, Permissions::from_mode(0o755)).unwrap();
        Update {
            image: AppImage {
                path: path.into(),
                stamp: path.metadata().unwrap().into(),
                version: Version::parse("0.1.0-preview.4").unwrap(),
                extract_and_run: false,
            },
            release: Release {
                version: Version::parse("0.1.0-preview.5+test").unwrap(),
                sha256: Sha256::digest(downloaded).into(),
                size: downloaded.len() as u64,
            },
        }
    }

    #[test]
    fn failed_download_verification_leaves_the_appimage_in_place() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("Respec.AppImage");
        let update = update(&path, b"good");
        for corrupt in [b"bad".as_slice(), b"fake".as_slice()] {
            assert!(
                update
                    .install_with(
                        |file| file.write_all(corrupt),
                        Command::new(&path),
                        Duration::from_secs(2),
                    )
                    .is_err()
            );
            assert_eq!(fs::read(&path).unwrap(), b"previous AppImage");
            assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
        }
    }

    #[test]
    fn failed_exec_and_early_exit_restore_the_previous_appimage() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("Respec.AppImage");
        for (bytes, error) in [
            (b"invalid executable".as_slice(), "Exec format error"),
            (b"#!/bin/sh\nexit 19\n".as_slice(), "exit status: 19"),
            (b"#!/bin/sh\nexec sleep 30\n".as_slice(), "did not open"),
        ] {
            let update = update(&path, bytes);
            let original = fs::metadata(&path).unwrap();
            let result = update.install_with(
                |file| {
                    let writer = file.try_clone()?;
                    thread::spawn(move || {
                        thread::sleep(Duration::from_millis(100));
                        drop(writer);
                    });
                    file.write_all(bytes)
                },
                Command::new(&path),
                Duration::from_millis(500),
            );
            let actual = result.unwrap_err().to_string();
            assert!(actual.contains(error), "expected {error}, got {actual}");
            assert_eq!(fs::read(&path).unwrap(), b"previous AppImage");
            assert_eq!(
                path.metadata().unwrap().permissions(),
                original.permissions()
            );
            assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
        }
    }

    #[test]
    fn an_offer_cannot_overwrite_an_appimage_replaced_in_the_meantime() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("Respec.AppImage");
        let bytes = b"new AppImage";
        let update = update(&path, bytes);
        let replaced = temp.path().join("newer.AppImage");
        fs::write(&replaced, "already replaced").unwrap();
        fs::rename(replaced, &path).unwrap();
        let result = update.install_with(
            |file| file.write_all(bytes),
            Command::new(&path),
            Duration::from_secs(2),
        );
        assert!(result.unwrap_err().to_string().contains("AppImage changed"));
        assert_eq!(fs::read(&path).unwrap(), b"already replaced");
    }

    #[test]
    fn only_the_expected_ready_version_commits_the_replacement() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("Respec.AppImage");
        let assets = temp.path().join("assets");
        fs::create_dir(&assets).unwrap();
        let bytes = b"new AppImage";
        for (tag, expected) in [
            ("v0.1.0-preview.5+other", b"previous AppImage".as_slice()),
            ("v0.1.0-preview.5+test", bytes.as_slice()),
        ] {
            let update = update(&path, bytes);
            fs::write(assets.join("release-tag"), tag).unwrap();
            let mut child = Command::new(env::current_exe().unwrap());
            child
                .args(["--ignored", "--exact", "appimage::tests::report_ready"])
                .env("DSF_TEST_READY_ASSETS", &assets)
                .stdout(Stdio::null());
            let result =
                update.install_with(|file| file.write_all(bytes), child, Duration::from_secs(5));
            if expected == bytes {
                let mut child = result.unwrap();
                child.kill().unwrap();
                child.wait().unwrap();
            } else {
                assert!(
                    result
                        .unwrap_err()
                        .to_string()
                        .contains("different version")
                );
            }
            assert_eq!(fs::read(&path).unwrap(), expected);
            assert_eq!(path.metadata().unwrap().mode() & 0o777, 0o755);
            assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 2);
        }
    }

    #[test]
    #[ignore = "started as the replacement process by the updater test"]
    fn report_ready() {
        let Some(assets) = env::var_os("DSF_TEST_READY_ASSETS").map(PathBuf::from) else {
            return;
        };
        RestartNotice::from_env().unwrap().ready(&assets).unwrap();
        thread::sleep(Duration::from_secs(5));
    }
}
