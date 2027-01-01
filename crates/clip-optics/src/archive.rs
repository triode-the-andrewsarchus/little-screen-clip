//! Lossless, self-describing binary exchange for complex fields and RGB
//! Stokes maps. The UTF-8 JSON header is followed by little-endian samples.
//! No paths, executable expressions, or tone mapping are stored.
pub mod bundle;
pub(crate) mod checked;
mod mask_file;
mod media;
#[cfg(feature = "image-plates")]
pub mod preview;
use crate::{
    C,
    field::{Field, Grid, jones::Jones},
};
pub use mask_file::MaskFile;
pub use media::{Drawing, Media};
use serde::{Deserialize, Serialize};

const MAGIC: &[u8; 8] = b"LSCOPT01";
const MAX_HEADER: usize = 16 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Samples {
    /// Two f64 values per pixel, real followed by imaginary.
    Scalar64,
    /// Four f64 values per pixel, real and imaginary S then P.
    Jones64,
    /// RGB triplets of f32 values, in I Q U V order.
    StokesRgb32,
    /// One linear RGB triplet per ray, with unpolarized emission assumed.
    RadianceRgb32,
}

impl Samples {
    pub fn is_field(self) -> bool {
        matches!(self, Self::Scalar64 | Self::Jones64)
    }

