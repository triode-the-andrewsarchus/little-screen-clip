//! One to three cemented elements. Positive radii have their center to
//! the right of the vertex. All distances are millimetres.
use super::{Part, catalog};
use nalgebra::Vector3;
use serde::{Deserialize, Serialize};

pub(super) type Vec3 = Vector3<f64>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) enum Form {
    #[default]
    Round,
    VerticalPower,
    HorizontalPower,
    Anamorphic,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Face {
    pub radius: f64,
    pub conic: f64,
    #[serde(default)]
    pub radius_x: f64,
    #[serde(default)]
    pub conic_x: f64,
    // Edge contributions at the clear radius in micrometres, orders 4, 6, 8.
    pub departure: [f64; 3],
}

impl Face {
    pub fn spherical(radius: f64) -> Self {
        Self {
            radius,
            ..Self::default()
        }
    }
    // Returns sag and twice the derivative with respect to squared height.
    pub fn profile(self, r2: f64, half: f64) -> Option<(f64, f64)> {
        let c = if self.radius == 0. {
            0.
        } else {
            1. / self.radius
        };
        let disc = 1. - (1. + self.conic) * c * c * r2;
        if disc <= 1e-12 {
            return None;
        }
        let root = disc.sqrt();
        let u = r2 / (half * half);
        let [a, b, d] = self.departure;
        let correction = u * u * (a + u * (b + u * d)) * 0.001;
        let slope = u * (4. * a + u * (6. * b + u * 8. * d)) * 0.001 / (half * half);
        Some((c * r2 / (1. + root) + correction, c / root + slope))
    }

    /// Biconic sag and partial derivatives `dsag/dy`, `dsag/dz` for anamorphic faces.
    pub fn biconic_profile(self, y: f64, z: f64, half: f64) -> Option<(f64, f64, f64)> {
        let cy = if self.radius == 0. {
            0.
        } else {
            1. / self.radius
        };
        let cz = if self.radius_x == 0. {
            0.
        } else {
            1. / self.radius_x
        };
        let disc = 1. - (1. + self.conic) * cy * cy * y * y - (1. + self.conic_x) * cz * cz * z * z;
        if disc <= 1e-12 {
            return None;
        }
        let q = disc.sqrt();
        let denom = 1. + q;
        let s = cy * y * y + cz * z * z;
        let r2 = y * y + z * z;
        let u = r2 / (half * half);
        let [a, b, d] = self.departure;
        let correction = u * u * (a + u * (b + u * d)) * 0.001;
        let dep_slope = u * (4. * a + u * (6. * b + u * 8. * d)) * 0.001 / (half * half);
        let dsag_dy = (2. * cy * y) / denom
            + (s * (1. + self.conic) * cy * cy * y) / (denom * denom * q)
            + dep_slope * y;
        let dsag_dz = (2. * cz * z) / denom
            + (s * (1. + self.conic_x) * cz * cz * z) / (denom * denom * q)
            + dep_slope * z;
        Some((s / denom + correction, dsag_dy, dsag_dz))
    }

    /// Local ray relative to the vertex. Newton steps use the analytic
    /// gradient of x - sag(y,z), with a final aperture and residual check.
    pub fn intersect(self, origin: Vec3, dir: Vec3, half: f64, form: Form) -> Option<(f64, Vec3)> {
        if dir.x.abs() < 1e-10 {
            return None;
        }
        let mut t = -origin.x / dir.x;
        for _ in 0..14 {
            let p = origin + t * dir;
            let (sag, grad) = if form == Form::Anamorphic {
                let (sag, gy, gz) = self.biconic_profile(p.y, p.z, half)?;
                (sag, Vec3::new(1., -gy, -gz))
            } else {
                let y = if form == Form::HorizontalPower {
                    0.
                } else {
                    p.y
                };
                let z = if form == Form::VerticalPower { 0. } else { p.z };
                let (sag, slope) = self.profile(y * y + z * z, half)?;
                (sag, Vec3::new(1., -slope * y, -slope * z))
            };
            let residual = p.x - sag;
            if residual.abs() < 1e-9 {
                return (t > 1e-6 && p.y * p.y + p.z * p.z <= half * half + 1e-8)
                    .then(|| (t, grad.normalize()));
            }
            let derivative = dir.dot(&grad);
            if derivative.abs() < 1e-10 {
                return None;
            }
            t -= residual / derivative;
        }
        None
    }
    fn valid(self) -> bool {
        self.radius.abs() <= 50000.
            && self.conic.abs() <= 100.
            && self.radius_x.abs() <= 50000.
            && self.conic_x.abs() <= 100.
            && self.departure.iter().all(|v| v.abs() <= 5000.)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Prescription {
    pub form: Form,
    pub layers: usize,
    pub faces: [Face; 4],
    pub joins: [f64; 2],
    pub glass: [usize; 2],
}

impl Prescription {
    pub fn from_part(p: &Part) -> Self {
        let r = p.curv();
        Self {
            form: Form::Round,
            layers: 1,
            faces: [
                Face::spherical(r),
                Face::spherical(-r),
                Face::default(),
                Face::default(),
            ],
            joins: [0.5, 0.75],
            glass: [1, 0],
        }
    }
    pub fn set_layers(&mut self, n: usize) {
        if n == self.layers {
            return;
        }
        let rear = self.faces[self.layers];
        for i in self.layers..n {
            self.faces[i] = Face::default();
        }
        self.faces[n] = rear;
        self.layers = n;
        self.joins = if n == 3 {
            [1. / 3., 2. / 3.]
        } else {
            [0.5, 0.75]
        };
    }
    pub fn vertex(&self, i: usize, thick: f64) -> f64 {
        let at = if i == 0 {
            0.
        } else if i == self.layers {
            1.
        } else {
            self.joins[i - 1]
        };
        (at - 0.5) * thick
    }
    pub fn section(&self, p: &Part, i: usize, y: f64) -> Option<f64> {
        let r2 = if self.form == Form::HorizontalPower {
            0.
        } else {
            y * y
        };
        Some(self.vertex(i, p.thick) + self.faces[i].profile(r2, p.half)?.0)
    }
    pub fn media(&self, p: &Part, i: usize, nm: f64) -> (f64, f64) {
        let medium = |j: usize| match j {
            0 => 1.,
            1 => p.ior(nm),
            _ if j > self.layers => 1.,
            _ => {
                p.spectra.bulk[j - 1]
                    .as_ref()
                    .map_or_else(|| catalog::index(self.glass[j - 2], nm), |c| c.at(nm).re)
                    * (1. + p.air_shift)
            }
        };
        (medium(i), medium(i + 1))
    }
    pub fn valid(&self) -> bool {
        (1..=3).contains(&self.layers)
            && self.faces.iter().all(|f| f.valid())
            && self.joins.iter().all(|t| (0.0..=1.).contains(t))
            && self
                .glass
                .iter()
                .all(|i| *i < catalog::len() && !matches!(*i, catalog::CUSTOM | catalog::AGED))
    }
    pub fn check(&self, p: &Part) -> Result<f64, String> {
        let mut min = p.thick;
        for k in 0..=64 {
            let h = p.half * k as f64 / 64.;
            min = min.min(self.clearance(p, h, false)?);
            if self.form == Form::Anamorphic {
                min = min.min(self.clearance(p, h, true)?);
            }
        }
        Ok(min)
    }

    fn clearance(&self, p: &Part, h: f64, horizontal: bool) -> Result<f64, String> {
        let mut prev = f64::NEG_INFINITY;
        let mut gap = p.thick;
        let axis = if horizontal { "horizontal" } else { "vertical" };
        for i in 0..=self.layers {
            let face = self.faces[i];
            let sag = if horizontal {
                face.biconic_profile(0., h, p.half).map(|r| r.0)
            } else {
                face.profile(h * h, p.half).map(|r| r.0)
            };
            let Some(sag) = sag else {
                return Err(format!(
                    "Face {} ends before the {axis} rim. Increase its radius or reduce the half height.",
                    i + 1
                ));
            };
            let x = self.vertex(i, p.thick) + sag;
            if x - prev < 0.01 {
                return Err(format!(
                    "Faces {} and {} meet on the {axis} meridian at {:.2} mm. Increase thickness or reduce the half height.",
                    i,
                    i + 1,
                    h
                ));
            }
            gap = gap.min(x - prev);
            prev = x;
        }
        Ok(gap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn spherical_sag_conic_and_cylinder_have_correct_normals() {
        let mut face = Face::spherical(50.);
        let origin = Vec3::new(-10., 0., 30.);
        let (t, n) = face.intersect(origin, Vec3::x(), 40., Form::Round).unwrap();
        assert!((t - 20.).abs() < 1e-9 && (n - Vec3::new(0.8, 0., -0.6)).norm() < 1e-9);
        let (t, n) = face
            .intersect(origin, Vec3::x(), 40., Form::VerticalPower)
            .unwrap();
        assert_eq!((t, n), (10., Vec3::x()));
        face.conic = -1.;
        face.departure = [100., 0., 0.];
        let (s, d) = face.profile(900., 30.).unwrap();
        assert!((s - 9.1).abs() < 1e-10);
        let slope =
            (face.profile(900.001, 30.).unwrap().0 - face.profile(899.999, 30.).unwrap().0) / 0.001;
        assert!((slope - d).abs() < 1e-8);
    }
    #[test]
    fn horizontal_overlap_and_air_correction_cover_all_layers() {
        let mut p = Part::new(super::super::Kind::Thick, 0.);
        p.half = 20.;
        p.thick = 8.;
        let mut lens = Prescription::from_part(&p);
        lens.form = Form::Anamorphic;
        lens.faces[0].radius_x = 25.;
        lens.faces[1].radius_x = -25.;
        assert!(lens.check(&p).unwrap_err().contains("horizontal"));
        lens.set_layers(3);
        for i in 0..3 {
            p.air_shift = 0.;
            let n = lens.media(&p, i, 550.).1;
            p.air_shift = 0.0001;
            assert!((lens.media(&p, i, 550.).1 - n * 1.0001).abs() < 1e-10);
        }
    }
    #[test]
    fn cement_has_no_air_gap_and_bad_faces_are_detected() {
        let p = Part::new(super::super::Kind::Thick, 0.);
        let mut lens = Prescription::from_part(&p);
        lens.set_layers(2);
        assert!(lens.check(&p).is_ok());
        let (a, b) = lens.media(&p, 1, 587.56);
        assert!((a - 1.5168).abs() < 1e-4 && (b - 1.78472).abs() < 1e-4);
        lens.faces[1].radius = 31.;
        assert!(lens.check(&p).is_err());
        lens.layers = 99;
        assert!(!lens.valid());
    }
    #[test]
    fn biconic_anamorphic_matches_round_when_symmetric_and_separates_axes() {
        let mut face = Face::spherical(60.);
        face.conic = -0.5;
        face.radius_x = 60.;
        face.conic_x = -0.5;
        let ray = Vec3::new(-10., 12., 18.);
        let (t_round, n_round) = face.intersect(ray, Vec3::x(), 30., Form::Round).unwrap();
        let (t_ana, n_ana) = face
            .intersect(ray, Vec3::x(), 30., Form::Anamorphic)
            .unwrap();
        assert!((t_round - t_ana).abs() < 1e-9);
        assert!((n_round - n_ana).norm() < 1e-9);

        face.radius_x = 150.;
        let (_, ny) = face
            .intersect(Vec3::new(-10., 15., 0.), Vec3::x(), 30., Form::Anamorphic)
            .unwrap();
        let (_, nz) = face
            .intersect(Vec3::new(-10., 0., 15.), Vec3::x(), 30., Form::Anamorphic)
            .unwrap();
        assert!(ny.y.abs() > 2. * nz.z.abs());
    }
}
