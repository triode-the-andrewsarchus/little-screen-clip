//! Radiance samples on a reference plane and a calibrated angular grid.
//!
//! All views share the same rectangular reference plane at z = 0.
//! Coordinates increase right and down. Positive z is the launch direction.
//! The grid contains registered subaperture views or parallel-ray images.
//! Each view retains the Stokes basis of its launch ray. Distinct rays are
//! mutually incoherent. No phase or unmeasured parallax is inferred.
mod frame;
mod render;
mod stack;
mod target;
use crate::sampling::bilinear;
pub use frame::{Frame, Radiance};
pub use render::Aim;
use serde::{Deserialize, Serialize};
pub use stack::Stack;
pub use target::target;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Plane {
    /// Center of projection of each view, in mm at the stated distance.
    Pupil { distance_mm: f64 },
    /// Orthographic directions parameterized by (dx/dz, dy/dz).
    Slopes,
}

/// Bound for a complete light-field archive including metadata.
pub const MAX_BYTES: usize = 768 << 20;

/// View centers in the second coordinate plane. View 0 is top left.
/// A singleton dimension assumes invariance along that axis.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Array {
    pub count: [usize; 2],
    pub plane: Plane,
    pub center: [f64; 2],
    pub step: [f64; 2],
}

impl Default for Array {
    fn default() -> Self {
        Self {
            count: [5, 5],
            plane: Plane::Pupil { distance_mm: 140. },
            center: [0.; 2],
            step: [10.; 2],
        }
    }
}

impl Array {
    pub fn validate(self) -> Result<(), String> {
        if self.count.iter().any(|n| !(1..=41).contains(n)) || !(2..=225).contains(&self.views()) {
            return Err("Use 2 to 225 views, with at most 41 on either axis.".into());
        }
        let max = match self.plane {
            Plane::Slopes => 10.,
            Plane::Pupil { distance_mm } => {
                if !(0.01..=1e6).contains(&distance_mm) {
                    return Err("Enter a positive pupil distance in mm.".into());
                }
                1e6
            }
        };
        if self.center.iter().any(|v| !(-max..=max).contains(v))
            || self.step.iter().any(|s| !(1e-9..=max).contains(s))
        {
            return Err("Check the angular grid center and positive spacing.".into());
        }
        Ok(())
    }

    pub fn views(self) -> usize {
        self.count[0].saturating_mul(self.count[1])
    }

    /// Pupil offset in mm or a pair of slopes for one view.
    pub fn position(self, view: usize) -> [f64; 2] {
        let ij = [view % self.count[0], view / self.count[0]];
        std::array::from_fn(|k| {
            self.center[k] + (ij[k] as f64 - 0.5 * (self.count[k] as f64 - 1.)) * self.step[k]
        })
    }

    /// Fractional view indices seen by a ray launched from x,y in mm.
    pub fn project(self, xy: [f64; 2], slopes: [f64; 2]) -> [f64; 2] {
        let origin = self.position(0);
        std::array::from_fn(|k| {
            let pos = match self.plane {
                Plane::Pupil { distance_mm } => xy[k] + distance_mm * slopes[k],
                Plane::Slopes => slopes[k],
            };
            (pos - origin[k]) / self.step[k]
        })
    }

    /// Bilinear interpolation inside measured angular support. Include
    /// endpoints to numerical precision. Unobserved rays have zero weight.
    pub fn weights(self, uv: [f64; 2]) -> impl Iterator<Item = (usize, f64)> {
        let coord = |k: usize| {
            let last = self.count[k] as f64 - 1.;
            if last == 0. {
                0.
            } else if (-1e-8..=last + 1e-8).contains(&uv[k]) {
                uv[k].clamp(0., last)
            } else {
                -2.
            }
        };
        bilinear(self.count, coord(0), coord(1))
    }

