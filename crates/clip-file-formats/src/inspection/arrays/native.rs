//! Small dense arrays on a pinned regular file. Decline the entire packet on
//! unsupported types, layouts or metadata so row indices, units and slice
//! semantics always come from one reader. The specialist reader handles the rest.
mod grib;
mod matlab;
mod netcdf;
pub(super) mod numpy;
mod zarr;

use super::{AtomicBool, Dataset, EDGE, File, Ordering, Packet, Plane};
use std::os::unix::fs::FileExt;

const MAX_INPUT: usize = 16 << 20;
const MAX_DECODED: usize = 32 << 20;

pub(super) fn read(
    file: &File,
    ext: &str,
    row: usize,
    fixed: &[usize],
    mode: &str,
    cancel: &AtomicBool,
) -> Option<Packet> {
    if !matches!(
        ext,
        "mat" | "nc" | "nc4" | "zarr" | "grib" | "grb" | "grib2" | "grb2"
    ) || cancel.load(Ordering::Relaxed)
    {
        return None;
    }
    let n = usize::try_from(file.metadata().ok()?.len()).ok()?;
    let mut magic = [0; 8];
    file.read_exact_at(&mut magic, 0).ok()?;
    if n > MAX_INPUT || magic == *b"\x89HDF\r\n\x1a\n" || (ext == "mat" && magic == *b"MATLAB 7") {
        return None;
    }
    // Positional reads leave the shared descriptor untouched for concurrent
    // slice requests and for a fallback after a partially understood header.
    let mut bytes = vec![0; n];
    for (i, block) in bytes.chunks_mut(1 << 20).enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        file.read_exact_at(block, (i as u64) << 20).ok()?;
    }
    let selection = (mode != "catalog").then_some((row, fixed));
    match ext {
        "grib" | "grb" | "grib2" | "grb2" => grib::read(&bytes, selection, cancel),
        "mat" => matlab::read(&bytes, selection, cancel),
        "zarr" => zarr::read(&bytes, row, fixed, mode, cancel),
        _ => netcdf::read(&bytes, selection, cancel),
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::inspection) enum Kind {
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    I64,
    U64,
    F32,
    F64,
}

pub(super) const TYPES: [(Kind, &str, &str); 10] = [
    (Kind::I8, "i1", "int8"),
    (Kind::U8, "u1", "uint8"),
    (Kind::I16, "i2", "int16"),
    (Kind::U16, "u2", "uint16"),
    (Kind::I32, "i4", "int32"),
    (Kind::U32, "u4", "uint32"),
    (Kind::I64, "i8", "int64"),
    (Kind::U64, "u8", "uint64"),
    (Kind::F32, "f4", "float32"),
    (Kind::F64, "f8", "float64"),
];

impl Kind {
    pub(in crate::inspection) fn size(self) -> usize {
        match self {
            Self::I8 | Self::U8 => 1,
            Self::I16 | Self::U16 => 2,
            Self::I32 | Self::U32 | Self::F32 => 4,
            Self::I64 | Self::U64 | Self::F64 => 8,
        }
    }

    pub(in crate::inspection) fn value(
        self,
        data: &[u8],
        index: usize,
        little: bool,
    ) -> Option<f64> {
        let size = self.size();
        let bytes = data.get(index.checked_mul(size)?..)?.get(..size)?;
        let mut buf = [0; 8];
        buf[..size].copy_from_slice(bytes);
        if !little {
            buf[..size].reverse();
        }
        let raw = u64::from_le_bytes(buf);
        Some(match self {
            Self::I8 => raw as i8 as f64,
            Self::I16 => raw as i16 as f64,
            Self::I32 => raw as i32 as f64,
            Self::I64 => raw as i64 as f64,
            Self::U8 | Self::U16 | Self::U32 | Self::U64 => raw as f64,
            Self::F32 => f32::from_bits(raw as u32) as f64,
            Self::F64 => f64::from_bits(raw),
        })
    }
}

// A compressed member must end at the declared length, including its
// checksum. An extra output byte distinguishes overflow from a full buffer.
fn inflate(bytes: &[u8], len: usize) -> Option<Vec<u8>> {
    use flate2::{Decompress, FlushDecompress, Status};
    if len > MAX_DECODED {
        return None;
    }
    let mut output = vec![0; len + 1];
    let mut decoder = Decompress::new(true);
    let status = decoder
        .decompress(bytes, &mut output, FlushDecompress::Finish)
        .ok()?;
    if status != Status::StreamEnd
        || decoder.total_in() != bytes.len() as u64
        || decoder.total_out() != len as u64
    {
        return None;
    }
    output.truncate(len);
    Some(output)
}

