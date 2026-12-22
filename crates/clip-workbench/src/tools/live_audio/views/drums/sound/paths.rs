//! Acoustic path construction is shared by the editor and renderer. A
//! destination names a physical capsule, before polarity and bus gains.
use super::*;
use acoustics::{Bands, Quality};
use wide::f32x4;
#[cfg(test)]
mod tests;

pub use super::microphones::Direct;
pub use placement::Destination;

impl Destination {
    // Preserve the floor before ranking the other images. The live
    // budget includes the floor even for the nearest spot microphone.
    fn budget(self, quality: Quality) -> (usize, usize) {
        use Quality::*;
        match (self, quality) {
            (_, Direct) => (0, 0),
            (Self::Close(..) | Self::Overhead(_), Live) => (1, 0),
            (Self::Close(..), Studio) => (2, 0),
            (Self::Room(_), Studio) | (Self::Overhead(_), Detailed) => (6, 4),
            (Self::Room(_), Detailed) => (6, 18),
            _ => (6, 0),
        }
    }

    fn spreading(self, distance: f32) -> f32 {
        match self {
            Self::Close(..) => 0.18 / distance.hypot(0.36),
            Self::Overhead(_) => 0.74 / distance.max(0.40),
            Self::Room(_) => 1. / distance.max(0.75),
        }
    }
}

#[derive(Clone, Copy)]
pub struct Arrival {
    pub ray: Ray,
    pub gain: Bands,
    pub cancellation: f32,
}

impl Arrival {
    pub fn score(&self) -> f32 {
        self.gain.iter().map(|v| v * v).sum()
    }
    /// Small-signal transfer for a unit pressure impulse, with the same
    /// two material filters and fractional delay as the early-path bank.
    /// The separate axial component depends on the instrument excitation.
    #[cfg(test)]
    pub fn transfer(self, hz: f32) -> rustfft::num_complex::Complex32 {
        self.at(hz, travel(self.ray.distance))
    }
    pub(super) fn at(self, hz: f32, samples: f32) -> rustfft::num_complex::Complex32 {
        use rustfft::num_complex::Complex32;
        let w = hz * (std::f32::consts::TAU / RATE);

        let frac = samples.fract();
        let delay = Complex32::from_polar(1., -w * samples.floor());
        let lerp = (1. - frac) + Complex32::from_polar(frac, -w);
        acoustics::response(self.gain, w) * delay * lerp
    }

    pub(super) fn tap(&self, advance: f32) -> Tap {
        let samples = travel((self.ray.distance - advance).max(0.));
        debug_assert!(samples < (HISTORY - 1) as f32);
        let [l, m, h] = self.gain;
        Tap {
            delay: samples as usize,
            fraction: samples.fract(),
            // Two one-pole low passes and the unchanged signal. Equal
            // gains collapse to a pure fractional delay, without phase EQ.
            weight: f32x4::new([l - m, m - h, h, l * (1. - self.cancellation)]),
        }
    }
}

pub(super) fn radiation(id: usize, axial: f32, rear: bool) -> (Bands, f32) {
    if rear {
        let rear = if id == SNARE {
            2.10 - 1.11 * axial
        } else {
            0.84
        };
        return ([rear; 3], 0.);
    }
    match kind(id) {
        KICK => ([1.; 3], 1. - 0.65 * axial),
        SNARE => ([1.; 3], 0.39 - 0.27 * axial),
        2..HAT => ([1.; 3], 1. - 0.25 * axial.abs()),
        HAT..=CHINA => {
            // The long-wave dipole reverses polarity below the plate.
            // Many shorter bending waves radiate off-axis as well.
            (
                [axial, 0.78 + 0.22 * axial.abs(), 0.48 + 0.52 * axial.abs()],
                0.,
            )
        }
        _ => ([1.; 3], 0.),
    }
}

pub struct Projector<'a> {
    pub id: usize,
    pub target: Destination,
    pub geometry: &'a Geometry,
    pub kit: &'a Kit,
}

