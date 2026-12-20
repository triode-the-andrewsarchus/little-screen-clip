//! Incoherent viewing through an on-axis entrance pupil.
//! Positions in the pupil are fractions of the clear diameter.
pub mod panel;
use crate::{
    C, check_cancelled,
    field::{Field, Grid, phasor},
};
use std::sync::atomic::AtomicBool;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Shape {
    #[default]
    Clear,
    Round,
    Segments,
    Survey,
    Eye,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Pupil {
    pub shape: Shape,
    pub angle_deg: f64,
    pub obstruction: f64,
    pub strut: f64,
    pub gap: f64,
    pub segment: usize,
    pub piston_nm: f64,
    pub missing: bool,
    /// Regular polygon inscribed in the circular pupil, disabled below three.
    pub sides: usize,
    /// Reflecting surface height relative to ideal focus, in micrometers.
    pub surface: crate::pupil::Aberration,
    pub diameter_mm: f64,
    pub opening: f64,
    pub lashes: bool,
    pub focus_d: f64,
    pub cylinder_d: f64,
    pub axis_deg: f64,
    pub spherical_um: f64,
}

impl Default for Pupil {
    fn default() -> Self {
        Self {
            shape: Shape::Clear,
            angle_deg: 0.,
            obstruction: 0.3,
            strut: 0.012,
            gap: 0.006,
            segment: 0,
            piston_nm: 0.,
            missing: false,
            sides: 0,
            surface: Default::default(),
            diameter_mm: 4.,
            opening: 1.,
            lashes: false,
            focus_d: 0.,
            cylinder_d: 0.,
            axis_deg: 0.,
            spherical_um: 0.06,
        }
    }
}

fn rotate(x: f64, y: f64, angle: f64) -> [f64; 2] {
    let (s, c) = angle.to_radians().sin_cos();
    [x * c + y * s, y * c - x * s]
}

// The central hexagon is absent. Horizontal flats and three half-spiders
// produce six strong spikes plus a weaker horizontal pair.
const H: f64 = 0.8660254037844386;
const R: f64 = 0.1145;
pub fn segment_center(i: usize) -> [f64; 2] {
    let mut k = 0;
    for r in -2i32..=2 {
        for q in -2i32..=2 {
            if (r + q).abs() > 2 || (r == 0 && q == 0) {
                continue;
            }
            if i == k {
                return [R * 1.5 * q as f64, R * H * (2 * r + q) as f64];
            }
            k += 1;
        }
    }
    [0., 0.]
}

pub fn segment_at(x: f64, y: f64, gap: f64) -> Option<usize> {
    static CENTERS: std::sync::LazyLock<[[f64; 2]; 18]> =
        std::sync::LazyLock::new(|| std::array::from_fn(segment_center));
    let apothem = R * H - gap * 0.5;
    CENTERS.iter().position(|[a, b]| {
        let v = (y - b).abs();
        v <= apothem && H * (x - a).abs() + 0.5 * v <= apothem
    })
}

impl Pupil {
    fn telescope(self, x: f64, y: f64) -> Option<f64> {
        let r = x.hypot(y);
        if r < self.obstruction * 0.5 {
            return None;
        }
        // Three peripheral pad shadows in the four-vane example.
        if self.shape == Shape::Round
            && [(0., -0.45), (0.39, 0.225), (-0.39, 0.225)]
                .iter()
                .any(|&(a, b)| (x - a).hypot(y - b) < 0.033)
        {
            return None;
        }
        let (arms, start) = match self.shape {
            Shape::Segments => (3, -90.),
            Shape::Survey => (6, 45.),
            _ => (4, 0.),
        };
        for i in 0..arms {
            let mut angle = start + 360. * i as f64 / arms as f64;
            if self.shape == Shape::Survey {
                angle = [77., 103., 193., 225., 315., 347.][i];
            }
            if self.shape == Shape::Segments {
                angle = [-90., 60., 120.][i];
            }
            let [a, b] = rotate(x, y, angle);
            if a >= 0. && b.abs() < 0.5 * self.strut {
                return None;
            }
        }
        if self.shape == Shape::Segments {
            let id = segment_at(x, y, self.gap)?;
            if self.segment == id {
                return (!self.missing).then_some(2. * self.piston_nm);
            }
        }
        Some(0.)
    }

    fn eye(self, x: f64, y: f64) -> Option<f64> {
        let half = self.opening * 0.5;
        let edge = half * (1. - 0.65 * x * x);
        if y.abs() > edge {
            return None;
        }
        let distance = y + edge;
        if self.lashes && distance < 0.19 {
            let u = x + distance * (0.24 + 0.25 * x);
            let slot = (u * 14.).round();
            let center = slot / 14. + 0.009 * (slot * 3.8).sin();
            if (u - center).abs() < 0.008 && distance < 0.14 + 0.045 * (slot * 1.7).cos() {
                return None;
            }
        }
        let rho2 = 4. * (x * x + y * y);
        let meridian = rotate(x, y, self.axis_deg)[1];
        // Half the vergence error times squared height, in micrometers.
        let defocus = 0.5
            * self.diameter_mm.powi(2)
            * (self.focus_d * rho2 / 4. + self.cylinder_d * meridian.powi(2));
        let spherical = self.spherical_um * crate::pupil::zernike(2. * x, 2. * y)[10];
        Some(1000. * (defocus + spherical))
    }

    pub fn sample(self, x: f64, y: f64) -> Option<f64> {
        if x * x + y * y > 0.25 {
            return None;
        }
        let [x, y] = rotate(x, y, self.angle_deg);
        if self.shape == Shape::Eye {
            return self.eye(x, y);
        }
        if self.sides >= 3 {
            let half = std::f64::consts::PI / self.sides as f64;
            let angle = (y.atan2(x) + half).rem_euclid(2. * half) - half;
            if x.hypot(y) * angle.cos() > 0.5 * half.cos() {
                return None;
            }
        }
        let piston = if self.shape == Shape::Clear {
            0.
        } else {
            self.telescope(x, y)?
        };
        Some(piston + 2000. * self.surface.opd_um(2. * x, 2. * y))
    }

    // Integrate complex amplitude and geometric clear area independently.
    fn integrate_cell(self, x: f64, y: f64, pitch: f64, nm: f64) -> (C, f64) {
        let mut field = C::default();
        let mut area = 0.;
        for dy in [-0.25, 0.25] {
            for dx in [-0.25, 0.25] {
                if let Some(opd) = self.sample(x + dx * pitch, y + dy * pitch) {
                    field += phasor(opd / nm) * 0.25;
                    area += 0.25;
                }
            }
        }
        (field, area)
    }

    /// Approximate a flat 80 nm passband with five equal-weight midpoints.
    /// Intensities share the central wavelength's angular sampling.
    pub fn band(self, side: usize, nm: f64, cancel: &AtomicBool) -> Result<Spot, String> {
        let mut center = self.diffraction(side, nm, cancel)?;
        for offset in [-32., -16., 16., 32.] {
            let s = self.diffraction(side, nm + offset, cancel)?;
            center.max_step = center.max_step.max(s.max_step);
            s.deposit(side, center.step_rad, |i, value| center.energy[i] += value);
        }
        let sum: f64 = center.energy.iter().sum();
        for value in &mut center.energy {
            *value /= sum;
        }
        Ok(center)
    }

    /// The FFT spans three pupil diameters. Each output cell subtends λ/(3D).
    pub fn diffraction(self, side: usize, nm: f64, cancel: &AtomicBool) -> Result<Spot, String> {
        let pitch = 3. / side as f64;
        let grid = Grid::new(side, pitch * self.diameter_mm, nm)?;
        let mut field = Field::generate(grid, |_, _| C::default());
        let mut max_step: f64 = 0.;
        let mut last = vec![None; side];
        let mut throughput = 0.;
        for (j, row) in field.samples_mut().chunks_mut(side).enumerate() {
            check_cancelled(cancel)?;
            let y = (j as f64 - side as f64 / 2.) * pitch;
            if y.abs() > 0.5 + pitch {
                continue;
            }
            let mut prev = None;
            for (i, z) in row.iter_mut().enumerate() {
                let x = (i as f64 - side as f64 / 2.) * pitch;
                if x.abs() > 0.5 + pitch {
                    continue;
                }
                let center = self.sample(x, y);
                if let Some(v) = center {
                    for u in [prev, last[i]].into_iter().flatten() {
                        let delta: f64 = v - u;
                        max_step = max_step.max(delta.abs() / nm);
                    }
                }
                prev = center;
                last[i] = center;
                let (value, area) = self.integrate_cell(x, y, pitch, nm);
                *z = value;
                throughput += area;
            }
        }
        field.fft(false);
        let sum = field.samples().iter().map(|z| z.norm_sqr()).sum::<f64>();
        if !sum.is_finite() || sum <= 0. {
            return Err("No light passed the sampled pupil.".into());
        }
        let energy = field.samples().iter().map(|z| z.norm_sqr() / sum).collect();
        Ok(Spot {
            energy,
            side,
            step_rad: nm * 1e-6 / (3. * self.diameter_mm),
            area: throughput * pitch * pitch * 4. / std::f64::consts::PI,
            max_step,
        })
    }
}

pub struct Spot {
    pub energy: Vec<f64>,
    pub side: usize,
    pub step_rad: f64,
    pub area: f64,
    pub max_step: f64,
}

impl Spot {
    fn deposit(&self, side: usize, step_rad: f64, mut add: impl FnMut(usize, f64)) -> f64 {
        let mut retained = 0.;
        let half = side as f64 * 0.5;
        let at = |i: usize| half + (i as f64 - self.side as f64 / 2.) * self.step_rad / step_rad;
        for (i, &power) in self.energy.iter().enumerate() {
            let (x, y) = (at(i % self.side), at(i / self.side));
            if !(1.0..side as f64 - 1.).contains(&x) || !(1.0..side as f64 - 1.).contains(&y) {
                continue;
            }
            retained += power;
            for (j, weight) in crate::sampling::bilinear([side; 2], x, y) {
                add(j, power * weight);
            }
        }
        retained
    }

    fn transfer(&self, grid: Grid, step_rad: f64) -> Result<(Field, f64), String> {
        let mut kernel = Field::generate(grid, |_, _| C::default());
        let retained = self.deposit(grid.side(), step_rad, |i, power| {
            kernel.samples_mut()[i].re += power
        });
        if retained < 1e-12 {
            return Err("Increase the image field angle.".into());
        }
        kernel.fft(false);
        Ok((kernel, retained))
    }

    /// Resample by depositing flux, then convolve on a zero-padded grid.
    /// Exclude support beyond the guard band and report the omitted energy.
    pub fn blur(
        &self,
        pixels: &mut [f32],
        [w, h]: [usize; 2],
        step_rad: f64,
    ) -> Result<f64, String> {
        let side = w
            .max(h)
            .checked_mul(2)
            .and_then(usize::checked_next_power_of_two)
            .ok_or("Image too large")?
            .max(8);
        let grid = Grid::new(side, 1., 550.)?;
        if pixels.len() != w * h || w.min(h) == 0 || !(step_rad > 0. && step_rad.is_finite()) {
            return Err("Invalid detector sampling".into());
        }
        let (kernel, retained) = self.transfer(grid, step_rad)?;
        let mut field = Field::generate(grid, |_, _| C::default());
        for (row, src) in field.samples_mut().chunks_mut(side).zip(pixels.chunks(w)) {
            for (v, &s) in row.iter_mut().zip(src) {
                v.re = s as f64;
            }
        }
        field.filter(kernel.samples());
        for (row, dst) in field.samples().chunks(side).zip(pixels.chunks_mut(w)) {
            for (v, s) in row.iter().zip(dst) {
                *s = (v.re * side as f64 / retained).max(0.) as f32;
            }
        }
        Ok(1. - retained)
    }
}

#[cfg(test)]
mod tests;
