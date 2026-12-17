//! Reduced-order instrument model. Mode positions start from membrane or
//! plate families. Loading, contact losses and shell colour are estimates.
//! A strike adds momentum to the live bank; it never restarts a sample.
use super::model::*;
use std::f32::consts::{PI, TAU};

pub const RATE: f32 = super::super::stereo::RATE as f32;
const PARTS: usize = 48;
#[derive(Default, Clone, Copy)]
struct Mode {
    x: f32,
    y: f32,
    s: f32,
    c: f32,
    hz: f32,
    loss: f32,
    weight: f32,
}

impl Mode {
    fn configure(&mut self, hz: f32, t60: f32, weight: f32) {
        self.hz = hz.clamp(18., 19000.);
        self.weight = if hz < 19500. { weight } else { 0. };
        self.loss = (-6.908 / (RATE * t60.max(0.015))).exp();
        self.tune(1.);
    }
    fn tune(&mut self, scale: f32) {
        let (s, c) = (TAU * self.hz * scale / RATE).sin_cos();
        self.s = s * self.loss;
        self.c = c * self.loss;
    }
    fn step(&mut self) -> f32 {
        (self.x, self.y) = (
            self.x * self.c + self.y * self.s,
            self.y * self.c - self.x * self.s,
        );
        self.x
    }
}

