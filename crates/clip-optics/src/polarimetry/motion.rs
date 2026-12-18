//! Estimate apparent local motion from disjoint total-intensity images.
//! Work on registered linear previews. The result is a diagnostic, never
//! a warp, correction, or automatic change to a measured Stokes vector.
//!
//! See [Stanford CS231A optical flow notes](https://web.stanford.edu/class/cs231a/course_notes/09-optical-flow.pdf).
mod flow;
mod groups;
use super::{Fit, MAX_EXPOSURES};
use flow::Image;
use groups::Group;
use std::sync::atomic::{AtomicBool, Ordering};

const STEP: usize = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Finding {
    /// Too little valid texture to constrain displacement in both axes.
    #[default]
    Unknown,
    /// Residuals or displacement are below the detection threshold.
    Quiet,
    /// A significant change did not fit a small translation.
    Unresolved,
    /// Best local displacement in registered preview samples.
    Shift { pixels: [f32; 2], explained: f32 },
}

impl Finding {
    fn rank(self) -> f32 {
        match self {
            Self::Unknown => 0.,
            Self::Quiet => 1.,
            Self::Unresolved => 2.,
            Self::Shift { explained, .. } => 3. + explained,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Cell {
    group: usize,
    finding: Finding,
}

pub struct Map {
    size: [usize; 2],
    groups: Vec<Vec<usize>>,
    cells: Vec<Cell>,
}

impl Map {
    /// Reference bracket, comparison bracket and displacement evidence.
    /// Each bracket lists zero-based analyzer slot numbers.
    pub fn at(&self, x: usize, y: usize) -> Option<(&[usize], &[usize], Finding)> {
        let [w, h] = self.size;
        if x >= w || y >= h {
            return None;
        }
        let cell = self.cells[(y / STEP) * w.div_ceil(STEP) + x / STEP];
        Some((&self.groups[0], &self.groups[cell.group], cell.finding))
    }

    fn compare(
        &mut self,
        reference: &[Image],
        other: &[Image],
        group: usize,
        noise: f64,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let [w, h] = self.size;
        let rows = self.cells.chunks_mut(w.div_ceil(STEP)).enumerate();
        crate::try_tiles(rows, |(j, row)| {
            cancelled(cancel)?;
            let middle = |k: usize, side: usize| (k * STEP + STEP / 2).min(side - 1);
            for (i, cell) in row.iter_mut().enumerate() {
                let p = [middle(i, w), middle(j, h)];
                let finding = flow::estimate(reference, other, noise, p);
                if cell.group == 0 || finding.rank() > cell.finding.rank() {
                    *cell = Cell { group, finding };
                }
            }
            Ok(())
        })
    }
}

fn cancelled(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err("Cancelled".into())
    } else {
        Ok(())
    }
}

/// Read registered linear RGB by exposure, column, row. The noise floor
/// is the standard deviation of one independent sensor sample. Omit the
/// map when the calibration cannot independently reconstruct intensity
/// at least twice. Storage stays bounded at preview resolution.
pub fn estimate(
    size: [u32; 2],
    fits: &[Fit; 3],
    gains: &[f32],
    white: f64,
    noise: f64,
    sample: impl Fn(usize, u32, u32) -> [f32; 3] + Sync,
    cancel: &AtomicBool,
) -> Result<Option<Map>, String> {
    cancelled(cancel)?;
    if size.into_iter().min().unwrap_or_default() < 12 || fits[0].redundancy() == 0 {
        return Ok(None);
    }
    if gains.len() > MAX_EXPOSURES || fits.iter().any(|f| f.rows.len() != gains.len()) {
        return Err("Motion analysis requires matching exposure and calibration counts.".into());
    }
    let [width, height] = size.map(|v| v as usize);
    if u64::from(size[0]) * u64::from(size[1]) > 2_097_152 {
        return Err("Motion analysis requires registered previews up to 2 megapixels.".into());
    }
    let groups = groups::independent(fits, gains);
    let Some(first) = groups.first() else {
        return Ok(None);
    };
    let images = |g: &Group| -> Result<Vec<Image>, String> {
        let mut data = vec![0.; width * height];
        crate::try_tiles(data.chunks_mut(width).enumerate(), |(y, row)| {
            cancelled(cancel)?;
            for (x, v) in row.iter_mut().enumerate() {
                *v = g.read(|slot| sample(slot, x as u32, y as u32), white);
            }
            Ok::<_, String>(())
        })?;
        Ok(Image {
            width,
            height,
            data,
        }
        .pyramid())
    };
    let reference = images(first)?;
    let mut map = Map {
        size: [width, height],
        groups: groups.iter().map(|g| g.slots.clone()).collect(),
        cells: vec![Cell::default(); width.div_ceil(STEP) * height.div_ceil(STEP)],
    };
    for (j, group) in groups.iter().enumerate().skip(1) {
        let other = images(group)?;
        map.compare(
            &reference,
            &other,
            j,
            noise * first.gain.hypot(group.gain),
            cancel,
        )?;
    }
    Ok(Some(map))
}

#[cfg(test)]
mod tests;
