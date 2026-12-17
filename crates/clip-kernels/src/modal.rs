//! Paired damped oscillators with reciprocal contact and two pickup projections.
//! Each row stores one coordinate across the bank. Collision, tuning and motion
//! display code access the same state as the vector loop.
use fearless_simd::{Level, Simd, dispatch, prelude::*};
use fearless_simd_macros::simd;
use std::ops::{Add, Mul, Range, Sub};

type Pair = [f32; 2];

/// Two instrument-frame coordinates, each indexed by mode family.
#[derive(Clone)]
pub struct Axes<const N: usize> {
    pub first: [f32; N],
    pub second: [f32; N],
}

impl<const N: usize> Default for Axes<N> {
    fn default() -> Self {
        Self {
            first: [0.; N],
            second: [0.; N],
        }
    }
}

impl<const N: usize> Axes<N> {
    pub fn clear(&mut self, count: usize) {
        self.first[..count].fill(0.);
        self.second[..count].fill(0.);
    }
    pub fn norm_squared(&self, i: usize) -> f32 {
        self.first[i] * self.first[i] + self.second[i] * self.second[i]
    }
    pub fn pair(&self, i: usize) -> Pair {
        [self.first[i], self.second[i]]
    }
    pub fn set(&mut self, i: usize, pair: Pair) {
        [self.first[i], self.second[i]] = pair;
    }
    pub fn add(&mut self, i: usize, weight: f32, pair: Pair) {
        self.first[i] += weight * pair[0];
        self.second[i] += weight * pair[1];
    }
}

/// Rotation in phase space. The optional second rotation advances the
/// principal axes by opposite phases without rotating previous strikes.
#[derive(Clone, Copy, Default)]
pub struct Rotation<T = f32> {
    pub sin: T,
    pub cos: T,
    split_cos: T,
    pub split: [T; 2],
}

impl Rotation {
    pub fn new(mut angle: f32, decay: f32, [a, b]: Pair) -> Self {
        let depth = a.hypot(b);
        let (split_cos, split) = if depth > 1e-6 {
            let hi = angle * (1. + depth).sqrt();
            let lo = angle * (1. - depth).sqrt();
            angle = 0.5 * (hi + lo);
            let (s, c) = (0.5 * (hi - lo)).sin_cos();
            (c, [s * a / depth, s * b / depth])
        } else {
            (1., [0.; 2])
        };
        let (s, c) = angle.sin_cos();
        Self {
            sin: s * decay,
            cos: c * decay,
            split_cos,
            split,
        }
    }
}

impl<T> Rotation<T>
where
    T: Copy + Mul<Output = T> + Add<Output = T> + Sub<Output = T>,
{
    /// q is angular frequency times displacement, v is velocity.
    #[inline(always)]
    pub fn advance(self, q: [T; 2], v: [T; 2], loss: T) -> ([T; 2], [T; 2]) {
        let q = q.map(|x| x * loss);
        let v = v.map(|y| y * loss);
        let x = [
            q[0] * self.cos + v[0] * self.sin,
            q[1] * self.cos + v[1] * self.sin,
        ];
        let y = [
            v[0] * self.cos - q[0] * self.sin,
            v[1] * self.cos - q[1] * self.sin,
        ];
        let [a, b] = self.split;
        let c = self.split_cos;
        (
            [
                c * x[0] + a * y[0] + b * y[1],
                c * x[1] + b * y[0] - a * y[1],
            ],
            [
                c * y[0] - a * x[0] - b * x[1],
                c * y[1] - b * x[0] + a * x[1],
            ],
        )
    }
}

impl<const N: usize> Rotation<[f32; N]> {
    pub fn set(&mut self, i: usize, r: Rotation) {
        self.sin[i] = r.sin;
        self.cos[i] = r.cos;
        self.split_cos[i] = r.split_cos;
        self.split[0][i] = r.split[0];
        self.split[1][i] = r.split[1];
    }
    pub fn at(&self, i: usize) -> Rotation {
        Rotation {
            sin: self.sin[i],
            cos: self.cos[i],
            split_cos: self.split_cos[i],
            split: [self.split[0][i], self.split[1][i]],
        }
    }

