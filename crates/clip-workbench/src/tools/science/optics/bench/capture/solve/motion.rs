//! Apparent motion is estimated once on the registered linear previews.
//! Relate a native pixel to its own preview cell through uncropped centers.
use super::{Frame, Options, Registration};
use clip_optics::polarimetry::motion::{self, Finding};
use std::sync::{Arc, atomic::AtomicBool};

pub(super) struct Comparison {
    start: [u32; 2],
    working: [u32; 2],
    map: motion::Map,
}

impl Registration {
    pub(super) fn track(
        &mut self,
        images: &[Frame<'_>],
        o: &Options,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let result = motion::estimate(
            self.size,
            self.calibration.nominal(),
            &self.gain,
            o.white,
            o.noise,
            |k, x, y| {
                let sample = self.sample(k, &images[k], x, y);
                if sample.peak.iter().any(|v| f64::from(*v) >= o.white) {
                    [f32::NAN; 3]
                } else {
                    sample.value
                }
            },
            cancel,
        )?;
        self.comparison = result.map(|map| {
            Arc::new(Comparison {
                start: self.start,
                working: self.working,
                map,
            })
        });
        Ok(())
    }

    pub fn motion_at(&self, point: [u32; 2]) -> Option<(&[usize], &[usize], Finding)> {
        let m = self.comparison.as_ref()?;
        let [x, y] = [0, 1].map(|k| {
            let center = f64::from(self.start[k] + point[k]) + 0.5;
            let position = center * f64::from(m.working[k]) / f64::from(self.working[k]);
            (position as usize).checked_sub(m.start[k] as usize)
        });
        let (a, b, mut finding) = m.map.at(x?, y?)?;
        if let Finding::Shift { pixels, .. } = &mut finding {
            for (k, v) in pixels.iter_mut().enumerate() {
                *v *= self.original[k] as f32 / m.working[k] as f32;
            }
        }
        Some((a, b, finding))
    }

    pub(super) fn motion_color(&self, point: [u32; 2], brightness: u8) -> [u8; 3] {
        let level = brightness / 2;
        match self.motion_at(point).map(|v| v.2).unwrap_or_default() {
            Finding::Unknown => [level / 2, level / 2, level / 2 + 58],
            Finding::Quiet => [level; 3],
            Finding::Unresolved => [235, 174, 52],
            Finding::Shift { explained, .. } => [255, 45, (100. * explained) as u8],
        }
    }
}
