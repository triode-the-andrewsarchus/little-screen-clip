//! Construction-time spatial modes shared by the renderer and the wireframe.
use super::*;
use element::{Alloy, Disc, Mesh};
pub use field::{RINGS, SPOKES};
use metalwork::{Design, Sheet};
use std::f64::consts::TAU;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering::Relaxed},
};

mod blank;
mod eigen;
mod element;
mod field;
mod finish;
mod paths;
mod radiation;
mod rim;
pub use rim::{Rim, SECTORS};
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
    pub fn new(slot: usize, p: Piece, mut design: Design) -> Self {
        // Audition routing is not a material property. Preview and
        // performance share the same solution, including in-flight jobs.
        design.enabled = true;
        let hats = slot == HAT;
        Self {
            stock: Self::stock(p, hats),
            design,
            hats,
        }
    }

    pub fn matches(&self, p: Piece, d: &Design) -> bool {
        self.stock == Self::stock(p, self.hats)
            && self.design.top == d.top
            && self.design.bottom == d.bottom
    }

    fn stock(p: Piece, hats: bool) -> blank::Stock {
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
        blank::Stock {
            diameter: p.size,
            thickness: p.thickness,
            alloy: p.material,
            plate,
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
            let population = finish::population(&list);
            let profile = face.profile(stock.plate);
            let chosen = blank::select(&list, (PARTS / stride).min(list.len()));
            // The stick loads the upper plate. Bottom excitation comes from rim contact.
            let treble = if i == 0 {
                blank::contact_bands(&mesh, profile.bell, &list, &chosen, self.hats)
            } else {
                [ContactBand::default(); CONTACT_WAVES]
            };
            let (trial, n) = blank::reduce(list, &chosen, sheet.symmetry != 0);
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
            expansion.write_grid(&mut grid, i, stride, cancel)?;
            radiation::project(&grid, &sheet, &mut families, i, stride);
            let finish = finish::Finish::new(
                &sheet,
                population,
                &trial[..n],
                families.iter().skip(i).step_by(stride).copied(),
            );
            let flight = if finish.coarse > 0. && !self.hats {
                paths::flights(&sheet, stock.disc(), profile)
            } else {
                [0.; 4]
            };
            Some(Skin {
                treble,
                flight,
                finish,
                sheet,
                expansion,
                mass: modes.mass as f32,
                stress: modes.stress as f32,
                blocks: modes.blocks,
                homogenized: modes.homogenized,
                profile,
            })
        };
        let top = build(0)?;
        let bottom = if self.hats { Some(build(1)?) } else { None };
        let rim = rim::meeting(&top, bottom.as_ref());
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Some(Solution {
            stock: self.stock,
            serial: NEXT.fetch_add(1, Relaxed),
            rim,
            top,
            bottom,
            families,
            grid,
        })
    }
}

// Strongest branch of each contact band followed by its neighbour.
// Hi-hats use only the leading branches for upper-plate contact.
pub const CONTACT_BANDS: usize = 4;
// The ride also retains one lower branch per band local to the cup.
pub const CUP_START: usize = 2 * CONTACT_BANDS;
pub const CONTACT_WAVES: usize = CUP_START + CONTACT_BANDS;

#[derive(Clone, Copy, Default)]
pub struct ContactBand {
    pub projection: f32,
    pub hz: f32,
    cup: [f32; 4],
    bow: [f32; 4],
}

impl ContactBand {
    const START: f32 = 0.32;
    const SPACING: f32 = 0.16;

    /// Same radial stations as the smooth blank projection.
    pub fn at(&self, fraction: f32, on_cup: bool) -> f32 {
        let gain = if on_cup { self.cup } else { self.bow };
        let x = ((fraction - Self::START) / Self::SPACING).clamp(0., 3.);
        let i = (x as usize).min(2);
        gain[i] + (x - i as f32) * (gain[i + 1] - gain[i])
    }
}

pub struct Skin {
    pub treble: [ContactBand; CONTACT_WAVES],
    pub finish: finish::Finish,
    pub flight: [f32; 4],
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

pub struct Solution {
    stock: blank::Stock,
    pub serial: u64,
    pub rim: Vec<Rim>,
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

    /// The fitted model stores construction in discrete selectors.
    /// Custom metal gets its broadband loss from the resolved sheet.
    pub fn voicing(&self, mut p: Piece) -> Piece {
        let sheet = &self.top.sheet;
        p.size = self.stock.diameter;
        p.thickness = self.stock.thickness;
        p.material = self.stock.alloy;
        p.plate.taper = self.stock.plate.taper;
        p.plate.mount = self.stock.plate.mount;
        if self.bottom.is_some() {
            p.plate.bottom_ratio = self.stock.plate.bottom_ratio;
        }
        p.holes = 0;
        p.plate.hammer = 0.23 + 0.77 * self.top.finish.work;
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

    pub fn pickup(&self, mic: Footprint) -> Field {
        let height = mic.height;
        let mut weights = self.sample(mic.radius, mic.azimuth);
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

/// Immutable delivery to the audio worker and the offline analysis jobs.
/// A new revision only replaces entries whose eigenbasis changed.
#[derive(Clone, Default)]
pub struct Plates(Arc<[Option<Arc<Solution>>; N]>);

impl PartialEq for Plates {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Plates {
    pub fn get(&self, slot: usize) -> Option<&Arc<Solution>> {
        self.0[slot].as_ref()
    }
    pub fn serial(&self, slot: usize) -> u64 {
        self.get(slot).map_or(0, |s| s.serial)
    }
    pub fn set(&mut self, slot: usize, value: Option<Arc<Solution>>) {
        if self.serial(slot) != value.as_ref().map_or(0, |s| s.serial) {
            Arc::make_mut(&mut self.0)[slot] = value;
        }
    }
    pub fn voiced(&self, mut kit: Kit) -> Kit {
        for (p, s) in kit.pieces.iter_mut().zip(self.0.iter()) {
            if let Some(s) = s {
                *p = s.voicing(*p);
            }
        }
        kit
    }
}
