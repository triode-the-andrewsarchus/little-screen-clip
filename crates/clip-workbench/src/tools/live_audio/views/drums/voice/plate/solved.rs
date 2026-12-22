//! Radiation and unresolved-wave budget on a solved blank. The response
//! curves below are broadband recording fits. A nodal line stays a null:
//! never invent a resonance or a nonzero point displacement here.
use super::*;
use surface::construction::Family;

fn bands(hz: f32, lo: f32, hi: f32, [a, b, c]: [f32; 3]) -> f32 {
    let low = 1. / (1. + (hz / lo).powi(6));
    let high = 1. / (1. + (hi / hz.max(1.)).powi(6));
    b + (a - b) * low + (c - b) * high
}

// Shorten the band of coherent long-wave radiation when both rims
// touch. Otherwise the sparse lower modes dominate the closed tick.
// For a heavy ride, soften the persistent middle register instead.
pub(super) fn projection(id: usize, p: Piece, hz: f32) -> f32 {
    let f = hz * p.size / 18.;
    match id {
        HAT => {
            // As the plates separate the squeeze pulse gives way to
            // bow radiation. Opposite faces still cancel long waves.
            let bow = 5.2 / (1. + (340. / f.max(1.)).powi(4));
            bands(
                f,
                425. + 95. * p.open,
                2250.,
                [
                    2. + (bow - 2.) * p.open,
                    0.19 - 0.075 * p.open,
                    0.55 + 0.46 * p.open,
                ],
            )
        }
        // Leave energy for unresolved waves launched by the same
        // contact, particularly in the sparse low and middle octaves.
        RIDE => bands(f, 690., 2620., [0.84, 0.225, 2.10]),
        SPLASH => bands(f, 490., 1430., [1.63, 0.61, 1.04]),
        CHINA => bands(f, 760., 2400., [1.5, 1.52, 1.08]),
        _ => bands(f, 820., 2300., [1.18, 0.68, 1.12]),
    }
}

fn outside_band(f: Family) -> bool {
    f.hz < 1. || f.frequencies().into_iter().any(|hz| hz > 19500.)
}

pub(super) fn configure(
    bank: &mut Motion,
    m: &mut Mode,
    k: usize,
    id: usize,
    p: Piece,
    s: &Solution,
) -> HatMode {
    let f = s.families[k];
    let t = (f.hz / 19_000.).clamp(0., 1.).sqrt();
    let mode = response(id, p, f.hz, t, 0., 0.);
    bank.inverse_mass[k] = 1. / f.mass.max(0.003);
    bank.observer.set(k, f.pressure());
    m.asymmetry = [f.split, 0.];
    m.configure(mode.hz, mode.t60, mode.level);
    m.hz = mode.hz.clamp(1., 19_000.);
    if outside_band(f) {
        m.weight = 0.;
    }
    let finish = &s.skin(id == HAT && k % 2 == 1).finish;
    let opening = finish.vents.min(1.);
    let efficiency = if f.order == 0 {
        f.efficiency[0]
    } else {
        0.5 * (f.efficiency[0] + f.efficiency[1])
    };
    // An efficient radiator also loses more energy. Air impedance
    // divided by areal mass gives about 45 / h(mm) per second. Add only
    // a fraction of the excess over the broad fitted decay.
    let fine = finish.fine;
    let air = 0.10 * 45. * efficiency / p.thickness * (1. - 0.985 * fine);
    // The perforated ride gives up much less energy to air. A long
    // bow vibration is still measurable well after the bright spray.
    let dense = if id == RIDE {
        m.loss = m.loss.powf(1. - 0.57 * fine);
        1.12 * (f.hz / 4000.).powi(2).min(1.)
    } else {
        2.
    };
    let edge = if id == HAT {
        0.
    } else {
        0.74 * opening * (1. - fine) + dense * fine
    };
    let air_loss = (-(air + edge) / RATE).exp();
    let energy = 1. + 0.48 * efficiency.sqrt();
    if id == HAT {
        return HatMode::new(mode, air_loss, energy);
    }
    m.loss *= air_loss;
    let mut drilled = p;
    drilled.holes = 1;
    let coupling = if id == CRASH { 0.60 } else { 0.21 };
    let amount = opening * (coupling + (1. - coupling) * fine);
    let gain =
        radiation(id, p, m.hz, true) * (1. - amount) + radiation(id, drilled, m.hz, true) * amount;
    let ring = if id == RIDE { 1. + 0.74 * fine } else { 1. };
    let shoulder = if id == SPLASH {
        1. + 0.3 * finish.coarse / (1. + (m.hz * p.size / 17_000.).powi(4))
    } else {
        1.
    };
    bank.radiation[k] = gain * shoulder * ring * projection(id, p, m.hz) * energy;
    HatMode::default()
}

