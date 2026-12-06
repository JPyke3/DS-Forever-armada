use std::fs::{self, OpenOptions};
use std::io::{Cursor, Read};
use std::num::NonZeroU32;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

use iced::{Task, widget::image::Handle};
use image::{DynamicImage, GenericImageView, ImageFormat};
use serde_json::{Map, Value};

use crate::{input_controls::publication_time, localization::tr};

const CAPTURE_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_SCREENSHOT: u64 = 40 * 1024 * 1024;
const MARKER_COLORS: [[u8; 3]; 4] = [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 255]];

enum Capture {
    Waiting {
        requested: SystemTime,
        deadline: Instant,
    },
    Reported {
        requested: SystemTime,
        token: NonZeroU32,
    },
    Reading(SystemTime),
}

#[derive(Default)]
pub(crate) struct Portrait {
    pub(super) image: Option<Handle>,
    pub(super) status: String,
    capture: Option<Capture>,
}

impl Portrait {
    pub(crate) fn busy(&self) -> bool {
        self.capture.is_some()
    }

    pub(crate) fn begin(&mut self, requested: SystemTime) {
        self.capture = Some(Capture::Waiting {
            requested,
            deadline: Instant::now() + CAPTURE_TIMEOUT,
        });
        self.status = tr("Capturing preview…").into();
    }

    pub(crate) fn fail(&mut self, status: String) {
        self.capture = None;
        self.status = status;
    }

    pub(crate) fn interrupt(&mut self) {
        if self.busy() {
            self.fail(tr("WoW interrupted the character preview. Try again.").into());
        }
    }

    pub(crate) fn transport_failed(&mut self, requested: SystemTime, error: String) {
        if matches!(self.capture, Some(Capture::Waiting { requested: current, .. }) if requested == current)
        {
            self.fail(error);
        }
    }

    pub(crate) fn observe(&mut self, doc: &Map<String, Value>, line: &[u8]) {
        match doc.get("type").and_then(Value::as_str) {
            Some("hello" | "bye") => *self = Self::default(),
            Some("load") if doc.get("on") == Some(&Value::Bool(true)) => self.interrupt(),
            Some("character") => {
                let Some(Capture::Waiting { requested, .. }) = self.capture else {
                    return;
                };
                let Some(report) = doc.get("c").and_then(|doc| doc.get("portrait")) else {
                    return;
                };
                let now = SystemTime::now();
                if publication_time(line, now).is_none_or(|stamp| stamp < requested || stamp > now)
                {
                    return;
                }
                if let Some(token) = report["token"]
                    .as_u64()
                    .and_then(|token| u32::try_from(token).ok())
                    .and_then(NonZeroU32::new)
                {
                    self.capture = Some(Capture::Reported { requested, token });
                } else {
                    self.fail(tr("WoW could not capture the character preview. Try again.").into());
                }
            }
            _ => {}
        }
    }

    pub(crate) fn read(&mut self, screenshots: &Path) -> Task<(SystemTime, Option<Handle>)> {
        match self.capture {
            Some(Capture::Reported { requested, token }) => {
                self.capture = Some(Capture::Reading(requested));
                let screenshots = screenshots.to_owned();
                Task::perform(
                    async move {
                        let image = tokio::task::spawn_blocking(move || {
                            find_capture(&screenshots, requested, token)
                        })
                        .await
                        .ok()
                        .flatten();
                        (requested, image)
                    },
                    |result| result,
                )
            }
            Some(Capture::Waiting { deadline, .. }) if Instant::now() >= deadline => {
                self.fail(
                    tr("WoW did not finish capturing the character preview. Try again.").into(),
                );
                Task::none()
            }
            _ => Task::none(),
        }
    }

    pub(crate) fn finish(&mut self, requested: SystemTime, image: Option<Handle>) {
        if !matches!(self.capture, Some(Capture::Reading(current)) if requested == current) {
            return;
        }
        if let Some(image) = image {
            self.image = Some(image);
            self.capture = None;
            self.status.clear();
        } else {
            self.fail(tr("The character preview screenshot could not be read. Try again.").into());
        }
    }
}

