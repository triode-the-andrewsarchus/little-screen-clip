//! Camera-axis depth and geometric confidence on a reference photograph.
//! Zero depth is missing. Positive depth with zero confidence is inferred.

const MAGIC: &[u8; 8] = b"LSCDEP01";
const HEADER: usize = 20;
const MAX_SAMPLES: usize = 16_777_216;

/// The scale of the stored positive camera-axis distances.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Units {
    Relative,
    Meters,
}

#[derive(Clone, Debug)]
pub struct Map {
    size: [u32; 2],
    units: Units,
    pixels: Vec<[f32; 2]>,
    range: [f32; 2],
    measured: usize,
}

impl Map {
    /// Samples are pairs of camera-axis distance and geometric confidence.
    pub fn new(size: [u32; 2], units: Units, pixels: Vec<[f32; 2]>) -> Result<Self, String> {
        if pixels.len() != samples(size)?
            || pixels.iter().any(|&[z, c]| {
                !z.is_finite() || z < 0. || !(0. ..=1.).contains(&c) || z == 0. && c != 0.
            })
        {
            return Err("Invalid depth or confidence samples.".into());
        }
        let measured = pixels.iter().filter(|p| p[1] > 0.).count();
        let use_observed = measured >= 64;
        let step = (pixels.len() / 32_768).max(1);
        let points = |observed_only: bool| {
            pixels
                .iter()
                .step_by(step)
                .filter_map(|&[z, c]| (z > 0. && (!observed_only || c > 0.)).then_some(z))
                .collect::<Vec<_>>()
        };
        let mut depths = points(use_observed);
        if depths.len() < 2 && use_observed {
            depths = points(false);
        }
        depths.sort_unstable_by(f32::total_cmp);
        let range = if depths.is_empty() {
            [0., 0.]
        } else {
            // Isolated bad pixels should not dominate the adjustable relief span.
            let trim = depths.len() / 100;
            [depths[trim], depths[depths.len() - 1 - trim]]
        };
        Ok(Self {
            size,
            units,
            pixels,
            range,
            measured,
        })
    }

    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    pub fn units(&self) -> Units {
        self.units
    }

    pub fn pixels(&self) -> &[[f32; 2]] {
        &self.pixels
    }

    pub fn measured(&self) -> usize {
        self.measured
    }

    /// Map a distance to the adjustable bench relief, with nearer geometry
    /// closer to the pupil. A missing sample remains at the focus plane.
    pub fn relief(&self, depth: f32, focus: f32) -> f32 {
        let [near, far] = self.range;
        if depth <= 0. || far <= near {
            return focus;
        }
        ((far - depth) / (far - near)).clamp(0., 1.)
    }

    /// Sample the same normalized reference grid at a render resolution.
    /// Nearest centers keep foreground/unknown/background boundaries sharp.
    pub fn levels(&self, [w, h]: [u32; 2], focus: f32) -> Vec<f32> {
        let [sw, sh] = self.size;
        let index = |p: u32, src: u32, dst: u32| {
            (((2 * u64::from(p) + 1) * u64::from(src)) / (2 * u64::from(dst))) as usize
        };
        let xs = (0..w).map(|x| index(x, sw, w)).collect::<Vec<_>>();
        let mut out = Vec::with_capacity(w as usize * h as usize);
        for y in 0..h {
            let row = index(y, sh, h) * sw as usize;
            out.extend(
                xs.iter()
                    .map(|&x| self.relief(self.pixels[row + x][0], focus)),
            );
        }
        out
    }

    pub fn encoded_len(&self) -> usize {
        HEADER + self.pixels.len() * 8
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.encoded_len());
        out.extend(MAGIC);
        for n in self.size {
            out.extend(n.to_le_bytes());
        }
        let unit = u32::from(self.units == Units::Meters);
        out.extend(unit.to_le_bytes());
        for &v in self.pixels.as_flattened() {
            out.extend(v.to_le_bytes());
        }
        out
    }

    pub(crate) fn header(bytes: &[u8]) -> Result<([u32; 2], Units), String> {
        if bytes.len() < HEADER || &bytes[..8] != MAGIC {
            return Err("Invalid optical depth header.".into());
        }
        let read = |i| u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap());
        let size = [read(8), read(12)];
        let units = match read(16) {
            0 => Units::Relative,
            1 => Units::Meters,
            _ => return Err("Unknown depth units.".into()),
        };
        if bytes.len() != HEADER + samples(size)? * 8 {
            return Err("Invalid optical depth length.".into());
        }
        Ok((size, units))
    }

    /// Read a versioned plane while checking dimensions, bounds and samples.
    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        let (size, units) = Self::header(bytes)?;
        Self::from_le_samples(size, units, &bytes[HEADER..])
    }

    /// Import interleaved little-endian float pairs from a reconstruction worker.
    pub fn from_le_samples(size: [u32; 2], units: Units, bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() != samples(size)? * 8 {
            return Err("Invalid optical depth sample count.".into());
        }
        let pixels = bytes
            .chunks_exact(8)
            .map(|p| {
                let at = |i| f32::from_le_bytes(p[i..i + 4].try_into().unwrap());
                [at(0), at(4)]
            })
            .collect();
        Self::new(size, units, pixels)
    }
}

fn samples([w, h]: [u32; 2]) -> Result<usize, String> {
    let len = u64::from(w) * u64::from(h);
    if len == 0 || len > MAX_SAMPLES as u64 || w.max(h) > 8192 {
        Err("Unsupported depth map dimensions.".into())
    } else {
        Ok(len as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn float_depth_survives_round_trip_and_blends_below_an_eight_bit_step() {
        let original = Map::new(
            [4, 1],
            Units::Meters,
            vec![[1., 0.9], [1.001, 0.8], [2., 0.], [0., 0.]],
        )
        .unwrap();
        let restored = Map::decode(&original.encode()).unwrap();
        assert_eq!(restored.pixels(), original.pixels());
        assert_eq!(restored.units(), Units::Meters);
        assert_eq!(restored.measured(), 2);
        let z = restored.levels([4, 1], 0.41);
        assert_eq!([z[0], z[2], z[3]], [1., 0., 0.41]);
        assert!((0.0009..0.0011).contains(&(z[0] - z[1])));
        assert!(Map::decode(&original.encode()[..20]).is_err());
    }
}
