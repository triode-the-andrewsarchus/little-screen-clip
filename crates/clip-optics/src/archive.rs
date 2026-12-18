//! Lossless, self-describing binary exchange for complex fields and RGB
//! Stokes maps. The UTF-8 JSON header is followed by little-endian samples.
//! No paths, executable expressions, or tone mapping are stored.
use crate::{
    C,
    field::{Field, Grid, jones::Jones},
};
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
}

impl Samples {
    pub fn stride(self) -> usize {
        match self {
            Self::Scalar64 => 16,
            Self::Jones64 => 32,
            Self::StokesRgb32 => 48,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub simulation: Option<Simulation>,
    pub origin: Origin,
    pub plane: String,
    pub convention: String,
}

pub const CONVENTION: &str = "x right, y down, S/P, exp(-i omega t), V=2 Im(P conj(S))";

impl Header {
    fn length(&self) -> Result<usize, String> {
        let count = u64::from(self.width) * u64::from(self.height);
        if count == 0
            || count > 48_000_000
            || self.width > 65536
            || self.height > 65536
            || self.plane.len() > 1024
            || self.simulation.is_some_and(|s| {
                !s.valid()
                    || self.origin != Origin::Generated
                    || self.samples != Samples::StokesRgb32
            })
            || self.convention != CONVENTION
            || self.pitch_mm.is_some_and(|v| !(1e-10..=1e6).contains(&v))
            || self
                .wavelength_nm
                .is_some_and(|v| !(1.0..=1e7).contains(&v))
        {
            return Err("Unsupported optical grid, convention or metadata.".into());
        }
        if self.samples != Samples::StokesRgb32 {
            self.grid()?;
        }
        Ok(count as usize * self.samples.stride())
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

pub fn unpack(bytes: &[u8]) -> Result<(Header, &[u8]), String> {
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
    let payload = &bytes[12 + n..];
    if header.length()? != payload.len() {
        return Err("Optical payload length does not match its grid.".into());
    }
    Ok((header, payload))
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
    if h.samples == Samples::StokesRgb32 {
        return Err("A Stokes map cannot supply mutual phase. Load it as a capture.".into());
    }
    let g = h.grid()?;
    let mut s = Vec::with_capacity(g.size());
    let mut p = Vec::with_capacity(g.size());
    let real = |bytes: &[u8]| -> Result<f64, String> {
        let bytes = bytes.try_into().map_err(|_| "Truncated complex sample.")?;
        Ok(f64::from_le_bytes(bytes))
    };
    for pixel in raw.chunks_exact(h.samples.stride()) {
        s.push(C::new(real(&pixel[..8])?, real(&pixel[8..16])?));
        p.push(if h.samples == Samples::Jones64 {
            C::new(real(&pixel[16..24])?, real(&pixel[24..32])?)
        } else {
            C::default()
        });
    }
    Ok((
        h,
        Jones::new(Field::from_samples(g, s)?, Field::from_samples(g, p)?)?,
    ))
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
}