/// Diameter and contact radius change which region of the plate the
/// stick loads. Redirect the fitted edge pulse to the actual flexural
/// modes instead of adding two fixed-frequency oscillators on top.
pub(super) fn drive(id: usize, p: Piece, r: f32, f: Family, opening: f32) -> f32 {
    if id == RIDE {
        let edge = ((r - 0.70) / 0.22).clamp(0., 1.);
        let bell = 1. - (r / p.plate.bell.max(0.001)).min(1.);
        let flex = 1. / (1. + ((f.hz / ride_flex_hz(p) - 1.) / 0.30).powi(4));
        // Broad neighbouring bands rather than a single ringing partial.
        let cup = 2.6 * cup_response(f.hz, p) + 1.6 * cup_response(0.66 * f.hz, p);
        // The stiff cup moves less under a long wave than the bow.
        let low = 1. / (1. + (f.hz / 1400.).powi(4));
        (1. + 3.65 * flex * edge) * (1. + bell * (cup - low))
    } else if id == CRASH {
        // A broad shoulder stroke drives the low pulse on the solid
        // outer bow. An opening vents this pulse before the wash.
        let shoulder = (1. - ((r - 0.82) / 0.115).powi(2)).max(0.);
        1. + 1.52 * shoulder * (1. - opening) * crash_flex(f.hz, p)
    } else {
        1.
    }
}

// Broadband radiation fit only. Large holes suppress short reflected
// paths. Dense perforation leaves a bright local tap, especially on the
// thick ride. Neither response moves an explicit eigenfrequency.
fn spray_scale(id: usize, hz: f32, mix: f32, fine: f32) -> f32 {
    let (large, dense) = match id {
        CRASH => (0.105, 0.105),
        SPLASH => (0.06, 0.18),
        CHINA => (0., 0.335),
        RIDE => (0., 0.60 * (9000. / hz.max(1.)).min(2.)),
        _ => return 1.,
    };
    (1. - large * mix * (1. - fine)) * (1. + dense * fine)
}

impl Voice {
    pub(super) fn load_solved_tip(&mut self, p: Piece, cutoff: f32, bell: f32) -> bool {
        let Some(solution) = &self.construction else {
            return false;
        };
        let [r, angle, v] = self.strike;
        // Keep the patch and velocity on this tip through its rebounds.
        // A rim blow also has zero bow focus, but cannot load the cup.
        if self.id == RIDE {
            let (radius, load) = if bell > 0. {
                (r / p.plate.bell, bell / (1. + v))
            } else {
                (r, 0.74 * self.wash.bow)
            };
            let scale = load * (1. - self.wash.fine);
            self.hands.points[0].plate.cup = bell * (1. - self.wash.fine);
            self.hands.points[0].plate.treble =
                solution.top.treble.map(|b| scale * b.at(radius, bell > 0.));
        } else if self.id == HAT {
            self.hands.points[0].plate.treble = solution
                .top
                .treble
                .map(|b| b.at(r, false) * (1. - self.wash.fine));
        }
        let field = solution.sample(r, angle);
        let lathe = solution.top.sheet.lathe.at(r);
        let patch = cutoff * (0.92 + 0.16 * lathe);
        for (k, shape) in field.into_iter().enumerate() {
            let m = self.modes[k];
            if self.id == HAT && k % 2 == 1 {
                continue;
            }
            let level = m.weight * drive(self.id, p, r, solution.families[k], self.wash.drilled)
                / (1. + (m.hz / patch).powi(2));
            self.hands.points[0].tip.set(k, shape.map(|x| x * level));
        }

        true
    }
}

impl PlateScatter {
    // Contact waves use the free blank. Only tune them at construction,
    // so the hat pedal can change loading without restarting a branch.
    pub(super) fn tune_contact(&mut self, id: usize, s: &Solution) {
        if !matches!(id, HAT | RIDE) {
            return;
        }
        let top = &s.top.finish;
        for (index, (m, band)) in self.treble.iter_mut().zip(s.top.treble).enumerate() {
            let hz = band.hz * top.speed.powi(2);
            // Fitted radiation tilt and free decay for clusters. Share the
            // finish attenuation of the spray outside the feedback loop.
            let (gain, t60) = if id == HAT {
                (0.00002 * hz, 2.5 * (2000. / hz.max(1.)).sqrt())
            } else if index >= CUP_START {
                // The lower, isolated branches radiate less efficiently
                // but outlast the short contact waves. The frequency
                // comes from the blank, the radiation and loss are fits.
                let relative = hz.max(1.) / 2300.;
                (
                    band.projection * 0.105 * relative.powf(1.42),
                    4.3 / relative.powf(0.65),
                )
            } else {
                (
                    band.projection * 2.89 * (hz / 6600.).powi(2),
                    5400. / hz.max(1.),
                )
            };
            m.configure(hz, t60, gain * top.unresolved(hz));
        }
    }
}

impl Wash {
    fn vented_bands(&mut self, id: usize, mut p: Piece, mix: f32) {
        let solid = self.bands;
        p.holes = 1;
        self.configure_bands(id, p);
        for (band, old) in self.bands.iter_mut().zip(solid) {
            let m = &mut band.params;
            m.hz = old.params.hz + (m.hz - old.params.hz) * mix;
            m.loss = old.params.loss + (m.loss - old.params.loss) * mix;
            m.weight = old.params.weight + (m.weight - old.params.weight) * mix;
        }
    }

