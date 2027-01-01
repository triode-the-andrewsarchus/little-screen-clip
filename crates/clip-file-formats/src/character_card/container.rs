//! PNG and WebP use different chunk framing. Skip over pixel data, which can
//! precede the metadata, without allocating or decoding a second raster.
use super::Parsed;
use base64::prelude::*;
use flate2::read::ZlibDecoder;
use std::{
    io::{Read, Seek, SeekFrom},
    sync::atomic::{AtomicBool, Ordering},
};

const METADATA_BYTES: usize = 2 * 1024 * 1024;
const MAX_TEXT: usize = 1024 * 1024;
const MAX_CHUNKS: usize = 4096;

enum Format {
    Png,
    WebP { remaining: u64 },
}

struct Chunk {
    kind: [u8; 4],
    len: usize,
    trailer: usize,
    metadata: bool,
}

impl Format {
    fn detect(input: &mut impl Read) -> Option<Self> {
        let mut signature = [0; 8];
        input.read_exact(&mut signature).ok()?;
        if &signature == b"\x89PNG\r\n\x1a\n" {
            return Some(Self::Png);
        }
        let [b'R', b'I', b'F', b'F', a, b, c, d] = signature else {
            return None;
        };
        let mut magic = [0; 4];
        input.read_exact(&mut magic).ok()?;
        let remaining = u32::from_le_bytes([a, b, c, d]).checked_sub(4)?;
        (magic == *b"WEBP").then_some(Self::WebP {
            remaining: remaining.into(),
        })
    }

    fn chunk(&mut self, input: &mut impl Read) -> Option<Chunk> {
        let mut header = [0; 8];
        input.read_exact(&mut header).ok()?;
        let [a, b, c, d, e, f, g, h] = header;
        let first = [a, b, c, d];
        let second = [e, f, g, h];
        match self {
            Self::Png if &second == b"IEND" => None,
            Self::Png => Some(Chunk {
                kind: second,
                len: u32::from_be_bytes(first) as usize,
                trailer: 4,
                metadata: matches!(&second, b"tEXt" | b"iTXt" | b"zTXt"),
            }),
            Self::WebP { remaining } => {
                let len = u32::from_le_bytes(second) as usize;
                // RIFF pads odd chunk lengths, and its size excludes the initial 8 bytes.
                *remaining = remaining.checked_sub(8 + len as u64 + (len % 2) as u64)?;
                Some(Chunk {
                    kind: first,
                    len,
                    trailer: len % 2,
                    metadata: &first == b"EXIF",
                })
            }
        }
    }
}

pub(super) fn read(input: &mut (impl Read + Seek), cancelled: &AtomicBool) -> Option<Parsed> {
    scan(input, cancelled, None)
}

pub(super) fn scan(
    input: &mut (impl Read + Seek),
    cancelled: &AtomicBool,
    mut graph: Option<&mut Option<crate::workflow::Graph>>,
) -> Option<Parsed> {
    // Keep the card probe's candidate budget independent from workflow chunks.
    let mut graphs_left = 8;
    extract(input, cancelled, |kind, buf, candidates| {
        if &kind == b"EXIF" {
            return webp(buf).map(|card| (true, card));
        }
        if graphs_left > 0
            && let Some(slot) = graph.as_deref_mut()
            && let Some((key, payload)) =
                png_text(kind, buf, &mut graphs_left, &[b"workflow", b"prompt"])
        {
            let layout = key.eq_ignore_ascii_case(b"workflow");
            if (layout || slot.is_none())
                && let Some(parsed) = crate::workflow::Graph::parse(&payload)
            {
                *slot = Some(parsed);
                if layout {
                    graphs_left = 0;
                }
            }
            return None;
        }
        let (keyword, payload) = png_text(kind, buf, candidates, &[b"chara", b"ccv3"])?;
        let v3 = keyword.eq_ignore_ascii_case(b"ccv3");
        let card = parse_payload(&payload)?;
        (!v3 || card.spec == "CCv3").then_some((v3, card))
    })
}

/// Reuse the bounded PNG metadata walk, CRC validation and decompression
/// without materializing a raster. Only return the named text field.
pub fn png_text_field(
    input: &mut (impl Read + Seek),
    keyword: &[u8],
    cancel: &AtomicBool,
) -> Option<Vec<u8>> {
    extract(input, cancel, |kind, buf, left| {
        if !matches!(&kind, b"tEXt" | b"iTXt" | b"zTXt") {
            return None;
        }
        let (_, payload) = png_text(kind, buf, left, &[keyword])?;
        Some((true, payload))
    })
}

