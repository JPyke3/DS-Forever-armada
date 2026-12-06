use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

use flate2::{Decompress, FlushDecompress, Status};

use super::http::{Cdn, Span, Spool};
use super::managed::{ClientPath, open_file};
use super::{BUFFER, Cancellation, Config, INDEX_MAX, Key, Result, SMALL, invalid, key_pair};

pub(super) struct Entry {
    pub path: ClientPath,
    pub content: Key,
    pub size: u64,
}

fn read_exact(source: &mut (impl Read + ?Sized), bytes: &mut [u8]) -> Result<()> {
    source.read_exact(bytes).map_err(|error| {
        if error.kind() == std::io::ErrorKind::UnexpectedEof {
            invalid("Truncated TACT data")
        } else {
            error.into()
        }
    })
}

fn read_array<const N: usize>(source: &mut (impl Read + ?Sized)) -> Result<[u8; N]> {
    let mut bytes = [0; N];
    read_exact(source, &mut bytes)?;
    Ok(bytes)
}

fn be(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(0, |number, &byte| (number << 8) | u64::from(byte))
}

#[derive(Clone, Copy)]
struct Chunk {
    offset: u64,
    encoded: u64,
    start: u64,
    decoded: u64,
    checksum: Key,
}

fn header_size(head: &[u8; 8]) -> Result<usize> {
    let size = be(&head[4..]) as usize;
    if &head[..4] != b"BLTE" {
        return Err(invalid("Not a BLTE object"));
    }
    if size != 0 && !(12..=SMALL).contains(&size) {
        return Err(invalid("Invalid BLTE header size"));
    }
    Ok(size)
}

fn chunks(header: &[u8], key: Key) -> Result<Vec<Chunk>> {
    if header.len() < 12 {
        return Err(invalid("Truncated BLTE chunk table"));
    }
    if Key::digest(header) != key {
        return Err(invalid("BLTE header encoding checksum mismatch"));
    }
    let count = be(&header[9..12]) as usize;
    if header[8] != 0x0f || count == 0 || header.len() != 12 + count * 24 {
        return Err(invalid("Invalid BLTE chunk table"));
    }
    let mut offset = header.len() as u64;
    let mut start = 0;
    let mut chunks = Vec::with_capacity(count);
    for data in header[12..].chunks_exact(24) {
        let encoded = be(&data[..4]);
        let decoded = be(&data[4..8]);
        if encoded == 0 {
            return Err(invalid("Empty BLTE chunk"));
        }
        chunks.push(Chunk {
            offset,
            encoded,
            start,
            decoded,
            checksum: Key(data[8..].try_into().unwrap()),
        });
        offset += encoded;
        start += decoded;
    }
    Ok(chunks)
}

fn decode_chunk(
    source: &mut (impl Read + ?Sized),
    length: u64,
    limit: u64,
    checksum: Key,
    prefix: &[u8],
    cancel: &Cancellation<'_>,
    mut write: impl FnMut(&[u8]) -> Result<()>,
) -> Result<u64> {
    if length == 0 {
        return Err(invalid("Empty BLTE chunk"));
    }
    let mut digest = md5::Context::new();
    digest.consume(prefix);
    let mode = read_array::<1>(source)?[0];
    digest.consume([mode]);
    let mut remaining = length - 1;
    let mut input = [0; BUFFER];
    let mut count = 0;
    match mode {
        b'N' => {
            if remaining > limit {
                return Err(invalid("BLTE decoded size exceeds its limit"));
            }
            while remaining > 0 {
                cancel.check()?;
                let size = remaining.min(BUFFER as u64) as usize;
                let block = &mut input[..size];
                read_exact(source, block)?;
                digest.consume(&*block);
                write(block)?;
                remaining -= size as u64;
            }
            count = length - 1;
        }
        b'Z' => {
            let mut inflate = Decompress::new(true);
            let mut output = [0; BUFFER];
            let mut consumed = 0;
            let mut loaded = 0;
            loop {
                cancel.check()?;
                if consumed == loaded {
                    loaded = remaining.min(BUFFER as u64) as usize;
                    read_exact(source, &mut input[..loaded])?;
                    digest.consume(&input[..loaded]);
                    remaining -= loaded as u64;
                    consumed = 0;
                }
                let available = (limit - count + 1).min(BUFFER as u64) as usize;
                let before = inflate.total_in();
                let status = inflate
                    .decompress(
                        &input[consumed..loaded],
                        &mut output[..available],
                        FlushDecompress::None,
                    )
                    .map_err(|error| invalid(format!("Invalid BLTE zlib stream: {error}")))?;
                let used = (inflate.total_in() - before) as usize;
                let decoded = (inflate.total_out() - count) as usize;
                consumed += used;
                count = inflate.total_out();
                if count > limit {
                    return Err(invalid("BLTE decoded size exceeds its limit"));
                }
                write(&output[..decoded])?;
                if status == Status::StreamEnd {
                    if consumed != loaded || remaining != 0 {
                        return Err(invalid("Trailing bytes in BLTE zlib stream"));
                    }
                    break;
                }
                if used == 0 && decoded == 0 {
                    return Err(invalid("Truncated BLTE zlib stream"));
                }
            }
        }
        _ => {
            return Err(invalid(format!(
                "Unsupported BLTE mode 0x{mode:02x}; only N and Z are supported"
            )));
        }
    }
    if checksum != Key([0; 16]) && Key(digest.finalize().0) != checksum {
        return Err(invalid("BLTE encoding checksum mismatch"));
    }
    Ok(count)
}

