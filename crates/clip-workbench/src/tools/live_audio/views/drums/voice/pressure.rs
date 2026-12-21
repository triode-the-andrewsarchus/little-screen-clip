//! Generalized forces due to a travelling pressure wave. Integrate signed
//! displacement, not its RMS. Two opposite lobes under the same pressure
//! then cancel even when both happen to be loud at a nearby microphone.
use super::*;
use fearless_simd::{Simd, SimdBase, SimdFrom, f32x8};
use placement::{Instrument, Point, Ray, SOUND_SPEED};
use surface::construction::{RINGS, SPOKES};
#[cfg(test)]
mod tests;

// In particular, a 24-spoke grid aliases high angular orders of the
// analytical crash onto its strongly coupled low orders.
const RINGS_Q: usize = 20;
const ANGLES: usize = 48;
const SAMPLES: usize = RINGS_Q * ANGLES;
const _: () = assert!(SPOKES.is_multiple_of(ANGLES) && RINGS.is_multiple_of(RINGS_Q));

// The first few spatial integrals dominate the small-signal response. Pick
// the strongest on *each* path, including oblique and perforated plates.
// A path is a compact list of generalized impulses, not a second modal bank.
const RETAIN: usize = 16;
const PAIRS: usize = RETAIN / 2;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Force {
    k: u8,
    // x = angular frequency * displacement, y = velocity. Rotating an
    // impulse by the local propagation phase preserves both quadratures.
    load: [[f32; 4]; 2],
    // Relative acceleration sensitivity of the two measured tom bands.
    attack: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(in super::super) struct Coupling {
    terms: [Force; RETAIN],
}

// Paths to the same receiver usually choose the same families. Sum
// each group's impulses in registers and scatter once per group, not
// once per source. Keep unusual directional lobes in their own groups.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(in super::super) struct Modes {
    pairs: u8,
    indices: [u8; RETAIN],
    attacks: [f32; RETAIN],
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(in super::super) struct Loads([[[f32; 8]; 2]; PAIRS]);
#[derive(Default)]
pub(in super::super) struct Incident([[f32; 8]; PAIRS]);

impl Coupling {
    // A quiet radiator can still receive considerable mechanical energy.
    // Discard only complete SIMD pairs negligible by *both* measures.
    fn trim(&mut self, scores: [f32; RETAIN]) {
        let energy = self
            .terms
            .map(|f| f.load.iter().flatten().map(|x| x * x).sum::<f32>());
        let keep = |weights: [f32; RETAIN]| {
            let budget = weights.iter().sum::<f32>() * 0.0005;
            let mut omitted = 0.;
            for (j, pair) in weights.as_chunks::<2>().0.iter().enumerate().rev() {
                omitted += pair[0] + pair[1];
                if omitted > budget {
                    return 2 * (j + 1);
                }
            }
            0
        };
        self.terms[keep(scores).max(keep(energy))..].fill(Force::default());
    }

    pub(in super::super) fn pack(mut self) -> (Modes, Loads) {
        let count = self
            .terms
            .iter()
            .rposition(|f| f.load != [[0.; 4]; 2])
            .map_or(0, |i| i + 1);
        let pairs = count.div_ceil(2);
        self.terms[..2 * pairs].sort_unstable_by_key(|q| q.k);
        (
            Modes {
                pairs: pairs as u8,
                indices: self.terms.map(|f| f.k),
                attacks: self.terms.map(|f| f.attack),
            },
            // Two families per eight-lane load. Within a family keep
            // both angular partners of displacement, then both velocities.
            Loads(std::array::from_fn(|j| {
                [0, 1].map(|side| {
                    std::array::from_fn(|lane| self.terms[2 * j + lane / 4].load[side][lane % 4])
                })
            })),
        )
    }
    #[cfg(test)]
    pub(in super::super) fn excite(&self, v: &mut Voice, pressure: Pair, transient: Pair) {
        let (modes, path) = self.pack();
        let mut field = Incident::default();
        fearless_simd::dispatch!(fearless_simd::Level::new(), simd => field.add::<true>(simd, &modes, &path, pressure, transient));
        field.apply(v, &modes);
    }
}

impl Incident {
    #[inline(always)]
    pub(in super::super) fn add<const ATTACK: bool>(
        &mut self,
        simd: impl Simd,
        modes: &Modes,
        path: &Loads,
        pressure: Pair,
        transient: Pair,
    ) {
        // Keep the two sides in the dispatched kernel. Mapping a closure
        // over the pair can generate a target-feature call per multiply.
        let primary = f32x8::splat(simd, pressure[0]);
        let secondary = f32x8::splat(simd, pressure[1]);
        for j in 0..usize::from(modes.pairs) {
            let (a, b) = if ATTACK {
                let w = f32x8::from_fn(simd, |k| modes.attacks[j * 2 + k / 4]);
                (primary + w * transient[0], secondary + w * transient[1])
            } else {
                (primary, secondary)
            };
            let front = f32x8::simd_from(simd, path.0[j][0]);
            let rear = f32x8::simd_from(simd, path.0[j][1]);
            let prev = f32x8::simd_from(simd, self.0[j]);
            self.0[j] = (prev + (front * a + rear * b)).into();
        }
    }
    #[inline]
    pub(in super::super) fn apply(&self, v: &mut Voice, modes: &Modes) {
        let indices = &modes.indices[..2 * usize::from(modes.pairs)];
        let Some(&last) = indices.last() else {
            return;
        };
        v.moving = v.moving.max(last as usize + 1);
        let (phases, _) = self.0.as_flattened().as_chunks::<4>();
        for (index, &[x, xx, y, yy]) in indices.iter().copied().zip(phases) {
            let k = index as usize;
            v.bank.x.first[k] += x;
            v.bank.x.second[k] += xx;
            v.bank.y.first[k] += y;
            v.bank.y.second[k] += yy;
        }
    }
}

struct Zone {
    k: usize,
    wave_number: Pair,
    // Inward pressure acts oppositely on the two exposed faces.
    faces: Pair,
    sensitivity: f32,
    attack: f32,
    scale: f32,
    shape: Box<[Pair]>,
}

pub(in super::super) struct Receiver {
    id: usize,
    zones: Vec<Zone>,
}

// Midpoint cells integrated with the area element r dr dθ. Use the same
// azimuth convention as stick, pickups and radiation. On solved surfaces
// bin the full signed mesh into cells, retaining fractional cutout area.
// Do not divide by the remaining area: missing metal receives no force.
fn disc() -> impl Iterator<Item = (usize, f32, f32)> {
    (0..SAMPLES).map(|i| {
        let r = ((i / ANGLES) as f32 + 0.5) / RINGS_Q as f32;
        let a = TAU * ((i % ANGLES) as f32 + 0.5) / ANGLES as f32;
        (i, r, a)
    })
}

fn projected(s: &Solution) -> Vec<Field> {
    let mut cells = vec![[[0.; 2]; PARTS]; SAMPLES];
    for (i, field) in s.grid.iter().enumerate().skip(SPOKES) {
        let r = (i / SPOKES) as f32 / RINGS as f32;
        let a = TAU * (i % SPOKES) as f32 / SPOKES as f32;
        let point = metalwork::unit(a) * r;
        let cell = (i / SPOKES - 1) * RINGS_Q / RINGS * ANGLES + (i % SPOKES) * ANGLES / SPOKES;
        let area = if r == 1. { 1. } else { 2. * r } / (RINGS * SPOKES) as f32;
        let sides = 1 + usize::from(s.bottom.is_some());
        for side in 0..sides {
            if !s.skin(side != 0).sheet.metal(point) {
                continue;
            }
            for k in (side..PARTS).step_by(sides) {
                cells[cell][k][0] += field[k][0] * area;
                cells[cell][k][1] += field[k][1] * area;
            }
        }
    }
    cells
}

fn circular(id: usize, k: usize) -> Box<[Pair]> {
    let radii: [_; RINGS_Q] =
        std::array::from_fn(|j| surface::radial(id, k, (j as f32 + 0.5) / RINGS_Q as f32));
    disc()
        .map(|(i, r, a)| {
            let (n, amplitude) = radii[i / ANGLES];
            let value = amplitude * (2. * r / SAMPLES as f32);
            let (s, c) = (a * n as f32).sin_cos();
            [value * c, value * s]
        })
        .collect()
}

impl Receiver {
    pub(in super::super) fn new(v: &Voice, p: Piece) -> Self {
        let id = v.id;
        let cells = v.construction.as_deref().map(projected);
        let membrane = p.build.is_none() && !metal(id);
        let zones = (0..v.count)
            .filter_map(|k| {
                let mode = v.modes[k];
                if mode.hz <= 0. || mode.weight == 0. || (membrane && (mode.film == 0. || k > 14)) {
                    return None;
                }
                // A fixed number of angular samples cannot resolve arbitrary
                // spatial frequencies. Reject aliases instead of folding them
                // back into a false low-order response.
                let ka = TAU * mode.hz * p.size * 0.0127 / SOUND_SPEED;
                if ka > 9. {
                    return None;
                }
                let shape = match &cells {
                    Some(cells) => cells.iter().map(|q| q[k]).collect(),
                    None if let Some(b) = p.build => disc()
                        .map(|(_, r, a)| b.shape(k, r, a).map(|v| v * 2. * r / SAMPLES as f32))
                        .collect(),
                    None => circular(id, k),
                };
                let norm = shape.iter().map(|&x| dot(x, x)).sum::<f32>();
                if norm < 1e-13 {
                    return None;
                }
                let faces = if id == HAT && k % 2 == 1 {
                    [0., -1.]
                } else if p.two_heads(id) {
                    [mode.participation, -mode.underside]
                } else {
                    [1., 0.]
                };
                let wave_number = match v.construction.as_deref() {
                    Some(s) => s.families[k].frequencies(),
                    None => [mode.hz; 2],
                }
                .map(|hz| TAU * hz / SOUND_SPEED);
                let (sensitivity, attack) = response(v, k);
                // Rank impulses by their reradiated amplitude. The response
                // of a lightly damped mode to a short wave scales as sqrt(Q/ω).
                let scale = v.bank.radiation[k].abs() / (1. - mode.loss).max(1e-5).sqrt();
                Some(Zone {
                    k,
                    faces,
                    wave_number,
                    shape,
                    sensitivity,
                    scale,
                    attack,
                })
            })
            .collect();
        Self { id, zones }
    }

    pub(in super::super) fn project(
        &self,
        source: &Instrument,
        receiver: &Instrument,
        ray: Ray,
        paired: bool,
        transmission: acoustics::Bands,
    ) -> Coupling {
        let direction = receiver.axes.local(ray.arrival);
        let underside = self.zones.iter().any(|zone| zone.faces[1] != 0.);
        let patches = Footprint::new(source, receiver, ray, paired, underside);
        let mut best = Coupling::default();
        let mut scores = [0.; RETAIN];
        let transverse = (1. - source.axes.normal.dot(&ray.departure).powi(2))
            .max(0.)
            .sqrt();
        for zone in &self.zones {
            let mut f = zone.integral(&patches);
            if transmission != [1.; 3] {
                zone.filter(&mut f, transmission);
            }
            // First-order compact piston radiation of the sender, at the
            // receiving resonance. A thin plate also sees a front/back
            // pressure difference which vanishes for grazing incidence.
            for lane in 0..2 {
                let kr = source.radius * transverse * zone.wave_number[lane];
                let size = if kr < 1e-3 {
                    1.
                } else {
                    2. * libm::j1(kr.into()) as f32 / kr
                };
                let polar = if metal(self.id) { direction.z } else { 1. };
                let gain = zone.sensitivity * size * polar;
                for impulse in &mut f.load {
                    impulse[lane] *= gain;
                    impulse[lane + 2] *= gain;
                }
            }
            let mut score = f.load.iter().flatten().map(|q| q * q).sum::<f32>()
                * zone.scale.powi(2)
                * (1. + (zone.attack * 0.02).powi(2));
            for (saved, weight) in best.terms.iter_mut().zip(&mut scores) {
                if score > *weight {
                    std::mem::swap(saved, &mut f);
                    std::mem::swap(weight, &mut score);
                }
            }
        }
        best.trim(scores);
        best
    }
}

struct Patch {
    from: usize,
    to: usize,
    samples: Vec<Pair>,
}
struct Footprint(Vec<Patch>);

impl Footprint {
    fn new(
        source: &Instrument,
        receiver: &Instrument,
        ray: Ray,
        paired: bool,
        underside: bool,
    ) -> Self {
        // Identical quadrature points on every path. The first preparation
        // runs on the scene producer, never during pressure playback.
        static DISC: std::sync::LazyLock<Box<[(Point, f32)]>> = std::sync::LazyLock::new(|| {
            disc()
                .map(|(_, r, a)| {
                    let (s, c) = a.sin_cos();
                    (Point::new(c, s, 0.), r)
                })
                .collect()
        });
        let separation = receiver.axes.local(ray.arrival) * ray.distance;
        let axis = receiver.axes.local(ray.image_vector(source.axes.normal));
        let mut paths =
            Vec::with_capacity((1 + usize::from(paired)) * (1 + usize::from(underside)));
        // The modal radiation is referenced to the instrument centre.
        // Correct the relative phase and pressure for the spherical wave
        // from each radiating face to each receiving patch. Below one
        // source radius use a finite piston rather than a singular point.
        let core = source.radius * 0.5;
        for from in 0..=usize::from(paired) {
            let offset = (0.5 - from as f32) * source.depth;
            for to in 0..=usize::from(underside) {
                let origin =
                    separation + axis * offset - Point::z() * ((0.5 - to as f32) * receiver.depth);
                let samples = DISC
                    .iter()
                    .map(|&(axis, r)| {
                        let d = (origin - axis * (r * receiver.radius)).norm();
                        [ray.distance - d, ray.distance.hypot(core) / d.hypot(core)]
                    })
                    .collect();
                paths.push(Patch { from, to, samples });
            }
        }
        Self(paths)
    }
}

impl Zone {
    // A narrow resonant band sees almost constant complex gain. Evaluate
    // the image-path filter at the modal frequency, including phase. This
    // needs no additional filter history or per-sample multiply per wall.
    fn filter(&self, force: &mut Force, transmission: acoustics::Bands) {
        for (lane, k) in self.wave_number.into_iter().enumerate() {
            let h = acoustics::response(transmission, k * SOUND_SPEED / RATE);
            for side in &mut force.load {
                let (x, y) = (side[lane], side[lane + 2]);
                side[lane] = x * h.re + y * h.im;
                side[lane + 2] = y * h.re - x * h.im;
            }
        }
    }
    fn integral(&self, patches: &Footprint) -> Force {
        let mut f = Force {
            k: self.k as u8,
            attack: self.attack,
            ..Force::default()
        };
        for path in &patches.0 {
            let signed = self.faces[path.to];
            if signed == 0. {
                continue;
            }
            let (mut x, mut y) = ([0.; 2], [0.; 2]);
            let split = self.wave_number[0] != self.wave_number[1];
            for (&[off, gain], shape) in path.samples.iter().zip(&self.shape) {
                let a = (off * self.wave_number[0]).sin_cos();
                let b = if split {
                    (off * self.wave_number[1]).sin_cos()
                } else {
                    a
                };
                x[0] += gain * shape[0] * a.0;
                x[1] += gain * shape[1] * b.0;
                y[0] += gain * shape[0] * a.1;
                y[1] += gain * shape[1] * b.1;
            }
            for i in 0..2 {
                f.load[path.from][i] += signed * x[i];
                f.load[path.from][i + 2] += signed * y[i];
            }
        }
        f
    }
}

impl Voice {
    // The in-phase pair moves in one physical direction. At the back it
    // has reversed pressure polarity. The upper pair squeezes the cavity
    // so both outwards velocities have the same sign. Keep mic gain and
    // microphone-local pickup completely out of these travelling waves.
    pub(in super::super) fn rear_pressure(&self, body: f32) -> f32 {
        if !double(self.id) || self.modes[14].hz <= 0. {
            return 0.;
        }
        let mut rear = 0.;
        let mut rest = body;
        // Remove the same filtered component that was projected onto
        // the front. The raw oscillator is still used for contact.
        let note = if self.dipole[0] != 0. {
            self.filtered_note
        } else {
            self.bank.y.first[0]
        };
        for (k, velocity) in [(0, note), (14, self.bank.y.first[14])] {
            rest -= velocity * self.emission[k].front;
            rear -= velocity * self.emission[k].back;
        }
        (rear - 0.32 * rest).clamp(-1., 1.)
    }
}

// The propagated signal is a calibrated pressure proxy, not pascals.
// Preserve the measured small-signal and velocity-front scales while
// distributing them by normalized area and modal inertia. The mean of
// the fundamental clamped membrane over the disc is 2 J1(z01)/z01.
fn response(v: &Voice, k: usize) -> (f32, f32) {
    const PISTON: f32 = 0.43175;
    let mobility = v.bank.inverse_mass[k];
    let reference = v.bank.inverse_mass[0].max(1.);
    let sustained = ((1. - v.modes[0].loss) * 0.32).min(0.00023) * (mobility / reference).min(3.);
    let sensitivity = if v.id == SNARE && k == 14 {
        0.0025
    } else {
        sustained
    };
    let attack = if tom(v.id) {
        match k {
            0 => mobility.min(200.) * 0.00536,
            1 => mobility.min(600.) * 0.0549,
            _ => 0.,
        }
    } else {
        0.
    };
    (sensitivity / PISTON, attack / sensitivity.max(1e-10))
}
