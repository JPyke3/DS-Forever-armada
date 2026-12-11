//! Boss portraits, read from the player's own Dungeon Journal add-on.
//!
//! The third-party journal add-on keeps its boss pictures as TGA files in its own folder, which is
//! under the game's `Interface/AddOns` ([`read`]). The add-on hands us the path it uses itself, so
//! a path is taken only when it is plainly a picture file under AddOns ([`safe`]); nothing is
//! written and nothing is copied out of the add-on's folder.
//!
//! The add-on's pictures are type 2 (uncompressed true-colour), 32 bits with 8 alpha bits,
//! bottom-left origin, and a few are 24 bits or type 10 (run-length). [`decode`] reads those and
//! types 3 / 11 (grey), 16 / 24 / 32 bits, either origin. A colour-mapped or broken file is an
//! error, never a partial picture. The cache, background reads and redraw callbacks belong to the
//! room that shows the journal; this module is the pure decoder and the file gate.

use std::fs::OpenOptions;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

/// The biggest side read (a portrait is 128): anything larger is refused, not allocated.
pub(crate) const MAX_SIDE: u32 = 1024;

/// A portrait file larger than this is not a portrait (128 x 128 x 4 is 64 KB).
const MAX_PORTRAIT_BYTES: u64 = 1 << 20;
const MAX_PATH_LEN: usize = 200;
const MIN_PATH_PARTS: usize = 2;
const MAX_PATH_PARTS: usize = 8;
const HEADER_SIZE: usize = 18;

/// Multiplying a grey byte by this puts it in red, green, and blue alike.
const EVERY_CHANNEL: u32 = 0x0101_0101;

/// A decoded picture: [`Image::argb`] holds `0xAARRGGBB` pixels, the top row first, left to right.
pub(crate) struct Image {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) argb: Vec<u32>,
}

/// Decode a TGA picture, or say why it is not one.
pub(crate) fn decode(bytes: &[u8]) -> Result<Image, &'static str> {
    if bytes.len() < HEADER_SIZE {
        return Err("The TGA file is shorter than its header");
    }
    let id_len = usize::from(bytes[0]);
    let colour_map = bytes[1];
    let kind = bytes[2];
    if colour_map != 0 {
        return Err("The TGA picture has a colour map");
    }
    if !matches!(kind, 2 | 3 | 10 | 11) {
        return Err("The TGA picture is neither true-colour nor grey");
    }
    let width = usize::from(u16_at(bytes, 12));
    let height = usize::from(u16_at(bytes, 14));
    let depth = bytes[16];
    let descriptor = bytes[17];
    if width == 0 || height == 0 || width > MAX_SIDE as usize || height > MAX_SIDE as usize {
        return Err("The TGA picture's sides are outside 1..=1024");
    }
    let grey = matches!(kind, 3 | 11);
    if (grey && !matches!(depth, 8 | 16)) || (!grey && !matches!(depth, 16 | 24 | 32)) {
        return Err("The TGA picture's depth is not one it knows");
    }
    let step = usize::from(depth).div_ceil(8);
    let alpha_bits = descriptor & 0x0F;
    let top_down = descriptor & 0x20 != 0;
    let right_to_left = descriptor & 0x10 != 0;

    let paint = |at: usize| -> Result<u32, &'static str> {
        let pixel = bytes
            .get(at..at + step)
            .ok_or("The TGA picture is cut short")?;
        Ok(match (grey, depth) {
            (true, 8) => (0xFF << 24) | (u32::from(pixel[0]) * EVERY_CHANNEL),
            (true, _) => (u32::from(pixel[1]) << 24) | (u32::from(pixel[0]) * EVERY_CHANNEL),
            (false, 32) => {
                let alpha = if alpha_bits == 0 { 0xFF } else { pixel[3] };
                (u32::from(alpha) << 24)
                    | (u32::from(pixel[2]) << 16)
                    | (u32::from(pixel[1]) << 8)
                    | u32::from(pixel[0])
            }
            (false, 24) => {
                (0xFF << 24)
                    | (u32::from(pixel[2]) << 16)
                    | (u32::from(pixel[1]) << 8)
                    | u32::from(pixel[0])
            }
            (false, _) => {
                let value = u16::from(pixel[0]) | (u16::from(pixel[1]) << 8);
                let red = u32::from((value >> 10) & 31) * 255 / 31;
                let green = u32::from((value >> 5) & 31) * 255 / 31;
                let blue = u32::from(value & 31) * 255 / 31;
                // a 16-bit pixel with alpha bits set uses its top bit for see-through
                let alpha = if alpha_bits > 0 && value & 0x8000 == 0 {
                    0
                } else {
                    0xFF
                };
                (alpha << 24) | (red << 16) | (green << 8) | blue
            }
        })
    };

    let count = width * height;
    let mut raw = vec![0; count];
    let mut at = HEADER_SIZE + id_len;
    if matches!(kind, 2 | 3) {
        if at + count * step > bytes.len() {
            return Err("The TGA picture is cut short");
        }
        for pixel in &mut raw {
            *pixel = paint(at)?;
            at += step;
        }
    } else {
        let mut done = 0;
        while done < count {
            let head = *bytes.get(at).ok_or("The TGA picture is cut short")?;
            at += 1;
            let run = usize::from(head & 0x7F) + 1;
            if done + run > count {
                return Err("The TGA picture has a run past its pixels");
            }
            if head & 0x80 != 0 {
                let value = paint(at)?;
                at += step;
                raw[done..done + run].fill(value);
            } else {
                for pixel in &mut raw[done..done + run] {
                    *pixel = paint(at)?;
                    at += step;
                }
            }
            done += run;
        }
    }

    // to the top row first, left to right
    let mut argb = vec![0; count];
    for y in 0..height {
        let row = if top_down { y } else { height - 1 - y };
        for x in 0..width {
            let column = if right_to_left { width - 1 - x } else { x };
            argb[y * width + x] = raw[row * width + column];
        }
    }
    Ok(Image {
        width: width as u32,
        height: height as u32,
        argb,
    })
}