fn extract<T>(
    input: &mut (impl Read + Seek),
    cancelled: &AtomicBool,
    mut parse: impl FnMut([u8; 4], &[u8], &mut usize) -> Option<(bool, T)>,
) -> Option<T> {
    let mut format = Format::detect(input)?;
    let mut remaining = METADATA_BYTES;
    let mut candidates = 8usize;
    let mut backup = None;
    for _ in 0..MAX_CHUNKS {
        if cancelled.load(Ordering::Relaxed) {
            return None;
        }
        if candidates == 0 {
            break;
        }
        let Some(Chunk {
            kind,
            len,
            trailer,
            metadata,
        }) = format.chunk(input)
        else {
            break;
        };
        if !metadata || len > remaining {
            input
                .seek(SeekFrom::Current(len as i64 + trailer as i64))
                .ok()?;
            continue;
        }
        remaining -= len;
        let mut buf = vec![0; len + trailer];
        input.read_exact(&mut buf).ok()?;
        if matches!(format, Format::WebP { .. }) {
            return parse(kind, &buf[..len], &mut candidates).map(|p| p.1);
        }
        if let Some((preferred, card)) = parse(kind, &buf, &mut candidates) {
            // Prefer the richest metadata over a legacy fallback.
            if preferred {
                return Some(card);
            }
            backup = Some(card);
        }
    }
    backup
}

fn png_text<'a>(
    kind: [u8; 4],
    buf: &'a [u8],
    candidates: &mut usize,
    keys: &[&[u8]],
) -> Option<(&'a [u8], Vec<u8>)> {
    let (chunk, crc) = buf.split_at(buf.len() - 4);
    let (keyword, raw) = split_nul(chunk)?;
    if !keys.iter().any(|key| keyword.eq_ignore_ascii_case(key)) {
        return None;
    }
    *candidates -= 1;
    let mut hash = crc32fast::Hasher::new();
    hash.update(&kind);
    hash.update(chunk);
    if hash.finalize().to_be_bytes() != crc {
        return None;
    }
    let (compressed, bytes) = match (&kind, raw) {
        (b"tEXt", data) => (false, data),
        (b"zTXt", [0, data @ ..]) => (true, data),
        (b"iTXt", [flag @ 0..=1, 0, rest @ ..]) => (*flag == 1, split_nul(split_nul(rest)?.1)?.1),
        _ => return None,
    };
    let mut inflated = Vec::new();
    let payload = if compressed {
        ZlibDecoder::new(bytes)
            .take(METADATA_BYTES as u64 + 1)
            .read_to_end(&mut inflated)
            .ok()?;
        if inflated.len() > METADATA_BYTES {
            return None;
        }
        inflated
    } else {
        bytes.to_vec()
    };
    Some((keyword, payload))
}

fn split_nul(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let n = bytes.iter().position(|&b| b == 0)?;
    Some((&bytes[..n], &bytes[n + 1..]))
}

fn parse_payload(bytes: &[u8]) -> Option<Parsed> {
    let raw = std::str::from_utf8(bytes)
        .ok()?
        .trim_matches('\0')
        .trim()
        .trim_start_matches('\u{feff}');
    let source = if raw.starts_with('{') {
        raw.to_string()
    } else {
        let data = if raw.starts_with("123,") {
            // Some legacy WebP exporters serialized a Uint8Array as decimal CSV.
            raw.split(',')
                .map(|s| s.trim().parse::<u8>())
                .collect::<Result<Vec<_>, _>>()
                .ok()?
        } else {
            let encoded: Vec<_> = raw.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
            BASE64_STANDARD
                .decode(&encoded)
                .or_else(|_| BASE64_STANDARD_NO_PAD.decode(&encoded))
                .ok()?
        };
        String::from_utf8(data).ok()?
    };
    if source.len() > MAX_TEXT {
        return None;
    }
    Parsed::parse(source)
}

fn webp(bytes: &[u8]) -> Option<Parsed> {
    let tiff = bytes.strip_prefix(b"Exif\0\0").unwrap_or(bytes);
    let exif = exif::Reader::new().read_raw(tiff.to_vec()).ok()?;
    [exif::Tag::UserComment, exif::Tag::ImageDescription]
        .into_iter()
        .find_map(|tag| {
            let field = exif.get_field(tag, exif::In::PRIMARY)?;
            match &field.value {
                exif::Value::Undefined(data, _) | exif::Value::Byte(data) => {
                    comment(data, tiff.starts_with(b"II"))
                }
                exif::Value::Ascii(values) => comment(values.first()?, tiff.starts_with(b"II")),
                _ => None,
            }
        })
}

fn comment(bytes: &[u8], little: bool) -> Option<Parsed> {
    if let Some(data) = bytes.strip_prefix(b"UNICODE\0") {
        let little = match data.get(..2) {
            Some(b"\xff\xfe") => true,
            Some(b"\xfe\xff") => false,
            _ => little,
        };
        let units = data.as_chunks::<2>().0.iter().map(|&p| {
            if little {
                u16::from_le_bytes(p)
            } else {
                u16::from_be_bytes(p)
            }
        });
        let text = String::from_utf16(&units.collect::<Vec<_>>()).ok()?;
        return parse_payload(text.as_bytes());
    }
    let data = bytes.strip_prefix(b"ASCII\0\0\0").unwrap_or(bytes);
    parse_payload(data)
}