    pub fn stride(self) -> usize {
        match self {
            Self::Scalar64 => 16,
            Self::Jones64 => 32,
            Self::StokesRgb32 => 48,
            Self::RadianceRgb32 => 12,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Origin {
    MeasuredLinear,
    MeasuredFull,
    Estimated,
    Painted,
    Generated,
}

impl Origin {
    /// Check each color channel independently, including the assumption
    /// made for the unobserved component of a linear measurement.
    pub fn validate(self, values: [[f32; 3]; 4]) -> Result<(), String> {
        let [i, q, u, v] = values;
        if !values.iter().flatten().all(|x| x.is_finite())
            || (0..3).any(|k| {
                i[k] < 0.
                    || q[k].hypot(u[k]).hypot(v[k]) > i[k] * (1. + 5e-6) + 1e-9
                    || self == Origin::MeasuredLinear && v[k] != 0.
            })
        {
            return Err(
                "Invalid intensity, degree of polarization or circular provenance in map.".into(),
            );
        }
        Ok(())
    }
}

/// A computed detector is always generated. Retain what was actually
/// supplied at the entrance separately from its simulated polarization.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Simulation {
    /// Absent for an ordinary, unpolarized RGB photograph.
    pub source: Option<Origin>,
    /// Effective spectral sample of each output channel in nanometers.
    pub wavelengths_nm: [f64; 3],
    pub rgb: bool,
}

impl Simulation {
    fn valid(self) -> bool {
        self.wavelengths_nm
            .into_iter()
            .all(|nm| (1.0..=1e7).contains(&nm))
            && (self.rgb || self.wavelengths_nm == [self.wavelengths_nm[0]; 3])
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Header {
    pub width: u32,
    pub height: u32,
    pub pitch_mm: Option<f64>,
    pub wavelength_nm: Option<f64>,
    pub samples: Samples,
    /// Frames are view-major, then row-major. Angles never represent
    /// extra coherent components of the same field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub array: Option<crate::lightfield::Array>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub simulation: Option<Simulation>,
    pub origin: Origin,
    pub plane: String,
    pub convention: String,
}

pub const CONVENTION: &str = "x right, y down, S/P, exp(-i omega t), V=2 Im(P conj(S))";

impl Header {
    fn validate_metadata(&self) -> Result<(), String> {
        if self.plane.len() > 1024 || self.convention != CONVENTION {
            return Err("Unsupported optical plane name or polarization convention.".into());
        }
        if let Some(sim) = self.simulation {
            let nm = (!sim.rgb).then_some(sim.wavelengths_nm[0]);
            if self.samples != Samples::StokesRgb32
                || self.origin != Origin::Generated
                || !sim.valid()
                || self.wavelength_nm.is_some() && self.wavelength_nm != nm
            {
                return Err("Inconsistent simulated-detector provenance or wavelengths.".into());
            }
        }
        if self.samples.is_field() {
            self.grid()?;
        } else if self.pitch_mm.is_some_and(|v| !(1e-10..=1e6).contains(&v))
            || self
                .wavelength_nm
                .is_some_and(|v| !(1.0..=1e7).contains(&v))
        {
            return Err("Invalid Stokes map pitch or wavelength.".into());
        }
        Ok(())
    }

    pub fn media(&self) -> Media {
        if self.array.is_some() {
            Media::LightField
        } else if self.samples.is_field() {
            Media::Field
        } else {
            Media::Stokes
        }
    }

    pub fn frame_bytes(&self) -> Result<usize, String> {
        let count = u64::from(self.width) * u64::from(self.height);
        if !(1..=48_000_000).contains(&count) || self.width > 65536 || self.height > 65536 {
            return Err("Unsupported optical grid dimensions.".into());
        }
        self.validate_metadata()?;
        Ok(count as usize * self.samples.stride())
    }

    pub(crate) fn length(&self) -> Result<usize, String> {
        let frame = self.frame_bytes()?;
        if self.samples == Samples::RadianceRgb32
            && (self.array.is_none() || self.origin != Origin::Generated)
        {
            return Err("RGB radiance requires an unpolarized light field.".into());
        }
        let Some(array) = self.array else {
            return Ok(frame);
        };
        array.validate()?;
        if self.samples.is_field() || self.pitch_mm.is_none() {
            return Err(
                "A light field needs a calibrated pitch and radiance or Stokes samples.".into(),
            );
        }
        frame
            .checked_mul(array.views())
            .filter(|n| *n <= crate::lightfield::MAX_BYTES - MAX_PREFIX)
            .ok_or_else(|| "Light field exceeds 768 MiB.".into())
    }

    pub fn grid(&self) -> Result<Grid, String> {
        if self.width != self.height {
            return Err("Complex field must be square.".into());
        }
        let pitch = self.pitch_mm.ok_or("Missing field sampling pitch.")?;
        let nm = self.wavelength_nm.ok_or("Missing wavelength.")?;
        Grid::new(self.width as usize, pitch, nm)
    }

    /// Returns a buffer with the archive prefix and declared payload capacity.
    pub fn begin(&self) -> Result<Vec<u8>, String> {
        let length = self.length()?;
        let json = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        if json.len() > MAX_HEADER {
            return Err("Optical header is too large.".into());
        }
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(length + 12 + json.len())
            .map_err(|e| e.to_string())?;
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&(json.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&json);
        Ok(bytes)
    }
}

/// Validate the header and declared size before processing a large file
/// one strip at a time. Returns the byte offset of the first complete sample.
pub fn prefix(bytes: &[u8], length: u64) -> Result<(Header, usize), String> {
    if !bytes.starts_with(MAGIC) || bytes.len() < 12 {
        return Err("Expected a Little Screen Clip optical field or Stokes map.".into());
    }
    let n = u32::from_le_bytes(
        bytes[8..12]
            .try_into()
            .map_err(|_| "Invalid optical header")?,
    ) as usize;
    if n > MAX_HEADER || bytes.len() < 12 + n {
        return Err("Truncated optical header.".into());
    }
    let header: Header = serde_json::from_slice(&bytes[12..12 + n]).map_err(|e| e.to_string())?;
    if header.length()? as u64 + (12 + n) as u64 != length {
        return Err("Optical payload length does not match its grid.".into());
    }
    Ok((header, 12 + n))
}

pub const MAX_PREFIX: usize = MAX_HEADER + 12;

pub fn unpack(bytes: &[u8]) -> Result<(Header, &[u8]), String> {
    let (header, offset) = prefix(bytes, bytes.len() as u64)?;
    Ok((header, &bytes[offset..]))
}

impl Header {
    /// Read one native RGB Stokes sample without allocating a complete map.
    pub fn stokes_at(&self, raw: &[u8]) -> Result<[[f32; 3]; 4], String> {
        if self.samples.is_field() || raw.len() != self.samples.stride() {
            return Err("Expected a complete RGB Stokes sample.".into());
        }
        let (words, _) = raw.as_chunks::<4>();
        let mut values = [[0_f32; 3]; 4];
        for (channel, data) in values.iter_mut().zip(words.as_chunks::<3>().0) {
            *channel = data.map(f32::from_le_bytes);
        }
        self.origin.validate(values)?;
        Ok(values)
    }

    pub fn field_at(&self, raw: &[u8]) -> Result<[C; 2], String> {
        if !self.samples.is_field() || raw.len() != self.samples.stride() {
            return Err("Expected a complete field sample.".into());
        }
        let (words, _) = raw.as_chunks::<8>();
        let mut axes = [C::default(); 2];
        for (z, pair) in axes.iter_mut().zip(words.as_chunks::<2>().0) {
            *z = C::new(f64::from_le_bytes(pair[0]), f64::from_le_bytes(pair[1]));
            if !z.is_finite() {
                return Err("The field contains a non-finite amplitude.".into());
            }
        }
        Ok(axes)
    }
}

pub fn encode_field(s: &Field, p: Option<&Field>, plane: &str) -> Result<Vec<u8>, String> {
    let grid = s.grid();
    if p.is_some_and(|p| p.grid() != grid) {
        return Err("Mismatched Jones components.".into());
    }
    let h = Header {
        width: grid.side() as u32,
        height: grid.side() as u32,
        pitch_mm: Some(grid.pitch_mm()),
        wavelength_nm: Some(grid.nm()),
        plane: plane.into(),
        array: None,
        samples: if p.is_some() {
            Samples::Jones64
        } else {
            Samples::Scalar64
        },
        convention: CONVENTION.into(),
        origin: Origin::Generated,
        simulation: None,
    };
    let mut out = h.begin()?;
    for i in 0..grid.size() {
        for z in [Some(s.samples()[i]), p.map(|field| field.samples()[i])]
            .into_iter()
            .flatten()
        {
            if !z.is_finite() {
                return Err("Cannot export a non-finite field.".into());
            }
            out.extend_from_slice(&z.re.to_le_bytes());
            out.extend_from_slice(&z.im.to_le_bytes());
        }
    }
    Ok(out)
}

pub fn decode_field(bytes: &[u8]) -> Result<(Header, Jones), String> {
    let (h, raw) = unpack(bytes)?;
    if !h.samples.is_field() {
        return Err("A Stokes map cannot supply mutual phase. Load it as a capture.".into());
    }
    let g = h.grid()?;
    let mut s = Vec::with_capacity(g.size());
    let mut p = Vec::with_capacity(g.size());
    for sample in raw.chunks_exact(h.samples.stride()) {
        let [a, b] = h.field_at(sample)?;
        s.push(a);
        p.push(b);
    }
    let s = Field::from_samples(g, s)?;
    let p = Field::from_samples(g, p)?;
    Ok((h, Jones::new(s, p)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn complex_fields_preserve_dimensions_units_and_phase_without_rgb() {
        let field = Field::generate(Grid::new(32, 0.0032, 589.3).unwrap(), |x, y| {
            C::new(x - 1., y + 9.)
        });
        let mut bytes = encode_field(&field, Some(&field), "Exit pupil").unwrap();
        let (h, out) = decode_field(&bytes).unwrap();
        assert_eq!(h.plane, "Exit pupil");
        assert_eq!(out.grid(), field.grid());
        for v in out.components() {
            assert_eq!(v.samples(), field.samples());
        }
        bytes.pop();
        assert!(decode_field(&bytes).is_err());
        bytes.extend_from_slice(&[0, 1]);
        assert!(unpack(&bytes).is_err());
    }

    #[test]
    fn scalar_archive_fills_the_missing_axis_and_rejects_nan() {
        let field = Field::generate(Grid::new(8, 0.1, 510.).unwrap(), C::new);
        let mut bytes = encode_field(&field, None, "object").unwrap();
        let (_, out) = decode_field(&bytes).unwrap();
        assert_eq!(out.components()[0].samples(), field.samples());
        assert!(
            out.components()[1]
                .samples()
                .iter()
                .all(|z| *z == C::default())
        );
        let last = bytes.len() - 8;
        bytes[last..].copy_from_slice(&f64::NAN.to_le_bytes());
        assert!(decode_field(&bytes).is_err());
    }

    #[test]
    fn angular_views_keep_their_calibration_and_prevent_accidental_flattening() {
        let mut h = Header {
            width: 7,
            height: 4,
            pitch_mm: Some(0.25),
            wavelength_nm: None,
            origin: Origin::MeasuredLinear,
            plane: "pupil views".into(),
            array: Some(crate::lightfield::Array::default()),
            samples: Samples::StokesRgb32,
            convention: CONVENTION.into(),
            simulation: None,
        };
        let mut bytes = h.begin().unwrap();
        let n = bytes.len();
        bytes.resize(n + 7 * 4 * 48 * 25, 0);
        let (got, samples) = unpack(&bytes).unwrap();
        assert_eq!(got, h);
        assert_eq!(got.media(), Media::LightField);
        assert_eq!(samples.len(), 25 * got.frame_bytes().unwrap());
        assert!(decode_field(&bytes).is_err());
        assert!(unpack(&bytes[..n + 7 * 4 * 48]).is_err());
        h.samples = Samples::RadianceRgb32;
        assert!(h.begin().is_err());
        h.origin = Origin::Generated;
        let sample = [0.2_f32, 1., 2.3].map(f32::to_le_bytes);
        assert_eq!(
            h.stokes_at(sample.as_flattened()).unwrap(),
            [[0.2, 1., 2.3], [0.; 3], [0.; 3], [0.; 3]]
        );
        assert!(h.field_at(sample.as_flattened()).is_err());
        h.pitch_mm = None;
        assert!(h.begin().is_err());
        h.pitch_mm = Some(0.1);
        h.width = 8192;
        h.height = 4096;
        assert!(h.begin().is_err());
        h.array = None;
        assert!(h.begin().is_err());
    }

    #[test]
    fn simulation_headers_cannot_claim_measurements_or_different_wavelengths() {
        let mut header = Header {
            width: 8,
            height: 6,
            pitch_mm: Some(0.015),
            wavelength_nm: Some(560.),
            origin: Origin::Generated,
            plane: "detector".into(),
            array: None,
            samples: Samples::StokesRgb32,
            convention: CONVENTION.into(),
            simulation: Some(Simulation {
                source: Some(Origin::MeasuredLinear),
                wavelengths_nm: [560.; 3],
                rgb: false,
            }),
        };
        assert!(header.begin().is_ok());
        header.wavelength_nm = Some(580.);
        assert!(header.begin().is_err());
        header.wavelength_nm = None;
        header.origin = Origin::MeasuredFull;
        assert!(header.begin().is_err());
    }
}
