//! Reduced models for percussion without a conventional two-head shell.
//! Each partial is a mode of the same live bank. Production coefficients
//! are prepared alongside the existing drums, including the tube doublets.
use super::*;
use Family::*;
#[cfg(test)]
mod calibration;
pub(super) mod friction;

// A padded mallet or fingertip delivers momentum over a finite time.
// Integrate the remaining impulse rather than gating the radiated sound,
// so another strike doesn't attenuate the already vibrating instrument.
#[derive(Clone, Default)]
pub(super) struct Impact {
    remaining: Axes<PARTS>,
    fraction: f32,
    samples: u32,
}
impl Impact {
    pub(super) fn cancel(&mut self) {
        self.samples = 0;
        self.remaining.clear(PARTS);
    }
    fn step(&mut self, bank: &mut Motion, count: usize) {
        if self.samples == 0 {
            return;
        }
        self.samples -= 1;
        bank.impulse(count, &self.remaining, self.fraction);
        for k in 0..count {
            self.remaining.first[k] *= 1. - self.fraction;
            self.remaining.second[k] *= 1. - self.fraction;
        }
        if self.samples == 0 {
            self.remaining.clear(count);
        }
    }
}

fn helmholtz(litres: f32, diameter_mm: f32, neck_mm: f32) -> f32 {
    let r = diameter_mm * 0.0005;
    placement::SOUND_SPEED / TAU
        * (PI * r * r / (litres * 0.001 * (neck_mm * 0.001 + 1.7 * r))).sqrt()
}
fn flex(speed: f32, radius_of_gyration: f32, length: f32) -> f32 {
    4.730f32.powi(2) * speed * radius_of_gyration / (TAU * length * length)
}
impl Build {
    fn speed(self) -> f32 {
        let (_, e, rho) = self.family.materials()[self.material];
        (e * 1e9 / rho).sqrt()
    }
    fn decay_scale(self) -> f32 {
        let (_, _, rho) = self.family.materials()[self.material];
        (rho / self.family.materials()[0].2).powf(0.18)
            / (0.65 + 2.6 * self.damping + 10. * self.damping.powi(3))
    }
    fn skins(self, k: usize) -> (f32, f32, f32) {
        let [a, b, c, d, e, f] = self.body;
        let j = k % 10;
        let big = self.family == Bongos && k >= 10;
        let (size, tension, mass) = if self.family == Djembe {
            (a, b, c)
        } else if big {
            (b, d, e)
        } else {
            (a, c, e)
        };
        let root = 2.40483 / (PI * size * 0.01) * (tension / mass).sqrt();
        let ratios = [1., 1.593, 2.136, 2.296, 2.653, 2.917, 3.156, 3.5];
        if j < 8 {
            let r = ratios[j];
            // The open goblet radiates its bass primarily through the
            // throat. The first asymmetric skin mode carries the rim tone.
            let weight = if self.family == Djembe {
                match j {
                    0 => 0.23,
                    1 => 0.83,
                    _ => 0.42 / r,
                }
            } else {
                0.67 / r
            };
            let t = match (self.family, big, j) {
                (Djembe, _, 1) => 1.15,
                (Bongos, false, 0) => 1.06,
                (Bongos, true, 0) => 0.54,
                _ => 0.72,
            };
            (root * r, t / r.sqrt(), weight)
        } else if j == 8 {
            let air = if self.family == Djembe {
                helmholtz(d, 10. * e, 10. * f)
            } else {
                placement::SOUND_SPEED / (0.04 * (f + size * 0.3))
            };
            if self.family == Djembe {
                (air, 0.69, 1.55 * self.coupling.sqrt())
            } else {
                (air, 0.44, 0.56 * self.coupling.sqrt())
            }
        } else {
            (self.speed() * 0.052 / (size * 0.01), 0.23, 0.12)
        }
    }
    fn wooden(self, k: usize) -> (f32, f32, f32) {
        let [a, b, c, d, e, f] = self.body;
        let speed = self.speed();
        let j = k % 5;
        let ratios = [1., 2.756, 5.404, 8.933, 13.344];
        let r = ratios[j];
        match self.family {
            Claves => {
                let len = a * 0.001 * if k >= 5 { e / 100. } else { 1. };
                let hz = flex(speed, b * 0.00025 * (1. + (c / 100.).powi(2)).sqrt(), len);
                let support = 1. + (d - 22.4).abs() * 0.24;
                (
                    hz * r,
                    0.31 / (support * r.sqrt()),
                    if k < 5 {
                        0.9 / r.sqrt()
                    } else {
                        f * 0.013 / r.sqrt()
                    },
                )
            }
            Block => {
                let slit = b * d * 0.00001;
                let cavity = helmholtz(a * slit * c * 0.0007, (a * e * 4. / PI).sqrt(), f);
                let root = flex(speed, f * 0.001 / 12f32.sqrt(), slit) * 0.1572;
                if k == 0 {
                    (cavity, 0.14, self.coupling.sqrt())
                } else {
                    let hz = if k <= 5 {
                        root
                    } else {
                        flex(speed, c * 0.001 / 12f32.sqrt(), a * 0.001)
                    };
                    (
                        hz * ratios[(k - 1) % 5],
                        0.32 / ratios[(k - 1) % 5].sqrt(),
                        if k == 1 {
                            0.94
                        } else {
                            0.065 / ratios[(k - 1) % 5]
                        },
                    )
                }
            }
            _ => {
                if k == 0 {
                    return (
                        helmholtz(a * b * c * 0.001, e, 10.),
                        1.13,
                        self.coupling.sqrt() * 1.48,
                    );
                }
                let u = 1 + (k - 1) % 4;
                let v = 1 + (k - 1) / 4;
                let bend = PI * 0.5 * speed * d * 0.001 / (12. * (1. - 0.3f32.powi(2))).sqrt();
                let hz =
                    1.26 * bend * ((100. * u as f32 / a).powi(2) + (100. * v as f32 / b).powi(2));
                (hz, 0.42 / (k as f32).powf(0.18), 0.58 / k as f32)
            }
        }
    }
    fn shell(self, k: usize) -> (f32, f32, f32) {
        let [a, b, c, d, e, f] = self.body;
        let n = k as f32;
        let speed = self.speed();
        match self.family {
            Cowbell => {
                let axis = if k.is_multiple_of(2) { b } else { d };
                let span = axis * 0.001 * (1. - e * 0.004);
                let root = flex(speed, c * 0.001 / 12f32.sqrt(), span) * 0.53;
                let longitudinal = speed / (a * 0.004);
                let m = (k / 2) as f32;
                let hz = ((root * (1. + 0.34 * m)).powi(2) + (longitudinal * m * 0.29).powi(2))
                    .sqrt()
                    / (1. + f / 210.);
                (hz, 0.36 / (1. + n * 0.16), 0.68 / (1. + m * 0.55))
            }
            Cabasa => {
                // Thin cylindrical shell with circumferential and longitudinal
                // bending. The bead chain also drives the axial families.
                let tone = speed * 0.039 / (a * 0.01) * (c / 1.2).sqrt();
                let axial = speed * c * 0.001 * PI / (2. * 12f32.sqrt())
                    * ((k % 3) as f32 / (b * 0.01)).powi(2);
                (
                    tone * (1. + 0.49 * n) + axial,
                    0.046 / (1. + n * 0.1),
                    0.085 * n / (1. + n * 0.06),
                )
            }
            _ => {
                let radius = a * 0.005;
                let bend = speed * b * 0.001 / (TAU * radius.powi(2) * 3.3);
                let crown = speed * c * 0.01 / (TAU * radius.powi(2));
                // Effective in-plane stiffness from forming and work hardening.
                // A flat, thin wind gong still has a membrane-like branch
                // scaling as 1/D. The former pure bending model scaled as 1/D².
                let tension = speed * 0.00682 / radius;
                let root =
                    (bend * 5.2).hypot(crown * 0.26).hypot(tension) * (1. + (d + e * 0.25) / a);
                let ratio = 1. + 0.42 * n + 0.007 * n * n + 0.063 * (n * 2.38).sin();
                // The four-lobed family projects strongly on a turned rim.
                let w = match k {
                    0 => 0.56 / (1. + d * 0.32),
                    4 => 0.48 + 0.032 * d,
                    8 => 0.63,
                    _ => 0.39 / (1. + 0.29 * n),
                };
                (root * ratio, 29. / (1. + 0.11 * n), w)
            }
        }
    }
    // Coupled-mode approximation near the fundamental. In the rotating
    // frame the off-diagonal terms are imaginary and conserve energy.
    // Retain both lossy poles. Absorptive broadening limits the splitting
    // at exact tuning, where a lossless eigenproblem incorrectly assigns
    // half the tube loss to the bar even at vanishing coupling.
    fn bar_tube(self, hz: f32, t: f32, trim: f32, q: f32, branch: usize) -> (f32, f32, f32) {
        use rustfft::num_complex::Complex32;
        let tube = hz / (1. + trim * 0.01);
        let bar = Complex32::new(-6.908 / t, TAU * hz);
        let air = Complex32::new(-PI * tube / q, TAU * tube);
        let delta = (bar - air) * 0.5;
        let coupling = self.coupling
            * TAU
            * hz
            * if self.family == Vibraphone {
                0.0025
            } else {
                0.006
            };
        let mut split = (delta * delta - coupling * coupling).sqrt();
        // Follow the pole nearest the uncoupled bar, even for a tube
        // with a longer decay than the bar at the bottom of the range.
        if (split * delta.conj()).re < 0. {
            split = -split;
        }
        let signed = if branch == 0 { split } else { -split };
        let pole = (bar + air) * 0.5 + signed;
        // Approximate radiated residue by normalized modal participation.
        let share = if coupling == 0. {
            f32::from(branch == 0)
        } else {
            let ratio = (signed - delta).norm() / coupling;
            1. / (1. + ratio * ratio)
        };
        (pole.im / TAU, -6.908 / pole.re.min(-0.01), 0.87 * share)
    }
    fn bar(self, hz: f32, j: usize) -> (f32, f32, f32) {
        let [_, b, c, d, e, f] = self.body;
        let vibes = self.family == Vibraphone;
        let (thickness, cut, trim) = if vibes { (b, c, d) } else { (c, d, e) };
        let ratio = if vibes { 4. } else { 3. };
        let width = if vibes { 38. } else { b };
        let t = if vibes {
            18.
        } else {
            (1.95 * 350. / hz).clamp(0.32, 3.)
        } * (thickness / 16.).sqrt();
        let tuned = 2.756 + (ratio - 2.756) * cut / 100.;
        let q = if vibes { 32. } else { f };
        match j {
            0 | 1 => self.bar_tube(hz, t, trim, q, j),
            2 => (hz * tuned, t * 0.52, 0.16 * (38. / width).sqrt()),
            _ => (
                hz * (5.404 + if vibes { 4.596 } else { 0.596 } * cut / 100.),
                t * 0.19,
                0.11,
            ),
        }
    }
    fn tuned(self, k: usize) -> (f32, f32, f32) {
        let [_, b, c, d, e, f] = self.body;
        let zone = k % self.family.zones();
        let j = k / self.family.zones();
        let hz = 440. * 2f32.powf((self.note(zone) as f32 - 69.) / 12.);
        if self.family.keys() {
            return self.bar(hz, j);
        }
        if j == 4 {
            return (helmholtz(d, e, c), 0.68, self.coupling * 0.49);
        }
        let t = match self.family {
            Handpan => 3.4,
            SteelTongue => 9.4,
            _ => 1.82,
        };
        // Low steel tongues have strong split-tongue overtones, often
        // louder than the nominal note. The smaller fields favor the octave.
        let (ratios, weights) = match self.family {
            Handpan => ([1., 2., 3., 4.82], [0.82, 0.14, 0.08, 0.045]),
            SteelTongue if hz < 156. => ([1., 2.5, 5., 6.], [0.27, 0.39, 0.82, 0.23]),
            SteelTongue => ([1., 2., 3., 4.], [0.82, 0.46, 0.16, 0.2]),
            _ => ([1., 3.21, 6.267, 9.24], [0.82, 0.053, 0.025, 0.012]),
        };
        let ratio = ratios[j];
        let size = if self.family == Handpan { 54. } else { 35. };
        let weight = weights[j] * (size / b).sqrt();
        let hz = hz * ratio * if j == 0 { 1. } else { 2f32.powf(f / 1200.) };
        (
            hz,
            t * (1. + 0.04 * c)
                / if self.family == SteelTongue {
                    ratio.powf(0.2)
                } else {
                    ratio.sqrt()
                },
            weight,
        )
    }
    fn partial(self, k: usize) -> (f32, f32, f32) {
        match self.family {
            Djembe | Bongos => self.skins(k),
            Claves | Cajon | Block => self.wooden(k),
            Gong | Cowbell | Cabasa => self.shell(k),
            _ => self.tuned(k),
        }
    }
}