#[derive(Clone)]
pub struct Voice {
    modes: [Mode; PARTS],
    count: usize,
    id: usize,
    noise: u32,
    attack: f32,
    attack_decay: f32,
    glide: f32,
    age: u32,
    ring: f32,
    rasp: f32,
    wire: f32,
    low: f32,
    colour: f32,
    filtered: [f32; 2],
    contact: f32,
}
impl Voice {
    pub fn new(id: usize, p: Piece) -> Self {
        let mut v = Self {
            modes: [Mode::default(); PARTS],
            count: 0,
            id,
            noise: 7361 + id as u32,
            attack: 0.,
            attack_decay: 0.,
            glide: 0.,
            // Only a direct strike starts the stick and wire attack envelopes.
            age: u32::MAX,
            ring: 0.,
            rasp: 0.,
            wire: 0.,
            low: 0.,
            colour: 0.,
            filtered: [0.; 2],
            contact: 0.,
        };
        v.configure(p);
        v
    }
    pub fn configure(&mut self, p: Piece) {
        if metal(self.id) {
            self.cymbal(p)
        } else {
            self.drum(p)
        }
    }
    fn drum(&mut self, p: Piece) {
        let i = self.id;
        let pitch = p.pitch(i);
        let tail = p.decay(i);
        // J_m roots relative to J_0's first zero. Higher radial modes
        // contribute strongly to the initial attack away from the centre.
        let ratios = match i {
            TIMP => [1., 1.519, 2.01, 2.51, 3.02, 0.72, 3.51, 3.94, 4.6, 5.52],
            TAIKO => [1., 1.54, 1.92, 2.27, 2.59, 2.97, 3.46, 3.89, 4.28, 4.76],
            _ => [
                1., 1.593, 2.136, 2.296, 2.653, 2.918, 3.156, 3.50, 3.60, 4.058,
            ],
        };
        let mass = p.mass(0) / 0.353;
        for (k, r) in ratios.into_iter().enumerate() {
            let strength = if k == 0 { 1. } else { 0.55 / (r * mass.sqrt()) };
            let sustained = if i == TIMP && k < 5 { 1. } else { 1. / r };
            self.modes[k].configure(pitch * r, tail * sustained, strength);
        }
        self.count = 10;
        if i == ROTO {
            return;
        }
        let wood = match i {
            TIMP => [1.2, 0.88, 1.35, 1.24, 1.55][p.variant],
            TAIKO => [1.15, 1.18, 1., 0.84, 0.94][p.variant],
            _ => [1., 1.11, 0.85, 1.18, 1.69, 1.42][p.material],
        };
        self.modes[10].configure(
            9200. * wood / p.size,
            0.19 * wood / (1. + p.damping),
            0.14 * wood,
        );
        self.count = 11;
        if (2..=4).contains(&i) {
            self.modes[10].configure(
                9200. * wood / p.size * [1., 1.4, 0.75, 1., 0.85][p.variant],
                0.17 * wood,
                [0.15, 0.23, 0.18, 0.12, 0.05][p.variant],
            );
            if !p.two_heads(i) {
                return;
            }
        }
        if i == TIMP {
            self.kettle(p, pitch, tail);
            return;
        }
        let vent = if i == KICK { p.port * 0.0127 } else { 0. };
        let air = if vent > 0. {
            343. / TAU * (PI * vent * vent / (p.volume() * 0.001 * (0.003 + 1.7 * vent))).sqrt()
        } else {
            343. / (2. * 0.0254 * p.depth)
        };
        self.modes[11].configure(air, tail * 0.46, if vent > 0. { 0.45 } else { 0.12 });
        self.modes[12].configure(p.edge[1], tail * 0.8, 0.22 * (0.353 / p.mass(1)).sqrt());
        self.modes[13].configure(p.edge[0], tail * 0.64, 0.21);
        // Antisymmetric companion of the loaded fundamental. For two
        // membranes, cavity compression adds a rank-one stiffness matrix.
        // Effective radiating area and moving mass use the (0,1) shape.
        let area = PI * (p.size * 0.0127).powi(2);
        let k = 1.4 * 101325. * (area * 0.432).powi(2) / (p.volume() * 0.001);
        let stiff = |side| k / (0.2695 * area * p.mass(side) * TAU * TAU);
        let a = stiff(0);
        let b = stiff(1);
        let delta = (p.edge[0].powi(2) - p.edge[1].powi(2)) / 1.593_f32.powi(2);
        let split = (a - b + delta).hypot(2. * (a * b).sqrt());
        self.modes[14].configure(
            (pitch * pitch + split).sqrt(),
            tail * 0.35,
            0.23 / (1. + vent * 15.),
        );
        self.count = 15;
    }
    // The Berlin array captures a fast initial drop and a much longer,
    // quieter pitched tail. A short radiating mode shares the main pitch.
    fn kettle(&mut self, p: Piece, pitch: f32, tail: f32) {
        let hardness = [0.14, 0.56, 0.74, 1.][p.mallet];
        for (k, m) in self.modes[..10].iter_mut().enumerate() {
            m.weight = match k {
                0 => 0.09,
                1 => 0.043 + hardness * 0.08,
                2..=4 => 0.025 + hardness * 0.025,
                _ => 0.08 + hardness * 0.32,
            };
        }
        self.modes[11].configure(343. / (4. * p.depth * 0.0254), 0.32, 0.15);
        self.modes[12].configure(pitch, tail * 0.12, 0.85);
        // Short upper membrane partials carry mallet hardness. Their
        // relative response increases near the edge.
        for (k, ratio) in [4.8, 5.52, 6.43, 9.82, 12.4, 14.7, 17.3]
            .into_iter()
            .enumerate()
        {
            self.modes[13 + k].configure(
                pitch * ratio,
                0.44 / (1. + p.damping),
                0.092 + 0.3 * hardness,
            );
        }
        self.count = 20;
    }
    fn cymbal(&mut self, p: Piece) {
        let i = self.id;
        let base = if i == CHINA { 234. } else { 310. }
            * p.thickness
            * (18. / p.size).powi(2)
            * [1., 1.06, 0.88, 0.95][p.material];
        let cut = [0., 0.13, 0.19, 0.28, 0.47][p.holes];
        let tail = p.decay(i);
        self.count = PARTS;
        for (k, m) in self.modes.iter_mut().enumerate() {
            let t = k as f32 / (PARTS - 1) as f32;
            let irregular = (k as f32 * 73.42).sin();
            let ratio = (1.
                + t * (8. + 36. * t)
                + irregular * (0.17 + cut + if p.variant == 3 { 0.34 } else { 0. }))
                * [1., 0.87, 1.16, 0.94, 1.05][p.variant];
            // Two plates split into pairs when separated. Pedal pressure
            // brings the modes together and adds contact losses in frame().
            let split = if i == HAT {
                1. + 0.035 * p.open * if k % 2 == 0 { 1. } else { -1. }
            } else {
                1.
            };
            let hz = base * ratio * split;
            let weight = (1. + cut * irregular)
                * [1., 1.15, 0.88, 0.91][p.material]
                * (0.95 + t.sqrt())
                * 0.16
                / (1. + (hz / if i == RIDE { 2700. } else { 5500. }).powi(2));
            m.configure(hz, tail * (1. - 0.72 * t) * (1. + irregular * 0.17), weight);
        }
    }
    fn rand(&mut self) -> f32 {
        self.noise ^= self.noise << 13;
        self.noise ^= self.noise >> 17;
        self.noise ^= self.noise << 5;
        (self.noise as i32) as f32 / 2147483648.
    }
    fn impulse(&mut self, k: usize, r: f32, velocity: f32) -> f32 {
        let m = self.modes[k];
        let bright = velocity.sqrt();
        let excitation = if metal(self.id) {
            let bell = if r < 0.24 && (k == 5 || k == 11) {
                4.5
            } else {
                0.
            };
            (bell + 0.2 + r) * (0.5 + 0.5 * bright) * self.rand()
        } else if self.id == TIMP && (k < 5 || k == 12) {
            (PI * r).sin().abs().sqrt()
        } else if k == 0 {
            1. - 0.64 * r * r
        } else if k == 3 || k >= 10 {
            (m.hz * 0.001 * r).cos() * bright
        } else {
            ((1. + k as f32 * 0.44) * r * 2.2).sin() * bright
        };
        excitation * velocity * m.weight
    }
    pub fn hit(&mut self, p: Piece, r: f32, v: f32) {
        self.age = 0;
        self.ring = 1.;
        self.glide = v
            * v
            * if self.id == KICK {
                0.51
            } else if self.id == TIMP {
                0.012
            } else if metal(self.id) {
                0.003
            } else {
                0.085
            };
        for k in 0..self.count {
            let impulse = self.impulse(k, r, v);
            let m = &mut self.modes[k];
            m.y = (m.y + impulse).clamp(-2., 2.);
        }
        let hardness = match self.id {
            KICK => [0.29, 0.54, 0.83, 1., 0.15][p.variant] * (1. + 0.08 * p.port),
            TIMP => [0.18, 0.37, 0.65, 0.84][p.mallet],
            TAIKO => 0.45,
            _ if metal(self.id) => 0.48 + r * 0.45,
            _ => 0.44 + r * r * 0.47,
        };
        self.attack = (self.attack + v * hardness).min(2.);
        self.attack_decay = (-1. / (RATE * (0.009 + 0.012 * (1. - hardness.min(1.))))).exp();
        if metal(self.id) {
            self.rasp = (self.rasp + v * (0.5 + 0.65 * r)).min(1.65);
        }
    }
    pub fn pedal(&mut self, old: f32, new: f32, speed: f32) {
        let close = (old - new).max(0.);
        let release = (new - old).max(0.);
        let energy = (self.rasp + self.ring * 0.3).min(1.);
        // Pressure damps stored energy. A fast rebound excites the upper
        // plate while the two edges are still in contact.
        self.contact = (self.contact + close * speed).min(1.);
        let spring = 0.08 * (1. - old).powi(3);
        let splash = release * speed * (spring + self.contact + energy * 0.5).min(1.);
        self.rasp = (self.rasp + close * speed * 0.45 + splash).min(1.65);
        self.ring = self.ring.max(splash).max(close * speed);
        for k in 0..self.count {
            let scatter = self.rand();
            let m = &mut self.modes[k];
            m.y = (m.y + scatter * m.weight * (close * speed + splash)).clamp(-2., 2.);
        }
    }
    pub fn choke(&mut self) {
        self.contact = 2.;
        self.wire = 0.;
        self.attack = 0.;
    }
    pub fn fundamental(&self) -> f32 {
        self.modes[0].x
            + if self.id == TIMP {
                self.modes[12].x
            } else {
                0.
            }
    }
    pub fn modes(&self) -> impl Iterator<Item = (f32, f32)> + '_ {
        self.modes[..self.count].iter().map(|m| (m.hz, m.weight))
    }
    pub fn frame(&mut self, p: Piece, drive: f32) -> [f32; 2] {
        if self.ring < 0.00001 && self.contact < 0.001 && drive.abs() < 1e-6 {
            return [0.; 2];
        }
        if self.age.is_multiple_of(64) {
            for mode in &mut self.modes[..self.count] {
                mode.tune(1. + self.glide);
            }
            self.glide *= 0.943;
        }
        self.age = self.age.saturating_add(1);
        let incoming = drive * ((1. - self.modes[0].loss) * 0.32).min(0.00023);
        self.modes[0].y += incoming;
        self.modes[1].y += incoming * 1.3;
        self.ring = (self.ring * 0.999973).max(drive.abs().min(1.));
        let loss = if self.contact > 1. {
            0.984
        } else if self.id == HAT {
            1. - (1. - p.open).powi(4) * 0.00027
        } else {
            1.
        };
        self.contact *= if self.contact > 1. { 0.9995 } else { 0.99972 };
        let mut body = 0.;
        for m in &mut self.modes[..self.count] {
            m.x *= loss;
            m.y *= loss;
            body += m.step();
        }
        let noise = self.rand();
        self.low += 0.42 * (noise - self.low);
        let hiss = noise - self.low;
        self.attack *= self.attack_decay;
        let mut detail = self.low * self.attack * if self.id == KICK { 0.30 } else { 0.45 };
        if self.id == SNARE && p.wires > 0 {
            detail += self.wires(p, body, hiss);
        }
        if metal(self.id) {
            detail = self.metal_detail(p, body, detail, hiss, loss);
            body *= 0.92;
        }
        [body, detail]
    }
    fn wires(&mut self, p: Piece, body: f32, hiss: f32) -> f32 {
        let v = p.variant;
        // Neighbouring drums already excite the head modes. Feeding their
        // pressure straight to the wires would bypass the head's selectivity.
        let impulse = body.abs() * 0.64;
        self.wire = (self.wire * (0.99973 - p.wire_tension * 0.001)).max(impulse);
        let grit = [0.62, 0.36, 0.78, 0.25, 0.13][v];
        self.colour += grit * (hiss - self.colour);
        (self.colour * 1.1 + hiss * 0.14)
            * (0.052 + 0.58 * (self.age as f32 / 2400.).min(1.).powi(2))
            * self.wire.min(1.)
            * (p.wires as f32 / 20.).sqrt()
            * (0.6 + p.wire_tension)
    }
    fn metal_detail(&mut self, p: Piece, body: f32, mut detail: f32, hiss: f32, loss: f32) -> f32 {
        let pressure = if self.id == HAT { 1. - p.open } else { 0. };
        self.rasp *= loss * (0.99997 - 0.000035 * p.holes as f32 - 0.00006 * p.damping);
        let clash = if self.id == CHINA { 1.6 } else { 1. };
        detail += hiss * clash * (self.rasp.min(1.4) + body.abs() * (0.41 + pressure * 0.32));
        let attack = (1. - self.age as f32 / 1800.).max(0.);
        let rate = match self.id {
            RIDE => 0.37 + 0.31 * attack,
            CRASH => 0.48 - 0.44 * attack,
            HAT => 0.606 + 0.065 * (1. - p.open),
            _ => 0.51,
        };
        self.filtered[0] += rate * (detail - self.filtered[0]);
        self.filtered[1] += rate * (self.filtered[0] - self.filtered[1]);
        self.filtered[1] * 1.55
    }
}
