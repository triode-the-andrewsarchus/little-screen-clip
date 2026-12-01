use super::{RecordData, encode, layouts::type2_area};
use crate::engineering::tags::{Error, Format, flipper, read_memory};
use std::{fmt::Write as _, io::Read, sync::atomic::AtomicBool};

/// Rewrites only the captured data pages occupied by a single NDEF TLV in a
/// writable Flipper Type 2 image. Use the result to create a separate saved tag.
///
/// # Errors
/// Returns an error for an incomplete, reserved, read-only, or incompatible image,
/// insufficient capacity, invalid records, cancellation, or a failed read.
pub fn update_type2_image(
    input: impl Read,
    records: &[RecordData],
    cancel: &AtomicBool,
) -> Result<Vec<u8>, Error> {
    let source = read_memory(input, cancel)?;
    let memory = flipper::parse(&source, Format::FlipperNfc, cancel)?;
    let (access, area) =
        type2_area(&memory).ok_or(Error::Unsupported("Type 2 capability container"))?;
    if access != 0 {
        return Err(Error::Unsupported("read-only or protected Type 2 image"));
    }
    let original = area
        .into_iter()
        .collect::<Option<Vec<_>>>()
        .ok_or(Error::Truncated)?;
    let encoded = encode(records)?;
    let changed = replace_tlv(&original, &encoded)?;
    let pages = original
        .as_chunks::<4>()
        .0
        .iter()
        .zip(changed.as_chunks::<4>().0);
    let mut pages_left = pages.clone().filter(|(old, new)| old != new).count();
    let mut output = String::with_capacity(source.len());
    let source =
        std::str::from_utf8(&source).map_err(|_| Error::Invalid("NFC document encoding"))?;
    for line in source.split_inclusive('\n') {
        let Some(page) = line
            .split_once(':')
            .and_then(|(key, _)| flipper::indexed_row(key.trim()))
            .and_then(|(address, is_page)| is_page.then_some(address))
            .and_then(|address| address.checked_sub(4))
        else {
            output.push_str(line);
            continue;
        };
        if let Some((old, bytes)) = pages.clone().nth(page as usize)
            && old != bytes
        {
            pages_left -= 1;
            write!(output, "Page {}:", page + 4).expect("writing a String cannot fail");
            for byte in bytes {
                write!(output, " {byte:02X}").expect("writing a String cannot fail");
            }
            if line.ends_with("\r\n") {
                output.push_str("\r\n");
            } else if line.ends_with('\n') {
                output.push('\n');
            }
        } else {
            output.push_str(line);
        }
    }
    if pages_left != 0 {
        return Err(Error::Unsupported(
            "NDEF update requires captured Type 2 page rows",
        ));
    }
    Ok(output.into_bytes())
}

fn replace_tlv(original: &[u8], encoded: &[u8]) -> Result<Vec<u8>, Error> {
    let start = original.iter().position(|&byte| byte != 0).unwrap_or(0);
    let old_end = match original.get(start) {
        Some(0 | 0xfe) => start + 1,
        Some(3) => ndef_end(original, start + 1)?,
        _ => return Err(Error::Unsupported("reserved or non-NDEF Type 2 TLVs")),
    };
    let end = original
        .get(old_end..)
        .ok_or(Error::Truncated)?
        .iter()
        .position(|&byte| byte != 0)
        .map(|position| old_end + position);
    let writable_end = match (original[start], end) {
        (3, Some(end)) if original[end] == 0xfe => end + 1,
        (3, Some(_)) => return Err(Error::Unsupported("additional Type 2 TLVs")),
        _ => old_end,
    };

    let mut tlv = vec![3];
    let size = u16::try_from(encoded.len()).map_err(|_| Error::Limit("NDEF tag payload"))?;
    if size < 255 {
        tlv.push(size as u8);
    } else {
        tlv.push(0xff);
        tlv.extend(size.to_be_bytes());
    }
    tlv.extend(encoded);
    tlv.push(0xfe);
    let new_end = start + tlv.len();
    if new_end > original.len() {
        return Err(Error::Limit("NDEF payload does not fit this tag"));
    }
    if new_end > writable_end
        && original[writable_end..new_end]
            .iter()
            .any(|&byte| byte != 0)
    {
        return Err(Error::Unsupported(
            "the new record would overwrite other tag bytes",
        ));
    }
    let mut changed = original.to_vec();
    changed[start..writable_end].fill(0);
    changed[start..new_end].copy_from_slice(&tlv);
    Ok(changed)
}

