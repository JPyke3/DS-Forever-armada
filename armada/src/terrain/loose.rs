use flate2::{Decompress, FlushDecompress, Status};
use std::fs::OpenOptions;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

const MAX_OBJECT: usize = 16 << 20;
const MAX_TABLE: usize = 8 << 20;
const CACHE_REQUEST: &str = "missing loose cache object ";

pub(super) fn map_sections(cache: Option<&Path>, message: &str) -> Result<Vec<u8>, String> {
    let (relative, key) = object_path(message).ok_or("No loose Map.db2 object was reported")?;
    let root = cache
        .ok_or("No loose cache configured")?
        .canonicalize()
        .map_err(|err| format!("Open loose cache: {err}"))?;
    let path = root
        .join(relative)
        .canonicalize()
        .map_err(|err| format!("Open cached Map.db2: {err}"))?;
    if !path.starts_with(root) {
        return Err("Cached Map.db2 is outside the loose cache".into());
    }
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|err| format!("Open cached Map.db2: {err}"))?;
    let metadata = file.metadata().map_err(|err| err.to_string())?;
    if !metadata.is_file() || metadata.len() > MAX_OBJECT as u64 {
        return Err("Invalid loose Map.db2 object size".into());
    }
    let mut data = Vec::new();
    file.take((MAX_OBJECT + 1) as u64)
        .read_to_end(&mut data)
        .map_err(|err| format!("Read cached Map.db2: {err}"))?;
    if data.len() > MAX_OBJECT {
        return Err("Loose Map.db2 object exceeds its size limit".into());
    }
    clear_sections(&data, key).map_err(str::to_owned)
}

pub(super) fn object_path(message: &str) -> Option<(&str, &str)> {
    let (_, path) = message.rsplit_once(CACHE_REQUEST)?;
    let key = path.rsplit_once('/')?.1;
    if key.len() != 32
        || !key
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        || path != format!("data/{}/{}/{key}", &key[..2], &key[2..4])
    {
        return None;
    }
    Some((path, key))
}

fn clear_sections(data: &[u8], key: &str) -> Result<Vec<u8>, &'static str> {
    fn word(bytes: &[u8]) -> usize {
        u32::from_be_bytes(bytes.try_into().unwrap()) as usize
    }

    if data.len() < 12 || &data[..4] != b"BLTE" || data[8] != 0x0f {
        return Err("Expected a sectioned BLTE object");
    }
    let size = word(&data[4..8]);
    let count = word(&data[8..12]) & 0x00ff_ffff;
    if count == 0 || size != 12 + count * 24 || size > data.len() {
        return Err("Invalid loose BLTE header size");
    }
    let (header, mut payload) = data.split_at(size);
    if format!("{:x}", md5::compute(header)) != key {
        return Err("Loose BLTE encoding checksum mismatch");
    }
    let mut result = Vec::new();
    for entry in header[12..].chunks_exact(24) {
        let encoded = word(&entry[..4]);
        let decoded = word(&entry[4..8]);
        if encoded == 0 || encoded > payload.len() || decoded > MAX_TABLE - result.len() {
            return Err("Invalid loose BLTE chunk bounds");
        }
        let (chunk, rest) = payload.split_at(encoded);
        payload = rest;
        if md5::compute(chunk).0 != entry[8..24] {
            return Err("Loose BLTE chunk checksum mismatch");
        }
        match chunk[0] {
            b'E' => result.resize(result.len() + decoded, 0),
            b'N' if encoded - 1 == decoded => result.extend_from_slice(&chunk[1..]),
            b'Z' => {
                let start = result.len();
                result.resize(start + decoded + 1, 0);
                let mut decoder = Decompress::new(true);
                let status = decoder
                    .decompress(&chunk[1..], &mut result[start..], FlushDecompress::Finish)
                    .map_err(|_| "Invalid loose BLTE zlib chunk")?;
                if status != Status::StreamEnd
                    || decoder.total_out() != decoded as u64
                    || decoder.total_in() != encoded as u64 - 1
                {
                    return Err("Invalid decoded loose BLTE zlib chunk size");
                }
                result.truncate(start + decoded);
            }
            _ => return Err("Unsupported loose BLTE chunk"),
        }
    }
    if !payload.is_empty() {
        return Err("Trailing bytes after loose BLTE chunks");
    }
    Ok(result)
}