    /// Signed displacement in reference-plane mm per unit pupil coordinate.
    /// Focus distance is positive towards the camera. The display keeps the
    /// framing of a virtual view on the central optical axis at every depth.
    pub fn shear(self, z_mm: f64) -> Result<f64, String> {
        self.validate()?;
        if !(-1e6..=1e6).contains(&z_mm) {
            return Err("Check the refocus distance in mm.".into());
        }
        match self.plane {
            Plane::Slopes => Ok(z_mm),
            Plane::Pupil { distance_mm } if z_mm < distance_mm => Ok(z_mm / (distance_mm - z_mm)),
            Plane::Pupil { .. } => {
                Err("The focus plane must be in front of the camera array.".into())
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Aperture {
    #[default]
    All,
    /// One physical view with no interpolation between directions.
    View(usize),
    /// A synthetic pupil in the same coordinates as the array.
    Disk { center: [f64; 2], radius: f64 },
}

impl Aperture {
    pub fn includes(self, a: Array, i: usize) -> bool {
        match self {
            Self::All => true,
            Self::View(k) => k == i,
            Self::Disk { center, radius } => {
                let [x, y] = a.position(i);
                (x - center[0]).hypot(y - center[1]) <= radius
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Focus {
    pub z_mm: f64,
    pub aperture: Aperture,
    /// Integrate cos(theta) dΩ. With this off the result is the arithmetic
    /// mean of the chosen subaperture views in linear radiance units.
    pub irradiance: bool,
}

impl Default for Focus {
    fn default() -> Self {
        Self {
            z_mm: 0.,
            aperture: Aperture::All,
            irradiance: false,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Tap {
    pub view: usize,
    /// Add this offset to the output coordinate to read the source.
    pub offset_mm: [f64; 2],
    slope_intercept: [f64; 2],
}

/// One refocus operation. Positions are in mm on the z = 0 reference grid.
pub struct Projection {
    pub taps: Vec<Tap>,
    coefficient: f64,
    slope_scale: Option<f64>,
    pub max_slope: f64,
    pub shift_per_view_mm: [f64; 2],
}

impl Projection {
    pub fn new(array: Array, focus: Focus) -> Result<Self, String> {
        let shear = array.shear(focus.z_mm)?;
        // x is the displayed coordinate. At depth z the physical point
        // is (1−z/D)x. The ray from it to u therefore has slope
        // u/(D−z)−x/D. Orthographic views are the D→∞ case with u/D fixed.
        let (scale, slope_scale) = match array.plane {
            Plane::Slopes => (1., 0.),
            Plane::Pupil { distance_mm } => (1. / (distance_mm - focus.z_mm), -1. / distance_mm),
        };
        let taps: Vec<_> = (0..array.views())
            .filter(|&i| focus.aperture.includes(array, i))
            .map(|view| {
                let point = array.position(view);
                Tap {
                    view,
                    offset_mm: point.map(|s| -shear * s),
                    slope_intercept: point.map(|s| scale * s),
                }
            })
            .collect();
        if taps.is_empty() {
            return Err("The synthetic pupil contains no views. Move or enlarge the disk.".into());
        }
        let max_slope = taps
            .iter()
            .map(|t| t.slope_intercept[0].hypot(t.slope_intercept[1]))
            .fold(0., f64::max);
        let (coefficient, slope_scale) = if focus.irradiance {
            (
                array.step[0] * array.step[1] * scale.powi(2),
                Some(slope_scale),
            )
        } else {
            (1. / taps.len() as f64, None)
        };
        Ok(Self {
            taps,
            coefficient,
            slope_scale,
            max_slope,
            shift_per_view_mm: std::array::from_fn(|k| {
                if array.count[k] == 1 {
                    0.
                } else {
                    shear * array.step[k]
                }
            }),
        })
    }

    /// Projected solid angle of this view or its normalized mean weight.
    /// For slopes p,q the solid-angle Jacobian is (1+p²+q²)^(-3/2).
    /// The extra obliquity factor gives a fourth power of the cosine.
    pub fn weight(&self, tap: Tap, xy: [f64; 2]) -> f64 {
        let Some(scale) = self.slope_scale else {
            return self.coefficient;
        };
        let [u, v] = tap.slope_intercept;
        let x = u + xy[0] * scale;
        let y = v + xy[1] * scale;
        self.coefficient / (1. + x * x + y * y).powi(2)
    }

    /// Recover a focus distance from measured parallax (distance moved by
    /// one feature per unit motion of the subaperture).
    pub fn depth(plane: Plane, shear: f64) -> Option<f64> {
        let z = match plane {
            Plane::Slopes => shear,
            Plane::Pupil { distance_mm } if shear > -1. => distance_mm * shear / (1. + shear),
            _ => return None,
        };
        z.is_finite().then_some(z)
    }
}

#[cfg(test)]
mod tests;
