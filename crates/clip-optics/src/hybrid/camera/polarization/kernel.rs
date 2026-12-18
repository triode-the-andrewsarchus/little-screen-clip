//! Construct a column of the local Mueller PSF for one signed image plane.
//! Equal weights and support for all four Stokes outputs preserve their
//! relative calibration. A signed kernel can have exactly zero integral.
use super::super::{
    convolution::{Kernel, Support, Target, wave_bins},
    raster::Patch,
};
use super::*;

struct Column {
    response: [Kernel; 2],
    integral: f64,
}

impl Column {
    pub fn new(
        spot: &Spot,
        operators: &Operators,
        support: &Support,
        pitch: f64,
        component: usize,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let mut unit = [0.; 4];
        unit[component] = 1.;
        let side = 2 * support.radius + 1;
        let count = support.fine.map_or(side * side, |g| g.size());
        let mut bins: [Vec<C>; 2] = std::array::from_fn(|_| vec![C::default(); count]);
        let mut integral = 0.;
        spot.visit(|index, xy, _| {
            // The operator and scalar spot arrays are constructed together.
            let h = operators.at(index);
            let [i, q, u, v] = h.transfer(unit);
            integral += i;
            let pair = [C::new(i, q), C::new(u, v)];
            if support.fine.is_some() {
                for (dst, val) in bins.iter_mut().zip(pair) {
                    dst[index] = val;
                }
            } else {
                let [x, y] = xy.map(|s| s / pitch + support.radius as f64);
                for (j, w) in crate::sampling::bilinear([side; 2], x, y) {
                    for (dst, val) in bins.iter_mut().zip(pair) {
                        dst[j] += w * val;
                    }
                }
            }
        });
        Ok(Self {
            response: integrate(support, bins, pitch, cancel)?,
            integral,
        })
    }
}

/// Apply detector integration to all entries of the column on exactly
/// the same grid. Cancellation is checked between the paired transforms.
fn integrate(
    support: &Support,
    bins: [Vec<C>; 2],
    pitch: f64,
    cancel: &AtomicBool,
) -> Result<[Kernel; 2], String> {
    let side = 2 * support.radius + 1;
    let [lower, upper] = bins.map(|v| {
        check(cancel)?;
        let values = match support.fine {
            Some(g) => wave_bins(g, v, pitch)?.1,
            None => v,
        };
        Ok::<_, String>(Kernel::packed(side, values.into_iter()))
    });
    Ok([lower?, upper?])
}

pub(super) struct Screen {
    planes: [[Vec<f64>; 2]; 2],
    width: usize,
    pub flux: Flux,
    area: f64,
    pitch: f64,
}

impl Screen {
    pub fn new([w, h]: [usize; 2], area: f64, pitch: f64, incident: f64) -> Self {
        Self {
            planes: std::array::from_fn(|_| std::array::from_fn(|_| vec![0.; w * h])),
            width: w,
            area,
            pitch,
            flux: Flux {
                incident,
                ..Flux::default()
            },
        }
    }

    pub fn expose(
        &mut self,
        spot: &Spot,
        operators: &Operators,
        patch: Patch<4>,
        support: &Support,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let gain = self.area / self.pitch.powi(2);
        let mut passed = 0.;
        let mut sampled = 0.;
        for (k, total) in patch.total.into_iter().enumerate() {
            check(cancel)?;
            let plane = patch.plane(k);
            if total == 0. && !plane.data.iter().any(|&v| v != 0.) {
                continue;
            }
            let column = Column::new(spot, operators, support, self.pitch, k, cancel)?;
            passed += total * self.area * column.integral;
            sampled += total * self.area * column.response[0].mass.re;
            for (dest, kernel) in self.planes.iter_mut().zip(column.response) {
                let target = Target::pair(dest, self.width, gain);
                kernel.convolve(patch.plane(k), target, cancel)?;
            }
        }
        self.flux.transmitted += passed;
        if support.truncated && passed > sampled {
            self.flux.truncated += passed - sampled;
        } else {
            self.flux.integration_error += sampled - passed;
        }
        Ok(())
    }

    pub fn finish(self, d: Detector, cancel: &AtomicBool) -> Result<Exposure<[f32; 4]>, String> {
        let mut flux = self.flux;
        flux.landed = self.planes[0][0].iter().sum::<f64>() * self.pitch.powi(2);
        let [w, h] = d.size;
        let mut samples = vec![[0.; 4]; w * h];
        for (j, plane) in self.planes.into_iter().flatten().enumerate() {
            let values = d.integrate(&plane, j != 0, cancel)?;
            for (dst, v) in samples.iter_mut().zip(values) {
                dst[j] = v;
            }
        }
        // Finite precision can move fully polarized or nearly extinguished
        // samples just outside the Stokes ball. Preserve I and azimuth.
        for cell in &mut samples {
            let [i, q, u, v] = *cell;
            let degree = q.hypot(u).hypot(v);
            if degree > i {
                flux.polarization_adjustment += f64::from(degree - i);
                for value in &mut cell[1..] {
                    *value *= i / degree;
                }
            }
            flux.collected += f64::from(i);
        }
        flux.collected *= d.pitch_mm.powi(2);
        flux.polarization_adjustment *= d.pitch_mm.powi(2);
        Ok(Exposure { samples, flux })
    }
}
