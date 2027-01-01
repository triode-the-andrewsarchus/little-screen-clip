//! Dense Level 5 numeric matrices. Read only a small header of each compressed
//! variable to build the catalog, then inflate the selected variable alone.
//! Sparse matrices, objects and HDF5-based workspaces use the isolated reader.
use super::{AtomicBool, Dataset, Kind, Ordering, Packet, Plane, Slice, count, select};
use flate2::{Decompress, FlushDecompress};
use std::{borrow::Cow, collections::HashSet};

const MATRIX: u32 = 14;
const COMPRESSED: u32 = 15;
const HEADER: usize = 1024;

#[derive(Clone, Copy)]
struct Endian {
    little: bool,
}

impl Endian {
    fn word(self, bytes: &[u8]) -> Option<u32> {
        let word = *bytes.first_chunk()?;
        Some(if self.little {
            u32::from_le_bytes(word)
        } else {
            u32::from_be_bytes(word)
        })
    }

    fn element<'a>(self, input: &mut &'a [u8]) -> Option<(u32, &'a [u8])> {
        let (tag, rest) = input.split_at_checked(8)?;
        let kind = self.word(tag)?;
        let small = (kind >> 16) as usize;
        if small != 0 {
            *input = rest;
            return Some((kind & 0xffff, tag[4..].get(..small)?));
        }
        let size = self.word(&tag[4..])? as usize;
        // Compressed elements are the exception to eight-byte padding.
        let span = if kind == COMPRESSED {
            size
        } else {
            size.checked_next_multiple_of(8)?
        };
        let (body, tail) = rest.split_at_checked(span)?;
        *input = tail;
        Some((kind, &body[..size]))
    }

    fn compressed_header<'a>(
        self,
        raw: &[u8],
        prefix: &'a mut [u8; HEADER],
    ) -> Option<(&'a [u8], usize)> {
        let mut decoder = Decompress::new(true);
        decoder
            .decompress(raw, prefix, FlushDecompress::None)
            .ok()?;
        let data = &prefix[..decoder.total_out() as usize];
        if self.word(data)? != MATRIX {
            return None;
        }
        let len = self.word(data.get(4..)?)? as usize;
        Some((data.get(8..)?, len.checked_add(8)?))
    }

    fn shape(self, body: &mut &[u8]) -> Option<Vec<usize>> {
        let (5, dimensions) = self.element(body)? else {
            return None;
        };
        let (words, remainder) = dimensions.as_chunks::<4>();
        if !(2..=32).contains(&words.len()) || !remainder.is_empty() {
            return None;
        }
        let shape = words
            .iter()
            .map(|n| usize::try_from(self.word(n)?).ok())
            .collect::<Option<Vec<_>>>()?;
        if shape.iter().any(|&n| n > i32::MAX as usize) {
            return None;
        }
        Some(shape)
    }
}

fn dataset(flags: u32, name: String, mut shape: Vec<usize>) -> Option<Dataset> {
    let class = flags & 0xff;
    let mut string_bytes = None;
    let dtype = match class {
        4 => {
            // SciPy reports each final-axis string as one character field.
            // The collapsed axis still occupies UTF-16 units in MATLAB.
            string_bytes = Some((shape.pop()? as u64).checked_mul(2)?);
            "char"
        }
        6..=15 if flags & 0x200 != 0 => "logical",
        6..=15 => [
            "double", "single", "int8", "uint8", "int16", "uint16", "int32", "uint32", "int64",
            "uint64",
        ][(class - 6) as usize],
        _ => return None,
    };
    let numeric = class != 4 && !shape.contains(&0) && count(&shape)? <= 16_777_216;
    Some(Dataset {
        name,
        shape,
        dtype: if flags & 0x800 != 0 {
            format!("complex {dtype}")
        } else {
            dtype.into()
        },
        numeric,
        string_bytes,
        ..Default::default()
    })
}

struct Variable<'a> {
    raw: &'a [u8],
    inflated: Option<usize>,
    start: usize,
    complex: bool,
}

impl<'a> Variable<'a> {
    fn inspect(kind: u32, raw: &'a [u8], endian: Endian) -> Option<(Dataset, Self)> {
        let mut prefix = [0; HEADER];
        let (header, inflated) = match kind {
            MATRIX => (raw, None),
            COMPRESSED => {
                let (body, size) = endian.compressed_header(raw, &mut prefix)?;
                (body, Some(size))
            }
            _ => return None,
        };
        let mut body = header;
        let (6, flags) = endian.element(&mut body)? else {
            return None;
        };
        let flags = endian.word(flags)?;
        let shape = endian.shape(&mut body)?;
        let (1, name) = endian.element(&mut body)? else {
            return None;
        };
        if name.is_empty() || name.len() > 500 {
            return None;
        }
        let name = std::str::from_utf8(name).ok()?.to_owned();
        let mut field = dataset(flags, name, shape)?;
        field.compression = if inflated.is_some() { "Zlib" } else { "None" }.into();
        let variable = Self {
            raw,
            inflated,
            start: header.len() - body.len(),
            complex: flags & 0x800 != 0,
        };
        Some((field, variable))
    }

