//! Collimated two-arm interferometers and the lossless Airy etalon.
//! A reciprocal splitter has t = √(1-R) and r = i√R. Each external mirror
//! contributes −1. Common arm piston is retained, not subtracted from fields.
use super::*;

impl Experiment {
    /// Signed path difference of the two fields at the observing plane.
    pub fn opd_mm(&self, x: f64, y: f64) -> f64 {
        let (sin, cos) = self.angle_deg.to_radians().sin_cos();
        let tilt = 0.001 * self.tilt_mrad;
        let transverse = x * cos + y * sin;
        let delay = self.delay_um * 0.001;
        match self.kind {
            Kind::Michelson => 2. * delay + transverse * (2. * tilt).sin(),
            Kind::Rings => {
                let r2 = x * x + y * y;
                let radius = self.focal_mm;
                2. * (delay
                    + r2 / (radius + (radius * radius - r2).max(0.).sqrt())
                    + transverse * tilt.tan())
            }
            Kind::Etalon => 2. * (delay + transverse * tilt.tan()),
            _ => delay + transverse * tilt.sin(),
        }
    }

    pub fn coherence(&self, opd_mm: f64) -> f64 {
        if self.coherence_um > 0. {
            self.overlap * (-0.5 * (1000. * opd_mm / self.coherence_um).powi(2)).exp()
        } else {
            self.overlap
        }
    }

    fn amplitudes(&self, lambda: f64) -> [C; 2] {
        let r = self.reflectivity;
        let common = match self.kind {
            Kind::Michelson => -phasor(200. / lambda),
            Kind::Rings => return [C::from(0.5), C::from(-0.5)],
            _ => -phasor(100. / lambda),
        };
        if self.bright_port {
            [common * C::i() * (r * (1. - r)).sqrt(); 2]
        } else {
            [common * (1. - r), -common * r]
        }
    }

    fn arm_b(&self, v: [C; 2], phase: C, nm: f64) -> [C; 2] {
        let (sin, cos) = self.arm_deg.to_radians().sin_cos();
        let [a, b] = jones::element(v, 45., [C::from(1.), phasor(self.retardance_nm / nm)]);
        [(a * cos - b * sin) * phase, (a * sin + b * cos) * phase]
    }

    /// The two paths at one wavelength are combined as a coherent
    /// reference plus the diagonal part of their mutual intensity matrix.
    fn recombine(&self, a: &Jones, b: &Jones) -> (Jones, Option<Vec<[f64; 4]>>) {
        let mut wave = a.clone();
        let mut other = b.samples();
        wave.map(|_, _, v| {
            let q = other.next().unwrap_or_default();
            [v[0] + q[0], v[1] + q[1]]
        });
        let mixed = self.overlap < 1. || self.coherence_um > 0.;
        let ensemble = mixed.then(|| {
            a.samples()
                .zip(b.samples())
                .zip(wave.samples())
                .enumerate()
                .map(|(i, ((a, b), sum))| {
                    let [x, y] = wave.grid().xy(i);
                    let gamma = self.coherence(self.opd_mm(x, y));
                    let [a, b, total] = [a, b, sum].map(jones::stokes);
                    std::array::from_fn(|k| gamma * total[k] + (1. - gamma) * (a[k] + b[k]))
                })
                .collect()
        });
        (wave, ensemble)
    }

    pub(super) fn interfere(
        &self,
        input: &Jones,
        cancel: &AtomicBool,
    ) -> Result<Observation, String> {
        let g = input.grid();
        let lambda = g.wavelength_mm();
        let mut a = input.clone();
        let mut b = input.clone();
        let mut warnings = vec![];
        let angular = self.tilt_mrad.abs() * 0.001;
        let slope = match self.kind {
            Kind::Rings => 2. * (angular + g.span_mm() * 0.5 / self.focal_mm),
            Kind::Michelson | Kind::Etalon => 2. * angular,
            _ => angular,
        };
        if slope * g.pitch_mm() > 0.5 * lambda {
            warnings.push("The fringe carrier exceeds Nyquist. Reduce tilt, narrow the field of view or increase samples.".into());
        }
        if self.kind == Kind::Etalon {
            return self.etalon(input, warnings);
        }
        let [t, u] = self.amplitudes(lambda);
        a.map(|_, _, v| v.map(|z| z * t));
        check(cancel)?;
        b.map(|x, y, v| {
            let phase = u * phasor(self.opd_mm(x, y) / lambda);
            self.arm_b(v, phase, g.nm())
        });
        if let Some(axis) = self.analyzer {
            a.analyzer(axis, 0.);
            b.analyzer(axis, 0.);
        }
        check(cancel)?;
        let (detector, ensemble) = self.recombine(&a, &b);
        Ok(Observation {
            intermediate: a,
            second: Some(b),
            detector,
            ensemble,
            warnings,
        })
    }

    fn etalon(&self, input: &Jones, mut warnings: Vec<String>) -> Result<Observation, String> {
        let g = input.grid();
        let lambda = g.wavelength_mm();
        let r = self.reflectivity;
        let slope = (self.tilt_mrad * 0.001).tan().abs();
        if self.delay_um * 0.001 <= slope * g.span_mm() / 2f64.sqrt() {
            return Err(
                "Increase the etalon gap. The wedge crosses zero thickness on the current grid."
                    .into(),
            );
        }
        let width = (1. - r) / (2. * std::f64::consts::PI * r.sqrt().max(1e-12));
        if 2. * slope * g.pitch_mm() / lambda > width * 0.5 {
            warnings.push("Narrow etalon resonances may be undersampled. Increase resolution or reduce reflectivity.".into());
        }
        let mut detector = input.clone();
        detector.map(|x, y, v| {
            let d = self.opd_mm(x, y) / lambda;
            let h = (1. - r) * phasor(0.5 * d) / (C::from(1.) - phasor(d) * r);
            v.map(|z| z * h)
        });
        let mut first = input.clone();
        first.map(|x, y, v| v.map(|z| z * (1. - r) * phasor(0.5 * self.opd_mm(x, y) / lambda)));
        if let Some(axis) = self.analyzer {
            detector.analyzer(axis, 0.);
            first.analyzer(axis, 0.);
        }
        Ok(Observation {
            intermediate: first,
            second: None,
            detector,
            ensemble: None,
            warnings,
        })
    }
}
