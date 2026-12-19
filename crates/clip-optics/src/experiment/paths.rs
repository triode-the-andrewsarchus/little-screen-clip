//! Combine collimated beams on one paraxial detector. Each arriving field
//! already carries its propagation and interface phases. A small residual
//! incidence angle adds a phase ramp about the central ray's own intercept.
use super::*;

#[derive(Clone, Copy, Debug, Default)]
pub struct Projection {
    /// Optical path of the central ray including propagation to the detector.
    pub length_mm: f64,
    /// Intercept in detector coordinates, positive along S × k_detector.
    pub offset_mm: f64,
    /// Direction cosine along the detector's positive Y.
    pub slope: f64,
}

impl Projection {
    pub fn path(self, y: f64) -> f64 {
        self.length_mm + self.slope * (y - self.offset_mm)
    }

    /// Align the envelope and carrier. Neglect second-order foreshortening
    /// and the short propagation across the tilted receiving plane.
    pub fn register(self, wave: &mut Jones) -> Result<(), String> {
        if !(0.0..=1e9).contains(&self.length_mm) || !(-0.01..=0.01).contains(&self.slope) {
            return Err("Use a finite optical path and detector tilt within 10 mrad.".into());
        }
        wave.translate_y(self.offset_mm)?;
        let cycles_per_mm = self.slope / wave.grid().wavelength_mm();
        if cycles_per_mm != 0. {
            wave.map(|_, y, v| {
                let phase = phasor(cycles_per_mm * (y - self.offset_mm));
                v.map(|z| z * phase)
            });
        }
        Ok(())
    }
}

/// Gaussian first-order temporal coherence with an independent incoherent
/// fraction per path. Both factors preserve a positive coherence matrix.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Coherence {
    /// Shared mode fraction in [0,1].
    pub overlap: f64,
    /// RMS scale of the amplitude envelope. Zero denotes infinite length.
    pub length_um: f64,
}
impl Default for Coherence {
    fn default() -> Self {
        Self {
            overlap: 1.,
            length_um: 0.,
        }
    }
}

impl Coherence {
    pub fn valid(self) -> bool {
        (0.0..=1.).contains(&self.overlap) && (0.0..=1e8).contains(&self.length_um)
    }
    pub fn degree(self, opd_mm: f64) -> f64 {
        if self.length_um > 0. {
            self.overlap * (-0.5 * (1000. * opd_mm / self.length_um).powi(2)).exp()
        } else {
            self.overlap
        }
    }

    fn mixture(
        self,
        arrivals: &[(Projection, Jones)],
        g: Grid,
        cancel: &AtomicBool,
    ) -> Result<Vec<[f64; 4]>, String> {
        let n = g.side();
        let mut out = vec![[0.; 4]; g.size()];
        crate::try_tiles(out.chunks_exact_mut(n).enumerate(), |(row, samples)| {
            check(cancel)?;
            let y = g.xy(row * n)[1];
            for (k, (path, beam)) in arrivals.iter().enumerate() {
                let [s, p] = line(beam, row, n);
                add_direct(samples, s, p);
                for (other, wave) in &arrivals[..k] {
                    let degree = self.degree(path.path(y) - other.path(y));
                    if degree != 0. {
                        let [a, b] = line(wave, row, n);
                        for i in 0..n {
                            add_cross(&mut samples[i], [s[i], p[i]], [a[i], b[i]], degree);
                        }
                    }
                }
            }
            Ok::<_, String>(())
        })?;
        Ok(out)
    }

    /// All fields must be registered on the same grid. Choose the arrival
    /// and its cyclic successor to inspect after summing the fields. The
    /// selection never changes the floating-point accumulation order.
    pub fn detect(
        self,
        mut arrivals: Vec<(Projection, Jones)>,
        inspect: usize,
        cancel: &AtomicBool,
    ) -> Result<Observation, String> {
        let Some((_, first)) = arrivals.first() else {
            return Err("No field reached this detector.".into());
        };
        let g = first.grid();
        if !self.valid() || arrivals.iter().any(|(_, w)| w.grid() != g) {
            return Err("Check path coherence and use a common detector grid.".into());
        }
        check(cancel)?;
        let mut detector = first.clone();
        let (low, high) = arrivals.iter().fold((0f64, 0f64), |(lo, hi), (path, _)| {
            (lo.min(path.slope), hi.max(path.slope))
        });
        for (_, wave) in &arrivals[1..] {
            check(cancel)?;
            for (dst, src) in detector.components_mut().into_iter().zip(wave.components()) {
                for (a, b) in dst.samples_mut().iter_mut().zip(src.samples()) {
                    *a += b;
                }
            }
        }
        let mut warnings = Vec::new();
        if (high - low) * g.pitch_mm() > 0.5 * g.wavelength_mm() {
            warnings.push("Carrier or path-pair fringes exceed Nyquist. Increase detector samples or reduce tilt.".into());
        }
        let ensemble = if arrivals.len() > 1 && self != Self::default() {
            Some(self.mixture(&arrivals, g, cancel)?)
        } else {
            None
        };
        let selected = inspect % arrivals.len();
        arrivals.rotate_left(selected);
        let mut paths = arrivals.into_iter().map(|(_, v)| v);
        Ok(Observation {
            intermediate: paths.next().unwrap(),
            second: paths.next(),
            detector,
            ensemble,
            warnings,
        })
    }
}

fn line(wave: &Jones, row: usize, n: usize) -> [&[C]; 2] {
    wave.components().map(|c| &c.samples()[row * n..][..n])
}

fn add_direct(samples: &mut [[f64; 4]], s: &[C], p: &[C]) {
    for ((dst, &a), &b) in samples.iter_mut().zip(s).zip(p) {
        for (u, v) in dst.iter_mut().zip(jones::stokes([a, b])) {
            *u += v;
        }
    }
}

// Stokes(A+B) − Stokes(A) − Stokes(B), expanded to retain weak arms.
fn add_cross(dst: &mut [f64; 4], [s, p]: [C; 2], [a, b]: [C; 2], degree: f64) {
    let x = (s * a.conj()).re;
    let y = (p * b.conj()).re;
    let z = p * a.conj() + b * s.conj();
    for (u, v) in dst.iter_mut().zip([x + y, x - y, z.re, z.im]) {
        *u += 2. * degree * v;
    }
}

#[cfg(test)]
mod tests;