fn count(shape: &[usize]) -> Option<usize> {
    shape.iter().copied().try_fold(1usize, usize::checked_mul)
}

// Row-major and Fortran-order offsets for a validated shape or chunk.
// Callers check the product and indices before walking a plane.
fn flat_index(
    shape: &[usize],
    column_major: bool,
    mut coordinate: impl FnMut(usize) -> usize,
) -> usize {
    let mut offset = 0;
    for step in 0..shape.len() {
        let axis = if column_major {
            shape.len() - step - 1
        } else {
            step
        };
        offset = offset * shape[axis] + coordinate(axis);
    }
    offset
}

// Match the helper's stable ordering, preferring plottable fields over axes.
// A catalog request needs neither a numeric field nor a valid slice.
struct Selection<T> {
    source: T,
    slice: Slice,
    row: usize,
}

fn select<T>(
    mut entries: Vec<(Dataset, T)>,
    selection: Option<(usize, &[usize])>,
) -> Option<(Packet, Option<Selection<T>>)> {
    entries.sort_by_key(|(d, _)| (!d.numeric, d.shape.len() < 2));
    let (items, sources): (Vec<_>, Vec<_>) = entries.into_iter().unzip();
    let selected = if let Some((row, fixed)) = selection {
        let dataset = items.get(row).filter(|d| d.numeric)?;
        Some(Selection {
            row,
            source: sources.into_iter().nth(row)?,
            slice: Slice::new(&dataset.shape, fixed)?,
        })
    } else {
        None
    };
    Some((
        Packet {
            items,
            ..Default::default()
        },
        selected,
    ))
}

struct Slice {
    origin: Vec<usize>,
    width: usize,
    height: usize,
    dx: usize,
    dy: usize,
}

impl Slice {
    fn new(shape: &[usize], fixed: &[usize]) -> Option<Self> {
        let axes = shape.len().saturating_sub(2);
        if shape.len() > 32
            || shape.contains(&0)
            || (!fixed.is_empty() && fixed.len() != axes)
            || fixed.iter().zip(shape).any(|(i, n)| i >= n)
        {
            return None;
        }
        let mut origin = fixed.to_vec();
        origin.resize(shape.len(), 0);
        let mut last = shape.iter().copied().rev();
        let axis = |n: usize| {
            let step = n.div_ceil(EDGE);
            (n.div_ceil(step), step)
        };
        let (width, dx) = axis(last.next().unwrap_or(1));
        let (height, dy) = axis(last.next().unwrap_or(1));
        Some(Self {
            origin,
            width,
            height,
            dx,
            dy,
        })
    }

    fn plane(
        &self,
        cancel: &AtomicBool,
        mut value: impl FnMut(&[usize]) -> Option<f64>,
    ) -> Option<Plane> {
        let mut values = Vec::with_capacity(self.width * self.height);
        self.visit(cancel, |index| {
            let sample = value(index)?;
            values.push(sample.is_finite().then_some(sample));
            Some(())
        })?;
        Some(Plane {
            width: self.width,
            height: self.height,
            values,
            ..Default::default()
        })
    }

    fn visit(
        &self,
        cancel: &AtomicBool,
        mut visit: impl FnMut(&[usize]) -> Option<()>,
    ) -> Option<()> {
        let mut index = self.origin.clone();
        for y in 0..self.height {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            if let [.., row, _] = &mut index[..] {
                *row = y * self.dy;
            }
            for x in 0..self.width {
                if let Some(col) = index.last_mut() {
                    *col = x * self.dx;
                }
                visit(&index)?;
            }
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scalar_vector_and_strided_slices_preserve_missing_samples() {
        let cancel = AtomicBool::new(false);
        let scalar = Slice::new(&[], &[])
            .unwrap()
            .plane(&cancel, |_| Some(f64::INFINITY))
            .unwrap();
        assert_eq!(
            (scalar.width, scalar.height, scalar.values),
            (1, 1, vec![None])
        );
        let v = Slice::new(&[400], &[])
            .unwrap()
            .plane(&cancel, |i| Some(i[0] as f64))
            .unwrap();
        assert_eq!((v.width, v.height, v.values[133]), (134, 1, Some(399.)));
        let s = Slice::new(&[3, 400, 2], &[2]).unwrap();
        let p = s
            .plane(&cancel, |i| Some((i[0] * 1000 + i[1] + i[2]) as f64))
            .unwrap();
        assert_eq!((p.width, p.height, p.values[267]), (2, 134, Some(2400.)));
        assert!(Slice::new(&[2, 3, 4], &[2]).is_none());
        assert!(Slice::new(&[0], &[]).is_none());
        assert!(s.plane(&AtomicBool::new(true), |_| Some(0.)).is_none());
    }
}
