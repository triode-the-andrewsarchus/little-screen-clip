//! Goblet drum. A short finger contact precedes the wider, slower
//! compression of the palm. Both drive the same vibrating head.
use super::*;

// Keep the throat and wood in their original slots. The other slots
// follow the clamped membrane roots, including their radial nodes.
pub(super) const COUNT: usize = 34;
const AIR: usize = 8;
const SHELL: usize = 9;

fn root(k: usize) -> usize {
    if k < AIR { k } else { k - 2 }
}

pub(super) fn partial(b: Build, k: usize) -> (f32, f32, f32) {
    let [size, tension, mass, litres, throat, stem] = b.body;
    let diameter = size * 0.01;
    let fundamental = 2.40483 / (PI * diameter) * (tension / mass).sqrt();
    match k {
        AIR => (
            helmholtz(litres, throat * 10., stem * 10.),
            0.79,
            1.55 * b.coupling.sqrt(),
        ),
        SHELL => (b.speed() * 0.052 / diameter, 0.23, 0.12),
        0 => {
            // Added air spring for the uniform-pressure component. For
            // the first disc mode, squared mean over mean square is 4/z².
            // Coupling represents the fraction confined by the open bowl.
            let area = PI * diameter.powi(2) * 0.25;
            let bulk = 1.2 * placement::SOUND_SPEED.powi(2);
            let stiffness =
                b.coupling * bulk * area * (4. / 2.40483f32.powi(2)) / (mass * litres * 0.001);
            (fundamental.hypot(stiffness.sqrt() / TAU), 0.48, 0.25)
        }
        1 => (fundamental * surface::ratio(1), 0.42, 1.09),
        2 => (fundamental * surface::ratio(2), 0.39, 0.235),
        3 => (fundamental * surface::ratio(3), 0.36, 0.098),
        _ => {
            let ratio = surface::ratio(root(k));
            (
                fundamental * ratio,
                0.53 * (3. / ratio).sqrt(),
                0.33 / ratio,
            )
        }
    }
}

pub(super) fn shape(k: usize, r: f32, angle: f32) -> Pair {
    match k {
        AIR => [1. - 0.88 * r, 0.],
        SHELL => [r, 0.],
        _ => {
            let (order, height) = surface::membrane_radial(root(k), r);
            let (s, c) = (angle * order as f32).sin_cos();
            [height * c, height * s]
        }
    }
}

#[derive(Clone, Default)]
struct Palm {
    delay: u32,
    impulse: Axes<COUNT>,
}

// Only the delayed part of the pressure needs queuing. Coincident
// contacts add linearly. Beyond four distinct onsets in ~5 ms, merge
// with the nearest arrival instead of losing or restarting a stroke.
#[derive(Clone, Default)]
pub(super) struct Palms([Palm; 4]);

impl Palms {
    fn schedule(&mut self, delay: u32) -> &mut Axes<COUNT> {
        let slot = self
            .0
            .iter_mut()
            .min_by_key(|p| {
                if p.delay == 0 {
                    1
                } else {
                    2 * p.delay.abs_diff(delay)
                }
            })
            .unwrap();
        if slot.delay == 0 {
            slot.delay = delay;
        }
        &mut slot.impulse
    }

    pub(super) fn advance(&mut self, remaining: &mut Axes<PARTS>, samples: &mut u32) {
        for p in &mut self.0 {
            if p.delay == 0 {
                continue;
            }
            p.delay -= 1;
            if p.delay == 0 {
                for k in 0..COUNT {
                    remaining.add(k, 1., p.impulse.pair(k));
                }
                p.impulse.clear(COUNT);
                *samples = 192;
            }
        }
    }
}