impl Build {
    pub(super) fn count(self) -> usize {
        match self.family {
            Bongos => 20,
            Djembe | Claves | Block => 10,
            Cowbell | Cajon => 17,
            Cabasa => 8,
            Gong => PARTS,
            Xylophone | Vibraphone => PARTS,
            _ => 37,
        }
    }
    // Mode projections share the strike coordinate system. A resonant
    // note field carries some motion into adjacent tongues via the body.
    pub(in super::super) fn shape(self, k: usize, r: f32, angle: f32) -> Pair {
        let (y, x) = angle.sin_cos();
        let zone = self.zone(r, angle);
        match self.family {
            Gong => {
                let order = k % 8;
                let phi = angle * order as f32;
                let radial = (PI * r * (k / 8) as f32 * 1.38).cos()
                    * if order == 0 {
                        1.
                    } else {
                        r.powf(0.4 + order as f32 * 0.08)
                    };
                [radial * phi.cos(), radial * phi.sin()]
            }
            Bongos | Djembe => {
                let rr = if self.family == Bongos {
                    (2. * (x * r).abs() - 1.).hypot(y * r).min(1.)
                } else {
                    r
                };
                let cross = if k / 10 == zone {
                    1.
                } else {
                    self.coupling * 0.09
                };
                match k % 10 {
                    8 => [cross * (1. - 0.87 * rr), 0.],
                    9 => [cross * rr, 0.],
                    j => {
                        let order = [0, 1, 2, 0, 3, 1, 4, 2][j];
                        let phi = angle * order as f32;
                        let height = if order == 0 {
                            (rr * PI * if j == 0 { 0.5 } else { 1.5 }).cos()
                        } else {
                            (rr * PI).sin() * rr.powf(order as f32 * 0.19)
                        };
                        [height * cross * phi.cos(), height * cross * phi.sin()]
                    }
                }
            }
            Cajon if k > 0 => {
                let u = (1 + (k - 1) % 4) as f32;
                let v = (1 + (k - 1) / 4) as f32;
                [
                    (PI * 0.5 * u * (1. + x * r)).sin() * (PI * 0.5 * v * (1. + y * r)).sin(),
                    0.,
                ]
            }
            Cajon => [1. - r * 0.88, 0.],
            _ if self.family.pitched() => {
                let n = self.family.zones();
                if k == 4 * n {
                    return [1., 0.];
                }
                let (radius, phi) = self.point(k % n);
                let dist = (x * r - radius * phi.cos()).hypot(y * r - radius * phi.sin());
                let weight = if zone == k % n {
                    1.
                } else {
                    self.coupling * 0.035 / (0.18 + dist)
                };
                let h = if self.family.keys() {
                    (y * r).abs()
                } else {
                    (dist * 2.4).min(1.)
                };
                [weight * (PI * h * (k / n) as f32).cos(), 0.]
            }
            _ => [
                (PI * x * r * (1 + k % 5) as f32 * 0.5).cos(),
                (PI * y * r * (1 + k % 4) as f32).sin(),
            ],
        }
    }
}

