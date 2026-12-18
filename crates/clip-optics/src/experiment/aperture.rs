use super::*;
use crate::{
    formula::{Expr, parse_field},
    pupil::disk,
};
use std::f64::consts::TAU;

fn coverage(x: f64, width: f64, pitch: f64) -> f64 {
    ((x + 0.5 * pitch).min(0.5 * width) - (x - 0.5 * pitch).max(-0.5 * width)).max(0.) / pitch
}

fn speckle(x: f64, y: f64, cell: f64, seed: u32) -> C {
    // SplitMix64 on a physical cell ID keeps a screen fixed as pitch changes.
    let index = |v: f64| (v / cell).floor() as i64 as u32 as u64;
    let mut n =
        (index(x) << 32 | index(y)).wrapping_add(u64::from(seed).wrapping_mul(0x9e3779b97f4a7c15));
    n = (n ^ (n >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    n = (n ^ (n >> 27)).wrapping_mul(0x94d049bb133111eb);
    phasor((n ^ (n >> 31)) as f64 / u64::MAX as f64)
}

fn edge_average(x: f64, y: f64, pitch: f64, inside: impl Fn(f64, f64) -> bool) -> f64 {
    let mut count = 0;
    for j in 0..4 {
        for i in 0..4 {
            count += u32::from(inside(
                x + pitch * (i as f64 - 1.5) * 0.25,
                y + pitch * (j as f64 - 1.5) * 0.25,
            ));
        }
    }
    count as f64 / 16.
}

fn polygon(x: f64, y: f64, r: f64, blades: u8, pitch: f64) -> f64 {
    let angle = TAU / f64::from(blades);
    let limit = r * (angle * 0.5).cos();
    let delta = |a: f64, b: f64| {
        let theta = (b.atan2(a) + 0.5 * angle).rem_euclid(angle) - 0.5 * angle;
        a.hypot(b) * theta.cos() - limit
    };
    let d = delta(x, y);
    if d.abs() > pitch {
        return if d < 0. { 1. } else { 0. };
    }
    edge_average(x, y, pitch, |x, y| delta(x, y) <= 0.)
}

fn zone(x: f64, y: f64, s: &Experiment, pitch: f64) -> f64 {
    let lambda = s.design_nm * 1e-6;
    let inside = |x: f64, y: f64| {
        let r2 = x * x + y * y;
        let f = s.focal_mm;
        let opd = r2 / ((r2 + f * f).sqrt() + f);
        r2 <= s.radius_mm.powi(2) && (2. * opd / lambda).rem_euclid(2.) < 1.
    };
    edge_average(x, y, pitch, inside)
}

struct Screen<'a> {
    s: &'a Experiment,
    g: Grid,
    rotation: (f64, f64),
    formula: Option<(Expr, Expr)>,
}

impl Screen<'_> {
    fn apply(&self, x: f64, y: f64, wave: [C; 2]) -> Result<[C; 2], String> {
        use Kind::*;
        let s = self.s;
        let g = self.g;
        let r = s.radius_mm;
        let pitch = g.pitch_mm();
        let (sin, cos) = self.rotation;
        let (a, b) = (x * cos + y * sin, y * cos - x * sin);
        let width = s.slit_mm;
        let slit = |p| coverage(p, width, pitch) * coverage(b, 2. * r, pitch);
        let aperture = || disk(x, y, r, pitch);
        let transmission = match s.kind {
            Young => C::from((slit(a - 0.5 * s.period_mm) + slit(a + 0.5 * s.period_mm)).min(1.)),
            Slit => C::from(slit(a)),
            Grating => {
                let d = s.period_mm;
                C::from(slit((a + 0.5 * d).rem_euclid(d) - 0.5 * d) * coverage(a, 2. * r, pitch))
            }
            Blades => C::from(polygon(a, b, r, s.blades, pitch)),
            Airy => C::from(aperture()),
            ZonePlate => C::from(zone(a, b, s, pitch)),
            Poisson => C::from(1. - aperture()),
            Speckle => speckle(a, b, s.period_mm, s.seed) * aperture(),
            Stress => {
                let phase = s.retardance_nm * (x * x + y * y) / (r * r * g.nm());
                let axis = b.atan2(a).to_degrees() + s.angle_deg * 2.;
                let field = jones::element(wave, axis, [phasor(-phase * 0.5), phasor(phase * 0.5)]);
                return Ok(field.map(|v| v * aperture()));
            }
            Modulator => {
                let Some((amplitude, phase)) = &self.formula else {
                    return Err("Missing phase function.".into());
                };
                let t = amplitude.at(a, b, g.nm());
                let phi = phase.at(a, b, g.nm());
                if !t.is_finite() || !phi.is_finite() {
                    return Err(format!("Undefined screen at ({x:.4},{y:.4}) mm."));
                }
                C::from_polar(t.clamp(0., 1.) * aperture(), phi)
            }
            _ => return Err("This experiment needs a different propagator.".into()),
        };
        if transmission == C::default() {
            return Ok([C::default(); 2]);
        }
        let opd = s.aberration.opd_um(x / r, y / r);
        let h = transmission * phasor(opd * 1000. / g.nm());
        Ok(wave.map(|v| v * h))
    }
}