pub(super) fn decode(
    source: &mut dyn Spool,
    out: &mut impl Write,
    content: Key,
    encoding: Key,
    limit: u64,
    expected: Option<u64>,
    cancel: &Cancellation<'_>,
) -> Result<()> {
    let mut digest = md5::Context::new();
    let mut write = |block: &[u8]| {
        digest.consume(block);
        out.write_all(block)?;
        Ok(())
    };
    let head = read_array::<8>(source)?;
    let size = header_size(&head)?;
    let count = if size != 0 {
        let mut header = vec![0; size];
        header[..8].copy_from_slice(&head);
        read_exact(source, &mut header[8..])?;
        let mut count = 0;
        for chunk in chunks(&header, encoding)? {
            if chunk.decoded > limit - count {
                return Err(invalid("BLTE decoded size exceeds its limit"));
            }
            let decoded = decode_chunk(
                source,
                chunk.encoded,
                chunk.decoded,
                chunk.checksum,
                &[],
                cancel,
                &mut write,
            )?;
            if decoded != chunk.decoded {
                return Err(invalid("BLTE chunk decoded size mismatch"));
            }
            count += decoded;
        }
        if source.read(&mut [0])? != 0 {
            return Err(invalid("Trailing bytes after BLTE chunks"));
        }
        count
    } else {
        let length = source.seek(SeekFrom::End(0))? - 8;
        source.seek(SeekFrom::Start(8))?;
        decode_chunk(source, length, limit, encoding, &head, cancel, write)?
    };
    if expected.is_some_and(|expected| count != expected) || Key(digest.finalize().0) != content {
        return Err(invalid(format!(
            "Decoded file size or content checksum mismatch for {content}"
        )));
    }
    Ok(())
}

struct EncodingTable<'a> {
    cdn: &'a Cdn<'a>,
    key: String,
    chunks: Vec<Chunk>,
    modes: HashMap<u64, u8>,
    decoded: Option<(u64, Vec<u8>)>,
}

impl<'a> EncodingTable<'a> {
    fn open(cdn: &'a Cdn<'a>, key: Key) -> Result<Self> {
        let mut table = Self {
            cdn,
            key: key.to_string(),
            chunks: Vec::new(),
            modes: HashMap::new(),
            decoded: None,
        };
        let head = table.raw(0, 8)?;
        let size = header_size(
            head.as_slice()
                .try_into()
                .map_err(|_| invalid("Truncated BLTE header"))?,
        )?;
        if size == 0 {
            return Err(invalid(
                "The TACT encoding table is not a ranged BLTE object",
            ));
        }
        table.chunks = chunks(&table.raw(0, size as u64)?, key)?;
        Ok(table)
    }

    fn raw(&self, offset: u64, length: u64) -> Result<Vec<u8>> {
        if !(1..=SMALL as u64).contains(&length) {
            return Err(invalid("Oversized read of the TACT encoding table"));
        }
        self.cdn.bytes(
            "data",
            &self.key,
            length,
            Some(Span { offset, length }),
            |_| Ok(()),
        )
    }

