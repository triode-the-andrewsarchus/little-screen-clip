//! Full-size photographic relays. A single padded FFT spans the photograph.
//! Only the local pixel operations may be tiled. Splitting the FFT at tile
//! boundaries would change the spatial frequencies passed by a physical mask.
use super::{C, Field};
use crate::field::Grid;
use std::sync::atomic::{AtomicBool, Ordering};

pub const MAX_SIDE: usize = 8192;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct Layout {
    size: [usize; 2],
    side: usize,
}

fn efficient(mut n: usize) -> bool {
    if n % 2 != 0 {
        return false;
    }
    for radix in [2, 3, 5] {
        while n % radix == 0 {
            n /= radix;
        }
    }
    n == 1
}

impl Layout {
    /// Keeps the original sample pitch and rounds the padded window up
    /// to an even 5-smooth side, without stretching the shorter edge.
    pub fn new(size: [u32; 2], padding: f64) -> Result<Self, String> {
        if size.contains(&0) || !(1.0..=4.).contains(&padding) {
            return Err("Choose a nonempty image and 1× to 4× native padding.".into());
        }
        let need = (f64::from(size[0].max(size[1])) * padding).ceil() as usize;
        let side = (need.max(8)..=MAX_SIDE).find(|&n| efficient(n))
            .ok_or_else(|| format!("A {need}-pixel window exceeds the {MAX_SIDE}-sample limit. Reduce padding or crop the source."))?;
        Ok(Self {
            size: size.map(|v| v as usize),
            side,
        })
    }

    pub fn side(self) -> usize {
        self.side
    }

    pub fn pixels(self) -> usize {
        self.size[0] * self.size[1]
    }

    /// Physical length is measured along the long side of the unpadded image.
    pub fn grid(self, long_mm: f64, nm: f64) -> Result<Grid, String> {
        Grid::sampled(
            self.side,
            long_mm / self.size[0].max(self.size[1]) as f64,
            nm,
        )
    }

    pub fn corner(self) -> [usize; 2] {
        self.size.map(|w| self.side / 2 - w / 2)
    }

    /// Maps a sample in the square object window to the rectangular photo.
    /// Outside the source support, the field must be zero even for phase slides.
    pub fn source(self, i: usize) -> Option<usize> {
        let [left, top] = self.corner();
        let x = (i % self.side).checked_sub(left)?;
        let y = (i / self.side).checked_sub(top)?;
        let [w, h] = self.size;
        (x < w && y < h).then_some(y * w + x)
    }

    /// Index in the detector FFT array for a pixel in the output crop.
    /// Two forward transforms send j to −j modulo N. With an even original
    /// width this crop starts one pixel past the input's left edge.
    pub fn detector(self, pixel: usize, upright: bool) -> usize {
        let [left, top] = self.corner();
        let i = if upright {
            pixel
        } else {
            self.pixels() - 1 - pixel
        };
        let x = left + i % self.size[0];
        let y = top + i / self.size[0];
        ((self.side - y) % self.side) * self.side + (self.side - x) % self.side
    }

    /// Fill only the illuminated rectangle, directly from a linear sample
    /// reader. Allocation is fallible before the first write to the window.
    pub fn object(
        self,
        grid: Grid,
        cancel: &AtomicBool,
        sample: impl Fn(usize) -> C + Send + Sync,
    ) -> Result<Field, String> {
        if grid.side() != self.side {
            return Err("The photo and field have different FFT windows.".into());
        }
        let mut data = Vec::new();
        data.try_reserve_exact(grid.size())
            .map_err(|_| "Cannot allocate the native optical field.")?;
        data.resize(grid.size(), C::default());
        let [w, h] = self.size;
        let [left, top] = self.corner();
        let start = top * self.side;
        let image = &mut data[start..start + h * self.side];
        crate::try_tiles(
            image.chunks_mut(16 * self.side).enumerate(),
            |(k, lines)| {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Cancelled".to_owned());
                }
                for (row, line) in lines.chunks_exact_mut(self.side).enumerate() {
                    let j = (k * 16 + row) * w;
                    for (col, z) in line[left..left + w].iter_mut().enumerate() {
                        *z = sample(j + col);
                    }
                }
                Ok(())
            },
        )?;
        Field::from_samples(grid, data)
    }
}

#[cfg(test)]
mod tests;
