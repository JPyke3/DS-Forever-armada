use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Output};
use std::time::{Duration, Instant};

use iced::Task;
use iced::widget::image::Handle;
use sha2::{Digest, Sha256};
use tiny_skia::{
    Color, FillRule, FilterQuality, IntSize, Mask, Paint, PathBuilder, Pixmap, PixmapPaint,
    Transform,
};

use super::Message;

const ICON_SIZE: u32 = 192;
const MEDALLION_SIZE: u32 = 164;
const MEDALLION_FACE_SIZE: u32 = MEDALLION_SIZE - 6;
const MAX_ARTWORK_BYTES: usize = 1 << 20;
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(10);
const DOWNLOAD_ATTEMPTS: usize = 3;
const RETRY_DELAY: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Asset {
    Masthead,
    Forever,
    Addons,
    BattleNet,
    Settings,
}

impl Asset {
    fn source(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Masthead => (
                "masthead.jpg",
                "https://blz-contentstack-images.akamaized.net/v3/assets/blt9c12f249ac15c7ec/blt4d412035d16da095/6aa204fb2c0580bfcf273e54/masthead-art.jpg?format=jpg&width=1920",
                "d72dbf14222d2e00e3342ccdf74e9c0d64374d8ea650717bded1359f66d08952",
            ),
            Self::Forever => (
                "world-of-warcraft-forever.svg",
                "https://forge.akamaized.net/icons/world-of-warcraft-forever.svg",
                "4e69437948beba4969105c8eab68aac7a89b49f43d4102dbb2641d6a04108dad",
            ),
            Self::Addons => (
                "inv_misc_book_07.jpg",
                "https://render.worldofwarcraft.com/us/icons/56/inv_misc_book_07.jpg",
                "2f70b1ebcd597d8378dce59d9cfc317b608eea5787093bafe754fb8c2098279a",
            ),
            Self::BattleNet => (
                "battlenet.svg",
                "https://forge.akamaized.net/icons/battlenet.svg",
                "51abaa140b748d33c0646441cedd17d1c02d412bb77403dd5d9efeb685a4286b",
            ),
            Self::Settings => (
                "trade_engineering.jpg",
                "https://render.worldofwarcraft.com/us/icons/56/trade_engineering.jpg",
                "945ec4c3b131272a78215fec08621b0f0e6691687eac4a0f5e459a55611e461f",
            ),
        }
    }

    fn load(self) -> Option<Handle> {
        let (name, url, digest) = self.source();
        let dir = crate::art::cache_root()?.join("launcher-v1");
        let bytes = cached(&dir, name, digest, || {
            download(name, |timeout| request_artwork(url, timeout))
        })?;
        let pixels = match self {
            Self::Masthead => return Some(Handle::from_bytes(bytes)),
            Self::Forever => {
                let mut crest = Pixmap::new(ICON_SIZE, ICON_SIZE)?;
                draw_svg(&mut crest, &bytes, "#fff3d9", 0.0)?;
                crest
            }
            Self::Addons | Self::Settings => {
                let jpeg = image::load_from_memory_with_format(&bytes, image::ImageFormat::Jpeg)
                    .ok()?
                    .into_rgba8();
                let size = IntSize::from_wh(jpeg.width(), jpeg.height())?;
                medallion(&Pixmap::from_vec(jpeg.into_raw(), size)?)?
            }
            Self::BattleNet => {
                let mut face = Pixmap::new(MEDALLION_FACE_SIZE, MEDALLION_FACE_SIZE)?;
                face.fill(Color::from_rgba8(23, 53, 83, 255));
                draw_svg(&mut face, &bytes, "#ebcf91", 21.0)?;
                medallion(&face)?
            }
        };
        Some(icon_handle(pixels))
    }
}

