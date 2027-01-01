use super::{AtomicBool, Kind, Plan, Read, Space, Volume, check};
use std::io::BufRead;

pub(super) const MAX_STREAM: usize = 1 << 30;

pub(super) struct Layout {
    pub dimensions: [usize; 3],
    pub frames: usize,
    pub kind: Kind,
    pub little: bool,
    pub components: usize,
    pub rgb: bool,
    pub scale: [f64; 2],
    pub space: Space,
    pub labels: bool,
}

impl Layout {
    fn width(&self) -> usize {
        self.kind.size() * self.components
    }

    pub fn bytes(&self) -> Result<usize, String> {
        if !(1..=16).contains(&self.components)
            || (self.rgb && (self.components < 3 || self.kind != Kind::U8))
            || !self.space.valid()
            || !self.scale.iter().all(|v| v.is_finite())
        {
            return Err("Invalid sample geometry or calibration".into());
        }
        self.dimensions
            .iter()
            .copied()
            .chain([self.frames, self.width()])
            .try_fold(1usize, usize::checked_mul)
            .filter(|n| (1..=MAX_STREAM).contains(n))
            .ok_or("Volume exceeds the 1 GiB stream limit".into())
    }

    pub fn read(
        self,
        mut input: impl Read,
        strip: bool,
        cancel: &AtomicBool,
    ) -> Result<Volume, String> {
        self.bytes()?;
        let budget = if strip {
            768 * 1024
        } else if self.rgb {
            16 << 20
        } else {
            28 << 20
        };
        let plan = Plan::new(self.dimensions, self.frames, strip, budget)?;
        let pixels = self.samples(&plan, &mut input, strip, cancel)?;
        let label = if self.rgb {
            "RGB".into()
        } else if self.components > 1 {
            format!("{}-vector magnitude", self.components)
        } else {
            format!("{:?}", self.kind)
        };
        let mut v = Volume::new(label, plan, self.space, pixels.values)?;
        v.rgb = pixels.rgb;
        v.labels = self.labels;
        v.scalar = self.components == 1;
        Ok(v)
    }

    fn samples(
        &self,
        plan: &Plan,
        mut input: impl Read,
        strip: bool,
        cancel: &AtomicBool,
    ) -> Result<Buffer, String> {
        let mut pixels = Buffer::new(plan, self.rgb);
        let [w, h, d] = plan.raw;
        let mut row = vec![0; w * self.width()];
        let mut next = 0;
        for frame in 0..plan.frames {
            for z in 0..plan.size[2] {
                let slab = (plan.frame(frame) * d + plan.source(2, z)) * h;
                for y in 0..plan.size[1] {
                    check(cancel)?;
                    let index = slab + plan.source(1, y);
                    skip(&mut input, (index - next) * row.len(), cancel)?;
                    input
                        .read_exact(&mut row)
                        .map_err(|e| format!("Incomplete voxel row · {e}"))?;
                    next = index + 1;
                    self.scanline(&row, plan, &mut pixels)?;
                }
            }
        }
        // Truncation at the last sample must not be hidden by subsampling.
        // A strip deliberately reads just the first frame of a time series.
        let last = if strip { 1 } else { plan.original_frames };
        skip(&mut input, (last * d * h - next) * row.len(), cancel)?;
        Ok(pixels)
    }

    fn scanline(&self, row: &[u8], plan: &Plan, pixels: &mut Buffer) -> Result<(), String> {
        for x in 0..plan.size[0] {
            let i = plan.source(0, x) * self.components;
            let value = |index| {
                self.kind
                    .value(row, index, self.little)
                    .ok_or("Missing voxel")
            };
            let raw = if self.rgb {
                pixels.color([row[i], row[i + 1], row[i + 2]]);
                continue;
            } else if self.components == 1 {
                value(i)?
            } else {
                let mut length = 0.;
                for j in i..i + self.components {
                    length += value(j)?.powi(2);
                }
                length.sqrt()
            };
            pixels
                .values
                .push(raw.mul_add(self.scale[0], self.scale[1]) as f32);
        }
        Ok(())
    }
}

pub(super) struct Buffer {
    pub values: Vec<f32>,
    pub rgb: Option<Vec<[u8; 3]>>,
}
impl Buffer {
    pub fn new(plan: &Plan, rgb: bool) -> Self {
        Self {
            values: Vec::with_capacity(plan.len()),
            rgb: rgb.then(|| Vec::with_capacity(plan.len())),
        }
    }
    pub fn color(&mut self, rgb: [u8; 3]) {
        if let Some(out) = &mut self.rgb {
            out.push(rgb);
        }
        let [r, g, b] = rgb.map(f32::from);
        self.values.push(r * 0.2126 + g * 0.7152 + b * 0.0722);
    }
}

pub(super) fn skip(
    input: &mut impl Read,
    mut total: usize,
    cancel: &AtomicBool,
) -> Result<(), String> {
    if total == 0 {
        return Ok(());
    }
    let mut buffer = [0; 16384];
    while total > 0 {
        check(cancel)?;
        let n = total.min(buffer.len());
        input
            .read_exact(&mut buffer[..n])
            .map_err(|e| e.to_string())?;
        total -= n;
    }
    Ok(())
}

/// Header lines share a single byte budget, even if a delimiter is missing.
pub(super) fn line(input: &mut impl BufRead, left: &mut u64) -> Result<String, String> {
    let mut text = String::new();
    let n = input
        .take(*left)
        .read_line(&mut text)
        .map_err(|e| e.to_string())? as u64;
    if n == 0 || !text.ends_with('\n') {
        return Err("Incomplete or oversized volume header".into());
    }
    *left -= n;
    Ok(text.trim().to_owned())
}
