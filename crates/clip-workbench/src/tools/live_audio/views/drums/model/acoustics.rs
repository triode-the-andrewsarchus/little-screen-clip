//! Surface energy losses for early paths and for the shared diffuse field.
//! Coefficients are approximate assembly properties, not a material's
//! impedance. The same coefficient must not be applied twice to a path.
use super::placement::{Bounce, Point, Ray, Wall};
use super::{Deserialize, Room, Serialize};

#[cfg(test)]
mod tests;

pub mod modes;

pub type Bands = [f32; 3];

// Two parallel one-poles at 300 Hz and 2 kHz at the engine's 48 kHz.
// Use one transfer function for recorded sound and incident pressure.
pub const POLES: [f32; 2] = [0.03850884, 0.230_334_6];

pub fn response([low, mid, high]: Bands, radians: f32) -> rustfft::num_complex::Complex32 {
    use rustfft::num_complex::Complex32;
    let delay = Complex32::from_polar(1., -radians);
    let [a, b] = POLES.map(|pole| pole / (1. - (1. - pole) * delay));
    (low - mid) * a + (mid - high) * b + high
}

// Approximate atmospheric loss at 125 Hz, 1 kHz and 4 kHz in dB per
// metre at 20 °C and 50% RH. See drum-calibration.md for the sources.
const AIR: Bands = [0.00045, 0.0047, 0.030];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Material {
    Hardwood,
    Concrete,
    Tile,
    Carpet,
    Padded,
    Drywall,
    Brick,
    Glass,
    Drapes,
    Panel,
    Ceiling,
    Wood,
    Diffuser,
    Open,
}