fn find_capture(directory: &Path, requested: SystemTime, token: NonZeroU32) -> Option<Handle> {
    let mut files: Vec<_> = fs::read_dir(directory)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let name = entry.file_name();
            if !name.to_str()?.starts_with("WoWScrnShot_") {
                return None;
            }
            let format = ImageFormat::from_path(&path).ok()?;
            if !matches!(
                format,
                ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::Tga
            ) {
                return None;
            }
            let modified = entry.metadata().ok()?.modified().ok()?;
            (modified >= requested).then_some((modified, path, format))
        })
        .collect();
    files.sort_unstable_by(|a, b| b.0.cmp(&a.0));
    files.into_iter().take(8).find_map(|(_, path, format)| {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
            .ok()?;
        let metadata = file.metadata().ok()?;
        if !metadata.is_file()
            || metadata.len() > MAX_SCREENSHOT
            || metadata.modified().ok()? < requested
        {
            return None;
        }
        let mut bytes = Vec::new();
        file.take(MAX_SCREENSHOT + 1).read_to_end(&mut bytes).ok()?;
        if bytes.len() as u64 > MAX_SCREENSHOT {
            return None;
        }
        let reader = || image::io::Reader::with_format(Cursor::new(&bytes), format);
        let (width, height) = reader().into_dimensions().ok()?;
        if width > 8192 || height > 8192 || u64::from(width) * u64::from(height) > 16 * 1024 * 1024
        {
            return None;
        }
        let mut reader = reader();
        let mut limits = image::io::Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        limits.max_alloc = Some(64 * 1024 * 1024);
        reader.limits(limits);
        crop(&reader.decode().ok()?, token)
    })
}

fn crop(frame: &DynamicImage, token: NonZeroU32) -> Option<Handle> {
    let (width, height) = frame.dimensions();
    let stage_width = 0.42 * f64::from(height);
    let stage_left = (f64::from(width) - stage_width) / 2.0;
    if stage_left < 1.0 || height < 360 {
        return None;
    }
    for cell in 0..16 {
        let x = (stage_left + (f64::from(cell) + 0.5) * stage_width / 16.0) as u32;
        let y = (0.18 * f64::from(height)) as u32;
        let expected = MARKER_COLORS[((token.get() >> (cell * 2)) & 3) as usize];
        let pixel = frame.get_pixel(x, y);
        if (0..3).any(|channel| pixel[channel].abs_diff(expected[channel]) > 72) {
            return None;
        }
    }
    let left = stage_left.ceil() as u32 + 1;
    let right = (stage_left + stage_width).floor() as u32 - 1;
    let top = (0.20 * f64::from(height)).ceil() as u32 + 2;
    let bottom = (0.84 * f64::from(height)).floor() as u32 - 1;
    let portrait = frame
        .crop_imm(left, top, right - left, bottom - top)
        .into_rgba8();
    Some(Handle::from_rgba(
        portrait.width(),
        portrait.height(),
        portrait.into_raw(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage, codecs::jpeg::JpegEncoder};

    #[test]
    fn a_transport_error_releases_only_its_own_request() {
        let mut portrait = Portrait::default();
        let requested = SystemTime::now();
        portrait.begin(requested);
        portrait.transport_failed(
            requested - Duration::from_secs(1),
            "Old request failed".into(),
        );
        assert!(portrait.busy());
        portrait.transport_failed(requested, "WoW window unavailable".into());
        assert!(!portrait.busy());
        assert_eq!(portrait.status, "WoW window unavailable");
    }

    #[test]
    fn only_the_requested_screenshot_supplies_the_cropped_portrait() {
        let directory = tempfile::tempdir().unwrap();
        let requested = SystemTime::now() - Duration::from_secs(1);
        let token = NonZeroU32::new(0x4e2b04c7).unwrap();
        let mut frame = RgbImage::from_pixel(960, 540, Rgb([12, 22, 31]));
        for y in 87..108 {
            for x in 367..593 {
                let index = (x - 367) * 16 / 226;
                let pair = (token.get() >> (index * 2)) & 3;
                frame.put_pixel(x, y, Rgb(MARKER_COLORS[pair as usize]));
            }
        }
        for y in 108..453 {
            for x in 367..593 {
                frame.put_pixel(x, y, Rgb([180, 120, 50]));
            }
        }
        let file = directory.path().join("WoWScrnShot_fixture.jpg");
        JpegEncoder::new_with_quality(fs::File::create(file).unwrap(), 55)
            .encode_image(&frame)
            .unwrap();

        assert!(find_capture(directory.path(), requested, NonZeroU32::new(7).unwrap()).is_none());
        assert!(
            find_capture(
                directory.path(),
                SystemTime::now() + Duration::from_secs(1),
                token
            )
            .is_none()
        );
        let Some(Handle::Rgba {
            width,
            height,
            pixels,
            ..
        }) = find_capture(directory.path(), requested, token)
        else {
            panic!("the matching JPEG should yield a portrait");
        };
        assert_eq!((width, height), (224, 342));
        let middle = ((height / 2 * width + width / 2) * 4) as usize;
        assert!(
            pixels[middle..middle + 3]
                .iter()
                .zip([180, 120, 50])
                .all(|(actual, expected)| actual.abs_diff(expected) <= 3)
        );
    }
}
