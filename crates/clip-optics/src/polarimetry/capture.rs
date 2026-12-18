//! A portable, editable polarimetric capture. Retain oriented RGB samples
//! in their original integer or floating representation. Empty slots and
//! rank-deficient measurement sets remain editable after reopening.
use super::{Analyzer, MAX_EXPOSURES};
use serde::{Deserialize, Serialize};
use std::io::Read;

/// Native-pixel similarity transform from reference to recorded coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pose {
    pub offset: [f64; 2],
    pub angle: f64,
    pub scale: f64,
}
impl Default for Pose {
    fn default() -> Self {
        Self {
            offset: [0.; 2],
            angle: 0.,
            scale: 1.,
        }
    }
}

/// Affine map in pixel center coordinates. Rotation is about the image center.
#[derive(Clone, Copy, Debug)]
pub struct Transform {
    origin: [f64; 2],
    a: f64,
    b: f64,
}
impl Pose {
    pub fn transform(self, [w, h]: [u32; 2]) -> Transform {
        let [dx, dy] = self.offset;
        let (y, x) = self.angle.to_radians().sin_cos();
        let (a, b) = (x * self.scale, y * self.scale);
        let [cx, cy] = [w, h].map(|v| 0.5 * (f64::from(v) - 1.));
        Transform {
            origin: [cx * (1. - a) + cy * b + dx, cy * (1. - a) - cx * b + dy],
            a,
            b,
        }
    }
}
impl Transform {
    /// Half-size of the axis-aligned bounds of a transformed rectangle.
    pub fn extent(self, radius: [f64; 2]) -> [f64; 2] {
        std::array::from_fn(|k| self.a.abs() * radius[k] + self.b.abs() * radius[1 - k])
    }

    pub fn at(self, x: f64, y: f64) -> [f64; 2] {
        [
            self.origin[0] + self.a * x - self.b * y,
            self.origin[1] + self.b * x + self.a * y,
        ]
    }
}

/// Recorded instrument, manual alignment and reconstruction settings.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Options {
    pub linear: bool,
    pub align: bool,
    pub rotate: bool,
    pub calibrate: bool,
    pub protect: bool,
    pub reverse: bool,
    pub full_stokes: bool,
    pub count: usize,
    pub analyzer: [Analyzer; MAX_EXPOSURES],
    pub manual: [Pose; MAX_EXPOSURES],
    pub white: f64,
    pub noise: f64,
    pub pitch_um: f64,
}

impl Default for Options {
    fn default() -> Self {
        let mut analyzer = std::array::from_fn(|i| Analyzer::linear((i % 4) as f64 * 45.));
        for (i, a) in analyzer.iter_mut().enumerate().skip(4) {
            a.angle = if i.is_multiple_of(2) { 0. } else { 90. };
            a.axis = 45. + ((i - 4) / 2) as f64 * 22.5;
            a.delay = [90.; 3];
        }
        Self {
            linear: false,
            align: true,
            rotate: true,
            calibrate: false,
            protect: true,
            reverse: false,
            full_stokes: false,
            count: 4,
            analyzer,
            manual: [Pose::default(); MAX_EXPOSURES],
            white: 0.999,
            noise: 0.002,
            pitch_um: 0.,
        }
    }
}
impl Options {
    pub fn pair_calibration(&self) -> bool {
        self.count == 4 && !self.full_stokes && self.analyzer[..4] == Self::default().analyzer[..4]
    }
    pub fn instrument(&self) -> Vec<Analyzer> {
        self.analyzer
            .iter()
            .take(self.count)
            .copied()
            .map(|mut a| {
                if self.reverse {
                    a.angle = -a.angle;
                    a.axis = -a.axis;
                }
                a
            })
            .collect()
    }
}

mod stream;
pub use stream::{Pixels, decode, encode};

const MAGIC: &[u8; 8] = b"LSCCAP01";
const PREFIX: usize = 12;
const DIGEST: u64 = 32;
const MAX_HEADER: usize = 128 * 1024;