    #[inline(always)]
    fn advance_chunk<S: Simd>(
        &self,
        simd: S,
        i: usize,
        q: &mut Axes<N>,
        v: &mut Axes<N>,
        loss: S::f32s,
    ) -> ([S::f32s; 2], [S::f32s; 2]) {
        let width = S::f32s::LEN;
        let read = |a: &[f32; N]| S::f32s::from_slice(simd, &a[i..i + width]);
        let phase = Rotation {
            sin: read(&self.sin),
            cos: read(&self.cos),
            split_cos: read(&self.split_cos),
            split: [read(&self.split[0]), read(&self.split[1])],
        };
        let x = [read(&q.first), read(&q.second)];
        let y = [read(&v.first), read(&v.second)];
        let (x, y) = phase.advance(x, y, loss);
        x[0].store_slice(&mut q.first[i..i + width]);
        x[1].store_slice(&mut q.second[i..i + width]);
        y[0].store_slice(&mut v.first[i..i + width]);
        y[1].store_slice(&mut v.second[i..i + width]);
        (x, y)
    }

    /// Advance the structural modes. Each direction radiates independently.
    pub fn ring(&self, x: &mut Axes<N>, y: &mut Axes<N>, loss: f32, seed: Pair) -> Pair {
        dispatch!(Level::new(), simd => ring(simd, self, x, y, loss, seed))
    }
}

#[simd]
fn ring<S: Simd, const N: usize>(
    simd: S,
    phase: &Rotation<[f32; N]>,
    x: &mut Axes<N>,
    y: &mut Axes<N>,
    loss: f32,
    mut sum: Pair,
) -> Pair {
    let mut i = 0;
    let width = S::f32s::LEN;
    while i + width <= N {
        let ([front, back], _) = phase.advance_chunk(simd, i, x, y, S::f32s::splat(simd, loss));
        for j in 0..width {
            sum[0] += front.as_slice()[j];
            sum[1] += back.as_slice()[j];
        }
        i += width;
    }
    for k in i..N {
        let (q, v) = phase.at(k).advance(x.pair(k), y.pair(k), loss);
        x.set(k, q);
        y.set(k, v);
        sum[0] += q[0];
        sum[1] += q[1];
    }
    sum
}

/// The only copy of the live oscillator coordinates, contact weights and
/// projections. Frequency and construction metadata stay with the caller.
#[derive(Clone)]
pub struct Bank<const N: usize> {
    pub x: Axes<N>,
    pub y: Axes<N>,
    pub mic: Axes<N>,
    pub under: Axes<N>,
    pub inverse_mass: [f32; N],
    pub radiation: [f32; N],
    /// Signed listener projection of each partner in its actual frame.
    pub observer: Axes<N>,
    pub absorption: [f32; N],
    pub phase: Rotation<[f32; N]>,
}

impl<const N: usize> Default for Bank<N> {
    fn default() -> Self {
        Self {
            x: Axes::default(),
            y: Axes::default(),
            mic: Axes::default(),
            under: Axes::default(),
            inverse_mass: [0.; N],
            radiation: [0.; N],
            observer: Axes {
                first: [1.; N],
                second: [0.42; N],
            },
            absorption: [0.; N],
            phase: Rotation {
                sin: [0.; N],
                cos: [0.; N],
                split_cos: [1.; N],
                split: [[0.; N]; 2],
            },
        }
    }
}