    fn read(&mut self, start: u64, length: u64) -> Result<Vec<u8>> {
        if length > SMALL as u64 {
            return Err(invalid("Oversized decoded read of the TACT encoding table"));
        }
        let mut result = Vec::with_capacity(length as usize);
        for &chunk in &self.chunks {
            let first = start.max(chunk.start);
            let last = (start + length).min(chunk.start + chunk.decoded);
            if first >= last {
                continue;
            }
            let low = first - chunk.start;
            let high = last - chunk.start;
            let mode = if let Some(mode) = self.modes.get(&chunk.offset) {
                *mode
            } else {
                let mode = self.raw(chunk.offset, 1)?[0];
                self.modes.insert(chunk.offset, mode);
                mode
            };
            if mode == b'N' {
                if chunk.decoded != chunk.encoded - 1 {
                    return Err(invalid("Wrong size for a plain encoding-table chunk"));
                }
                // Plain chunks can be larger than the bounded read. Read only the
                // selected slices and check the page hashes before using their keys.
                result.extend(self.raw(chunk.offset + 1 + low, high - low)?);
            } else {
                if self
                    .decoded
                    .as_ref()
                    .is_none_or(|(offset, _)| *offset != chunk.offset)
                {
                    if chunk.decoded > SMALL as u64 {
                        return Err(invalid("Oversized encoding-table chunk"));
                    }
                    let mut data = Vec::new();
                    self.cdn.bytes(
                        "data",
                        &self.key,
                        chunk.encoded,
                        Some(Span {
                            offset: chunk.offset,
                            length: chunk.encoded,
                        }),
                        |source| {
                            data.clear();
                            let decoded = decode_chunk(
                                source,
                                chunk.encoded,
                                chunk.decoded,
                                chunk.checksum,
                                &[],
                                self.cdn.cancel,
                                |block| {
                                    data.extend_from_slice(block);
                                    Ok(())
                                },
                            )?;
                            if decoded != chunk.decoded {
                                return Err(invalid("Encoding-table chunk decoded size mismatch"));
                            }
                            Ok(())
                        },
                    )?;
                    self.decoded = Some((chunk.offset, data));
                }
                let (_, data) = self.decoded.as_ref().unwrap();
                result.extend_from_slice(&data[low as usize..high as usize]);
            }
        }
        if result.len() as u64 != length {
            return Err(invalid("Read past the end of the TACT encoding table"));
        }
        Ok(result)
    }
}

pub(super) fn encoding_keys(
    cdn: &Cdn<'_>,
    key: Key,
    wanted: &HashSet<Key>,
) -> Result<HashMap<Key, Key>> {
    let mut table = EncodingTable::open(cdn, key)?;
    let head = table.read(0, 22)?;
    if &head[..5] != b"EN\x01\x10\x10" {
        return Err(invalid("Unsupported TACT encoding table"));
    }
    let size = be(&head[5..7]) * 1024;
    let count = be(&head[9..13]);
    let start = 22 + be(&head[18..22]);
    let index_length = count * 32;
    if size == 0 || count == 0 || size > SMALL as u64 || index_length > SMALL as u64 {
        return Err(invalid("Invalid TACT encoding page layout"));
    }
    let index = table.read(start, index_length)?;
    let rows: Vec<_> = index.chunks_exact(32).collect();
    let first_keys: Vec<_> = rows.iter().map(|row| &row[..16]).collect();
    if first_keys.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err(invalid("Unsorted TACT encoding page index"));
    }
    let mut pages: Vec<_> = wanted
        .iter()
        .filter_map(|key| {
            first_keys
                .partition_point(|first| *first <= key.0.as_slice())
                .checked_sub(1)
        })
        .collect();
    pages.sort_unstable();
    pages.dedup();
    let mut result = HashMap::new();
    for page in pages {
        let data = table.read(start + index_length + page as u64 * size, size)?;
        if Key::digest(&data).0 != rows[page][16..] {
            return Err(invalid("TACT encoding page checksum mismatch"));
        }
        let mut remaining = data.as_slice();
        while let Some(&keys) = remaining.first().filter(|&&keys| keys != 0) {
            let entry_size = 22 + 16 * usize::from(keys);
            if remaining.len() < entry_size {
                return Err(invalid("Truncated TACT encoding page entry"));
            }
            let content = Key(remaining[6..22].try_into().unwrap());
            if wanted.contains(&content) {
                result.insert(content, Key(remaining[22..38].try_into().unwrap()));
            }
            remaining = &remaining[entry_size..];
        }
    }
    Ok(result)
}