impl Voice {
    pub(in super::super) fn zone_fundamental(&self, b: Build) -> f32 {
        let zone = b.zone(self.strike[0], self.strike[1]);
        self.modes[if b.family == Bongos { zone * 10 } else { zone }].hz
    }

    pub(super) fn prepare_extra(&mut self, p: Piece, b: Build, spots: [placement::Footprint; 2]) {
        self.count = b.count();
        self.rub = (b.family == Gong).then(Box::default);
        self.soft_impact = matches!(b.family, Gong | Handpan | WoodTongue).then(|| {
            let hz = 420. + 3200. * b.hardness * b.hardness;
            Box::new(Impact {
                fraction: 1. - (-TAU * hz / RATE).exp(),
                ..Default::default()
            })
        });
        for k in 0..self.count {
            let (hz, decay, w) = b.partial(k);
            let mode = &mut self.modes[k];
            mode.configure(hz, decay * b.decay_scale(), w);
            if b.family == Gong && !k.is_multiple_of(8) {
                mode.asymmetry = [0.0025 * (k as f32 * 1.73).sin(), 0.001];
            }
            self.bank.phase.set(k, mode.rotation(1.));
            self.bank.inverse_mass[k] = 1.;
            self.bank.radiation[k] = mode.weight;
            self.emission[k].front = mode.weight;
            self.emission[k].back = -0.7 * mode.weight;
        }
        let projection = Projection::prepare(self.id, Some(b), spots, None);
        self.aim(p, &projection);
    }
    pub(super) fn hit_extra(&mut self, b: Build, r: f32, v: f32, angle: f32) {
        self.begin(r, angle, v);
        self.contact = 0.;
        let edge = match b.family {
            Bongos => (2. * (angle.cos() * r).abs() - 1.)
                .hypot(r * angle.sin())
                .min(1.),
            _ => r,
        };
        let sharp = b.hardness;
        let cutoff = (550. + 8500. * sharp * sharp) * (0.6 + v);
        let level = if b.family == Cabasa { 0.025 } else { 0.47 };
        for k in 0..self.count {
            let q = b.shape(k, r, angle);
            let shape = 1. / (1. + (self.modes[k].hz / cutoff).powi(2));
            let pressure = level * v * shape;
            if let Some(tip) = &mut self.soft_impact {
                tip.samples = 192;
                tip.remaining.add(k, pressure, q);
            } else {
                self.bank.y.add(k, pressure, q);
            }
        }
        // Broadband impact left after the resolved modes. The contact
        // time and radiation of a hard bar strike differ markedly from
        // a finger on a tuned shell or a padded gong beater.
        let (gain, duration) = match b.family {
            Gong => (0.11, 0.016),
            // Leave a weak scatter tail where the recorded treble lasts
            // past the first contact. Keep the initial energy separate
            // from its lifetime, especially on the paired skins.
            Handpan | WoodTongue => (0.065, 0.14),
            Bongos if b.zone(r, angle) == 0 => (2.05, 0.103),
            Bongos => (0.56, 0.115),
            Djembe => (0.6, 0.113),
            SteelTongue => (1.25, 0.14),
            Xylophone => (4.4, 0.049),
            Vibraphone => (0.65, 0.115),
            _ => (1., 0.025),
        };
        self.attack = (self.attack + gain * v * (0.012 + 0.047 * sharp)).min(0.65);
        self.attack_decay = Mode::loss(duration);
        match b.family {
            Bongos | Djembe => self.attack = (self.attack + v * edge.powi(4) * 0.18).min(0.65),
            Cajon => self.rasp += v * (0.45 + edge) * b.body[5] * 0.009,
            Cabasa => {
                self.rasp = (self.rasp + v).min(2.);
                self.attack_decay = Mode::loss(0.003 * b.body[5]);
            }
            Gong => self.glide = (self.glide + v * v * 0.046).min(0.09),
            _ => {}
        }
    }
    fn bloom(&mut self, b: Build) {
        // A rotating pair of low and high mode coordinates exchanges
        // velocity without a net increase in squared velocity.
        let intensity = b.body[5] * 0.01;
        if self.control_clock.is_multiple_of(32) {
            self.glide *= 0.994;
            for (k, mode) in self.modes[..self.count].iter().enumerate() {
                self.bank
                    .phase
                    .set(k, mode.rotation(1. + self.glide / (1. + k as f32)));
            }
        }
        let a = self.control_clock as usize % 6;
        let j = 6 + self.control_clock as usize % (PARTS - 6);
        let vel = &mut self.bank.y.first;
        let theta = vel[a] * intensity * 0.029;
        let (s, c) = theta.sin_cos();
        (vel[a], vel[j]) = (vel[a] * c - vel[j] * s, vel[j] * c + vel[a] * s);
    }
    pub(super) fn extra_frame(&mut self, b: Build, drive: f32) -> Pair {
        self.age = self.age.saturating_add(1);
        self.control_clock = self.control_clock.wrapping_add(1);
        if let Some(tip) = &mut self.soft_impact {
            tip.step(&mut self.bank, self.count);
        }
        let noise = self.rand();
        if self.contact > 0. {
            self.rasp = 0.;
        }
        let mut detail = noise * self.attack;
        self.attack *= self.attack_decay;
        match b.family {
            Gong => {
                if let Some(rub) = &mut self.rub {
                    self.force = rub.step(&mut self.bank, self.count);
                }
                self.bloom(b);
            }
            Cabasa => {
                // Stochastic bead contacts renew the cylinder modes.
                let rows = b.body[3];
                let bead = b.body[4];
                let probability = (self.rasp * rows * 0.022 / bead.sqrt()).min(1.);
                if noise * 0.5 + 0.5 < probability {
                    let impulse = self.rand() * 0.13 * self.rasp.sqrt() * (bead / 3.5).powf(1.5);
                    for k in 0..self.count {
                        self.bank.y.first[k] += impulse * self.rand();
                    }
                    detail += impulse;
                }
                self.rasp *= self.attack_decay;
            }
            Cajon => {
                let slap = (self.bank.y.first[1].abs() - 0.07).max(0.);
                self.rasp = (self.rasp * 0.99969).max(slap * b.body[5] * 0.002);
                detail += (noise - self.low) * self.rasp;
                self.low = 0.7 * self.low + 0.3 * noise;
            }
            _ => {}
        }
        let loss = if self.contact > 0. { 0.992 } else { 1. };
        let [mut body, mut top, mut bottom] =
            self.bank.render(0..self.moving, loss, 0., false, [0.; 3]);
        if b.family == Vibraphone && b.body[4] > 0. {
            self.filtered[0] = (self.filtered[0] + b.body[4] / RATE).fract();
            let gain = 1. - b.body[5] * 0.005 * (1. - (TAU * self.filtered[0]).cos());
            body *= gain;
            top *= gain;
            bottom *= gain;
        }
        self.local = [top, bottom];
        self.ring = (self.ring * 0.998)
            .max(body.abs())
            .max(top.abs())
            .max(self.rasp)
            .max(drive.abs().min(1.));
        if self.ring < 1e-5 {
            self.contact = 0.;
        }
        [body, detail]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_region_drives_a_finite_live_resonator_and_can_be_stopped() {
        for family in FAMILIES {
            let b = Build::new(family);
            let mut p = Kit::default().pieces[ROTO];
            p.set_build(b);
            let mut v = Voice::new(FIXED, p);
            let mut peak = 0f32;
            let mut energy = 0f32;
            for j in 0..family.zones() {
                let (r, a) = b.point(j);
                assert_eq!(b.zone(r, a), j);
                v.hit(p, r, 0.72, a);
                let mut power = 0.;
                for _ in 0..4800 {
                    let [body, attack] = v.frame(p, 0.);
                    assert!(body.is_finite() && attack.is_finite());
                    power += body * body;
                    peak = peak.max((body + attack).abs());
                }
                assert!(power > 0.001, "silent {family:?} zone {j}");
                energy += power;
            }
            eprintln!(
                "Percussion {family:?} peak {peak:.3} rms {:.4} low {:.1}",
                (energy / (4800 * family.zones()) as f32).sqrt(),
                b.partial(0).0
            );
            v.choke();
            for _ in 0..18000 {
                v.frame(p, 0.);
            }
            assert!(!v.ringing(), "{family:?} failed to choke");
        }
    }

    #[test]
    fn tension_material_and_tube_length_change_the_expected_bands() {
        let mut b = Build::new(Bongos);
        let base = b.partial(0).0;
        let low = b.partial(10).0;
        b.body[2] *= 2.;
        assert!((b.partial(0).0 / base - 2f32.sqrt()).abs() < 0.001);
        assert_eq!(b.partial(10).0, low);
        let mut c = Build::new(Claves);
        let base = c.partial(0).0;
        c.body[0] *= 1.5;
        assert!((c.partial(0).0 / base - 1. / 2.25).abs() < 0.001);
        c.material = 4;
        assert_ne!(base / 2.25, c.partial(0).0);
        for family in [Xylophone, Vibraphone] {
            let mut b = Build::new(family);
            let lo = b.partial(0).0;
            let hi = b.partial(13).0;
            assert!((lo - 261.63).abs() < 0.01 && (hi - 261.63).abs() < 0.01);
            let coupled = b.partial(0).1;
            b.coupling = 0.;
            assert!(b.partial(0).1 > coupled && b.partial(13).2 == 0.);
            b.coupling = 0.36;
            b.body[if family == Xylophone { 4 } else { 3 }] = 10.;
            assert!(b.partial(0).0 > lo && b.partial(13).0 < hi && b.partial(0).1 > coupled);
        }
    }

    #[test]
    fn tuned_fields_radiate_the_selected_fundamental() {
        for family in [SteelTongue, WoodTongue, Handpan, Xylophone, Vibraphone] {
            let b = Build::new(family);
            let mut p = Kit::default().pieces[ROTO];
            p.set_build(b);
            for zone in 0..family.zones() {
                let mut v = Voice::new(FIXED, p);
                let (r, a) = b.point(zone);
                v.hit(p, r, 0.72, a);
                let hz = 440. * 2_f32.powf((b.note(zone) as f32 - 69.) / 12.);
                assert!((v.zone_fundamental(b) - hz).abs() < 0.1);
                let samples: Vec<_> = (0..9600).map(|_| v.frame(p, 0.)[0]).collect();
                let magnitude = |offset: f32| {
                    let phase = TAU * hz * 2f32.powf(offset / 12.) / RATE;
                    let mut re = 0.;
                    let mut im = 0.;
                    for (i, &s) in samples.iter().enumerate().skip(960) {
                        let (sin, cos) = (i as f32 * phase).sin_cos();
                        re += s * cos;
                        im += s * sin;
                    }
                    re.hypot(im)
                };
                let separation = magnitude(0.) / magnitude(1.).max(magnitude(-1.));
                assert!(separation > 2., "{family:?} zone {zone}: {separation}");
            }
        }
    }

    #[test]
    fn a_second_note_keeps_energy_in_the_first_note_field() {
        let mut p = Kit::default().pieces[ROTO];
        for family in [SteelTongue, WoodTongue, Handpan, Vibraphone, Xylophone] {
            let b = Build::new(family);
            p.set_build(b);
            let mut v = Voice::new(FIXED, p);
            let (r, a) = b.point(0);
            v.hit(p, r, 0.85, a);
            for _ in 0..512 {
                v.frame(p, 0.);
            }
            let power = v.bank.motion_squared(0);
            let (r, a) = b.point(5);
            v.hit(p, r, 0.85, a);
            assert!(power > 0.001 && v.bank.motion_squared(0) > power * 0.7);
            for _ in 0..192 {
                v.frame(p, 0.);
            }
            assert!(v.bank.motion_squared(5) > 0.035);
            assert!(v.bank.motion_squared(0) > power * 0.65);
        }
    }
}
