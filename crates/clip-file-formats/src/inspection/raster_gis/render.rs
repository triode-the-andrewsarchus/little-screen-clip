use super::{AtomicBool, ImageThumbnail, Ordering, Raster};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Color,
    Gray,
    Terrain,
    Relief,
    Palette,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Display {
    pub mode: Mode,
    pub channels: [usize; 3],
    pub stretch: bool,
}

impl Raster {
    pub fn initial(&self) -> Display {
        let mode = if self.has_palette() {
            Mode::Palette
        } else if self.bands.len() >= 3 {
            Mode::Color
        } else if self.bands[0]
            .range
            .is_some_and(|r| r[0] < 0. || r[1] > 255.)
        {
            Mode::Terrain
        } else {
            Mode::Gray
        };
        Display {
            mode,
            channels: [0, 1, 2],
            stretch: !self.color
                || self
                    .bands
                    .iter()
                    .take(3)
                    .any(|b| b.range.is_some_and(|r| r[1] > 255. || r[0] < 0.)),
        }
    }

    pub fn has_palette(&self) -> bool {
        !self.palette.is_empty()
    }

    pub fn render(&self, view: Display, cancel: &AtomicBool) -> Result<ImageThumbnail, String> {
        let [width, height] = self.preview;
        let mut rgba = Vec::with_capacity(width * height * 4);
        for row in 0..height {
            if cancel.load(Ordering::Relaxed) {
                return Err("Preview cancelled".into());
            }
            for i in row * width..(row + 1) * width {
                rgba.extend_from_slice(&self.pixel(view, i).unwrap_or([0; 4]));
            }
        }
        Ok(ImageThumbnail {
            width: width as u32,
            height: height as u32,
            premultiplied_rgba: rgba,
        })
    }

    fn pixel(&self, view: Display, i: usize) -> Option<[u8; 4]> {
        let unit = |band| self.normalized(band, i, view.stretch);
        let [r, g, b] = view.channels;
        let color = match view.mode {
            Mode::Color => [unit(r)?, unit(g)?, unit(b)?],
            Mode::Gray => [unit(r)?; 3],
            Mode::Terrain => terrain(self.normalized(r, i, true)?),
            Mode::Relief => [self.relief(r, i)?; 3],
            Mode::Palette => {
                let index = self.bands[0].values[i];
                if !index.is_finite() {
                    return None;
                }
                self.palette
                    .get(index as usize)?
                    .map(|v| f32::from(v) / 255.)
            }
        };
        let opacity = match self.alpha {
            Some(index) if !view.channels.contains(&index) || view.mode != Mode::Color => {
                self.normalized(index, i, false)?
            }
            _ => 1.,
        };
        let [r, g, b] = color.map(|c| (c * opacity * 255.).round() as u8);
        Some([r, g, b, (opacity * 255.).round() as u8])
    }

    fn normalized(&self, band: usize, i: usize, stretch: bool) -> Option<f32> {
        let b = self.bands.get(band)?;
        let value = b.values[i];
        if !value.is_finite() {
            return None;
        }
        if !stretch {
            return Some((value / 255.).clamp(0., 1.));
        }
        let [lo, hi] = b.range?;
        if hi == lo {
            return Some(0.5);
        }
        Some(((value - lo) / (hi - lo)).clamp(0., 1.))
    }

    fn relief(&self, band: usize, i: usize) -> Option<f32> {
        let [w, h] = self.preview;
        let center = self.normalized(band, i, true)?;
        let at = |k| self.normalized(band, k, true).unwrap_or(center);
        let x = i % w;
        let left = at(i - usize::from(x > 0));
        let right = at(i + usize::from(x + 1 < w));
        let up = at(i.saturating_sub(w).max(x));
        let down = at((i + w).min((h - 1) * w + x));
        let normal = glam::Vec3::new((left - right) * w as f32, (up - down) * h as f32, 1.5)
            .normalize_or_zero();
        let light = glam::Vec3::new(-0.5, -0.5, 0.70710677);
        Some(0.13 + 0.87 * normal.dot(light).max(0.))
    }
}

fn terrain(x: f32) -> [f32; 3] {
    const COLORS: [[u8; 3]; 6] = [
        [26, 54, 113],
        [27, 143, 159],
        [131, 189, 123],
        [221, 202, 126],
        [164, 103, 73],
        [249, 247, 238],
    ];
    let t = x * 5.;
    let i = (t as usize).min(4);
    std::array::from_fn(|k| {
        let a = f32::from(COLORS[i][k]);
        let b = f32::from(COLORS[i + 1][k]);
        (a + (b - a) * (t - i as f32)) / 255.
    })
}
