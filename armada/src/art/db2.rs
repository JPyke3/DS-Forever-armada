// WDC5 scalar records shared by the UI atlas and terrain table.
use std::collections::HashMap;
use std::ops::Range;

const HEADER: usize = 204;
const SECTION: usize = 40;
const FORMAT: usize = 24;
const INVALID: &str = "Invalid or unsupported WDC5 file";

struct Section {
    encrypted: bool,
    offset: usize,
    records: usize,
    strings: usize,
    ids: usize,
    relationships: usize,
    sparse: usize,
    copies: usize,
}

struct Format {
    bit: usize,
    width: usize,
    storage: Storage,
}

enum Storage {
    Unsigned,
    Signed,
    Common(u32, HashMap<u32, u32>),
    Palette(Range<usize>),
    Unsupported,
}

pub(crate) struct Record<'a, const N: usize> {
    pub values: [i64; N],
    pub parent: Option<u32>,
    bits: [usize; N],
    strings: &'a [u8],
    string_offset: i64,
}

impl<'a, const N: usize> Record<'a, N> {
    pub(crate) fn string(&self, index: usize) -> Result<&'a str, &'static str> {
        let value = self.values[index];
        if value == 0 {
            return Ok("");
        }
        let offset = value + self.string_offset + (self.bits[index] / 8) as i64;
        let Some(bytes) = usize::try_from(offset)
            .ok()
            .and_then(|offset| self.strings.get(offset..))
        else {
            return Ok("");
        };
        let Some(end) = bytes.iter().position(|&byte| byte == 0) else {
            return Ok("");
        };
        std::str::from_utf8(&bytes[..end]).map_err(|_| "Invalid UTF-8 in WDC5 string table")
    }
}

