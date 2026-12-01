use super::{Records, message, read_tlvs};
use crate::engineering::tags::{Format, Memory, MemoryRow, RowRole, hex_bytes};
use std::collections::BTreeMap;

fn row_bytes(memory: &Memory, address: u32) -> Option<&[Option<u8>]> {
    Some(&memory.rows.iter().find(|row| row.address == address)?.bytes)
}

/// Decodes the NDEF application data carried by the saved tag or raw message.
pub fn inspect(memory: &Memory) -> Option<Records> {
    match memory.format {
        Format::Ndef => memory.ndef.clone(),
        Format::FlipperNfc | Format::ProxmarkDump | Format::MifareDump => memory
            .ndef
            .clone()
            .or_else(|| type2_records(memory))
            .or_else(|| type5_records(memory))
            .or_else(|| classic_records(memory)),
        _ => None,
    }
}

/// Reads NDEF messages from the capability-container data area of a saved Type 2 tag.
pub fn type2_records(memory: &Memory) -> Option<Records> {
    let (_, data) = type2_area(memory)?;
    Some(read_tlvs(&data, |offset| 4 + (offset / 4) as u32))
}

pub(super) fn type2_area(memory: &Memory) -> Option<(u8, Vec<Option<u8>>)> {
    if !matches!(memory.format, Format::FlipperNfc | Format::ProxmarkDump)
        || !memory
            .rows
            .iter()
            .any(|row| row.address == 3 && row.name == "Page 3")
    {
        return None;
    }
    let &[Some(0xe1), Some(version), Some(capacity), Some(access)] = row_bytes(memory, 3)? else {
        return None;
    };
    if version >> 4 != 1 || capacity == 0 {
        return None;
    }
    let mut data = vec![None; usize::from(capacity) * 8];
    for row in &memory.rows {
        if let Some(page) = row.address.checked_sub(4)
            && let Some(slot) = data.chunks_mut(4).nth(page as usize)
            && row.bytes.len() == slot.len()
        {
            slot.copy_from_slice(&row.bytes);
        }
    }
    Some((access, data))
}

fn type5_records(memory: &Memory) -> Option<Records> {
    if memory.format != Format::FlipperNfc
        || !memory.fields.iter().any(|(key, _)| key == "Block Count")
    {
        return None;
    }
    let width = row_bytes(memory, 0)?.len();
    let data: Vec<_> = memory
        .rows
        .iter()
        .flat_map(|row| row.bytes.iter().copied())
        .collect();
    let &[Some(0xe1 | 0xe2), Some(version), Some(size), Some(_), ..] = data.as_slice() else {
        return None;
    };
    if version >> 6 != 1 || width == 0 {
        return None;
    }
    let (start, capacity) = match size {
        1..=255 => (4, usize::from(size) * 8),
        0 => {
            let [Some(high), Some(low)] = data.get(6..8)? else {
                return None;
            };
            (8, usize::from(u16::from_be_bytes([*high, *low])) * 8)
        }
    };
    if capacity == 0 {
        return None;
    }
    let mut area = data
        .get(start..(start + capacity).min(data.len()))?
        .to_vec();
    if area.len() < capacity {
        // An unknown byte terminates parsing beyond the captured prefix.
        area.push(None);
    }
    Some(read_tlvs(&area, |offset| ((start + offset) / width) as u32))
}

fn classic_records(memory: &Memory) -> Option<Records> {
    let (sectors, incomplete) = classic_ndef_sectors(memory)?;
    if sectors.is_empty() {
        return incomplete.then(unavailable);
    }
    let mut data = Vec::new();
    let mut addresses = Vec::new();
    for row in &memory.rows {
        if row.role == RowRole::Data && row.sector.is_some_and(|sector| sectors.contains(&sector)) {
            data.extend_from_slice(&row.bytes);
            addresses.extend(std::iter::repeat_n(row.address, row.bytes.len()));
        }
    }
    let mut records = read_tlvs(&data, |offset| addresses[offset]);
    records.partial |= incomplete;
    Some(records)
}