impl Experiment {
    fn aperture_warnings(&self, g: Grid) -> Vec<String> {
        use Kind::*;
        let mut warnings = Vec::new();
        let pitch = g.pitch_mm();
        let feature = match self.kind {
            Slit | Young => self.slit_mm,
            Grating => self.slit_mm.min(self.period_mm - self.slit_mm),
            ZonePlate => self.design_nm * 1e-6 * self.focal_mm / (2. * self.radius_mm),
            Speckle => self.period_mm,
            _ => self.radius_mm,
        };
        if feature < 2. * pitch {
            warnings.push("Aperture features span fewer than two samples. Increase grid resolution independently of padding.".into());
        }
        if self.radius_mm * 2. >= g.span_mm() {
            warnings.push("The screen extends outside the sampled window.".into());
        }
        if self.model == Propagation::FarField && self.distance_mm > 0. {
            let nf = self.radius_mm.powi(2) / (g.wavelength_mm() * self.distance_mm);
            if nf > 0.1 {
                warnings.push(format!("Fresnel number {nf:.2}. Treat this as a Fourier pattern. Near the aperture, use Fresnel or angular spectrum."));
            }
        }
        warnings
    }

    pub(super) fn diffract(
        &self,
        input: &Jones,
        cancel: &AtomicBool,
    ) -> Result<Observation, String> {
        let g = input.grid();
        let formula = if self.kind == Kind::Modulator {
            Some((parse_field(&self.amplitude)?, parse_field(&self.phase)?))
        } else {
            None
        };
        let screen = Screen {
            s: self,
            g,
            rotation: self.angle_deg.to_radians().sin_cos(),
            formula,
        };
        let mut s = Vec::with_capacity(g.size());
        let mut p = Vec::with_capacity(g.size());
        for (i, v) in input.samples().enumerate() {
            if i % g.side() == 0 {
                check(cancel)?;
            }
            let [x, y] = g.xy(i);
            let [a, b] = screen.apply(x, y, v)?;
            s.push(a);
            p.push(b);
        }
        let intermediate = Jones::new(Field::from_samples(g, s)?, Field::from_samples(g, p)?)?;
        let mut detector = intermediate.clone();
        check(cancel)?;
        detector.propagate(self.distance_mm, self.model)?;
        let mut warnings = self.aperture_warnings(g);
        if self.model != Propagation::FarField
            && detector
                .components()
                .iter()
                .any(|f| f.edge_fraction() > 0.02)
        {
            warnings.push(
                "Light at the detector boundary may wrap into the opposite edge. Increase padding."
                    .into(),
            );
        }
        Ok(Observation {
            intermediate,
            second: None,
            detector,
            ensemble: None,
            warnings,
        })
    }
}
