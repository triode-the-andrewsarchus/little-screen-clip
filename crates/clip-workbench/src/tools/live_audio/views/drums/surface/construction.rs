//! Construction-time spatial modes shared by the renderer and the wireframe.
use super::*;
use element::{Alloy, Disc, Mesh};
pub use field::{RINGS, SPOKES};
use metalwork::{Design, Sheet};
use std::f64::consts::TAU;

mod blank;
mod eigen;
mod element;
mod field;
mod radiation;
mod ritz;
mod work;

#[cfg(test)]
mod validation;

#[derive(Clone, PartialEq)]
pub struct Request {
    stock: blank::Stock,
    pub design: Design,
    pub hats: bool,
}

impl Request {
    pub fn new(slot: usize, p: Piece, design: Design) -> Self {
        let hats = slot == HAT;
        // Playing controls, the pedal opening and mic placement don't
        // invalidate the eigensystem.
        let plate = Plate {
            taper: p.plate.taper,
            bell: p.plate.bell,
            lip: p.plate.lip,
            mount: p.plate.mount,
            bow: p.plate.bow,
            bottom_ratio: if hats { p.plate.bottom_ratio } else { 1. },
            ..Plate::default()
        };
        let stock = blank::Stock {
            diameter: p.size,
            thickness: p.thickness,
            alloy: p.material,
            plate,
        };
        Self {
            stock,
            design,
            hats,
        }
    }

    pub fn solve(&self, cancel: &impl Fn() -> bool) -> Option<Solution> {
        let mut families = [Family::default(); PARTS];
        let mut grid = vec![[[0.; 2]; PARTS]; SPOKES * (RINGS + 1)];
        let mut build = |i| {
            let mut stock = self.stock;
            if i != 0 {
                stock.thickness *= stock.plate.bottom_ratio;
            }
            let face = self.design.face(i != 0);
            let sheet = face.resolve(stock.diameter * 12.7);
            let mesh = stock.mesh(face);
            let stride = 1 + usize::from(self.hats);
            let list = blank::candidates(&mesh, cancel)?;
            let (trial, n) = blank::reduce(list, PARTS / stride, sheet.symmetry != 0);
            if n == 0 {
                return None;
            }
            let modes = ritz::Reduced::project(&mesh, &sheet, &trial, n, cancel)?;
            let expansion = field::Expansion::new(&mesh, &trial, &modes);
            for (j, branches) in modes.branches.iter().enumerate() {
                let a = branches[0].as_ref()?.squared;
                let b = branches[1].as_ref().map_or(a, |v| v.squared);
                families[j * stride + i] = Family {
                    hz: ((0.5 * (a + b)).sqrt() / TAU) as f32,
                    split: ((a - b) / (a + b)) as f32,
                    mass: 0.14 * modes.mass as f32,
                    order: trial[j].order,
                    ..Family::default()
                };
            }
            for (j, row) in grid.chunks_exact_mut(SPOKES).enumerate() {
                if cancel() {
                    return None;
                }
                for (k, v) in row.iter_mut().enumerate() {
                    expansion.evaluate(
                        j as f32 / RINGS as f32,
                        (TAU * k as f64 / SPOKES as f64) as f32,
                        v,
                        i,
                        stride,
                    );
                }
            }
            radiation::project(&grid, &sheet, &mut families, i, stride);
            Some(Skin {
                sheet,
                expansion,
                mass: modes.mass as f32,
                stress: modes.stress as f32,
                blocks: modes.blocks,
                homogenized: modes.homogenized,
                profile: face.profile(stock.plate),
            })
        };
        let top = build(0)?;
        let bottom = if self.hats { Some(build(1)?) } else { None };
        let (rim, air_gap_mm) = meeting(&top, bottom.as_ref());
        Some(Solution {
            rim,
            air_gap_mm,
            top,
            bottom,
            families,
            grid,
        })
    }
}

pub struct Skin {
    pub sheet: Sheet,
    pub mass: f32,
    pub stress: f32,
    pub blocks: usize,
    pub homogenized: bool,
    pub profile: Plate,
    expansion: field::Expansion,
}

