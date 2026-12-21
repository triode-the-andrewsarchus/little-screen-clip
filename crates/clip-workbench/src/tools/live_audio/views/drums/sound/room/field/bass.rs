//! A reduced rectangular Green function for the late part of the
//! pressure response. One set of coordinates is shared by every emitter
//! and capsule, with SIMD lanes for independent mixer sends.
use super::*;
use acoustics::modes::{Mode, Spectrum};
use placement::{Capsule, Instrument};
use rustfft::num_complex::Complex32 as Complex;
use std::f32::consts::{LN_10, PI, TAU};

mod crossover;
mod scan;
pub use scan::Resonances;
#[cfg(test)]
mod tests;
use crossover::{Crossover, Split};

const STEP: usize = 16;
const HZ: f32 = RATE / STEP as f32;

struct Pole {
    order: [u8; 3],
    rotation: Complex,
    impulse: Complex,
}
impl Pole {
    fn new(m: Mode, volume: f32, start: usize) -> Self {
        // For unit far-field pressure at one metre the spatially
        // normalized room Green function has modal residue 4πc²/V.
        // Only continue the response after the direct and early sound.
        // Keep the elapsed phase as well as the elapsed attenuation.
        let w = TAU * m.frequency;
        let gamma = 3. * LN_10 / m.seconds;
        let scale = 4. * PI * SOUND_SPEED.powi(2) / (volume * w * HZ);
        let advance = |sec: f32| Complex::from_polar((-gamma * sec).exp(), w * sec);
        Self {
            order: m.order,
            rotation: advance(1. / HZ),
            impulse: advance(start as f32 / RATE) * scale,
        }
    }
}

#[derive(Default, Clone, Copy)]
pub(super) struct Coordinate {
    re: f32x4,
    im: f32x4,
}

impl Coordinate {
    fn ring(&mut self, pole: &Pole) {
        let a = pole.rotation.re;
        let b = pole.rotation.im;
        let re = self.re * a - self.im * b;
        let im = self.im * a + self.re * b;
        let active = (re.abs() + im.abs()).simd_gt(f32x4::splat(1e-20));
        self.re = re & active;
        self.im = im & active;
    }
}

#[derive(Default)]
struct Projection {
    front: Complex,
    axial: Complex,
    back: Complex,
}
impl Projection {
    // A cosine product is a sum of travelling waves. Project the
    // actual departure pattern onto all eight signed directions. A
    // cymbal dipole then excites a different set of modes from a
    // monopole at the same position.
    fn new(m: Mode, pole: &Pole, id: usize, body: &Instrument) -> Self {
        let mut q = Self::default();
        let scale = pole.impulse * (m.normalization / 8.);
        let norm = m.wave.norm();
        for octant in 0..8 {
            let wave = Point::from_fn(|i, _| {
                if octant & (1 << i) == 0 {
                    m.wave[i]
                } else {
                    -m.wave[i]
                }
            });
            let cosine = (body.axes.normal.dot(&wave) / norm).clamp(-1., 1.);
            let (pattern, cancel) = paths::radiation(id, cosine, false);
            let weight = |p: Point| scale * Complex::from_polar(1., wave.dot(&p));
            let front = weight(body.anchor) * pattern[0];
            q.front += front;
            q.axial += front * (1. - cancel);
            if matches!(kind(id), KICK | SNARE) {
                q.back += weight(body.faces[1]) * paths::radiation(id, cosine, true).0[0];
            }
        }
        q
    }
}

#[derive(Clone)]
pub(super) struct Chamber {
    lag: usize,
    phase: usize,
    poles: Arc<[Pole]>,
    launch: [Arc<[Projection]>; N],
    split: Split,
}

// Leave one step for decimation, one for interpolation. The late
// pressure starts beyond the longest possible direct path in the room.
fn onset(g: &Geometry) -> usize {
    travel(g.bounds.size.norm()).ceil() as usize + STEP
}

impl Chamber {
    pub fn new(g: &Geometry, k: &Kit, spectrum: &Spectrum) -> Self {
        let lag = onset(g);
        let volume = g.bounds.size.product();
        let poles: Arc<[_]> = spectrum
            .modes
            .iter()
            .map(|&m| Pole::new(m, volume, lag + STEP))
            .collect();
        let mut chamber = Self {
            lag,
            phase: 0,
            poles,
            launch: Default::default(),
            split: Split::new(spectrum.crossover),
        };
        chamber.place(g, k, spectrum, u32::MAX);
        chamber
    }

