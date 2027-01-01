//! Encapsulated pixel data is a sequence of fragments. A frame may span
//! more than one item. Offsets start at the first item after the offset table.
use super::{
    File,
    header::Syntax,
    image::{Color, FRAME_LIMIT, Image},
};
use std::os::unix::fs::FileExt;

const LIMIT: usize = 16384;
const ITEM: [u8; 4] = [0xfe, 0xff, 0, 0xe0];
const END: [u8; 4] = [0xfe, 0xff, 0xdd, 0xe0];

struct Fragment {
    at: u64,
    len: usize,
    // Big endian OW is stored as words, even if pixels are only one byte.
    // An odd-sized frame can share its boundary word with the adjacent one.
    skip: Option<usize>,
}

impl Fragment {
    fn native(at: u64, offset: usize, len: usize, words: bool) -> Self {
        let skip = words.then_some(offset % 2);
        let pad = skip.unwrap_or_default();
        Self {
            at: at + (offset - pad) as u64,
            len: if words {
                (len + pad).next_multiple_of(2)
            } else {
                len
            },
            skip,
        }
    }
}

pub(super) struct Frames {
    pieces: Vec<Fragment>,
    first: Vec<usize>,
}

impl Frames {
    pub fn read(file: &File, im: &Image) -> Result<Self, String> {
        if im.compressed() {
            Self::encapsulated(file, im)
        } else {
            Self::native(file, im)
        }
    }

    fn native(file: &File, im: &Image) -> Result<Self, String> {
        let fmt = im.format;
        let offset = im.a.offset;
        let length = u64::from(im.a.length);
        let len = file.metadata().map_err(|e| e.to_string())?.len();
        let components = if fmt.color == Color::Packed422 {
            2
        } else {
            fmt.components()
        };
        let n = fmt.len() * components * fmt.kind.size();
        let required = if fmt.packed {
            (n * im.frames).div_ceil(8)
        } else {
            n * im.frames
        };
        let words = im.a.syntax == Syntax::Big
            && im.a.pixel_vr == dicom_core::header::VR::OW
            && fmt.kind.size() == 1;
        let required = if words {
            required.next_multiple_of(2)
        } else {
            required
        };
        if im.a.length == u32::MAX || length < required as u64 || offset + length > len {
            return Err("Truncated or invalid DICOM pixel buffer".into());
        }
        if fmt.packed && fmt.rgb() {
            return Err("Unknown binary color data".into());
        }
        let pieces = (0..im.frames)
            .map(|i| {
                let start = n * i;
                let (offset_bytes, len) = if fmt.packed {
                    (start / 8, (start % 8 + n).div_ceil(8))
                } else {
                    (start, n)
                };
                Fragment::native(offset, offset_bytes, len, words)
            })
            .collect();
        Ok(Self {
            pieces,
            first: (0..=im.frames).collect(),
        })
    }

    fn encapsulated(file: &File, im: &Image) -> Result<Self, String> {
        if im.a.length != u32::MAX || im.frames > LIMIT || im.format.packed {
            return Err("Invalid encapsulated DICOM frames".into());
        }
        let mut cursor = im.a.offset;
        let (tag, n) = item(file, cursor)?;
        if tag != ITEM || n != 0 && n != im.frames * 4 {
            return Err("Invalid DICOM offset table".into());
        }
        let mut table = vec![0; n];
        file.read_exact_at(&mut table, cursor + 8)
            .map_err(|e| e.to_string())?;
        cursor += 8 + n as u64;
        Self::fragments(file, cursor, &table, im.frames)
    }

    fn fragments(
        file: &File,
        mut cursor: u64,
        table: &[u8],
        frames: usize,
    ) -> Result<Self, String> {
        let start = cursor;
        let mut offsets = table
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| u64::from(u32::from_le_bytes(*b)))
            .peekable();
        let mut pieces = Vec::new();
        let mut first = Vec::new();
        loop {
            let (tag, len) = item(file, cursor)?;
            if tag == END && len == 0 {
                break;
            }
            if tag != ITEM || len == 0 || len > FRAME_LIMIT || pieces.len() >= LIMIT {
                return Err("Invalid or excessive DICOM fragments".into());
            }
            if offsets.next_if_eq(&(cursor - start)).is_some() {
                first.push(pieces.len());
            }
            pieces.push(Fragment {
                at: cursor + 8,
                len,
                skip: None,
            });
            cursor += 8 + len as u64;
        }
        if table.is_empty() {
            first = if frames == 1 {
                vec![0]
            } else {
                (0..pieces.len()).collect()
            };
        }
        if pieces.is_empty() || first.len() != frames || first.first() != Some(&0) {
            return Err("Ambiguous DICOM frame boundaries".into());
        }
        first.push(pieces.len());
        Ok(Self { pieces, first })
    }

    pub fn frame(&self, file: &File, image: &Image, index: usize) -> Result<Vec<u8>, String> {
        let [start, end] = *self
            .first
            .get(index..)
            .and_then(|s| s.first_chunk::<2>())
            .ok_or("Missing DICOM frame")?;
        let mut data = vec![];
        for part in &self.pieces[start..end] {
            let len = data.len();
            if len + part.len > FRAME_LIMIT {
                return Err("Oversized DICOM frame".into());
            }
            data.resize(len + part.len, 0);
            file.read_exact_at(&mut data[len..], part.at)
                .map_err(|e| e.to_string())?;
            if let Some(skip) = part.skip {
                for word in data.as_chunks_mut::<2>().0 {
                    word.swap(0, 1);
                }
                data.drain(..skip);
            }
        }
        let fmt = image.format;
        let n = fmt.len();
        let bytes = match image.a.syntax {
            Syntax::Rle => super::rle::decode(&data, fmt)?,
            Syntax::Jpeg => super::jpeg::decode(&data, fmt)?,
            Syntax::JpegLs => super::jpeg::ls(&data, fmt)?,
            Syntax::Jpeg2000 => super::jpeg::wavelet(&data, fmt)?,
            _ if fmt.packed => {
                let bit = (n * index) % 8;
                (bit..bit + n)
                    .map(|i| (data[i / 8] >> (i % 8)) & 1)
                    .collect()
            }
            _ => data,
        };
        Ok(bytes)
    }
}

fn item(file: &File, offset: u64) -> Result<([u8; 4], usize), String> {
    let mut header = [0; 8];
    file.read_exact_at(&mut header, offset)
        .map_err(|e| e.to_string())?;
    let [a, b, c, d, x, y, z, w] = header;
    Ok(([a, b, c, d], u32::from_le_bytes([x, y, z, w]) as usize))
}