impl<const N: usize> Bank<N> {
    pub fn motion_squared(&self, i: usize) -> f32 {
        self.x.norm_squared(i) + self.y.norm_squared(i)
    }
    #[inline]
    pub fn step(&mut self, i: usize, loss: f32) {
        let (x, y) = self
            .phase
            .at(i)
            .advance(self.x.pair(i), self.y.pair(i), loss);
        self.x.set(i, x);
        self.y.set(i, y);
    }
    pub fn project(&self, i: usize, [x, y]: Pair) -> [f32; 3] {
        [
            (x * self.observer.first[i] + y * self.observer.second[i]) * self.radiation[i],
            x * self.mic.first[i] + y * self.mic.second[i],
            x * self.under.first[i] + y * self.under.second[i],
        ]
    }
    /// Accumulate body, near and far pressure in increasing mode order. A caller
    /// can filter the fundamental separately and pass its contribution in seed.
    pub fn render(
        &mut self,
        range: Range<usize>,
        loss: f32,
        grip: f32,
        plate: bool,
        seed: [f32; 3],
    ) -> [f32; 3] {
        assert!(range.start <= range.end && range.end <= N);
        dispatch!(Level::new(), simd => render(simd, self, range, loss, grip, plate, seed))
    }
    /// The speed of the contact patch and its inverse effective mass.
    pub fn contact(&self, count: usize, tip: &Axes<N>) -> Pair {
        assert!(count <= N);
        dispatch!(Level::new(), simd => contact(simd, self, count, tip))
    }
    pub fn impulse(&mut self, count: usize, tip: &Axes<N>, impulse: f32) {
        assert!(count <= N);
        dispatch!(Level::new(), simd => excite(simd, self, count, tip, impulse))
    }
}

#[simd]
fn render<S: Simd, const N: usize>(
    simd: S,
    bank: &mut Bank<N>,
    range: Range<usize>,
    loss: f32,
    grip: f32,
    plate: bool,
    mut sum: [f32; 3],
) -> [f32; 3] {
    let mut i = range.start;
    let width = S::f32s::LEN;
    let p = &bank.phase;
    let one = S::f32s::splat(simd, 1.);
    while i + width <= range.end {
        let read = |a: &[f32; N]| S::f32s::from_slice(simd, &a[i..i + width]);
        let (x, y) = p.advance_chunk(
            simd,
            i,
            &mut bank.x,
            &mut bank.y,
            (one - read(&bank.absorption) * grip) * loss,
        );
        let [a, b] = if plate {
            x
        } else {
            let membrane = read(&bank.inverse_mass).simd_gt(0.);
            [membrane.select(y[0], x[0]), membrane.select(y[1], x[1])]
        };
        let body = (a * read(&bank.observer.first) + b * read(&bank.observer.second))
            * read(&bank.radiation);
        let near = a * read(&bank.mic.first) + b * read(&bank.mic.second);
        let far = a * read(&bank.under.first) + b * read(&bank.under.second);
        // Horizontal additions feed other coupled voices. A tree reduction
        // changes the next bounce and eventually the entire performance.
        for j in 0..width {
            sum[0] += body.as_slice()[j];
            sum[1] += near.as_slice()[j];
            sum[2] += far.as_slice()[j];
        }
        i += width;
    }
    for k in i..range.end {
        bank.step(k, loss * (1. - bank.absorption[k] * grip));
        let q = if !plate && bank.inverse_mass[k] > 0. {
            &bank.y
        } else {
            &bank.x
        };
        for (v, add) in sum.iter_mut().zip(bank.project(k, q.pair(k))) {
            *v += add;
        }
    }
    sum
}

#[simd]
fn contact<S: Simd, const N: usize>(simd: S, bank: &Bank<N>, count: usize, tip: &Axes<N>) -> Pair {
    let mut speed = 0.;
    let mut mass = 0.;
    let width = S::f32s::LEN;
    let mut i = 0;
    while i + width <= count {
        let read = |a: &[f32; N]| S::f32s::from_slice(simd, &a[i..i + width]);
        let a = read(&tip.first);
        let b = read(&tip.second);
        let v = read(&bank.y.first) * a + read(&bank.y.second) * b;
        let m = (a * a + b * b) * read(&bank.inverse_mass);
        for j in 0..width {
            speed += v.as_slice()[j];
            mass += m.as_slice()[j];
        }
        i += width;
    }
    for k in i..count {
        let [a, b] = tip.pair(k);
        speed += bank.y.first[k] * a + bank.y.second[k] * b;
        mass += (a * a + b * b) * bank.inverse_mass[k];
    }
    [speed, mass]
}

