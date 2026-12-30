//! Optional web metadata is inert text. A broken block must not hide a valid face.
use super::{metadata::Fields, web_font::word};
use std::io::Read;

pub(super) fn unpack(mut data: Vec<u8>, ext: &str) -> Result<(Vec<u8>, Fields), String> {
    let mut fields = Fields::new();
    match data.get(..4) {
        Some(b"wOFF") => web(&data, 24, &mut fields),
        Some(b"wOF2") => web(&data, 28, &mut fields),
        _ if ext == "eot" => {
            let (start, version) = eot(&data)?;
            fields.push((
                "Embedded OpenType".into(),
                format!(
                    "Version 0x{version:05X} · {} bytes of font data",
                    data.len() - start
                ),
            ));
            data.drain(..start);
        }
        _ => {}
    }
    Ok((data, fields))
}

fn eot(data: &[u8]) -> Result<(usize, u32), String> {
    let le = |at| word(data, at).map(u32::swap_bytes);
    let version = le(8)?;
    if le(0)? as usize != data.len()
        || data.get(34..36) != Some(b"LP")
        || !matches!(version, 0x10000 | 0x20001 | 0x20002)
    {
        return Err("Invalid Embedded OpenType header".into());
    }
    if le(12)? & (0x4 | 0x10000000) != 0 {
        return Err("Compressed or protected EOT payloads cannot be previewed".into());
    }
    let length = le(4)? as usize;
    let start = data
        .len()
        .checked_sub(length)
        .filter(|&n| n >= 82 && length >= 12)
        .ok_or("Invalid EOT payload length")?;
    Ok((start, version))
}

fn web(data: &[u8], offset: usize, fields: &mut Fields) {
    let format = if offset == 24 { "WOFF" } else { "WOFF2" };
    fields.push(("Container".into(), format.into()));
    for (key, location) in [("XML metadata", offset), ("Private data", offset + 12)] {
        let result = block(data, location).and_then(|block| {
            let Some((start, bytes)) = block else {
                return Ok("Absent".into());
            };
            let content = if location == offset {
                xml(bytes, word(data, offset + 8)? as usize, offset == 28)?
            } else {
                dump(bytes)
            };
            Ok(format!(
                "{} bytes at offset {start}\n{content}",
                bytes.len()
            ))
        });
        fields.push((
            key.into(),
            result.unwrap_or_else(|error| format!("Unavailable · {error}")),
        ));
    }
}

fn block(data: &[u8], at: usize) -> Result<Option<(usize, &[u8])>, String> {
    let start = word(data, at)? as usize;
    let length = word(data, at + 4)? as usize;
    if start == 0 && length == 0 {
        return Ok(None);
    }
    if start < 44 || length == 0 {
        return Err("Invalid web font block".into());
    }
    let block = data
        .get(start..)
        .and_then(|s| s.get(..length))
        .ok_or("Truncated web font block")?;
    Ok(Some((start, block)))
}

fn xml(bytes: &[u8], expected: usize, woff2: bool) -> Result<String, String> {
    if !(1..=512 * 1024).contains(&expected) {
        return Err("XML size outside the 512 KiB preview limit".into());
    }
    let decoder: Box<dyn Read + '_> = if woff2 {
        Box::new(brotli::Decompressor::new(bytes, 4096))
    } else {
        Box::new(flate2::read::ZlibDecoder::new(bytes))
    };
    let mut text = String::new();
    decoder
        .take(expected as u64 + 1)
        .read_to_string(&mut text)
        .map_err(|e| e.to_string())?;
    if text.len() != expected {
        return Err("Incorrect expanded metadata size".into());
    }
    if text.len() > 32768 {
        text.truncate(text.floor_char_boundary(32768));
        text.push_str("\n… XML preview limited to 32 KiB");
    }
    Ok(text)
}

fn dump(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut text = String::new();
    for (i, row) in bytes.chunks(16).take(64).enumerate() {
        let _ = write!(text, "{:04X}  ", i * 16);
        for byte in row {
            let _ = write!(text, "{byte:02X} ");
        }
        text.push('\n');
    }
    if bytes.len() > 1024 {
        text.push_str("… showing the first 1024 bytes");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    #[test]
    fn optional_blocks_decode_both_compressions_and_reject_size_lies() {
        let source = b"<metadata><vendor name=\"Pier\"/></metadata>";
        for (signature, at) in [(b"wOFF", 24), (b"wOF2", 28)] {
            let mut compressed = Vec::new();
            if at == 24 {
                let mut encoder =
                    flate2::write::ZlibEncoder::new(&mut compressed, flate2::Compression::fast());
                encoder.write_all(source).unwrap();
                encoder.finish().unwrap();
            } else {
                let mut encoder = brotli::CompressorWriter::new(&mut compressed, 4096, 4, 20);
                encoder.write_all(source).unwrap();
            }
            let mut data = vec![0; 48];
            data[..4].copy_from_slice(signature);
            for (i, v) in [48, compressed.len(), source.len(), 48 + compressed.len(), 3]
                .into_iter()
                .enumerate()
            {
                data[at + i * 4..at + i * 4 + 4].copy_from_slice(&(v as u32).to_be_bytes());
            }
            data.extend(compressed);
            data.extend([0, 0xab, 0xff]);
            let (mut data, fields) = unpack(data, "woff").unwrap();
            assert!(fields[1].1.contains("Pier"));
            assert!(fields[2].1.contains("00 AB FF"));
            data[at + 8..at + 12].fill(0xff);
            data[at + 12..at + 16].fill(0xff);
            let (_, fields) = unpack(data, "woff").unwrap();
            assert!(fields[1..].iter().all(|(_, v)| v.contains("Unavailable")));
        }
    }

    #[test]
    fn embedded_font_is_sliced_from_the_declared_tail_only() {
        let mut data = vec![0; 128];
        data[..4].copy_from_slice(&128u32.to_le_bytes());
        data[4..8].copy_from_slice(&16u32.to_le_bytes());
        data[8..12].copy_from_slice(&0x20001u32.to_le_bytes());
        data[34..36].copy_from_slice(b"LP");
        data[112..116].copy_from_slice(b"OTTO");
        assert_eq!(unpack(data.clone(), "eot").unwrap().0, &data[112..]);
        for flags in [4u32, 0x10000000] {
            data[12..16].copy_from_slice(&flags.to_le_bytes());
            assert!(eot(&data).is_err());
        }
        data[12..16].fill(0);
        data[4..8].fill(0xff);
        assert!(eot(&data).is_err());
    }
}
