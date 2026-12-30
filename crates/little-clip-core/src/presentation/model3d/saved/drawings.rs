//! Saved views in named SolidWorks blocks, CATIA V5 catalogued documents and
//! Archicad random object files. None of the three parsers resolve links.
use super::{IMAGE_BYTES, PNG, Preview, SLDBLOCK, cancelled, locate, picture, u32_at};
use flate2::{
    Crc,
    read::{DeflateDecoder, ZlibDecoder},
};
use std::{io::Read, sync::atomic::AtomicBool};

pub(super) fn solidworks(
    view: &mut Preview,
    bytes: &[u8],
    cancel: &AtomicBool,
) -> Result<(), String> {
    let mut found = 0;
    let mut records = 0;
    let mut picture_block = None;
    let mut input = bytes;
    while let Some(off) = locate(input, SLDBLOCK, input.len()) {
        cancelled(cancel)?;
        let block = &input[off..];
        records += 1;
        if records > 65_536 {
            return Err("Too many SolidWorks blocks".into());
        }
        // Index records can repeat the block signature without a payload.
        let Some((name, payload)) = named_block(block) else {
            input = &block[SLDBLOCK.len()..];
            continue;
        };
        found += 1;
        if name == "PreviewPNG" || (name == "Preview" && picture_block.is_none()) {
            picture_block = Some((block, payload, name == "PreviewPNG"));
        }
        input = &block[26 + name.len() + payload.len()..];
    }
    if found == 0 {
        return Err("No SolidWorks streams".into());
    }
    view.details
        .push(("Named blocks".into(), found.to_string()));
    if let Some((block, payload, png)) = picture_block {
        let data =
            expand(block, payload).ok_or("SolidWorks preview failed length or CRC validation")?;
        view.image = picture(if png {
            &data
        } else {
            data.get(4..).unwrap_or_default()
        });
    }
    Ok(())
}

fn named_block(block: &[u8]) -> Option<(String, &[u8])> {
    let n = u32_at(block, 22)?;
    if !(1..=1024).contains(&n) {
        return None;
    }
    let name: String = block
        .get(26..26 + n)?
        .iter()
        .map(|b| char::from(b.rotate_left(4)))
        .collect();
    if !name.bytes().all(|b| (32..=126).contains(&b)) {
        return None;
    }
    let payload = block.get(26 + n..)?.get(..u32_at(block, 14)?)?;
    Some((name, payload))
}

fn expand(block: &[u8], payload: &[u8]) -> Option<Vec<u8>> {
    let expected = u32_at(block, 18)?;
    if expected > IMAGE_BYTES || payload.len() > IMAGE_BYTES {
        return None;
    }
    let checksum = u32_at(block, 10)?;
    let decode = |source: &mut dyn Read| {
        let mut data = vec![];
        source
            .take(expected as u64 + 1)
            .read_to_end(&mut data)
            .ok()?;
        if data.len() != expected {
            return None;
        }
        let mut crc = Crc::new();
        crc.update(&data);
        (crc.sum() as usize == checksum).then_some(data)
    };
    decode(&mut DeflateDecoder::new(payload))
        .or_else(|| decode(&mut ZlibDecoder::new(payload)))
        .or_else(|| decode(&mut std::io::Cursor::new(payload)))
}

pub(super) fn catia(view: &mut Preview, bytes: &[u8]) -> Result<(), String> {
    let header = bytes.get(8..16).ok_or("Missing CATIA directory")?;
    let word = |b: &[u8]| u32::from_be_bytes(b.first_chunk().copied().unwrap_or_default()) as usize;
    let offset = word(header);
    let directory = bytes
        .get(offset..)
        .and_then(|b| b.get(..word(&header[4..])))
        .ok_or("Bad CATIA directory")?;
    if !directory.starts_with(b"CATIA_V5") {
        return Err("Missing CATIA V5 directory".into());
    }
    view.details
        .push(("Container".into(), "CATIA V5 compound file".into()));
    let body = &bytes[..offset];
    if let Some(at) = locate(body, b"CATIAV5R", body.len()) {
        let version: String = body[at + 8..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .take(4)
            .map(|b| char::from(*b))
            .collect();
        if !version.is_empty() {
            view.details
                .push(("Release".into(), format!("V5R{version}")));
        }
    }
    // A linked product may carry many JPEGs. Only accept a picture next
    // to the named preview record in the data segment.
    if let Some(at) = locate(body, b"CATPreview", body.len()) {
        let record = &body[at..];
        if let Some(pos) =
            locate(record, b"\xff\xd8\xff", 8192).or_else(|| locate(record, PNG, 8192))
        {
            view.image = picture(&record[pos..]);
        }
    }
    Ok(())
}

pub(super) fn archicad(
    view: &mut Preview,
    bytes: &[u8],
    cancel: &AtomicBool,
) -> Result<(), String> {
    const PROJECT_PREVIEW: [u8; 16] = [
        0x98, 0x8b, 0x37, 0xd8, 0x7c, 0x43, 0x47, 0x47, 0x86, 0x3d, 0xee, 0x9d, 0x09, 0x64, 0x69,
        0xd5,
    ];
    let mut blocks = 0;
    let mut source = bytes.get(32..).ok_or("Missing Archicad header")?;
    let mut preview = None;
    while source.len() >= 16 {
        cancelled(cancel)?;
        if !source.starts_with(b"BL") {
            source = &source[16..];
            continue;
        }
        let length = u32_at(source, 2)
            .and_then(|n| n.checked_mul(16))
            .filter(|n| *n > 0)
            .ok_or("Bad Archicad allocation")?;
        let (block, remaining) = source
            .split_at_checked(length)
            .ok_or("Truncated Archicad allocation")?;
        source = remaining;
        blocks += 1;
        if let Some(data) = unpacked_object(block)
            && data.starts_with(&PROJECT_PREVIEW)
            && let Some(at) = locate(data, PNG, IMAGE_BYTES)
        {
            preview = Some(&data[at..]);
        }
    }
    if blocks == 0 {
        return Err("No Archicad object records".into());
    }
    view.details
        .push(("Object blocks".into(), blocks.to_string()));
    view.image = preview.and_then(picture);
    view.notes
        .push("Only direct, uncompressed project previews are supported.".into());
    Ok(())
}

fn unpacked_object(block: &[u8]) -> Option<&[u8]> {
    let form = *block.get(9)?;
    let (start, n) = match (form >> 4, block.get(10)?) {
        (0xb, _) => (31, u32_at(block, 27)?),
        (0xa, 0x84) if form & 15 >= 7 => (35, u32_at(block, 27)?),
        (0xa, 0x84) => (
            33,
            u16::from_le_bytes(*block.get(27..)?.first_chunk()?) as usize,
        ),
        _ => return None,
    };
    block.get(start..)?.get(..n)
}