fn request_artwork(url: &str, timeout: Duration) -> std::io::Result<Output> {
    let max_time = format!("{}.{:03}", timeout.as_secs(), timeout.subsec_millis());
    Command::new("curl")
        .args([
            "-q",
            "--silent",
            "--fail",
            "--proto",
            "=https",
            "--connect-timeout",
            "3",
            "--max-time",
            &max_time,
            "--max-filesize",
            &MAX_ARTWORK_BYTES.to_string(),
            "--write-out",
            "%{stderr}%{http_code}",
            url,
        ])
        .output()
}

fn download(
    name: &str,
    mut request: impl FnMut(Duration) -> std::io::Result<Output>,
) -> Option<Vec<u8>> {
    let deadline = Instant::now() + DOWNLOAD_TIMEOUT;
    let mut failure = String::from("download timed out");
    for retries_left in (0..DOWNLOAD_ATTEMPTS).rev() {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.as_millis() == 0 {
            break;
        }
        let response = match request(remaining) {
            Ok(response) => response,
            Err(error) => {
                failure = format!("could not run curl ({})", error.kind());
                break;
            }
        };
        if response.status.success() {
            if response.stdout.len() <= MAX_ARTWORK_BYTES {
                return Some(response.stdout);
            }
            failure = String::from("response exceeds 1 MiB");
            break;
        }

        failure = format!("curl {}", response.status);
        let retryable = match response.status.code() {
            // DNS, connection, HTTP/2, partial transfer, timeout, and socket failures.
            Some(5 | 6 | 7 | 16 | 18 | 28 | 52 | 55 | 56 | 92) => true,
            Some(22) => matches!(
                response.stderr.as_slice(),
                b"408" | b"429" | b"500" | b"502" | b"503" | b"504"
            ),
            _ => false,
        };
        if retries_left == 0
            || !retryable
            || deadline.saturating_duration_since(Instant::now()) <= RETRY_DELAY
        {
            break;
        }
        std::thread::sleep(RETRY_DELAY);
    }
    eprintln!("Launcher artwork {name} download failed ({failure})");
    None
}

