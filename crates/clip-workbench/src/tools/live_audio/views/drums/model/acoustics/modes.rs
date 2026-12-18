//! Low-frequency cosine modes of the same rectangular bounds used by
//! image sources. Dimensions and coordinates are physical metres.
use super::super::placement::SOUND_SPEED;
use super::*;
use std::f32::consts::{LN_10, PI};

#[derive(Clone, Copy, Debug)]
pub struct Mode {
    pub order: [u8; 3],
    pub frequency: f32,
    pub seconds: f32,
    pub wave: Point,
    pub normalization: f32,
}

impl Mode {
    /// Signed pressure with unit mean-square amplitude over the room.
    pub fn pressure(self, p: Point) -> f32 {
        let a = self.wave.component_mul(&p);
        self.normalization * a.x.cos() * a.y.cos() * a.z.cos()
    }

    /// The velocity component is in quadrature with the pressure. A
    /// figure-eight along the propagation axis has maximum sensitivity
    /// at an axial pressure node, whereas an omni has zero there.
    pub fn pickup(self, mic: super::super::placement::Capsule) -> [f32; 2] {
        let k = self.wave;
        let a = k.component_mul(&mic.position);
        let (sx, cx) = a.x.sin_cos();
        let (sy, cy) = a.y.sin_cos();
        let (sz, cz) = a.z.sin_cos();
        let velocity = Point::new(k.x * sx * cy * cz, k.y * cx * sy * cz, k.z * cx * cy * sz);
        let gradient = mic.pattern.gradient();
        [
            (1. - gradient) * self.pressure(mic.position),
            gradient * self.normalization * velocity.dot(&mic.axis) / k.norm(),
        ]
    }

    fn new(order: [u8; 3], size: Point, k: Point, r: &Room) -> Self {
        let active = order.iter().filter(|&&v| v != 0).count();
        Self {
            order,
            wave: k,
            frequency: SOUND_SPEED / (2. * PI) * k.norm(),
            seconds: lifetime(r, size, k),
            normalization: ((1 << active) as f32).sqrt(),
        }
    }
}

// Integrate normalized cos² over the *clipped* rug footprint. Its position
// matters for a mode with a horizontal component even at fixed coverage.
fn rug_fraction(rug: &Rug, size: Point, k: Point) -> f32 {
    if !rug.enabled {
        return 0.;
    }
    let integral = |i: usize| {
        let f = |x: f32| {
            let v = x.clamp(0., size[i]);
            if k[i] == 0. {
                v
            } else {
                v + (2. * k[i] * v).sin() / (2. * k[i])
            }
        };
        let half = 0.5 * rug.size[i];
        (f(rug.centre[i] + half) - f(rug.centre[i] - half)) / size[i]
    };
    (integral(0) * integral(1)).clamp(0., 1.)
}

fn lifetime(r: &Room, size: Point, k: Point) -> f32 {
    let t = r.treatment;
    if !t.physical {
        return r.rt60;
    }
    // Energy loss per metre along the mode's travelling-wave directions
    // (Rindel 2016, eq. 8). The rate of encounters with each wall is
    // the corresponding direction cosine divided by the round trip.
    let mut faces = t.walls.map(|m| m.absorption()[0]);
    let floor = &mut faces[Wall::Floor as usize];
    *floor += rug_fraction(&t.rug, size, k) * (t.rug.material.absorption()[0] - *floor);
    let direction = k.normalize();
    let mut loss = AIR[0] * LN_10 / 10.;
    for (axis, pair) in faces.as_chunks::<2>().0.iter().enumerate() {
        if direction[axis] > 0. {
            let retained = (1. - pair[0]) * (1. - pair[1]);
            if retained <= 0. {
                return 0.;
            }
            loss -= retained.ln() * direction[axis] / (2. * size[axis]);
        }
    }
    (6. * LN_10 / (SOUND_SPEED * loss)).min(12.)
}

#[derive(Default)]
pub struct Spectrum {
    pub schroeder: f32,
    pub crossover: f32,
    pub modes: Vec<Mode>,
}

impl Room {
    pub fn spectrum(&self) -> Spectrum {
        let d = self.decay();
        let schroeder = 2000. * (d.seconds[1] / d.volume).sqrt();
        if schroeder == 0. {
            return Spectrum::default();
        }
        let budget = match self.treatment.quality {
            Quality::Direct => return Spectrum::default(),
            Quality::Live => 24,
            Quality::Studio => 64,
            Quality::Detailed => 128,
        };
        // Keep the lowpass transition inside the set of retained modes.
        // Do not accidentally prefer one side of a degenerate pair.
        let top = schroeder.min(240.) * 1.5;
        let size = Point::new(self.width, self.depth, self.ceiling);
        let limit = size.map(|x| (top * 2. * x / SOUND_SPEED).floor() as u8);
        let mut modes = Vec::new();
        for x in 0..=limit.x {
            for y in 0..=limit.y {
                for z in 0..=limit.z {
                    let order = [x, y, z];
                    let k = Point::from(order.map(f32::from)).component_div(&size) * PI;
                    if order != [0; 3] && k.norm() <= top * (2. * PI / SOUND_SPEED) {
                        modes.push(Mode::new(order, size, k, self));
                    }
                }
            }
        }
        modes.sort_by(|a, b| a.frequency.total_cmp(&b.frequency));
        let edge = modes.get(budget).map_or(top, |m| m.frequency - 0.001);
        modes.retain(|m| m.frequency <= edge && m.seconds > 0.);
        let crossover = if modes.is_empty() { 0. } else { edge / 1.5 };
        Spectrum {
            schroeder,
            crossover,
            modes,
        }
    }
}