/// `rel`, the add-on's own path to a boss picture (relative to `Interface/AddOns`, its `.tga`
/// optional), as a safe relative file path; `None` when it is not plainly a picture file under
/// AddOns.
pub(crate) fn safe(rel: &str) -> Option<String> {
    let path = rel.trim().replace('\\', "/");
    if path.is_empty() || path.len() > MAX_PATH_LEN {
        return None;
    }
    let parts: Vec<&str> = path.split('/').collect();
    if !(MIN_PATH_PARTS..=MAX_PATH_PARTS).contains(&parts.len()) {
        return None;
    }
    if !parts.iter().all(|part| plain(part)) {
        return None;
    }
    let name = parts.last()?;
    let extension = name.rsplit_once('.').map_or("", |(_, tail)| tail);
    if extension.eq_ignore_ascii_case("tga") {
        return Some(path.to_owned());
    }
    let another_kind = !extension.is_empty() && !extension.bytes().all(|b| b.is_ascii_digit());
    if name.contains('.') && another_kind {
        return None;
    }
    Some(format!("{path}.tga"))
}

/// Read and decode the picture `rel` names under `addons` (the game's `Interface/AddOns`).
pub(crate) fn read(addons: &Path, rel: &str) -> Result<Image, String> {
    let path = safe(rel).ok_or("The add-on gave no picture path under Interface/AddOns")?;
    let root = addons
        .canonicalize()
        .map_err(|err| format!("Resolve Interface/AddOns: {err}"))?;
    let file = root
        .join(&path)
        .canonicalize()
        .map_err(|err| format!("Resolve {path}: {err}"))?;
    if !file.starts_with(&root) {
        return Err(format!("{path} is not a file under Interface/AddOns"));
    }
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(file)
        .map_err(|err| format!("Read {path}: {err}"))?;
    let metadata = file
        .metadata()
        .map_err(|err| format!("Read {path}: {err}"))?;
    if !metadata.is_file() || metadata.len() > MAX_PORTRAIT_BYTES {
        return Err(format!("{path} is not a portrait file"));
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(MAX_PORTRAIT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|err| format!("Read {path}: {err}"))?;
    if bytes.len() as u64 > MAX_PORTRAIT_BYTES {
        return Err(format!("{path} is larger than a portrait"));
    }
    decode(&bytes).map_err(|err| format!("{path}: {err}"))
}

/// A plain directory or file name: no separators, no climbing, nothing another file system could
/// read as more than one name.
fn plain(part: &str) -> bool {
    !part.is_empty()
        && part != "."
        && part != ".."
        && part.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, ' ' | '_' | '.' | '\'' | '(' | ')' | '-')
        })
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    // the caller checked the header length
    u16::from(bytes[at]) | (u16::from(bytes[at + 1]) << 8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const A: u32 = 0xFFFF_0000; // red
    const B: u32 = 0x8000_FF00; // half-clear green
    const C: u32 = 0xFF00_00FF; // blue
    const D: u32 = 0x00FF_FFFF; // clear white

    fn picture() -> Image {
        Image {
            width: 2,
            height: 2,
            argb: vec![A, B, C, D],
        }
    }

    fn header(kind: u8, depth: u8, descriptor: u8, width: u16, height: u16) -> Vec<u8> {
        let mut head = vec![0; HEADER_SIZE];
        head[2] = kind;
        head[12..14].copy_from_slice(&width.to_le_bytes());
        head[14..16].copy_from_slice(&height.to_le_bytes());
        head[16] = depth;
        head[17] = descriptor;
        head
    }

    /// A TGA of `image` (type 2, 32 bits, bottom-left origin: the add-on's own kind), or type 10
    /// when `rle`, written the way the add-on writes them.
    fn encode(image: &Image, rle: bool) -> Vec<u8> {
        let mut out = header(
            if rle { 10 } else { 2 },
            32,
            8,
            image.width as u16,
            image.height as u16,
        );
        for y in (0..image.height as usize).rev() {
            let row = &image.argb[y * image.width as usize..][..image.width as usize];
            if !rle {
                for value in row {
                    out.extend_from_slice(&value.to_le_bytes());
                }
                continue;
            }
            let mut x = 0;
            while x < row.len() {
                let mut run = 1;
                while x + run < row.len() && run < 128 && row[x + run] == row[x] {
                    run += 1;
                }
                out.push(0x80 | (run - 1) as u8);
                out.extend_from_slice(&row[x].to_le_bytes());
                x += run;
            }
        }
        out
    }

    fn refusal(bytes: &[u8]) -> Option<&'static str> {
        decode(bytes).err()
    }

    #[test]
    fn round_trips_uncompressed_and_rle() {
        for rle in [false, true] {
            let back = decode(&encode(&picture(), rle)).unwrap();
            assert_eq!((2, 2), (back.width, back.height), "rle={rle}");
            assert_eq!(picture().argb, back.argb, "rle={rle}");
        }
    }

    #[test]
    fn top_down_and_bottom_up() {
        // 24-bit BGR, top-left origin (descriptor 0x20): rows as written
        let pixels = [0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255];
        let mut top = header(2, 24, 0x20, 2, 2);
        top.extend_from_slice(&pixels);
        assert_eq!(
            vec![A, 0xFF00_FF00, C, 0xFFFF_FFFF],
            decode(&top).unwrap().argb
        );
        // the same bytes bottom-left (the default): the rows swap
        let mut bottom = header(2, 24, 0, 2, 2);
        bottom.extend_from_slice(&pixels);
        assert_eq!(
            vec![C, 0xFFFF_FFFF, A, 0xFF00_FF00],
            decode(&bottom).unwrap().argb
        );
    }

    #[test]
    fn grey_and_16_bit() {
        let mut grey = header(3, 8, 0x20, 2, 1);
        grey.extend_from_slice(&[0, 255]);
        assert_eq!(vec![0xFF00_0000, 0xFFFF_FFFF], decode(&grey).unwrap().argb);
        // 16-bit A1R5G5B5: pure red with its bit set, then pure blue with none (clear)
        let red: u16 = (1 << 15) | (31 << 10);
        let blue: u16 = 31;
        let mut pixels = header(2, 16, 0x21, 2, 1);
        pixels.extend_from_slice(&red.to_le_bytes());
        pixels.extend_from_slice(&blue.to_le_bytes());
        let got = decode(&pixels).unwrap().argb;
        assert_eq!(A, got[0]);
        assert_eq!(0, got[1] >> 24);
    }

    #[test]
    fn refuses_what_is_not_a_picture() {
        assert!(refusal(&[0; 10]).is_some(), "short");
        let mut colour_mapped = header(1, 8, 0, 2, 2);
        colour_mapped.push(1);
        colour_mapped.extend_from_slice(&[0; 4]);
        assert!(refusal(&colour_mapped).is_some(), "a colour map");
        let mut cut_short = header(2, 32, 0, 2, 2);
        cut_short.extend_from_slice(&[0; 7]);
        assert!(refusal(&cut_short).is_some(), "cut short");
        assert!(
            refusal(&header(2, 32, 0, MAX_SIDE as u16 + 1, 1)).is_some(),
            "too big a side"
        );
        assert!(refusal(&header(2, 32, 0, 0, 0)).is_some(), "no pixels");
        let mut unknown_depth = header(2, 12, 0, 2, 2);
        unknown_depth.extend_from_slice(&[0; 32]);
        assert!(
            refusal(&unknown_depth).is_some(),
            "a depth it does not know"
        );
        let mut long_run = header(10, 32, 0, 2, 2);
        long_run.extend_from_slice(&[0x84, 0, 0, 0, 0]);
        assert!(refusal(&long_run).is_some(), "a run past the picture");
    }

    #[test]
    fn takes_only_plain_picture_paths_under_addons() {
        assert_eq!(
            Some("ForeverDungeonJournal/Media/boss.tga".to_owned()),
            safe("ForeverDungeonJournal\\Media\\boss.tga")
        );
        assert_eq!(None, safe(" /ForeverDungeonJournal/Media/boss "));
        assert_eq!(
            Some("A/boss.tga".to_owned()),
            safe("A/boss"),
            "the .tga is optional"
        );
        assert_eq!(Some("A/1.tga".to_owned()), safe("A/1"), "digits are a name");
        assert_eq!(None, safe("boss.tga"), "not under an add-on's own folder");
        assert_eq!(None, safe("../boss.tga"), "no climbing out");
        assert_eq!(None, safe("A/../boss.tga"), "no climbing out");
        assert_eq!(None, safe("A//boss.tga"), "no empty part");
        assert_eq!(None, safe("A/boss.png"), "another kind of file");
        assert_eq!(None, safe("A/boss.txt"), "another kind of file");
        assert_eq!(None, safe("A/bo:ss.tga"), "no separators");
        assert_eq!(
            None,
            safe(&format!("A/{}.tga", "b".repeat(MAX_PATH_LEN))),
            "too long a path"
        );
        assert_eq!(None, safe("  "), "empty");
    }

    #[test]
    fn reads_a_portrait_under_addons_and_nothing_outside_it() {
        let directory = tempfile::tempdir().unwrap();
        let addons = directory.path().join("Interface/AddOns");
        let media = addons.join("ForeverDungeonJournal/Media");
        let outside = directory.path().join("outside.tga");
        let bytes = encode(&picture(), false);
        fs::create_dir_all(&media).unwrap();
        fs::write(media.join("boss.tga"), &bytes).unwrap();
        fs::write(
            media.join("huge.tga"),
            vec![0; MAX_PORTRAIT_BYTES as usize + 1],
        )
        .unwrap();
        fs::write(&outside, &bytes).unwrap();

        let name = "ForeverDungeonJournal/Media";
        assert_eq!(
            picture().argb,
            read(&addons, &format!("{name}/boss.tga")).unwrap().argb
        );
        assert_eq!(
            picture().argb,
            read(&addons, &format!("{name}/boss")).unwrap().argb
        );
        assert!(read(&addons, &format!("{name}/missing.tga")).is_err());
        assert!(read(&addons, &format!("{name}/../../../outside.tga")).is_err());
        assert!(read(&addons, &format!("{name}/huge.tga")).is_err());
        std::os::unix::fs::symlink(&outside, media.join("linked.tga")).unwrap();
        assert!(read(&addons, &format!("{name}/linked.tga")).is_err());
        assert!(read(&addons.join("no-such-game"), &format!("{name}/boss.tga")).is_err());
    }
}