impl Projector<'_> {
    pub fn origin(&self, rear: bool) -> Point {
        let body = &self.geometry.instruments[self.id];
        if rear { body.faces[1] } else { body.anchor }
    }
    pub fn ray(&self, origin: Point) -> Ray {
        Ray::direct(origin, self.target.mic(self.geometry).position)
    }

    pub(super) fn radial(&self, ray: Ray, rear: bool) -> (Bands, f32) {
        let axial = self.geometry.instruments[self.id]
            .axes
            .normal
            .dot(&ray.departure)
            .clamp(-1., 1.);
        radiation(self.kit.role(self.id), axial, rear)
    }

    // Only a close receiver has a known intervening head. Do this
    // before ranking images, for both its own source and incoming spill.
    fn head_screen(&self, ray: Ray) -> Bands {
        let (Destination::Close(id, bottom), Some(last)) =
            (self.target, ray.bounces[1].or(ray.bounces[0]))
        else {
            return [1.; 3];
        };
        let mic = self.target.mic(self.geometry);
        if mic.internal || !self.kit.pieces[id].two_heads(id) {
            return [1.; 3];
        }
        let shell = &self.geometry.instruments[id];
        let extra = shell.head_detour(bottom, last.point, mic.position);
        // Smooth finite-disc approximation, not a hard shadow. Increase
        // insertion loss with Fresnel number, fading the barrier out for
        // wavelengths much larger than the head. Keep the specular delay.
        [125., 1000., 4000.].map(|hz| {
            let k = hz / SOUND_SPEED;
            let ka = std::f32::consts::TAU * shell.radius * k;
            let opacity = ka * ka / (1. + ka * ka);
            let fresnel = 2. * extra * k;
            (1. + 20. * opacity * fresnel).sqrt().recip()
        })
    }

    pub fn arrival(&self, ray: Ray, rear: bool) -> Arrival {
        let mic = self.target.mic(self.geometry);
        let amp = self.target.spreading(ray.distance) * ray.response(mic);
        let pressure = self.kit.space.treatment.pressure(ray);
        let screen = self.head_screen(ray);
        let (radial, cancellation) = self.radial(ray, rear);
        Arrival {
            ray,
            gain: std::array::from_fn(|i| amp * pressure[i] * radial[i] * screen[i]),
            cancellation,
        }
    }

    pub fn spill(&self) -> bool {
        matches!(self.target,Destination::Close(other,_) if other!=self.id)
    }

    // Spot spill uses the measured effective radius, before channel trims.
    pub fn spill_direct(&self) -> Arrival {
        let ray = self.ray(self.origin(false));
        let radius = if self.kit.role(self.id) < HAT {
            0.18
        } else {
            0.16
        };
        let amp =
            radius * ray.response(self.target.mic(self.geometry)) / ray.distance.hypot(2. * radius);
        let axial = ray
            .departure
            .dot(&self.geometry.instruments[self.id].axes.normal);
        let gain = if metal(self.kit.role(self.id)) {
            self.radial(ray, false).0.map(|v| v * amp)
        } else {
            [amp; 3]
        };
        Arrival {
            ray,
            gain,
            cancellation: match self.kit.role(self.id) {
                KICK => 1. - axial,
                SNARE..HAT => 0.66,
                _ => 0.,
            },
        }
    }

    pub(super) fn spill_floor(&self) -> Option<Arrival> {
        let mic = self.target.mic(self.geometry);
        if mic.internal || self.kit.space.treatment.quality == Quality::Direct {
            return None;
        }
        Ray::reflected(
            &self.geometry.bounds,
            self.origin(false),
            mic.position,
            Wall::Floor,
            None,
        )
        .map(|ray| self.arrival(ray, false))
        .filter(|a| a.score() > 1e-12)
    }

    pub fn images(&self, rear: bool) -> Vec<Arrival> {
        if self.spill() {
            return if rear {
                Vec::new()
            } else {
                self.spill_floor().into_iter().collect()
            };
        }
        let (first, second) = self.target.budget(self.kit.space.treatment.quality);
        let mic = self.target.mic(self.geometry);
        if first == 0 || mic.internal {
            return Vec::new();
        }
        let mut paths = Vec::with_capacity(6 + second);
        let source = self.origin(rear);
        let image = |a, b| {
            Ray::reflected(&self.geometry.bounds, source, mic.position, a, b)
                .map(|ray| self.arrival(ray, rear))
        };
        if let Some(floor) = image(Wall::Floor, None) {
            paths.push(floor);
        }
        if first > 1 {
            let begin = paths.len();
            paths.extend(
                Wall::ALL
                    .into_iter()
                    .filter(|w| *w != Wall::Floor)
                    .filter_map(|w| image(w, None)),
            );
            keep(&mut paths, begin, first);
        }
        if second > 0 {
            let begin = paths.len();
            for a in Wall::ALL {
                paths.extend(Wall::ALL.into_iter().filter_map(|b| image(a, Some(b))));
            }
            keep(&mut paths, begin, begin + second);
        }
        paths
    }
}

fn keep(paths: &mut Vec<Arrival>, start: usize, limit: usize) {
    if paths.len() > limit {
        paths[start..].sort_by(|a, b| b.score().total_cmp(&a.score()));
        paths.truncate(limit);
    }
}

#[derive(Default, Clone, Copy, PartialEq)]
pub(super) struct Tap {
    delay: usize,
    fraction: f32,
    pub(super) weight: f32x4,
}