    fn data(&self) -> Option<Cow<'a, [u8]>> {
        let Some(len) = self.inflated else {
            return Some(Cow::Borrowed(self.raw));
        };
        super::inflate(self.raw, len).map(Cow::Owned)
    }

    fn sample(
        &self,
        shape: &[usize],
        slice: &Slice,
        endian: Endian,
        cancel: &AtomicBool,
    ) -> Option<Plane> {
        let little = endian.little;
        let data = self.data()?;
        let mut body = data.get(self.start + if self.inflated.is_some() { 8 } else { 0 }..)?;
        let len = count(shape)?;
        let (kind, real) = component(&mut body, endian, len)?;
        let imaginary = if self.complex {
            Some(component(&mut body, endian, len)?)
        } else {
            None
        };
        if !body.is_empty() {
            return None;
        }
        let mut plane = slice.plane(cancel, |index| {
            // A MATLAB matrix is column-major, including its leading slice axes.
            let offset = index.iter().zip(shape).rev().fold(0, |p, (i, n)| p * n + i);
            let value = kind.value(real, offset, little)?;
            if let Some((kind, parts)) = imaginary {
                return Some(value.hypot(kind.value(parts, offset, little)?));
            }
            Some(value)
        })?;
        plane.magnitude = self.complex;
        Some(plane)
    }
}

fn component<'a>(input: &mut &'a [u8], endian: Endian, size: usize) -> Option<(Kind, &'a [u8])> {
    let (tag, bytes) = endian.element(input)?;
    let kind = match tag {
        1 => Kind::I8,
        2 => Kind::U8,
        3 => Kind::I16,
        4 => Kind::U16,
        5 => Kind::I32,
        6 => Kind::U32,
        7 => Kind::F32,
        9 => Kind::F64,
        12 => Kind::I64,
        13 => Kind::U64,
        _ => return None,
    };
    (bytes.len() == size.checked_mul(kind.size())?).then_some((kind, bytes))
}

pub(super) fn read(
    bytes: &[u8],
    selection: Option<(usize, &[usize])>,
    cancel: &AtomicBool,
) -> Option<Packet> {
    let (header, mut rest) = bytes.split_at_checked(128)?;
    let little = match &header[124..] {
        b"\0\x01IM" => true,
        b"\x01\0MI" => false,
        _ => return None,
    };
    let endian = Endian { little };
    let mut entries = Vec::new();
    let mut names = HashSet::new();
    while !rest.is_empty() {
        if entries.len() == 512 || cancel.load(Ordering::Relaxed) {
            return None;
        }
        let (tag, data) = endian.element(&mut rest)?;
        let field = Variable::inspect(tag, data, endian)?;
        if !names.insert(field.0.name.clone()) {
            return None;
        }
        entries.push(field);
    }
    let (mut packet, selected) = select(entries, selection)?;
    let Some(super::Selection {
        source: var,
        slice,
        row,
    }) = selected
    else {
        return Some(packet);
    };
    packet.title = "MATLAB Level 5".into();
    packet.info = format!(
        "{} · {} endian",
        String::from_utf8_lossy(&header[..116])
            .trim_end_matches('\0')
            .trim(),
        if little { "little" } else { "big" }
    );
    let plane = var.sample(&packet.items[row].shape, &slice, endian, cancel)?;
    if plane.magnitude {
        packet.items[row].detail = "Complex values shown as magnitude".into();
    }
    packet.plane = Some(plane);
    Some(packet)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn big_endian_complex_matrix_handles_short_name_and_column_order() {
        let mut file = vec![0; 124];
        file.extend(b"\x01\0MI");
        for word in [
            MATRIX,
            88,
            6,
            8,
            0x807,
            0,
            5,
            8,
            2,
            2,
            (1 << 16) | 1,
            u32::from(b'x') << 24,
            7,
            16,
            3f32.to_bits(),
            5f32.to_bits(),
            8f32.to_bits(),
            f32::NAN.to_bits(),
            7,
            16,
            4f32.to_bits(),
            12f32.to_bits(),
            15f32.to_bits(),
            0,
        ] {
            file.extend(word.to_be_bytes());
        }
        let token = AtomicBool::new(false);
        let packet = read(&file, Some((0, &[])), &token).unwrap();
        assert_eq!(packet.items[0].name, "x");
        assert_eq!(packet.items[0].payload_bytes(), Some(32));
        let plane = packet.plane.unwrap();
        assert!(plane.magnitude);
        assert_eq!(plane.values, [Some(5.), Some(17.), Some(13.), None]);
        for end in 0..file.len() {
            assert!(read(&file[..end], Some((0, &[])), &token).is_none());
        }
    }

    #[test]
    fn truncated_compression_and_inconsistent_column_sizes_decline() {
        let little = Endian { little: true };
        assert!(Variable::inspect(COMPRESSED, &[0; 8], little).is_none());
        let mut bad = b"\x01\0\0\0\x01\0\0\0\0\0\0\0\0\0\0\0".as_slice();
        assert!(component(&mut bad, little, 2).is_none());
        let mut bad = b"\x01\0\x05\0\0\0\0\0".as_slice();
        assert!(little.element(&mut bad).is_none());
    }
}