impl Options {
    /// Check values before using a file-supplied count or applying a
    /// geometric transform. Solvability is checked by the fitter.
    pub fn valid(&self) -> bool {
        (3..=MAX_EXPOSURES).contains(&self.count)
            && (0.0001..=1e6).contains(&self.white)
            && (0.0..=1.).contains(&self.noise)
            && (0.0..=10000.).contains(&self.pitch_um)
            && self.analyzer.iter().all(|a| a.valid())
            && self.manual.iter().all(|p| {
                p.offset.iter().all(|v| v.abs() <= 4096.)
                    && p.angle.abs() <= 15.
                    && (0.8..=1.2).contains(&p.scale)
            })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Encoding {
    Rgb8,
    Rgb16,
    Rgb32F,
}

impl Encoding {
    pub fn stride(self) -> usize {
        match self {
            Self::Rgb8 => 3,
            Self::Rgb16 => 6,
            Self::Rgb32F => 12,
        }
    }
}

pub fn check_size([width, height]: [u32; 2]) -> Result<(), String> {
    if width.min(height) < 2
        || width.max(height) > 16384
        || u64::from(width) * u64::from(height) > 48_000_000
    {
        return Err("Choose a photo up to 48 megapixels, with sides of 2–16384 pixels.".into());
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Exposure {
    /// Display label only. Capture sessions never reference external files.
    pub name: String,
    pub size: [u32; 2],
    pub encoding: Encoding,
    pub demo: bool,
}

impl Exposure {
    pub fn bytes(&self) -> Result<usize, String> {
        check_size(self.size)?;
        if self.name.len() > 4096 {
            return Err("Exposure label exceeds the capture limit.".into());
        }
        Ok(self.size[0] as usize * self.size[1] as usize * self.encoding.stride())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub options: Options,
    /// Exactly one entry per active analyzer slot, including empty ones.
    pub exposures: Vec<Option<Exposure>>,
}

impl Manifest {
    fn payload_len(&self) -> Result<u64, String> {
        if !self.options.valid() || self.exposures.len() != self.options.count {
            return Err("Invalid capture calibration or number of analyzer slots.".into());
        }
        self.exposures
            .iter()
            .flatten()
            .try_fold(0u64, |total, frame| Ok(total + frame.bytes()? as u64))
    }

    fn prefix(&self) -> Result<Vec<u8>, String> {
        self.payload_len()?;
        let json = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        if json.len() > MAX_HEADER {
            return Err("Capture metadata is too large.".into());
        }
        let mut bytes = Vec::with_capacity(PREFIX + json.len());
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&(json.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&json);
        Ok(bytes)
    }

    pub fn length(&self) -> Result<u64, String> {
        Ok(self.prefix()?.len() as u64 + self.payload_len()? + DIGEST)
    }

    fn parse(input: &mut impl Read, length: u64) -> Result<(Self, Vec<u8>), String> {
        let mut fixed = [0; PREFIX];
        input.read_exact(&mut fixed).map_err(|e| e.to_string())?;
        let len = u32::from_le_bytes([fixed[8], fixed[9], fixed[10], fixed[11]]) as usize;
        if &fixed[..8] != MAGIC || len > MAX_HEADER || (len + PREFIX) as u64 + DIGEST > length {
            return Err("Unrecognized or incomplete capture header.".into());
        }
        let mut bytes = Vec::from(fixed);
        bytes.resize(PREFIX + len, 0);
        input
            .read_exact(&mut bytes[PREFIX..])
            .map_err(|e| e.to_string())?;
        let manifest: Self = serde_json::from_slice(&bytes[PREFIX..])
            .map_err(|e| format!("Invalid capture settings · {e}"))?;
        if manifest.payload_len()? + bytes.len() as u64 + DIGEST != length {
            return Err("Exposure sizes do not match the capture length.".into());
        }
        Ok((manifest, bytes))
    }

    /// Read only the bounded header for inspection. Returns the byte
    /// position of the first frame. Use [decode] to check the digest.
    pub fn inspect(input: &mut impl Read, length: u64) -> Result<(Self, u64), String> {
        Self::parse(input, length).map(|(m, bytes)| (m, bytes.len() as u64))
    }
}

#[cfg(test)]
mod tests;