#[derive(Default, Clone, Copy)]
pub struct Family {
    pub hz: f32,
    pub split: f32,
    pub mass: f32,
    pub order: usize,
    pub efficiency: Pair,
    observer: Pair,
}

impl Family {
    pub fn frequencies(&self) -> Pair {
        [
            (1. + self.split).sqrt() * self.hz,
            (1. - self.split).sqrt() * self.hz,
        ]
    }
    pub fn pressure(&self) -> Pair {
        radiation::pressure(self)
    }
}

pub struct Rim {
    pub index: usize,
    pub x: f32,
    pub height_mm: f32,
}

/// Sample the two physical outlines at their common contact radius.
/// Integrate leakage around the entire circumference, independently of
/// the coarser pedal impulse sectors (e.g. 24 waves on 16 sectors).
fn meeting(top: &Skin, bottom: Option<&Skin>) -> (Vec<Rim>, f32) {
    let Some(lower) = bottom else {
        return (Vec::new(), 0.);
    };
    let mut out = Vec::new();
    let mut mean = 0.;
    let mut min = f32::INFINITY;
    for i in 0..SPOKES {
        let a = (TAU * i as f64 / SPOKES as f64) as f32;
        let r = top
            .sheet
            .outline
            .radius(a)
            .min(lower.sheet.outline.radius(a));
        let p = metalwork::unit(a) * r;
        let height = |s: &Skin| s.sheet.relief_mm(p) + s.profile.elevation(r) * s.sheet.radius_mm;
        let z = height(top) + height(lower);
        mean += z;
        min = min.min(z);
        if i % (SPOKES / 16) == 0 {
            let index = (r * RINGS as f32).round() as usize * SPOKES + i;
            out.push(Rim {
                index,
                x: p.x,
                height_mm: z,
            });
        }
    }
    (out, (mean / SPOKES as f32 - min).max(0.))
}

pub struct Solution {
    pub rim: Vec<Rim>,
    pub air_gap_mm: f32,
    pub top: Skin,
    pub bottom: Option<Skin>,
    pub families: [Family; PARTS],
    pub grid: Vec<Field>,
}

impl Solution {
    pub fn skin(&self, bottom: bool) -> &Skin {
        if bottom {
            self.bottom.as_ref().unwrap_or(&self.top)
        } else {
            &self.top
        }
    }

    /// Keep broad, measured diffuse-loss classes separate from geometry.
    /// Neither these classes nor the profile selector retunes solved modes.
    pub fn voicing(&self, mut p: Piece) -> Piece {
        let sheet = &self.top.sheet;
        p.holes = if self.top.homogenized && sheet.open() > 0.15 {
            PRACTICE
        } else if sheet.open() < 0.018 {
            0
        } else if sheet.open() > 0.155 {
            3
        } else if sheet.cuts.len() == 8 {
            2
        } else {
            1
        };
        let l = sheet.lathe;
        p.plate.grooves = l.outer + (l.inner - l.outer) * l.boundary.powi(2);
        p.plate.bell = self.top.profile.bell;
        p.plate.lip = self.top.profile.lip;
        p.plate.bow = self.top.profile.bow;
        if let Some(bottom) = &self.bottom {
            p.plate.seat = if bottom.sheet.outline.waves > 0 {
                2
            } else if bottom.sheet.open() > 0.005 {
                1
            } else {
                0
            };
        }
        p
    }

    pub fn pickup(&self, p: Piece) -> Field {
        let height = p.close / (p.size * 1.27);
        let mut weights = self.sample(capsule_radius(p, height), p.azimuth.to_radians());
        for (w, f) in weights.iter_mut().zip(self.families) {
            let scale = (1. + f.hz / 500. + 0.3 * f.order as f32).sqrt();
            let focus = 1. / (1. + height * scale * 0.62);
            for x in w {
                *x *= focus;
            }
        }
        weights
    }

    pub fn sample(&self, r: f32, theta: f32) -> Field {
        let mut out = [[0.; 2]; PARTS];
        let stride = 1 + usize::from(self.bottom.is_some());
        for (i, skin) in std::iter::once(&self.top).chain(&self.bottom).enumerate() {
            let (r, a) = skin.sheet.nearest(r, theta);
            skin.expansion.evaluate(r, a, &mut out, i, stride);
        }
        out
    }
}