    pub fn place(&mut self, g: &Geometry, k: &Kit, spectrum: &Spectrum, moved: u32) {
        for (id, column) in self.launch.iter_mut().enumerate() {
            if moved & (1 << id) != 0 {
                *column = if k.has(id) {
                    spectrum
                        .modes
                        .iter()
                        .zip(self.poles.iter())
                        .map(|(&m, p)| Projection::new(m, p, k.role(id), &g.instruments[id]))
                        .collect()
                } else {
                    Arc::default()
                };
            }
        }
    }

    pub fn step(&mut self, mics: &[Mics; N], mixes: &mut [Mix; PACKS]) {
        let tick = self.phase == 0;
        self.phase = (self.phase + 1) % STEP;
        if !tick {
            return;
        }
        for mix in mixes.iter_mut().filter(|m| !m.coords.is_empty()) {
            for (v, pole) in mix.coords.iter_mut().zip(self.poles.iter()) {
                v.ring(pole);
            }
            for &(i, send) in &mix.injection {
                let h = &mics[i].history;
                if h.quiet > self.lag + STEP {
                    continue;
                }
                let center = h.pos.wrapping_sub(self.lag + 1);
                let [_, _, front, axial] = h.air.average::<STEP>(center);
                let back = if matches!(mics[i].current.role, KICK | SNARE) {
                    h.back.average::<STEP>(center)[2]
                } else {
                    0.
                };
                for (v, q) in mix.coords.iter_mut().zip(self.launch[i].iter()) {
                    let x = q.front * front + q.axial * axial + q.back * back;
                    v.re += send * x.re;
                    v.im += send * x.im;
                }
            }
            for mic in &mut mix.outputs {
                mic.bass.observe(&mix.coords, mic.lane);
            }
        }
    }

    // When only listeners move, advance the oscillators once and
    // project their motion at both sets of capsule locations.
    pub fn follow(&mut self, active: &Self, old: &mut [Mix; PACKS], current: &[Mix; PACKS]) {
        self.phase = active.phase;
        if self.phase == 1 {
            for (outgoing, mix) in old.iter_mut().zip(current) {
                for mic in &mut outgoing.outputs {
                    mic.bass.observe(&mix.coords, mic.lane);
                }
            }
        }
    }

    pub fn inherit(&mut self, prior: &Self, mixes: &mut [Mix; PACKS], before: &[Mix; PACKS]) {
        self.phase = prior.phase;
        for (mix, old) in mixes.iter_mut().zip(before) {
            if old.coords.is_empty() || mix.coords.is_empty() {
                continue;
            }
            let mut src = prior.poles.iter().zip(&old.coords).peekable();
            for (pole, v) in self.poles.iter().zip(&mut mix.coords) {
                while src.peek().is_some_and(|(p, _)| p.order < pole.order) {
                    src.next();
                }
                if let Some((_, state)) = src.next_if(|(p, _)| p.order == pole.order) {
                    *v = *state;
                }
            }
            for mic in &mut mix.outputs {
                if let Some(was) = old.outputs.iter().find(|m| m.target == mic.target) {
                    mic.bass.read = was.bass.read;
                }
            }
        }
    }
}

#[derive(Default, Clone, Copy)]
struct Readout {
    start: f32,
    next: f32,
    cross: Crossover,
}

#[derive(Default, Clone)]
pub(super) struct Observer {
    weights: Vec<[f32; 2]>,
    read: Readout,
}
impl Observer {
    pub fn new(modes: &[Mode], mic: Capsule) -> Self {
        Self {
            weights: modes.iter().map(|m| m.pickup(mic)).collect(),
            read: Readout::default(),
        }
    }

    pub fn scaled(&self, gain: f32) -> Self {
        let mut ear = self.clone();
        if gain != 1. {
            for point in &mut ear.weights {
                *point = point.map(|w| w * gain);
            }
        }
        ear
    }

    fn observe(&mut self, state: &[Coordinate], lane: usize) {
        let r = &mut self.read;
        r.start = r.next;
        r.next = self
            .weights
            .iter()
            .zip(state)
            .map(|(w, q)| q.im.to_array()[lane] * w[0] + q.re.to_array()[lane] * w[1])
            .sum();
    }

    pub fn mix(&mut self, room: &Chamber, diffuse: f32) -> f32 {
        let t = ((room.phase + STEP - 1) % STEP) as f32 / STEP as f32;
        let r = &mut self.read;
        let pressure = r.start + t * (r.next - r.start);
        r.cross.sample(&room.split, diffuse, pressure)
    }
}