fn string<'a>(source: &mut &'a [u8]) -> Result<&'a str> {
    let end = source
        .iter()
        .position(|&byte| byte == 0)
        .ok_or_else(|| invalid("Unterminated string in the TACT install manifest"))?;
    let value = std::str::from_utf8(&source[..end])
        .map_err(|_| invalid("Invalid UTF-8 in the TACT install manifest"))?;
    *source = &source[end + 1..];
    Ok(value)
}

fn files(mut manifest: &[u8], region: &str) -> Result<Vec<Entry>> {
    let head = read_array::<10>(&mut manifest)?;
    if &head[..4] != b"IN\x01\x10" {
        return Err(invalid("Unsupported TACT install manifest"));
    }
    let tag_count = be(&head[4..6]);
    let count = be(&head[6..10]) as usize;
    if count > manifest.len() / 21 {
        return Err(invalid("Invalid TACT install manifest entry count"));
    }
    let mask_size = count.div_ceil(8);
    let region = region.to_ascii_uppercase();
    let wanted = [
        "Windows",
        "arm64",
        region.as_str(),
        "enUS",
        "speech",
        "text",
    ];
    let mut seen = HashSet::new();
    let mut grouped: HashMap<u16, Vec<&[u8]>> = HashMap::new();
    for _ in 0..tag_count {
        let tag = string(&mut manifest)?;
        let kind = u16::from_be_bytes(read_array(&mut manifest)?);
        let (mask, rest) = manifest
            .split_at_checked(mask_size)
            .ok_or_else(|| invalid("Truncated TACT install manifest tag mask"))?;
        manifest = rest;
        if wanted.contains(&tag) {
            seen.insert(tag);
            grouped.entry(kind).or_default().push(mask);
        }
    }
    if seen.len() != wanted.len() {
        let missing = wanted
            .into_iter()
            .filter(|tag| !seen.contains(tag))
            .collect::<Vec<_>>()
            .join(", ");
        return Err(invalid(format!(
            "Install manifest lacks Windows ARM64 selection tags: {missing}"
        )));
    }
    let mut entries = Vec::new();
    let mut paths = HashSet::new();
    let mut directories = BTreeMap::new();
    for entry in 0..count {
        let name = string(&mut manifest)?;
        let content = Key(read_array(&mut manifest)?);
        let size = u64::from(u32::from_be_bytes(read_array(&mut manifest)?));
        let selected = grouped.values().all(|masks| {
            masks
                .iter()
                .any(|mask| mask[entry / 8] & (0x80 >> (entry % 8)) != 0)
        });
        if !selected {
            continue;
        }
        let path = ClientPath::parse(&name.replace('\\', "/"))?;
        if !paths.insert(path.folded.clone()) {
            return Err(invalid(format!("Duplicate Windows install path {name:?}")));
        }
        let path = path.canonical_case(&mut directories);
        entries.push(Entry {
            path,
            content,
            size,
        });
    }
    if !manifest.is_empty() || !paths.contains(&vec!["wow-arm64.exe".to_owned()]) {
        return Err(invalid(
            "Invalid Windows ARM64 install manifest: missing Wow-arm64.exe or trailing data",
        ));
    }
    for path in &paths {
        if (1..path.len()).any(|size| paths.contains(&path[..size])) {
            return Err(invalid(
                "Conflicting file and directory paths in the install manifest",
            ));
        }
    }
    entries.sort_by_key(|entry| {
        entry
            .path
            .folded
            .last()
            .is_some_and(|name| name == "wow-arm64.exe")
    });
    Ok(entries)
}

