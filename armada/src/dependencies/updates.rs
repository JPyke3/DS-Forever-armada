use std::cmp::Ordering;
use std::fs::{self, OpenOptions};
use std::io;
use std::process::{Command, Stdio};
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use super::catalog::{Follow, Package};

const MAX_PKG: u64 = 4_000_000_000;
const GROW: u64 = 4;
const SHA: LazyLock<Regex> = LazyLock::new(|| Regex::new("^[0-9a-f]{64}$").unwrap());
const PRERELEASE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"-(alpha|beta|rc)\.?(\d+)$").unwrap());

/// A newer release GitHub has for a package's pin. Its size and digest were checked before it was
/// accepted; the version is all the add-on's notice needs.
#[derive(Clone, Debug)]
pub(crate) struct Release {
    pub version: String,
}

impl Release {
    pub(crate) fn notice(&self, package: &Package) -> String {
        format!(
            "A newer version is out: {} {} (you have {}).",
            package.title, self.version, package.version
        )
    }
}

/// Plain versions compare as numbers component by component ("1.10" above "1.2"); a prerelease
/// ranks below its plain version (beta.4 above beta.3, above beta).
pub(crate) fn version_compare(a: &str, b: &str) -> Ordering {
    let (base_a, pre_a) = split_prerelease(a);
    let (base_b, pre_b) = split_prerelease(b);
    match numeric_compare(base_a, base_b) {
        Ordering::Equal => compare_prerelease(pre_a, pre_b),
        other => other,
    }
}

fn split_prerelease(version: &str) -> (&str, Option<(&str, u64)>) {
    let Some(captures) = PRERELEASE.captures(version) else {
        return (version, None);
    };
    let at = captures
        .get(0)
        .expect("prerelease capture has a full match");
    (
        &version[..at.start()],
        Some((captures.get(1).unwrap().as_str(), number(&captures[2]))),
    )
}

fn number(text: &str) -> u64 {
    text.parse().unwrap_or(0)
}

fn numeric_compare(a: &str, b: &str) -> Ordering {
    let a: Vec<u64> = a.split('.').map(number).collect();
    let b: Vec<u64> = b.split('.').map(number).collect();
    for index in 0..a.len().max(b.len()) {
        match a
            .get(index)
            .copied()
            .unwrap_or(0)
            .cmp(&b.get(index).copied().unwrap_or(0))
        {
            Ordering::Equal => {}
            other => return other,
        }
    }
    Ordering::Equal
}

fn compare_prerelease(a: Option<(&str, u64)>, b: Option<(&str, u64)>) -> Ordering {
    match (a, b) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater, // plain is newer than its prereleases
        (Some(_), None) => Ordering::Less,
        (Some(a), Some(b)) => {
            let rank = |kind: &str| match kind {
                "alpha" => 0,
                "beta" => 1,
                _ => 2,
            };
            rank(a.0).cmp(&rank(b.0)).then_with(|| a.1.cmp(&b.1))
        }
    }
}

/// GitHub's releases as one JSON array; the newest plain release on [package]'s own track above
/// its pin, or `None` when there is none. Pure: the tests call it with a fixture.
pub(crate) fn pick_release(package: &Package, releases: &Value) -> Option<Release> {
    let follow = package.follow.as_ref()?;
    let mut best: Option<String> = None;
    for release in releases.as_array()? {
        if release.get("draft") == Some(&Value::Bool(true))
            || release.get("prerelease") == Some(&Value::Bool(true))
        {
            continue;
        }
        let tag = release.get("tag_name")?.as_str()?;
        let version = plain_version(follow, tag)?;
        if version_compare(version, package.version) != Ordering::Greater {
            continue;
        }
        if best
            .as_ref()
            .is_some_and(|current| version_compare(version, current) != Ordering::Greater)
        {
            continue;
        }
        if !believable_asset(follow, release, version, package.size) {
            continue;
        }
        best = Some(version.to_owned());
    }
    best.map(|version| Release { version })
}

fn plain_version<'a>(follow: &Follow, tag: &'a str) -> Option<&'a str> {
    let version = tag.strip_prefix(follow.tag_prefix)?;
    (!version.is_empty()
        && version
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'.'))
    .then_some(version)
}

fn believable_asset(follow: &Follow, release: &Value, version: &str, pin: u64) -> bool {
    let name = format!("{}{}{}", follow.asset_prefix, version, follow.asset_suffix);
    let Some(assets) = release.get("assets").and_then(Value::as_array) else {
        return false;
    };
    let Some(asset) = assets
        .iter()
        .find(|asset| asset.get("name").and_then(Value::as_str) == Some(name.as_str()))
    else {
        return false;
    };
    let (Some(digest), Some(bytes), Some(url)) = (
        asset
            .get("digest")
            .and_then(Value::as_str)
            .and_then(|digest| digest.strip_prefix("sha256:")),
        asset.get("size").and_then(Value::as_u64),
        asset.get("browser_download_url").and_then(Value::as_str),
    ) else {
        return false;
    };
    SHA.is_match(digest) && !url.is_empty() && sane(pin, bytes)
}

/// A newer release's size is believable: more than nothing, at most [GROW] times the pin's.
fn sane(pin: u64, bytes: u64) -> bool {
    bytes > 0 && bytes <= (pin.saturating_mul(GROW)).min(MAX_PKG)
}

/// The newest release GitHub has for [package]'s pin, read live; `None` on any failure (offline,
/// no newer plain release, the host has no API). Nothing is downloaded.
pub(crate) fn fetch_release(package: &Package) -> Option<Release> {
    let follow = package.follow.as_ref()?;
    let url = format!(
        "https://api.github.com/repos/{}/releases?per_page=100",
        follow.repo
    );
    pick_release(package, &serde_json::from_str(&fetch(&url).ok()?).ok()?)
}

fn fetch(url: &str) -> io::Result<String> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("releases.json");
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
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
            "--max-time",
            "30",
            "--user-agent",
            env!("CARGO_PKG_NAME"),
        ])
        .arg(url)
        .stdout(Stdio::from(file))
        .spawn()?;
    let status = curl.wait()?;
    if !status.success() {
        return Err(io::Error::other(format!("GitHub answered {}", status)));
    }
    fs::read_to_string(&path)
}
