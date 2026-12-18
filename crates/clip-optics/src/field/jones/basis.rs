use serde::{Deserialize, Serialize};
pub type Stokes = [f64; 4];

/// Orientation and ellipticity of the first eigenpolarization, in the
/// same S/P convention as [`crate::field::jones::vector`].
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Axis {
    pub angle_deg: f64,
    pub ellipticity_deg: f64,
}

impl Axis {
    pub fn valid(self) -> bool {
        self.angle_deg.abs() <= 180. && self.ellipticity_deg.abs() <= 45.
    }

    pub fn basis(self) -> Basis {
        let (sa, ca) = (2. * self.angle_deg).to_radians().sin_cos();
        let (se, ce) = (2. * self.ellipticity_deg).to_radians().sin_cos();
        Basis { sa, ca, se, ce }
    }
}

#[derive(Clone, Copy)]
pub struct Basis {
    pub(crate) sa: f64,
    pub(crate) ca: f64,
    pub(crate) se: f64,
    pub(crate) ce: f64,
}

impl Basis {
    pub fn resolve(self, [i, q, u, v]: Stokes) -> Stokes {
        let a = self.ca * q + self.sa * u;
        [
            i,
            self.ce * a + self.se * v,
            self.ca * u - self.sa * q,
            self.ce * v - self.se * a,
        ]
    }

    pub fn restore(self, [i, q, u, v]: Stokes) -> Stokes {
        let a = self.ce * q - self.se * v;
        [
            i,
            self.ca * a - self.sa * u,
            self.sa * a + self.ca * u,
            self.se * q + self.ce * v,
        ]
    }

    /// Irradiance transmitted by an ideal elliptical analyzer.
    pub fn analyze(self, light: Stokes) -> f64 {
        let [i, q, ..] = self.resolve(light);
        (0.5 * (i + q)).max(0.)
    }
}

pub(crate) fn validate([i, q, u, v]: Stokes) -> Result<(), String> {
    let polarized = q.hypot(u).hypot(v);
    if !(0.0..=1e30).contains(&i) || !polarized.is_finite() || polarized > i * (1. + 1e-5) {
        return Err("An emitter needs finite physical Stokes samples.".into());
    }
    Ok(())
}
