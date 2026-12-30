//! Bounded document text extraction inside the disposable source reader.
mod html;
mod office;
use super::Prepared;
pub(super) const PART_LIMIT: usize = 512;
use std::io::Read;

pub(super) const TEXT_LIMIT: usize = 8 << 20;
const PARTIAL: &str =
    "partial: extraction/representation budget or unsupported visual/style content";
const BAD_CURSOR: &str = "Document cursor is outside extracted coverage";

impl Prepared {
    /// Charge queued parts and the current text against one reply budget.
    pub(super) fn remaining_document_bytes(&self) -> Result<usize, String> {
        let mut remaining = TEXT_LIMIT;
        if !self.document_parts.is_empty() {
            let count = self.document_parts.len();
            if self.modality != "text"
                || self.data.is_some()
                || self
                    .next
                    .is_none_or(|next| next == 0 || next.saturating_add(count) > PART_LIMIT)
            {
                return Err("Invalid document cursor batch".into());
            }
            for (location, text) in &self.document_parts {
                if location.len() > 2048 || text.len() > remaining {
                    return Err("Document parts exceed the staging budget".into());
                }
                remaining -= text.len();
            }
        }
        Ok(remaining)
    }

    pub(crate) fn take_document_part(&mut self) -> Option<Self> {
        let cursor = self.next?;
        let (location, text) = self.document_parts.pop()?;
        Some(Self {
            text,
            location,
            modality: "text".into(),
            coverage: self.coverage.clone(),
            next: (!self.document_parts.is_empty()).then_some(cursor + 1),
            document_parts: std::mem::take(&mut self.document_parts),
            ..Default::default()
        })
    }
}

pub(super) fn extract(file: &std::fs::File, kind: &str, cursor: usize) -> Result<Prepared, String> {
    match kind {
        "txt" => plain(file, cursor, false),
        "html" | "htm" | "xhtml" => plain(file, cursor, true),
        _ => office::extract(file, kind, cursor),
    }
}

fn plain(source: impl Read, cursor: usize, html: bool) -> Result<Prepared, String> {
    if cursor != 0 {
        return Err(BAD_CURSOR.into());
    }
    let mut bytes = Vec::new();
    source
        .take(TEXT_LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    let truncated = bytes.len() > TEXT_LIMIT;
    bytes.truncate(TEXT_LIMIT);
    let text = decode(bytes, truncated)?;
    if text.contains('\0') {
        return Err("Binary content is not searchable text".into());
    }
    let (text, partial) = if html {
        html::extract(&text)
    } else {
        (text, false)
    };
    Ok(prepared(text, "document text".into(), truncated || partial))
}

fn prepared(mut text: String, location: String, partial: bool) -> Prepared {
    // UTF-16 can expand when re-encoded as UTF-8.
    let partial = partial || text.len() > TEXT_LIMIT;
    text.truncate(text.floor_char_boundary(TEXT_LIMIT));
    Prepared {
        text,
        modality: "text".into(),
        location,
        coverage: if partial { PARTIAL } else { "complete" }.into(),
        ..Default::default()
    }
}

// Only a truncated input may end in an incomplete code point. All malformed
// sequences inside the retained prefix still fail, including lone surrogates.
fn decode(mut bytes: Vec<u8>, truncated: bool) -> Result<String, String> {
    match bytes.as_slice() {
        [0xff, 0xfe, 0, 0, data @ ..] => utf32(data, u32::from_le_bytes, truncated),
        [0, 0, 0xfe, 0xff, data @ ..] => utf32(data, u32::from_be_bytes, truncated),
        [0xff, 0xfe, data @ ..] => utf16(data, u16::from_le_bytes, truncated),
        [0xfe, 0xff, data @ ..] => utf16(data, u16::from_be_bytes, truncated),
        _ => {
            if bytes.starts_with(b"\xef\xbb\xbf") {
                bytes.drain(..3);
            }
            match String::from_utf8(bytes) {
                Ok(text) => Ok(text),
                Err(e) if truncated && e.utf8_error().error_len().is_none() => {
                    let end = e.utf8_error().valid_up_to();
                    let mut bytes = e.into_bytes();
                    bytes.truncate(end);
                    String::from_utf8(bytes).map_err(|e| e.to_string())
                }
                Err(e) => Err(e.to_string()),
            }
        }
    }
}

fn utf16(data: &[u8], unit: fn([u8; 2]) -> u16, truncated: bool) -> Result<String, String> {
    let (mut words, tail) = data.as_chunks::<2>();
    if !truncated && !tail.is_empty() {
        return Err("Incomplete UTF-16 code unit".into());
    }
    if truncated
        && let Some((last, rest)) = words.split_last()
        && (0xd800..=0xdbff).contains(&unit(*last))
    {
        words = rest;
    }
    char::decode_utf16(words.iter().copied().map(unit))
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())
}