impl Voice {
    pub(super) fn hand_strike(&mut self, b: Build, r: f32, velocity: f32, angle: f32) {
        let tip = self.soft_impact.as_mut().expect("prepared hand contact");
        let delay = (RATE * (0.0035 + r * 0.001)) as u32;
        let palm = tip
            .palms
            .as_mut()
            .expect("prepared palm queue")
            .schedule(delay);
        // A light tap has much less participating hand mass. The short
        // skin noise stays audible when the bass is barely driven.
        let level = 0.47 * velocity * (velocity / 0.72).powf(0.65) * (1. - 0.05 * r);
        let span = 7.6 / b.body[0];
        let finger = (r + span * (1. - 1.15 * r)).clamp(0., 0.99);
        let mix = 0.09 + 0.075 * r;
        let cutoff = (550. + 8500. * b.hardness.powi(2)) * (0.6 + velocity);
        for (k, mode) in self.modes[..COUNT].iter().enumerate() {
            let force = level / (1. + (mode.hz / cutoff).powi(2));
            // The broad palm moves the column of air. Fingertips mostly
            // excite shorter waves, especially near the bearing edge.
            let part = if k == AIR { 0. } else { mix };
            palm.add(k, force * (1. - part), shape(k, 0.98 * r, angle));
            let tap = force * part / (1. + (mode.hz / 1900.).powi(2));
            self.bank.y.add(k, tap, shape(k, finger, angle));
        }
        self.head_tip.configure(1200. + 2400. * b.hardness, 1., 1.2);
        self.attack = (self.attack + velocity * (0.25 + 0.97 * b.hardness)).min(1.4);
        self.attack_decay = Mode::loss(0.028);
        self.rasp = (self.rasp + velocity * (0.064 + 0.06 * r)).min(0.5);
    }

    pub(super) fn hand_sound(&mut self, noise: f32) -> f32 {
        // The contact is brighter and much shorter than the unresolved
        // skin waves. Keep their bandwidth separate from the bass tone.
        let filtered = self.head_tip.sample(0, noise);
        self.filtered[0] += 0.08 * (filtered - self.filtered[0]);
        self.filtered[1] += 0.33 * (filtered - self.filtered[1]);
        let scatter = (self.filtered[1] - self.filtered[0]) * self.rasp;
        self.rasp *= 0.99961;
        scatter + (0.74 * filtered + 0.26 * noise) * self.attack
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bowl_loads_bass_but_leaves_opposing_skin_lobes_alone() {
        let b = Build::new(Djembe);
        let mut deep = b;
        deep.body[3] *= 2.;
        assert!(partial(deep, 0).0 < partial(b, 0).0);
        assert_eq!(partial(deep, 1), partial(b, 1));
        assert!((partial(b, AIR).0 / partial(deep, AIR).0 - 2f32.sqrt()).abs() < 1e-5);
        for k in (0..COUNT).filter(|&k| k != AIR && k != SHELL) {
            assert_eq!(shape(k, 1., 0.7), [0.; 2]);
        }
        assert!(shape(10, 0., 0.)[0] > 0. && shape(10, 0.4, 0.)[0] < 0.);
    }

    #[test]
    fn overlapping_palms_preserve_arrival_times_and_total_impulse() {
        let mut queue = Palms::default();
        for delay in [8, 3, 7, 3, 15, 16] {
            queue.schedule(delay).add(7, 1., [1., -0.5]);
        }
        let mut total = Axes::default();
        let mut samples = 0;
        let mut expected = 0.;
        for tick in 1..=18 {
            queue.advance(&mut total, &mut samples);
            expected += match tick {
                3 | 15 => 2.,
                7 | 8 => 1.,
                _ => 0.,
            };
            assert_eq!(total.pair(7), [expected, -0.5 * expected], "{tick}");
        }
    }

    #[test]
    fn fingers_lead_bass_and_a_choke_cancels_the_pending_palm() {
        let mut p = Kit::default().pieces[ROTO];
        p.set_build(Build::new(Djembe));
        let mut v = Voice::new(FIXED, p);
        v.hit(p, 0., 0.72, 0.);
        assert!(v.bank.motion_squared(1) > 0.);
        for _ in 0..120 {
            v.frame(p, 0.);
        }
        assert_eq!(v.bank.motion_squared(AIR), 0.);
        let mut muted = v.clone();
        muted.choke();
        v.hit(p, 0.8, 0.47, 1.2);
        for _ in 0..130 {
            v.frame(p, 0.);
            muted.frame(p, 0.);
        }
        // The second palm hasn't arrived yet.
        assert!(v.bank.motion_squared(AIR) > 0.01);
        assert_eq!(muted.bank.motion_squared(AIR), 0.);
        assert!(v.bank.y.second[1].abs() > 1e-6);
    }

    #[test]
    fn soft_taps_keep_more_hand_texture_relative_to_the_body() {
        let mut p = Kit::default().pieces[ROTO];
        p.set_build(Build::new(Djembe));
        let texture = |velocity| {
            let mut v = Voice::new(FIXED, p);
            v.hit(p, 0.6, velocity, 0.);
            let mut power = [0.; 2];
            for _ in 0..4800 {
                for (sum, x) in power.iter_mut().zip(v.frame(p, 0.)) {
                    *sum += x * x;
                }
            }
            power[1] / power[0]
        };
        assert!(texture(0.12) > 4. * texture(0.84));
    }
}