fn cached(
    dir: &Path,
    name: &str,
    digest: &str,
    fetch: impl FnOnce() -> Option<Vec<u8>>,
) -> Option<Vec<u8>> {
    let path = dir.join(name);
    let valid = |data: &[u8]| hex::encode(Sha256::digest(data)) == digest;
    if let Ok(file) = std::fs::File::open(&path) {
        let mut bytes = Vec::new();
        if file
            .take(MAX_ARTWORK_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .is_ok()
            && bytes.len() <= MAX_ARTWORK_BYTES
            && valid(&bytes)
        {
            return Some(bytes);
        }
    }
    let bytes = fetch()?;
    if !valid(&bytes) {
        eprintln!("Launcher artwork {name} download failed (SHA-256 mismatch)");
        return None;
    }
    if std::fs::create_dir_all(dir).is_ok()
        && let Ok(mut temp) = tempfile::NamedTempFile::new_in(dir)
        && temp.write_all(&bytes).is_ok()
    {
        let _ = temp.persist(&path);
    }
    Some(bytes)
}

fn draw_svg(pixels: &mut Pixmap, bytes: &[u8], tint: &str, inset: f32) -> Option<()> {
    let svg = std::str::from_utf8(bytes)
        .ok()?
        .replace("currentColor", tint);
    let tree = resvg::usvg::Tree::from_str(&svg, &Default::default()).ok()?;
    let scale = (pixels.width() as f32 - 2.0 * inset) / tree.size().width();
    resvg::render(
        &tree,
        Transform::from_scale(scale, scale).post_translate(inset, inset),
        &mut pixels.as_mut(),
    );
    Some(())
}

fn medallion(face: &Pixmap) -> Option<Pixmap> {
    let mut pixels = Pixmap::new(ICON_SIZE, ICON_SIZE)?;
    let center = ICON_SIZE as f32 / 2.0;
    let rim = PathBuilder::from_circle(center, center, MEDALLION_SIZE as f32 / 2.0)?;
    let diameter = MEDALLION_FACE_SIZE as f32;
    let opening = PathBuilder::from_circle(center, center, diameter / 2.0)?;
    let mut paint = Paint::default();
    paint.set_color_rgba8(198, 175, 141, 255);
    pixels.fill_path(&rim, &paint, FillRule::Winding, Transform::identity(), None);

    let mut mask = Mask::new(ICON_SIZE, ICON_SIZE)?;
    mask.fill_path(&opening, FillRule::Winding, true, Transform::identity());
    let scale = diameter / face.width().min(face.height()) as f32;
    let transform = Transform::from_scale(scale, scale).post_translate(
        center - face.width() as f32 * scale / 2.0,
        center - face.height() as f32 * scale / 2.0,
    );
    pixels.draw_pixmap(
        0,
        0,
        face.as_ref(),
        &PixmapPaint {
            quality: FilterQuality::Bilinear,
            ..PixmapPaint::default()
        },
        transform,
        Some(&mask),
    );
    Some(pixels)
}

fn icon_handle(pixels: Pixmap) -> Handle {
    let rgba: Vec<_> = pixels
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect();
    Handle::from_rgba(pixels.width(), pixels.height(), rgba)
}

pub(super) fn load() -> Task<Message> {
    use Asset::*;
    Task::batch(
        [Masthead, Forever, Addons, BattleNet, Settings].map(|asset| {
            Task::perform(
                async move {
                    tokio::task::spawn_blocking(move || asset.load())
                        .await
                        .ok()
                        .flatten()
                },
                move |handle| Message::Artwork(asset, handle),
            )
        }),
    )
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::ExitStatusExt;
    use std::process::ExitStatus;

    use super::*;

    #[test]
    fn medallion_clips_the_face_and_preserves_the_rim() {
        let mut face = Pixmap::new(56, 56).unwrap();
        face.fill(Color::from_rgba8(30, 53, 83, 255));
        let pixels = medallion(&face).unwrap();
        let pixel = |x, y| pixels.pixel(x, y).unwrap().demultiply();

        assert_eq!((pixels.width(), pixels.height()), (192, 192));
        assert_eq!(pixel(25, 25).alpha(), 0);
        assert_eq!(pixel(96, 96), pixel(96, 40));
        assert_eq!(pixel(96, 96).blue(), 83);
        assert_ne!(pixel(96, 15), pixel(96, 96));
        assert_eq!(pixel(96, 15).alpha(), 255);
    }

    #[test]
    fn only_verified_art_survives_offline() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        let hash = hex::encode(Sha256::digest(b"image"));
        assert!(cached(path, "file", &hash, || Some(b"bad".to_vec())).is_none());
        assert!(!path.join("file").exists());
        std::fs::write(path.join("file"), b"damaged").unwrap();
        assert!(cached(path, "file", &hash, || Some(b"image".to_vec())).is_some());
        assert_eq!(
            cached(path, "file", &hash, || panic!("unexpected download")).unwrap(),
            b"image"
        );
    }

    #[test]
    fn transient_download_failures_allow_verified_art_to_be_cached() {
        let dir = tempfile::tempdir().unwrap();
        let hash = hex::encode(Sha256::digest(b"image"));
        let mut responses = [
            (6, b"".as_slice()),
            (18, b"partial".as_slice()),
            (0, b"image".as_slice()),
        ]
        .into_iter();
        let bytes = cached(dir.path(), "file", &hash, || {
            download("file", |_| {
                let (code, body) = responses.next().expect("unexpected download attempt");
                Ok(Output {
                    status: ExitStatus::from_raw(code << 8),
                    stdout: body.to_vec(),
                    stderr: Vec::new(),
                })
            })
        });
        assert_eq!(bytes.as_deref(), Some(b"image".as_slice()));
        assert_eq!(std::fs::read(dir.path().join("file")).unwrap(), b"image");
    }
}
