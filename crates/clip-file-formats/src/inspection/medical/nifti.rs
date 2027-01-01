//! Single-file NIfTI-1 and NIfTI-2. Do not resolve Analyze partners or
//! interpret header extensions as a relative filename or executable recipe.
use super::{
    AtomicBool, File, Kind, Read, Space, Volume,
    data::{self, Layout},
};
use flate2::read::GzDecoder;
use glam::{Quat, Vec3};
use std::io::BufReader;

fn stream(file: &mut File) -> Result<Box<dyn Read + '_>, String> {
    use std::os::unix::fs::FileExt;
    let mut prefix = [0; 2];
    file.read_exact_at(&mut prefix, 0)
        .map_err(|e| e.to_string())?;
    let source = file.take(data::MAX_STREAM as u64 + (1 << 20));
    let bytes: Box<dyn Read + '_> = if prefix == [0x1f, 0x8b] {
        Box::new(GzDecoder::new(source))
    } else {
        Box::new(source)
    };
    Ok(bytes)
}

pub(super) fn layout(file: &mut File) -> Result<Layout, String> {
    Header::parse(&mut stream(file)?.take(540))?.layout()
}

pub(super) fn read(file: &mut File, strip: bool, cancel: &AtomicBool) -> Result<Volume, String> {
    let mut input = BufReader::with_capacity(64 << 10, stream(file)?);
    let header = Header::parse(&mut input)?;
    let layout = header.layout()?;
    data::skip(&mut input, header.skip()?, cancel)?;
    layout.read(input, strip, cancel)
}

struct Header {
    data: [u8; 540],
    v2: bool,
    little: bool,
}

impl Header {
    fn parse(input: &mut impl Read) -> Result<Self, String> {
        let mut data = [0; 540];
        let mut prefix = [0; 4];
        input.read_exact(&mut prefix).map_err(|e| e.to_string())?;
        let little = matches!(u32::from_le_bytes(prefix), 348 | 540);
        let length = if little {
            u32::from_le_bytes(prefix)
        } else {
            u32::from_be_bytes(prefix)
        };
        if !matches!(length, 348 | 540) {
            return Err("Not a NIfTI header".into());
        }
        input
            .read_exact(&mut data[4..length as usize])
            .map_err(|e| e.to_string())?;
        let v2 = length == 540;
        let valid = if v2 {
            &data[4..12] == b"n+2\0\r\n\x1a\n"
        } else {
            &data[344..348] == b"n+1\0"
        };
        if !valid {
            return Err("Expected single-file NIfTI magic".into());
        }
        Ok(Self { data, v2, little })
    }

    // All offsets and element counts in these fields are fixed by the two
    // header layouts. No file-provided offset indexes into this buffer.
    fn field(&self, old: (usize, Kind), new: (usize, Kind), i: usize) -> f64 {
        let (at, kind) = if self.v2 { new } else { old };
        kind.value(&self.data[at..], i, self.little)
            .unwrap_or(f64::NAN)
    }
    fn real(&self, old: usize, new: usize, i: usize) -> f64 {
        self.field((old, Kind::F32), (new, Kind::F64), i)
    }
    fn code(&self, old: usize, new: usize) -> i32 {
        self.field((old, Kind::I16), (new, Kind::I32), 0) as i32
    }
    fn skip(&self) -> Result<usize, String> {
        let start = self.field((108, Kind::F32), (168, Kind::I64), 0);
        let len = if self.v2 { 540 } else { 348 };
        if !(len as f64 + 4.0..=(16 << 20) as f64).contains(&start) || start.fract() != 0. {
            return Err("Invalid NIfTI data offset".into());
        }
        Ok(start as usize - len)
    }

    fn dimensions(&self) -> Result<([usize; 3], usize), String> {
        let dim = |i| self.field((40, Kind::I16), (16, Kind::I64), i) as usize;
        let rank = dim(0);
        if !(1..=7).contains(&rank) || (5..=rank).any(|i| dim(i) != 1) {
            return Err("Expected up to four NIfTI dimensions".into());
        }
        let extent = |n| if n <= rank { dim(n) } else { 1 };
        Ok(([extent(1), extent(2), extent(3)], extent(4)))
    }