    pub(super) fn on_blank(&mut self, id: usize, p: Piece, s: &Solution) {
        let top = &s.top.finish;
        let mix = top.vents.min(1.);
        self.dispersion += mix * (1. - self.dispersion);
        self.solved_ride = id == RIDE;
        // The resolved plate already supplies the moving return field
        // across the full pedal range, including clamped impacts.
        self.hat_mobility = 1.;
        self.fine = top.fine;
        self.drilled = mix * (0.63 + 0.37 * top.fine);
        let pressure = if id == RIDE { 0.06_f32 } else { 0.077 };
        self.output = pressure.powf(top.fine);
        if id != HAT {
            let growth = if id == RIDE { 0. } else { top.vents };
            self.transfer *= 1. + 0.25 * growth;
            self.fast_loss = self.fast_loss.powf(1. + 0.96 * growth);
            self.fast_loss += top.fine * (practice_loss(id, p.size) - self.fast_loss);
        }
        if mix > 0. && matches!(id, CRASH | CHINA | SPLASH) {
            // The rate of encounters scales inversely with the
            // bending-wave travel time. Do not apply this again to
            // the dense, effectively homogeneous fraction.
            let rate = match id {
                CRASH => 1.06,
                CHINA => 0.45,
                _ => 0.24,
            };
            // As holes interrupt the flange, replace its level-dependent
            // loss progressively with the scattering of the openings.
            if id == CHINA {
                self.spray_loss += mix * (1.14 - self.spray_loss);
                self.crossover += mix * (0.5 - self.crossover);
            }
            self.edge_loss = (1. - mix) * self.edge_loss
                + rate / RATE * top.scatter * (18. / p.size).powi(2) * (1. - top.fine);
            self.vented_bands(id, p, mix);
        }
        for (k, band) in self.bands.iter_mut().enumerate() {
            let finish = &s.skin(id == HAT && k % 2 == 1).finish;
            let m = &mut band.params;
            let scale = spray_scale(id, m.hz, finish.vents.min(1.), finish.fine);
            m.hz = (m.hz * finish.speed.powi(2) * scale).min(18500.);
            m.weight *= finish.unresolved(m.hz);
            band.phase = m.rotation(1.);
        }
        if let Some(scatter) = &mut self.scatter {
            scatter.configure(id, p, &self.bands, Some(s));
            if self.solved_ride {
                // Shift the balance from direct tick to early reflections.
                // Shorten the drive into the network, not its ring time.
                // Fine holes vent the surface on this length scale.
                self.spray_loss = 1.5 - 0.5 * self.drilled;
                self.bow_spread = 1. - top.fine;
                scatter.pulse_loss -= 0.01125 * self.bow_spread;
            }
        }
    }
}

impl PlateScatter {
    pub(super) fn prepare_turns(
        &mut self,
        id: usize,
        p: Piece,
        modes: &[Mode; PARTS],
        solution: Option<&Solution>,
    ) {
        // Fitted and perforated analytical plates retain their previous
        // scattering. The solid splash has actual free-disc pairs.
        if solution.is_none() && (id != SPLASH || p.holes != 0) {
            self.knee = 0.;
            return;
        }
        // The high bands already have diffuse returns. The ride resolves
        // more partials near the cup. Never rotate a singlet into silence.
        let cutoff = if id == RIDE { 2600. } else { 1700. };
        self.knee = (0.018 * p.thickness).powi(2);
        self.turn = std::array::from_fn(|k| {
            let hz = if let Some(s) = solution {
                let f = s.families[k];
                if f.order == 0 || outside_band(f) {
                    return 0.;
                }
                f.hz
            } else {
                if modes[k].weight == 0. || surface::radial(id, k, 1.).0 == 0 {
                    return 0.;
                }
                modes[k].hz
            };
            0.19 / (1. + (hz / cutoff).powi(4))
        });
    }

    // Unresolved stress fluctuations redistribute motion between the
    // two orientations of a bending wave. Rotate only their velocities:
    // equal modal masses, continuous displacement, no extra wash power.
    // Use a local sequence so this never advances the stick or rim RNG.
    pub(super) fn turn_pairs(&self, bank: &mut Motion, moving: usize, mut seed: u32, freedom: f32) {
        if freedom == 0. {
            return;
        }
        for (k, &rate) in self.turn[..moving].iter().enumerate() {
            if rate == 0. {
                continue;
            }
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let strength = bank.motion_squared(k);
            let roughness = seed as i32 as f32 / 2147483648.;
            let t = freedom * rate * (strength / (self.knee + strength)) * roughness;
            let [c, s] = cayley(t);
            let [u, v] = bank.y.pair(k);
            bank.y.set(k, [c * u - s * v, s * u + c * v]);
        }
    }
}