fn ndef_end(original: &[u8], offset: usize) -> Result<usize, Error> {
    match original.get(offset) {
        Some(255) => {
            let [high, low] = *original
                .get(offset + 1..offset + 3)
                .ok_or(Error::Truncated)?
                .first_chunk::<2>()
                .ok_or(Error::Truncated)?;
            Ok(offset + 3 + usize::from(u16::from_be_bytes([high, low])))
        }
        Some(&size) => Ok(offset + 1 + usize::from(size)),
        None => Err(Error::Truncated),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engineering::tags::{Document, ndef, preview};
    use std::{io::Cursor, path::Path};

    fn fixture() -> Vec<u8> {
        let mut source = String::from(
            "Filetype: Flipper NFC device\r\nVersion: 4\r\nDevice type: NTAG/Ultralight\r\nUID: 04 00 00 00 00 00 00\r\nPages total: 20\r\nPage 3: E1 10 06 00\r\n# original comment\r\n",
        );
        for page in 4..16 {
            let bytes = match page {
                4 => "03 03 D0 00",
                5 => "00 FE 00 00",
                15 => "A1 B2 C3 D4",
                _ => "00 00 00 00",
            };
            write!(&mut source, "Page {page}: {bytes}\r\n").unwrap();
        }
        source.into_bytes()
    }

    #[test]
    fn copied_type2_updates_ndef_and_preserves_other_source_bytes() {
        let original = fixture();
        let record = RecordData::uri("https://example.org").unwrap();
        let cancel = AtomicBool::new(false);
        let copy =
            update_type2_image(&original[..], std::slice::from_ref(&record), &cancel).unwrap();
        let text = std::str::from_utf8(&copy).unwrap();
        assert!(text.contains("Page 3: E1 10 06 00\r\n# original comment\r\n"));
        assert!(text.contains("Page 15: A1 B2 C3 D4\r\n"));
        let Document::Memory(memory) =
            preview(Path::new("copied.nfc"), Cursor::new(copy), &cancel).unwrap()
        else {
            panic!("expected tag memory")
        };
        let records = ndef::inspect(&memory).unwrap();
        assert_eq!(records.entries[0].data, record);

        let longer = RecordData::text("en", &"x".repeat(38)).unwrap();
        assert!(update_type2_image(&original[..], &[longer], &cancel).is_err());
        let locked = String::from_utf8(original)
            .unwrap()
            .replace("E1 10 06 00", "E1 10 06 0F");
        assert!(update_type2_image(locked.as_bytes(), &[], &cancel).is_err());
    }

    #[test]
    fn type2_copy_preserves_unknown_fields_with_oversized_page_numbers() {
        let mut original = String::from_utf8(fixture()).unwrap();
        let field = format!("Page {}: unrelated metadata\r\n", usize::MAX);
        original.push_str(&field);
        let record = RecordData::uri("https://example.org").unwrap();
        let cancel = AtomicBool::new(false);
        let copy = update_type2_image(original.as_bytes(), &[record], &cancel).unwrap();
        assert!(std::str::from_utf8(&copy).unwrap().ends_with(&field));
    }

    #[test]
    fn type2_copy_requires_page_records_for_every_changed_row() {
        let input = String::from_utf8(fixture())
            .unwrap()
            .replace("Page 4:", "Block 4:");
        let record = RecordData::uri("https://example.org").unwrap();
        let cancel = AtomicBool::new(false);
        assert!(update_type2_image(input.as_bytes(), &[record], &cancel).is_err());
    }
}