fn classic_ndef_sectors(memory: &Memory) -> Option<(Vec<u16>, bool)> {
    if memory.rows.first()?.sector != Some(0) {
        return None;
    }
    let directory = row_bytes(memory, 3)?.get(9)?.as_ref()?;
    let version = directory & 3;
    if directory & 0x80 == 0 || !matches!(version, 1 | 2) {
        return None;
    }
    let mut sectors = Vec::new();
    let mut incomplete = false;
    for (first, blocks, sector) in [(1, 2, 1), (64, 3, 17)] {
        if sector == 17 && version != 2 {
            continue;
        }
        let bytes: Vec<_> = (first..first + blocks)
            .flat_map(|address| {
                row_bytes(memory, address)
                    .unwrap_or(&[None; 16])
                    .iter()
                    .copied()
            })
            .collect();
        for (index, aid) in bytes.get(2..)?.as_chunks::<2>().0.iter().enumerate() {
            match aid {
                [Some(0x03), Some(0xe1)] => sectors.push(sector + index as u16),
                [Some(_), Some(_)] => {}
                _ => incomplete = true,
            }
        }
    }
    Some((sectors, incomplete))
}

pub(in crate::engineering::tags) fn read_flipper_layout(
    memory: &mut Memory,
    fields: &[(&str, &str)],
) -> Option<Records> {
    if memory.protocol.eq_ignore_ascii_case("FeliCa") {
        type3_records(memory, fields)
    } else if memory.protocol.eq_ignore_ascii_case("Mifare DESFire") {
        type4_records(memory, fields)
    } else {
        None
    }
}

fn type3_records(memory: &Memory, fields: &[(&str, &str)]) -> Option<Records> {
    let mut systems = fields.iter().filter(|(key, _)| {
        key.strip_prefix("System ")
            .is_some_and(|index| index.parse::<usize>().is_ok())
    });
    let (_, system) = systems.next()?;
    if systems.next().is_some()
        || !system
            .split('|')
            .next()?
            .trim()
            .eq_ignore_ascii_case("12FC")
    {
        return None;
    }
    let mut read_only = BTreeMap::new();
    let mut read_write = BTreeMap::new();
    for &(key, value) in fields {
        let Some(address) = key
            .strip_prefix("Block ")
            .and_then(|text| text.parse().ok())
        else {
            continue;
        };
        let field = |prefix: &str| {
            value
                .split('|')
                .map(str::trim)
                .find_map(|part| part.strip_prefix(prefix))
                .and_then(|value| u16::from_str_radix(value, 16).ok())
        };
        let Some(block) = field("Block index ") else {
            continue;
        };
        match field("Service code ") {
            Some(0x000b) => read_only.insert(block, address),
            Some(0x0009) => read_write.insert(block, address),
            _ => None,
        };
    }
    let read = |blocks: &BTreeMap<u16, u32>| type3_message(memory, blocks);
    let result = read(&read_only);
    if result.as_ref().is_some_and(|result| !result.partial) {
        result
    } else {
        read(&read_write).or(result).or_else(|| Some(unavailable()))
    }
}

fn unavailable() -> Records {
    Records {
        partial: true,
        ..Default::default()
    }
}

fn type3_message(memory: &Memory, blocks: &BTreeMap<u16, u32>) -> Option<Records> {
    let attribute = row_bytes(memory, *blocks.get(&0)?)?;
    let attribute: [u8; 16] = attribute
        .iter()
        .copied()
        .collect::<Option<Vec<_>>>()?
        .try_into()
        .ok()?;
    let sum: u16 = attribute[..14].iter().map(|&byte| u16::from(byte)).sum();
    if attribute[0] >> 4 != 1 || sum != u16::from_be_bytes([attribute[14], attribute[15]]) {
        return None;
    }
    let max_blocks = usize::from(u16::from_be_bytes([attribute[3], attribute[4]]));
    let length = u32::from_be_bytes([0, attribute[11], attribute[12], attribute[13]]) as usize;
    if attribute[9] != 0 || length > max_blocks * 16 {
        return Some(unavailable());
    }
    let mut bytes = Vec::with_capacity(length.min(blocks.len() * 16));
    for index in 1..=length.div_ceil(16) as u16 {
        let Some(block) = blocks
            .get(&index)
            .and_then(|&address| row_bytes(memory, address))
        else {
            return Some(unavailable());
        };
        let count = (length - bytes.len()).min(16);
        if block.len() != 16 {
            return Some(unavailable());
        }
        let Some(valid) = block[..count].iter().copied().collect::<Option<Vec<_>>>() else {
            return Some(unavailable());
        };
        bytes.extend(valid);
    }
    Some(message(&bytes, |offset| blocks[&(1 + (offset / 16) as u16)]).unwrap_or_else(unavailable))
}

