//! A saved plate is a small, editable recipe. Resolve it only when its
//! construction changes, never on the audio thread. Strokes, overlays,
//! wire clipping and the reduced shell share the resolved metal mask.
mod aperture;
mod factory;
mod hammer;
mod pattern;
mod sheet;

use super::{HAT, Piece, Plate};
use serde::{Deserialize, Serialize};
use std::f32::consts::{PI, TAU};

pub use aperture::{Bore, Cut, Cutter, Shape};
pub use factory::Template;
pub use hammer::{Hammer, Impression};
pub use pattern::{Layout, Pattern};
pub use sheet::{Origin, Sheet};

pub type Pt = nalgebra::Vector2<f32>;

pub fn unit(angle: f32) -> Pt {
    let (s, c) = angle.sin_cos();
    Pt::new(c, s)
}

// Index the random stream by tool, instance and coordinate. Removing a
// cut or adding a paint stroke must never re-roll an unrelated pattern.
fn noise(seed: u32, i: u16, channel: u32) -> f32 {
    let mut z = seed ^ (u32::from(i) << 8 | channel).wrapping_mul(0x9e37_79b9);
    z = (z ^ (z >> 16)).wrapping_mul(0x7feb_352d);
    z = (z ^ (z >> 15)).wrapping_mul(0x846c_a68b);
    ((z ^ (z >> 16)) >> 8) as f32 * (2. / 16_777_216.) - 1.
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Outline {
    /// Zero is a round blank. Polygons are inscribed in the same blank.
    pub sides: u8,
    pub waves: u8,
    pub lift_mm: f32,
}

impl Outline {
    fn valid(self) -> bool {
        (self.sides == 0 || (5..=16).contains(&self.sides))
            && self.waves <= 48
            && (0.0..=4.).contains(&self.lift_mm)
    }

    pub fn area(self) -> f32 {
        if self.sides == 0 {
            return PI;
        }
        let n = f32::from(self.sides);
        0.5 * n * (TAU / n).sin()
    }

    pub fn radius(self, angle: f32) -> f32 {
        if self.sides == 0 {
            return 1.;
        }
        let w = PI / f32::from(self.sides);
        w.cos() / ((angle + w).rem_euclid(2. * w) - w).cos()
    }

    pub fn lift(self, r: f32, angle: f32) -> f32 {
        if self.waves == 0 {
            return 0.;
        }
        let u = ((r / self.radius(angle) - 0.84) / 0.16).clamp(0., 1.);
        self.lift_mm * u * u * (3. - 2. * u) * (f32::from(self.waves) * angle).cos()
    }

    /// Include every corner even if the drawing resolution is not a
    /// multiple of the number of sides. Straight edges stay straight.
    pub fn contour(self, samples: usize) -> impl Iterator<Item = Pt> {
        let sides = usize::from(self.sides.max(1));
        let steps = samples.max(sides).next_multiple_of(sides);
        let offset = if self.sides == 0 {
            0.
        } else {
            PI / sides as f32
        };
        (0..steps).map(move |j| {
            let a = offset + TAU * j as f32 / steps as f32;
            unit(a) * self.radius(a)
        })
    }

    /// Parts of a segment outside the inscribed polygon. Radial and
    /// circumferential mesh wires already lie within the circular blank.
    fn clip(self, p: Pt, d: Pt, gaps: &mut Vec<(f32, f32)>) {
        let n = usize::from(self.sides);
        if n == 0 {
            return;
        }
        let limit = (PI / n as f32).cos();
        for j in 0..n {
            let normal = unit(TAU * j as f32 / n as f32);
            let a = p.dot(&normal) - limit;
            let b = a + d.dot(&normal);
            match (a > 0., b > 0.) {
                (true, true) => {
                    gaps.push((0., 1.));
                    return;
                }
                (true, false) => gaps.push((0., a / (a - b))),
                (false, true) => gaps.push((a / (a - b), 1.)),
                _ => {}
            }
        }
    }

    fn fits(self, bore: &Bore, web: f32) -> bool {
        if self.sides == 0 {
            if bore.center.norm() + bore.extent() + web <= 1. {
                return true;
            }
            // Circumscribe the rim check with support lines on an
            // *inscribed* regular polygon. No missed corners on slots.
            return fits_polygon(96, bore, web);
        }
        fits_polygon(self.sides, bore, web)
    }
}

fn fits_polygon(n: u8, bore: &Bore, web: f32) -> bool {
    let limit = (PI / f32::from(n)).cos() - web;
    (0..n).all(|i| {
        let axis = unit(TAU * f32::from(i) / f32::from(n));
        bore.center.dot(&axis) + bore.support(axis) <= limit
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Lathe {
    pub boundary: f32,
    pub inner: f32,
    pub outer: f32,
}
impl Default for Lathe {
    fn default() -> Self {
        Self {
            boundary: 0.63,
            inner: 0.,
            outer: 0.,
        }
    }
}
impl Lathe {
    pub fn at(self, r: f32) -> f32 {
        let u = ((r - self.boundary) / 0.018 + 0.5).clamp(0., 1.);
        self.inner + (self.outer - self.inner) * u
    }
}

pub const MAX_PATTERNS: usize = 48;
pub const MAX_HAND: usize = 512;
pub const MAX_MARKS: usize = 1024;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Face {
    pub outline: Outline,
    pub flat: bool,
    pub lathe: Lathe,
    pub hammer: Hammer,
    pub patterns: Vec<Pattern>,
    pub hand: Vec<Cut>,
    pub painted: Vec<Impression>,
}

impl Face {
    fn valid(&self) -> bool {
        self.outline.valid()
            && self.hammer.valid()
            && [self.lathe.inner, self.lathe.outer, self.lathe.boundary]
                .iter()
                .all(|x| (0.0..=1.).contains(x))
            && self.patterns.len() <= MAX_PATTERNS
            && self.patterns.iter().all(Pattern::valid)
            && self.hand.len() <= MAX_HAND
            && self.hand.iter().all(|c| c.valid())
            && self.painted.len() <= MAX_MARKS
            && self.painted.iter().all(|m| m.valid())
    }

    pub fn remove(&mut self, origin: Origin) {
        match origin {
            Origin::Hand(i) => {
                self.hand.remove(i);
            }
            Origin::Array(i, j) => {
                self.patterns[i].omitted.insert(j);
            }
        }
    }

    pub fn replace(&mut self, origin: Option<Origin>, cut: Cut) -> Option<Origin> {
        if !cut.valid() {
            return None;
        }
        if let Some(Origin::Hand(i)) = origin {
            self.hand[i] = cut;
            return origin;
        }
        if self.hand.len() >= MAX_HAND {
            return None;
        }
        if let Some(id) = origin {
            self.remove(id);
        }
        self.hand.push(cut);
        Some(Origin::Hand(self.hand.len() - 1))
    }

    pub fn profile(&self, mut plate: Plate) -> Plate {
        if self.flat {
            plate.bell = 0.;
            plate.bow = 0.;
            plate.lip = 0.;
        }
        plate
    }

    pub fn resolve(&self, radius_mm: f32) -> Sheet {
        Sheet::new(self, radius_mm)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Design {
    pub enabled: bool,
    pub top: Face,
    pub bottom: Option<Face>,
}

impl Design {
    pub fn valid(&self, slot: usize) -> bool {
        slot < super::N
            && super::metal(slot)
            && self.top.valid()
            && self
                .bottom
                .as_ref()
                .is_none_or(|face| slot == HAT && face.valid())
    }

    pub fn face(&self, bottom: bool) -> &Face {
        if bottom {
            self.bottom.as_ref().unwrap_or(&self.top)
        } else {
            &self.top
        }
    }

    pub fn face_mut(&mut self, bottom: bool) -> &mut Face {
        if bottom {
            self.bottom.get_or_insert_with(|| self.top.clone())
        } else {
            &mut self.top
        }
    }
}

#[cfg(test)]
mod tests;