impl Material {
    pub const ALL: [Self; 14] = [
        Self::Hardwood,
        Self::Concrete,
        Self::Tile,
        Self::Carpet,
        Self::Padded,
        Self::Drywall,
        Self::Brick,
        Self::Glass,
        Self::Drapes,
        Self::Panel,
        Self::Ceiling,
        Self::Wood,
        Self::Diffuser,
        Self::Open,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Hardwood => "Hardwood",
            Self::Concrete => "Concrete",
            Self::Tile => "Glazed tile",
            Self::Carpet => "Thin carpet",
            Self::Padded => "Padded carpet",
            Self::Drywall => "Drywall",
            Self::Brick => "Bare brick",
            Self::Glass => "Glass",
            Self::Drapes => "Heavy curtains",
            Self::Panel => "Absorber · 50 mm",
            Self::Ceiling => "Ceiling tile",
            Self::Wood => "Wood paneling",
            Self::Diffuser => "Wood diffuser",
            Self::Open => "No return",
        }
    }

    // Table 11 of Daikin AG 31-010. Use 125 Hz and averages of the
    // 500/1000 and 2000/4000 Hz columns. A wood diffuser is a proxy.
    pub fn absorption(self) -> Bands {
        match self {
            Self::Hardwood => [0.15, 0.085, 0.065],
            Self::Concrete => [0.01, 0.0175, 0.02],
            Self::Tile => [0.01, 0.01, 0.02],
            Self::Carpet => [0.02, 0.255, 0.625],
            Self::Padded => [0.08, 0.365, 0.555],
            Self::Drywall => [0.29, 0.045, 0.08],
            Self::Brick => [0.03, 0.035, 0.06],
            Self::Glass => [0.35, 0.15, 0.055],
            Self::Drapes => [0.07, 0.62, 0.65],
            Self::Panel => [0.22, 1., 1.],
            Self::Ceiling => [0.58, 0.775, 0.795],
            Self::Wood | Self::Diffuser => [0.28, 0.13, 0.105],
            Self::Open => [1.; 3],
        }
    }

    pub fn reflection(self) -> Bands {
        // Scattered energy leaves the specular path without being
        // absorbed. It remains available to the statistical room field.
        let scatter = if self == Self::Diffuser {
            [0.05, 0.45, 0.78]
        } else {
            [0.; 3]
        };
        let alpha = self.absorption();
        std::array::from_fn(|i| ((1. - alpha[i]) * (1. - scatter[i])).sqrt())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rug {
    pub enabled: bool,
    /// Physical centre from left and back walls. Moving a stand or the
    /// entire kit never drags the floor treatment with it.
    pub centre: [f32; 2],
    pub size: [f32; 2],
    pub material: Material,
}

impl Rug {
    const fn new(x: f32, enabled: bool) -> Self {
        Self {
            enabled,
            centre: [x, 1.45],
            size: [2.2, 1.8],
            material: Material::Padded,
        }
    }
    pub fn contains(self, point: Point) -> bool {
        self.enabled && (0..2).all(|i| (point[i] - self.centre[i]).abs() <= 0.5 * self.size[i])
    }
    fn area(self, width: f32, depth: f32) -> f32 {
        if !self.enabled {
            return 0.;
        }
        let extent = |i: usize, edge: f32| {
            let half = 0.5 * self.size[i];
            ((self.centre[i] + half).min(edge) - (self.centre[i] - half).max(0.)).max(0.)
        };
        extent(0, width) * extent(1, depth)
    }
    pub(super) fn valid(self) -> bool {
        self.centre.iter().all(|v| (0.0..=12.).contains(v))
            && self.size.iter().all(|v| (0.1..=12.).contains(v))
    }
}
impl Default for Rug {
    fn default() -> Self {
        Self::new(2.5, false)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Quality {
    Direct,
    Live,
    Studio,
    Detailed,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Treatment {
    pub walls: [Material; 6],
    pub rug: Rug,
    pub physical: bool,
    pub quality: Quality,
    pub modes: bool,
    pub reflected_coupling: bool,
}

impl Default for Treatment {
    fn default() -> Self {
        Self::STUDIO
    }
}
impl Treatment {
    const fn new(walls: [Material; 6], rug: Rug) -> Self {
        Self {
            walls,
            rug,
            physical: true,
            quality: Quality::Studio,
            modes: true,
            reflected_coupling: false,
        }
    }
    // Wall order is the order of Wall::ALL.
    pub const STUDIO: Self = {
        use Material::*;
        Self::new(
            [Wood, Drywall, Drapes, Brick, Hardwood, Ceiling],
            Rug::new(2.5, false),
        )
    };
    pub const BOOTH: Self = {
        use Material::*;
        Self::new(
            [Panel, Drapes, Panel, Drywall, Padded, Ceiling],
            Rug::new(1.6, false),
        )
    };
    pub const GARAGE: Self = {
        use Material::*;
        Self::new(
            [Brick, Brick, Wood, Concrete, Concrete, Drywall],
            Rug::new(2., false),
        )
    };
    pub const HALL: Self = {
        use Material::*;
        Self::new(
            [Brick, Brick, Wood, Drapes, Hardwood, Wood],
            Rug::new(4.5, false),
        )
    };

    pub(super) fn legacy() -> Self {
        // Existing sessions keep the decay settings they saved.
        Self {
            physical: false,
            modes: false,
            ..Self::STUDIO
        }
    }

    pub fn surfaces(&self) -> (Quality, [Material; 6], Rug) {
        (self.quality, self.walls, self.rug)
    }

    pub fn material(&self, bounce: Bounce) -> Material {
        if bounce.wall == Wall::Floor && self.rug.contains(bounce.point) {
            self.rug.material
        } else {
            self.walls[bounce.wall as usize]
        }
    }
    pub fn pressure(&self, ray: Ray) -> Bands {
        let mut weight = AIR.map(|loss| 10_f32.powf(-0.05 * loss * ray.distance));
        for bounce in ray.bounces.into_iter().flatten() {
            let specular = self.material(bounce).reflection();
            for (value, factor) in weight.iter_mut().zip(specular) {
                *value *= factor;
            }
        }
        weight
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Decay {
    pub volume: f32,
    pub free_path: f32,
    pub seconds: Bands,
    pub faces: [Bands; 6],
}

impl Room {
    pub fn size(&self) -> Point {
        Point::new(self.width, self.depth, self.ceiling)
    }

    pub fn decay(&self) -> Decay {
        let t = &self.treatment;
        let [w, d, h] = self.size().into();
        let area = [d * h, w * h, w * d];
        let volume = w * d * h;
        let boundary = 2. * area.iter().sum::<f32>();
        let mut faces = t.walls.map(Material::absorption);
        let fraction = t.rug.area(w, d) / (w * d);
        for (a, b) in faces[Wall::Floor as usize]
            .iter_mut()
            .zip(t.rug.material.absorption())
        {
            *a += fraction * (b - *a);
        }
        let seconds = if t.quality == Quality::Direct {
            [0.; 3]
        } else if t.physical {
            std::array::from_fn(|band| {
                let total = Wall::ALL
                    .into_iter()
                    .map(|wall| faces[wall as usize][band] * area[wall.axis()])
                    .sum::<f32>();
                let reflect = (1. - total / boundary).max(0.);
                // Eyring with an air energy attenuation term in nepers/m.
                let air = AIR[band] * std::f32::consts::LN_10 / 10.;
                (0.161 * volume / (-boundary * reflect.ln() + 4. * air * volume)).min(12.)
            })
        } else {
            [self.rt60, self.rt60, self.rt60 * (1. - 0.85 * self.damping)]
        };
        Decay {
            volume,
            free_path: 4. * volume / boundary,
            seconds,
            faces,
        }
    }
}