pub(super) fn manifest(
    cdn: &Cdn<'_>,
    config: &Config<'_>,
    region: &str,
) -> Result<(Vec<Entry>, Key, usize)> {
    let (content, encoding) = key_pair(config, "install")?;
    let mut decoded = Vec::new();
    let encoded = cdn.bytes(
        "data",
        &encoding.to_string(),
        SMALL as u64,
        None,
        |source| {
            decoded.clear();
            decode(
                source,
                &mut decoded,
                content,
                encoding,
                SMALL as u64,
                None,
                cdn.cancel,
            )
        },
    )?;
    Ok((files(&decoded, region)?, encoding, encoded.len()))
}

struct IndexLayout {
    blocks: usize,
    block_size: usize,
    sizes: usize,
    offsets: usize,
    toc: [u8; 8],
}

fn index_layout(source: &mut (impl Read + Seek + ?Sized), key: Key) -> Result<IndexLayout> {
    let length = source.seek(SeekFrom::End(0))?;
    if !(28..=INDEX_MAX).contains(&length) {
        return Err(invalid("Invalid CDN index size"));
    }
    source.seek(SeekFrom::End(-28))?;
    let footer = read_array::<28>(source)?;
    let [block_kib, offsets, sizes, keys, checksums]: [u8; 5] = footer[11..16].try_into().unwrap();
    if block_kib == 0
        || offsets > 8
        || !(1..=8).contains(&sizes)
        || keys != 16
        || checksums != 8
        || Key::digest(&footer) != key
    {
        return Err(invalid("CDN index footer format or checksum mismatch"));
    }
    let block_size = usize::from(block_kib) * 1024;
    let length = length as usize - 28;
    if length % (block_size + 24) != 0 {
        return Err(invalid("CDN index has an incomplete block or TOC"));
    }
    Ok(IndexLayout {
        blocks: length / (block_size + 24),
        block_size,
        sizes: usize::from(sizes),
        offsets: usize::from(offsets),
        toc: footer[..8].try_into().unwrap(),
    })
}

pub(super) fn verify_index(
    source: &mut dyn Spool,
    key: Key,
    cancel: &Cancellation<'_>,
) -> Result<()> {
    let layout = index_layout(source, key)?;
    let mut toc = vec![0; layout.blocks * 24];
    source.seek(SeekFrom::Start((layout.blocks * layout.block_size) as u64))?;
    read_exact(source, &mut toc)?;
    if Key::digest(&toc).0[..8] != layout.toc {
        return Err(invalid("CDN index TOC checksum mismatch"));
    }
    source.rewind()?;
    let mut block = vec![0; layout.block_size];
    for checksum in toc[layout.blocks * 16..].chunks_exact(8) {
        cancel.check()?;
        read_exact(source, &mut block)?;
        if Key::digest(&block).0[..8] != *checksum {
            return Err(invalid("CDN index block checksum mismatch"));
        }
    }
    Ok(())
}

pub(super) struct Location {
    pub archive: Key,
    pub span: Span,
}

pub(super) fn archive_locations(
    directory: &Path,
    archives: &[Key],
    mut wanted: HashSet<Key>,
    cancel: &Cancellation<'_>,
) -> Result<HashMap<Key, Location>> {
    let mut locations = HashMap::new();
    for &archive in archives {
        if wanted.is_empty() {
            break;
        }
        cancel.check()?;
        let path = directory.join(format!("{archive}.index"));
        let Some(mut source) = open_file(&path)? else {
            return Err(invalid(format!(
                "Archive index vanished: {}",
                path.display()
            )));
        };
        let layout = index_layout(&mut source, archive)?;
        if layout.offsets == 0 {
            return Err(invalid(format!("Archive index {archive} has no offsets")));
        }
        let mut block = vec![0; layout.block_size];
        source.rewind()?;
        for _ in 0..layout.blocks {
            cancel.check()?;
            read_exact(&mut source, &mut block)?;
            for entry in block.chunks_exact(16 + layout.sizes + layout.offsets) {
                let key = Key(entry[..16].try_into().unwrap());
                if wanted.remove(&key) {
                    let length = be(&entry[16..16 + layout.sizes]);
                    let offset = be(&entry[16 + layout.sizes..]);
                    locations.insert(
                        key,
                        Location {
                            archive,
                            span: Span { offset, length },
                        },
                    );
                }
            }
            if wanted.is_empty() {
                break;
            }
        }
    }
    Ok(locations)
}