impl Tap {
    #[inline]
    fn accumulate(self, wave: &Wave, cursor: usize, values: &mut [f32x4; 4]) {
        let mut j = cursor.wrapping_sub(self.delay);
        let mut last = wave.line[j.wrapping_sub(1) & (HISTORY - 1)];
        for value in values {
            let a = wave.line[j & (HISTORY - 1)];
            *value += (a + (last - a) * self.fraction) * self.weight;
            last = a;
            j = j.wrapping_add(1);
        }
    }
    pub(super) fn spill(self, wave: &Wave, cursor: usize) -> f32x4 {
        let mut values = [f32x4::ZERO; 4];
        self.accumulate(wave, cursor, &mut values);
        let [a, b, c, d] = f32x4::transpose(values);
        a + b + c + d
    }
    #[inline]
    pub(super) fn sample(self, wave: &Wave, cursor: usize) -> f32x4 {
        let pos = cursor.wrapping_sub(self.delay);
        let a = wave.line[pos & (HISTORY - 1)];
        let b = wave.line[pos.wrapping_sub(1) & (HISTORY - 1)];
        (a + (b - a) * self.fraction) * self.weight
    }
}

// Compute each band once per radiator, even when thirty different
// microphones receive its sound from a hundred different directions.
pub(super) struct Wave {
    line: Box<[f32x4; HISTORY]>,
    low: f32,
    mid: f32,
}
impl Default for Wave {
    fn default() -> Self {
        Self {
            line: vec![f32x4::ZERO; HISTORY].try_into().unwrap(),
            low: 0.,
            mid: 0.,
        }
    }
}
impl Wave {
    /// Two boxcar averages at the decimated rate give a triangular,
    /// unity-DC anti-alias filter with a zero at each fold frequency.
    pub(super) fn average<const STEP: usize>(&self, center: usize) -> [f32; 4] {
        let mut y = self.line[center & (HISTORY - 1)] * STEP as f32;
        for j in 1..STEP {
            let a = self.line[center.wrapping_sub(j) & (HISTORY - 1)];
            let b = self.line[center.wrapping_add(j) & (HISTORY - 1)];
            y += (a + b) * (STEP - j) as f32;
        }
        (y * (1. / (STEP * STEP) as f32)).to_array()
    }

    pub(super) fn emit(&mut self, cursor: usize, pressure: f32, axial: f32) {
        // Separate the long-wave head component before filtering. Its
        // directional null must survive a frequency-dependent reflection.
        let pressure = pressure - axial;
        // 300 and 2000 Hz at 48 kHz. The guard is below -390 dBFS.
        let pole = |value: f32, alpha: f32| {
            let y = value + alpha * (pressure - value);
            if y.abs() < 1e-20 { 0. } else { y }
        };
        self.low = pole(self.low, acoustics::POLES[0]);
        self.mid = pole(self.mid, acoustics::POLES[1]);
        self.line[cursor] = f32x4::new([self.low, self.mid, pressure, axial]);
    }
}

#[derive(Default)]
struct Flights {
    front: Vec<Tap>,
    rear: Vec<Tap>,
}

#[derive(Clone, Default)]
pub(super) struct PickupPaths {
    flights: Arc<Flights>,
    frames: [f32; 4],
    index: usize,
    span: usize,
}
impl PickupPaths {
    pub(super) fn prepare(&mut self, projector: &Projector<'_>, advance: f32) {
        let direct = matches!(projector.target, Destination::Room(_));
        let make = |rear| {
            let source = projector.origin(rear);
            let first = direct.then(|| projector.arrival(projector.ray(source), rear));
            first
                .into_iter()
                .chain(projector.images(rear))
                .filter(|p| p.score() > 1e-12)
                .map(|p| p.tap(advance))
                .collect()
        };
        let front = make(false);
        let rear = if matches!(projector.kit.role(projector.id), SNARE | KICK) {
            make(true)
        } else {
            Vec::new()
        };
        self.flights = Arc::new(Flights { front, rear });
        self.span = self
            .flights
            .front
            .iter()
            .chain(&self.flights.rear)
            .map(|tap| tap.delay + 1)
            .min()
            .unwrap_or(4)
            .min(4);
        self.index = self.span;
    }

    pub(super) fn shared(&self, old: &Self) -> bool {
        Arc::ptr_eq(&self.flights, &old.flights)
    }

    // Later arrivals use only pressure that was emitted in the past.
    // Compute a few consecutive delayed reads together with no lookahead
    // into live input. Very short paths shorten the burst to stay causal.
    fn fill(&mut self, mic: &History) {
        let sum = |taps: &[Tap], line: &Wave| {
            let mut values = [f32x4::ZERO; 4];
            for t in taps {
                t.accumulate(line, mic.pos, &mut values);
            }
            values
        };
        let first = sum(&self.flights.front, &mic.air);
        let second = sum(&self.flights.rear, &mic.back);
        self.frames = std::array::from_fn(|i| (first[i] + second[i]).reduce_add());
        self.index = 0;
    }

    pub(super) fn reset(&mut self) {
        self.index = self.span;
    }

    #[inline]
    pub(super) fn sample(&mut self, mic: &History) -> f32 {
        if self.index >= self.span {
            self.fill(mic);
        }
        let value = self.frames[self.index];
        self.index += 1;
        value
    }
}