pub(crate) fn rows<const N: usize>(
    data: &[u8],
    fields: [usize; N],
    visit: impl FnMut(u32, Record<'_, N>) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    visit_rows(data, fields, false, visit)
}

pub(crate) fn related_rows<const N: usize>(
    data: &[u8],
    fields: [usize; N],
    visit: impl FnMut(u32, Record<'_, N>) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    visit_rows(data, fields, true, visit)
}

fn visit_rows<const N: usize>(
    data: &[u8],
    fields: [usize; N],
    related: bool,
    mut visit: impl FnMut(u32, Record<'_, N>) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    if data.len() < HEADER || &data[..4] != b"WDC5" {
        return Err(INVALID);
    }
    let count = word(data, 136);
    let physical = word(data, 140);
    let stride = word(data, 144);
    let flags = half(data, 172);
    let id_field = half(data, 174);
    let total = word(data, 176);
    let info_size = word(data, 188);
    let common_size = word(data, 192);
    let palette_size = word(data, 196);
    let section_count = word(data, 200);
    if flags & 1 != 0
        || !(1..=4096).contains(&stride)
        || count > 1_000_000
        || physical > 4096
        || total > 4096
        || info_size != total * FORMAT
        || !(1..=4096).contains(&section_count)
        || fields.iter().any(|&field| field >= total)
    {
        return Err(INVALID);
    }
    let formats_offset = HEADER + section_count * SECTION + physical * 4;
    let palette_start = formats_offset + info_size;
    let common_start = palette_start.checked_add(palette_size).ok_or(INVALID)?;
    let metadata_end = common_start.checked_add(common_size).ok_or(INVALID)?;
    if metadata_end > data.len() {
        return Err(INVALID);
    }

    let sections: Vec<_> = data[HEADER..HEADER + section_count * SECTION]
        .chunks_exact(SECTION)
        .map(|section| Section {
            encrypted: section[..8] != [0; 8],
            offset: word(section, 8),
            records: word(section, 12),
            strings: word(section, 16),
            ids: word(section, 24),
            relationships: word(section, 28),
            sparse: word(section, 32),
            copies: word(section, 36),
        })
        .collect();
    let first = sections[0].offset;
    if !(metadata_end..=data.len()).contains(&first)
        || ![false, true].into_iter().any(|every| {
            let mut trailer = metadata_end;
            for section in &sections {
                if section.encrypted && (every || section.ids != 0) {
                    if first.saturating_sub(trailer) < 4 {
                        return false;
                    }
                    let Some(size) = word(data, trailer).checked_mul(4) else {
                        return false;
                    };
                    if section.ids != 0 && section.ids != size || size > first - trailer - 4 {
                        return false;
                    }
                    trailer += 4 + size;
                }
            }
            trailer == first
        })
    {
        return Err("WDC5 metadata does not end at the first section");
    }

    let mut palette = palette_start;
    let mut common = common_start;
    let mut formats = Vec::with_capacity(total);
    for (index, field) in data[formats_offset..palette_start]
        .chunks_exact(FORMAT)
        .enumerate()
    {
        let extra = word(field, 4);
        let storage = match word(field, 8) {
            0 | 1 => Storage::Unsigned,
            2 => {
                if extra % 8 != 0 || extra > metadata_end - common {
                    return Err("Invalid WDC5 common data");
                }
                let entries = if fields.contains(&index) {
                    let mut entries = HashMap::new();
                    for pair in data[common..common + extra].chunks_exact(8) {
                        entries.insert(word(pair, 0) as u32, word(pair, 4) as u32);
                    }
                    entries
                } else {
                    HashMap::new()
                };
                common += extra;
                Storage::Common(word(field, 12) as u32, entries)
            }
            kind @ (3 | 4) => {
                if extra % 4 != 0 || extra > common_start - palette {
                    return Err("Invalid WDC5 palette data");
                }
                let span = palette..palette + extra;
                palette += extra;
                if kind == 3 {
                    Storage::Palette(span)
                } else {
                    Storage::Unsupported
                }
            }
            5 => Storage::Signed,
            _ => Storage::Unsupported,
        };
        formats.push(Format {
            bit: half(field, 0),
            width: half(field, 2),
            storage,
        });
    }

    let bits = fields.map(|index| formats[index].bit);
    let mut visited = 0;
    for section in sections {
        if section.encrypted || section.records == 0 {
            continue;
        }
        if section.sparse != 0
            || section.offset < first
            || section.records > count - visited
            || section.ids != 0 && section.ids != section.records * 4
        {
            return Err(INVALID);
        }
        visited += section.records;
        let strings = section
            .offset
            .checked_add(section.records * stride)
            .ok_or(INVALID)?;
        let ids = strings.checked_add(section.strings).ok_or(INVALID)?;
        let Some(end) = section.copies.checked_mul(8).and_then(|copies| {
            ids.checked_add(section.ids)?
                .checked_add(section.relationships)?
                .checked_add(copies)
        }) else {
            return Err(INVALID);
        };
        if end > data.len() {
            return Err(INVALID);
        }

        let mut parents = Vec::new();
        if related && section.relationships != 0 {
            let start = ids + section.ids + section.copies * 8;
            let block = &data[start..end];
            if block.len() < 12 || word(block, 0).checked_mul(8) != Some(block.len() - 12) {
                return Err("Invalid WDC5 relationship table");
            }
            parents.resize(section.records, None);
            for entry in block[12..].chunks_exact(8) {
                let parent = parents.get_mut(word(entry, 4)).ok_or(INVALID)?;
                *parent = Some(word(entry, 0) as u32);
            }
        }
        let inline_id = formats
            .get(id_field)
            .filter(|fmt| !matches!(fmt.storage, Storage::Common(..)));
        for row in 0..section.records {
            let offset = section.offset + row * stride;
            let record = &data[offset..offset + stride];
            let id = if section.ids != 0 {
                word(data, ids + row * 4) as u32
            } else {
                scalar(
                    data,
                    record,
                    inline_id.ok_or("Unsupported WDC5 record IDs")?,
                    0,
                )? as u32
            };
            let mut values = [0; N];
            for (slot, index) in values.iter_mut().zip(fields) {
                *slot = scalar(data, record, &formats[index], id)?;
            }
            visit(
                id,
                Record {
                    values,
                    parent: parents.get(row).copied().flatten(),
                    bits,
                    strings: &data[strings..ids],
                    string_offset: (row as i64 - count as i64) * stride as i64,
                },
            )?;
        }
    }
    Ok(())
}

fn scalar(data: &[u8], record: &[u8], format: &Format, id: u32) -> Result<i64, &'static str> {
    if let Storage::Common(default, entries) = &format.storage {
        return Ok(i64::from(*entries.get(&id).unwrap_or(default)));
    }
    let Format {
        bit,
        width,
        storage,
    } = format;
    let end = bit + width;
    if *width > 32 || end > record.len() * 8 {
        return Err("Invalid WDC5 scalar field");
    }
    let start = bit / 8;
    let mut bytes = [0; 8];
    let sample = &record[start..end.div_ceil(8)];
    bytes[..sample.len()].copy_from_slice(sample);
    let value = (u64::from_le_bytes(bytes) >> (bit % 8)) & ((1 << width) - 1);
    match storage {
        Storage::Unsigned => Ok(value as i64),
        Storage::Signed => {
            if *width > 0 && value >> (width - 1) != 0 {
                Ok(value as i64 - (1i64 << width))
            } else {
                Ok(value as i64)
            }
        }
        Storage::Palette(span) => {
            if value >= (span.len() / 4) as u64 {
                return Err("WDC5 palette index outside field");
            }
            Ok(word(data, span.start + value as usize * 4) as i64)
        }
        _ => Err("Unsupported WDC5 field storage"),
    }
}

fn word(bytes: &[u8], offset: usize) -> usize {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize
}

fn half(bytes: &[u8], offset: usize) -> usize {
    u16::from_le_bytes(bytes[offset..offset + 2].try_into().unwrap()) as usize
}