#[simd]
fn excite<S: Simd, const N: usize>(
    simd: S,
    bank: &mut Bank<N>,
    count: usize,
    tip: &Axes<N>,
    j: f32,
) {
    let width = S::f32s::LEN;
    let mut i = 0;
    while i + width <= count {
        let read = |a: &[f32; N]| S::f32s::from_slice(simd, &a[i..i + width]);
        let gain = read(&bank.inverse_mass) * j;
        let a = read(&bank.y.first) + gain * read(&tip.first);
        let b = read(&bank.y.second) + gain * read(&tip.second);
        a.store_slice(&mut bank.y.first[i..i + width]);
        b.store_slice(&mut bank.y.second[i..i + width]);
        i += width;
    }
    for k in i..count {
        bank.y.add(k, j * bank.inverse_mass[k], tip.pair(k));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Bank<48> {
        let mut bank = Bank::default();
        for i in 0..48 {
            let t = i as f32 * 0.017;
            let split = if i % 3 == 0 {
                [0.; 2]
            } else {
                [0.02 * t, 0.004]
            };
            bank.phase.set(i, Rotation::new(t * 3. + 0.1, 0.999, split));
            bank.x.set(i, [0.1 - t, 0.2 * t]);
            bank.y.set(i, [-t * t, 0.01 + t]);
            bank.mic.set(i, [0.14 * t, 0.1 - t * t]);
            bank.under.set(i, [0.06 - t, -0.13 * t]);
            bank.inverse_mass[i] = if i % 5 == 3 { 0. } else { 2. + t };
            bank.absorption[i] = 0.4 + t;
            bank.radiation[i] = 2. * t - 0.5;
            bank.observer.set(i, [1. - t, 0.42 - t * t]);
        }
        bank
    }

    #[test]
    fn ordered_contact_and_impulse_match_scalar_at_every_length() {
        for count in 0..=48 {
            let mut b = fixture();
            let mut tip = Axes::default();
            for i in 0..count {
                let t = i as f32 * 0.017;
                tip.set(i, [t - 0.46, t * t + 0.001]);
            }
            let mut speed = 0.;
            let mut mass = 0.;
            let mut y = b.y.clone();
            for i in 0..count {
                let [a, c] = tip.pair(i);
                speed += a * y.first[i] + c * y.second[i];
                mass += (a * a + c * c) * b.inverse_mass[i];
                y.add(i, -0.31 * b.inverse_mass[i], [a, c]);
            }
            assert_eq!(b.contact(count, &tip), [speed, mass]);
            b.impulse(count, &tip, -0.31);
            assert_eq!(b.y.first, y.first);
            assert_eq!(b.y.second, y.second);
        }
    }

    #[test]
    fn structural_pairs_keep_both_faces_and_the_contact_seed() {
        let mut b = fixture();
        let mut reference = b.clone();
        for _ in 0..128 {
            let seed = [0.001, 0.];
            let mut expected = seed;
            for k in 0..48 {
                reference.step(k, 0.998);
                expected[0] += reference.x.first[k];
                expected[1] += reference.x.second[k];
            }
            assert_eq!(b.phase.ring(&mut b.x, &mut b.y, 0.998, seed), expected);
        }
    }

    #[test]
    fn coupled_modes_and_both_capsules_keep_the_scalar_accumulation_order() {
        for (first, count) in [(0, 2), (1, 15), (0, 37), (1, 37), (0, 48)] {
            for plate in [false, true] {
                let mut b = fixture();
                let mut reference = b.clone();
                for _ in 0..128 {
                    let seed = [-0.1, 0.005, 0.16];
                    let mut expected = seed;
                    for k in first..count {
                        reference.step(k, 0.9994 * (1. - 0.00038 * reference.absorption[k]));
                        let motion = if plate || reference.inverse_mass[k] == 0. {
                            reference.x.pair(k)
                        } else {
                            reference.y.pair(k)
                        };
                        for (sum, term) in expected.iter_mut().zip(reference.project(k, motion)) {
                            *sum += term;
                        }
                    }
                    assert_eq!(
                        b.render(first..count, 0.9994, 0.00038, plate, seed),
                        expected
                    );
                    assert_eq!(b.x.first, reference.x.first);
                    assert_eq!(b.x.second, reference.x.second);
                    assert_eq!(b.y.first, reference.y.first);
                    assert_eq!(b.y.second, reference.y.second);
                }
            }
        }
    }
}