struct CapturedFile {
    first_row: u32,
    bytes: Vec<Option<u8>>,
}

fn type4_records(memory: &mut Memory, fields: &[(&str, &str)]) -> Option<Records> {
    let mut files = BTreeMap::new();
    for &(key, value) in fields {
        let mut words = key.split_ascii_whitespace();
        let [Some("Application"), Some(app), Some("File"), Some(id), None] =
            std::array::from_fn(|_| words.next())
        else {
            continue;
        };
        if app.len() != 6 || !app.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            continue;
        }
        let (Ok(id), Ok(bytes)) = (id.parse::<u8>(), hex_bytes(value)) else {
            continue;
        };
        let app = app.to_ascii_uppercase();
        let first_row = memory.rows.last().map_or(0, |row| row.address + 1);
        memory.rows.extend(
            bytes
                .chunks(16)
                .enumerate()
                .map(|(index, bytes)| MemoryRow {
                    address: first_row + index as u32,
                    name: format!("Application {app} · File {id} · 0x{:04X}", index * 16),
                    bytes: bytes.to_vec(),
                    sector: None,
                    role: RowRole::Data,
                }),
        );
        files
            .entry((app, id))
            .or_insert(CapturedFile { first_row, bytes });
    }
    // The two NFC Forum mappings use different DESFire application and file IDs.
    for (app, cc_file, fixed_ndef_file) in [("010000", 1, Some(2)), ("10EEEE", 3, None)] {
        let Some(cc) = files.get(&(app.to_owned(), cc_file)) else {
            if files.keys().any(|(id, _)| id == app) {
                return Some(unavailable());
            }
            continue;
        };
        let result = type4_container(&cc.bytes).and_then(|(file_id, capacity, length_size)| {
            let data = files.get(&(app.to_owned(), fixed_ndef_file.unwrap_or(file_id)))?;
            type4_message(&data.bytes, capacity, length_size, data.first_row)
        });
        return Some(result.unwrap_or_else(unavailable));
    }
    None
}

fn type4_container(cc: &[Option<u8>]) -> Option<(u8, usize, usize)> {
    let size = usize::from(u16::from_be_bytes([
        cc.first().copied()??,
        cc.get(1).copied()??,
    ]));
    let version = cc.get(2).copied()?? >> 4;
    if !matches!(version, 1..=3) {
        return None;
    }
    // The mandatory file-control TLV begins after the seven-byte CC header.
    let file = cc.get(7..size)?;
    match file {
        [
            Some(4),
            Some(6),
            Some(0xe1),
            Some(id),
            Some(a),
            Some(b),
            Some(_),
            Some(_),
            ..,
        ] => Some((*id, usize::from(u16::from_be_bytes([*a, *b])), 2)),
        [
            Some(6),
            Some(8),
            Some(0xe1),
            Some(id),
            Some(a),
            Some(b),
            Some(c),
            Some(d),
            Some(_),
            Some(_),
            ..,
        ] => Some((*id, u32::from_be_bytes([*a, *b, *c, *d]) as usize, 4)),
        _ => None,
    }
}

fn type4_message(
    file: &[Option<u8>],
    max_size: usize,
    length_size: usize,
    first_row: u32,
) -> Option<Records> {
    let mut size = 0;
    for byte in file.get(..length_size)? {
        size = size * 256 + usize::from((*byte)?);
    }
    let end = size.checked_add(length_size)?;
    if end > max_size {
        return None;
    }
    let data = file
        .get(length_size..end)?
        .iter()
        .copied()
        .collect::<Option<Vec<_>>>()?;
    message(&data, |offset| {
        first_row + ((length_size + offset) / 16) as u32
    })
}