    fn layout(&self) -> Result<Layout, String> {
        let (dimensions, frames) = self.dimensions()?;
        let code = self.field((70, Kind::I16), (12, Kind::I16), 0) as u16;
        let (kind, components, rgb) = datatype(code)?;
        let bits = self.field((72, Kind::I16), (14, Kind::I16), 0) as usize;
        if bits != kind.size() * components * 8 {
            return Err("NIfTI sample width does not match datatype".into());
        }
        let intent = self.code(68, 504);
        if (3000..3100).contains(&intent) {
            return Err("CIFTI matrices are not voxel volumes".into());
        }
        let slope = self.real(112, 176, 0);
        let scale = if slope == 0. || !slope.is_finite() || rgb {
            [1., 0.]
        } else {
            [slope, self.real(116, 184, 0)]
        };
        Ok(Layout {
            dimensions,
            frames,
            kind,
            components,
            rgb,
            little: self.little,
            scale,
            labels: intent == 1002,
            space: self.space(),
        })
    }

    fn space(&self) -> Space {
        let units = self.field((123, Kind::U8), (500, Kind::I32), 0) as u8 & 7;
        let factor = match units {
            1 => 1000.,
            3 => 0.001,
            _ => 1.,
        };
        let mm = matches!(units, 1..=3);
        let spacing = std::array::from_fn(|i| {
            let d = self.real(76, 104, i + 1).abs() as f32;
            if d > 0. && d.is_finite() {
                d * factor
            } else {
                1.
            }
        });
        if self.code(254, 348) > 0 {
            let s = self.sform(factor, mm);
            if s.valid() {
                return s;
            }
        }
        if self.code(252, 344) > 0 {
            let q = self.qform(spacing, factor, mm);
            if q.valid() {
                return q;
            }
        }
        Space::simple(spacing, mm)
    }
    fn sform(&self, factor: f32, mm: bool) -> Space {
        let column = |i| {
            Vec3::new(
                self.real(280, 400, i) as f32,
                self.real(296, 432, i) as f32,
                self.real(312, 464, i) as f32,
            ) * factor
        };
        Space {
            axes: std::array::from_fn(column),
            origin: column(3),
            mm,
            anatomical: true,
        }
    }
    fn qform(&self, mut spacing: [f32; 3], factor: f32, mm: bool) -> Space {
        if self.real(76, 104, 0) < 0. {
            spacing[2] *= -1.;
        }
        let vector = |a, b| Vec3::from_array(std::array::from_fn(|i| self.real(a, b, i) as f32));
        let v = vector(256, 352);
        let q =
            Quat::from_xyzw(v.x, v.y, v.z, (1. - v.length_squared()).max(0.).sqrt()).normalize();
        let axes = std::array::from_fn(|i| q * Vec3::AXES[i] * spacing[i]);
        Space {
            axes,
            origin: vector(268, 376) * factor,
            mm,
            anatomical: true,
        }
    }
}

fn datatype(code: u16) -> Result<(Kind, usize, bool), String> {
    let kind = match code {
        2 => Kind::U8,
        4 => Kind::I16,
        8 => Kind::I32,
        16 => Kind::F32,
        64 => Kind::F64,
        256 => Kind::I8,
        512 => Kind::U16,
        768 => Kind::U32,
        1024 => Kind::I64,
        1280 => Kind::U64,
        32 => return Ok((Kind::F32, 2, false)),
        1792 => return Ok((Kind::F64, 2, false)),
        128 => return Ok((Kind::U8, 3, true)),
        2304 => return Ok((Kind::U8, 4, true)),
        _ => return Err(format!("Unsupported NIfTI datatype {code}")),
    };
    Ok((kind, 1, false))
}