fn utf32(data: &[u8], unit: fn([u8; 4]) -> u32, truncated: bool) -> Result<String, String> {
    let (words, tail) = data.as_chunks::<4>();
    if !truncated && !tail.is_empty() {
        return Err("Incomplete UTF-32 code unit".into());
    }
    words
        .iter()
        .map(|word| char::try_from(unit(*word)).map_err(|e| e.to_string()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_preserves_unicode_and_line_breaks_in_both_byte_orders() {
        let text = "Résumé 🦇\r\nLine two";
        let marked = format!("\u{feff}{text}");
        for data in [
            text.as_bytes().to_owned(),
            marked.as_bytes().to_owned(),
            marked.encode_utf16().flat_map(u16::to_le_bytes).collect(),
            marked.encode_utf16().flat_map(u16::to_be_bytes).collect(),
            marked
                .chars()
                .map(u32::from)
                .flat_map(u32::to_le_bytes)
                .collect(),
            marked
                .chars()
                .map(u32::from)
                .flat_map(u32::to_be_bytes)
                .collect(),
        ] {
            let part = plain(data.as_slice(), 0, false).unwrap();
            assert_eq!(part.text, text);
            assert_eq!(part.location, "document text");
            assert_eq!(part.modality, "text");
            assert_eq!(part.coverage, "complete");
            assert!(part.next.is_none() && part.data.is_none());
        }
        assert!(plain(text.as_bytes(), 1, false).is_err());
    }

    #[test]
    fn reject_binary_content_and_invalid_encodings_even_after_a_bom() {
        for bytes in [
            b"binary\0text".as_slice(),
            b"\xff",
            b"\xf0\x90",
            b"\xfe\xff\x00a\0\0",
            b"\xff\xfe\x00\xd8",
            b"\xfe\xff\x01",
            b"\0\0\xfe\xff\x00\x11\0\0",
            b"\xff\xfe\0\0a",
        ] {
            assert!(plain(bytes, 0, false).is_err());
        }
        assert!(decode(b"\xffa".to_vec(), true).is_err());
        assert_eq!(decode(b"\xff\xfe\x00\xd8".to_vec(), true).unwrap(), "");
    }

    #[test]
    fn limit_applies_to_both_input_bytes_and_decoded_utf8() {
        let mut bytes = vec![b'a'; TEXT_LIMIT - 1];
        bytes.extend("é".as_bytes());
        let part = plain(bytes.as_slice(), 0, false).unwrap();
        assert_eq!(part.text.len(), TEXT_LIMIT - 1);
        assert_eq!(part.coverage, PARTIAL);
        let bytes = [0xff, 0xfe]
            .into_iter()
            .chain(
                "漢"
                    .encode_utf16()
                    .flat_map(u16::to_le_bytes)
                    .cycle()
                    .take(TEXT_LIMIT - 2),
            )
            .collect::<Vec<_>>();
        let part = plain(bytes.as_slice(), 0, false).unwrap();
        assert_eq!(part.text.len(), TEXT_LIMIT / 3 * 3);
        assert!(part.text.ends_with('漢'));
        assert_eq!(part.coverage, PARTIAL);
    }
}
