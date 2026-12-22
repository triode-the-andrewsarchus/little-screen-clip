//! Four representative lanes across the snare bed. A finite-difference
//! string with fixed ends is free to separate from the resonant head.
//! Distance is stored in metres times sample rate, velocity in m/s.
use super::*;

const LANES: usize = 4;
const POINTS: usize = 11;
// Piston, two dipole axes, concentric ring and two quadrupole axes.
type Profile = [f32; 6];
pub type Positions = [[f32; POINTS]; LANES];

#[derive(Clone, Default)]
struct Strand {
    position: [f32; POINTS],
    speed: [f32; POINTS],
    load: [f32; POINTS],
    shape: [Profile; POINTS],
    travel: f32,
}
#[derive(Clone, Default)]
pub(super) struct Bed {
    lanes: [Strand; LANES],
    cavity: Cavity,
    loss: f32,
    tone: f32,
    gain: f32,
    spring: f32,
    node_mass: f32,
    contact_power: f32,
    spread_rate: f32,
    echo: StrandEcho,
    scattered_power: [f32; 3],
    excursion: f32,
    coil_power: f32,
    tail: f32,
    peak: f32,
    colour: f32,
    shell: f32,
    shell_low: f32,
    cavity_low: f32,
    shell_corner: f32,
    underside: Pair,
    previous_coil: Pair,
    coil: Pair,
    last: f32,
}

// Power in the first return from the anchors, before successive
// reflections mix the fine wire motion. Schedule at launch so retuning
// cannot read the same packet twice or skip a return already in flight.
const ECHO_SAMPLES: usize = 2048;
#[derive(Clone)]
struct StrandEcho {
    power: [f32; ECHO_SAMPLES],
    cursor: usize,
    transit: usize,
}

impl Default for StrandEcho {
    fn default() -> Self {
        Self {
            power: [0.; ECHO_SAMPLES],
            cursor: 0,
            transit: 1,
        }
    }
}

impl StrandEcho {
    fn advance(&mut self, power: f32) -> f32 {
        let target = (self.cursor + self.transit) % ECHO_SAMPLES;
        self.power[target] += power;
        let arrived = std::mem::take(&mut self.power[self.cursor]);
        self.cursor = (self.cursor + 1) % ECHO_SAMPLES;
        arrived
    }
}

// A collision at the bottom head also sends sound back to the batter.
// Store the pressure itself so changing the strainer never re-excites
// the cavity from an old envelope.
#[derive(Clone)]
struct Cavity {
    path: Scatter<256>,
    pressure: [f32; 256],
    lag: usize,
    pos: usize,
    low: f32,
}
impl Default for Cavity {
    fn default() -> Self {
        Self {
            path: Scatter::default(),
            pressure: [0.; 256],
            lag: 0,
            pos: 0,
            low: 0.,
        }
    }
}
impl Cavity {
    fn configure(&mut self, p: Piece) {
        // Contact generates pressure at the resonant head. Sound crosses
        // the cavity once on its way to the batter. Each mic accounts
        // for the remaining distance from its own face separately.
        let across = RATE / (placement::SOUND_SPEED * 100.);
        self.lag = (p.shell_cm() * across).round() as usize;
        let diameter = p.size * 2.54 * across;
        self.path.delays =
            [0.66, 1.19, 1.61, 2.43].map(|x| (diameter * x).round().clamp(1., 255.) as usize);
        self.path.gain = 0.64;
        self.path.wet = 1.;
    }
    fn clear(&mut self) {
        self.path.clear();
        self.pressure.fill(0.);
        self.low = 0.;
    }
    fn transmit(&mut self, pressure: f32) -> f32 {
        self.pressure[self.pos] = pressure;
        let arrived = self.pressure[self.pos.wrapping_sub(self.lag) % self.pressure.len()];
        self.low += 0.48 * (arrived - self.low);
        let reflections = self.path.phase(self.low, self.pos);
        self.pos = (self.pos + 1) % self.pressure.len();
        // The first arrival preserves fast changes in contact power.
        // The less correlated interior drive already includes scattering
        // across the bed. Keep the longer cavity paths secondary.
        0.50 * self.low + 0.31 * reflections
    }
}

impl Bed {
    pub(super) fn retune(&mut self, prepared: &Self, p: Piece) {
        // Preserve the wire positions, coil energy and pressure in flight.
        for (s, next) in self.lanes.iter_mut().zip(&prepared.lanes) {
            s.travel = next.travel;
            s.shape = next.shape;
        }
        self.cavity.lag = prepared.cavity.lag;
        self.cavity.path.delays = prepared.cavity.path.delays;
        self.tone = prepared.tone;
        self.shell_corner = prepared.shell_corner;
        self.loss = prepared.loss;
        self.gain = prepared.gain;
        self.node_mass = prepared.node_mass;
        self.spring = prepared.spring;
        self.tail = prepared.tail;
        self.spread_rate = prepared.spread_rate;
        self.echo.transit = prepared.echo.transit;
        if !p.wires_engaged() {
            self.damp();
        }
    }

    // Return the residual load shared by the head and hoop projections.
    pub fn configure(&mut self, p: Piece) -> f32 {
        self.cavity.configure(p);
        let t = p.wire_tension;
        let kind = p.variant;
        // Effective transverse wave speeds and brightness for coiled steel,
        // brass, twisted steel, cable and gut. These are engineering estimates.
        let c = [68., 68., 83., 102., 51.][kind] * (0.28 + 1.2 * t).sqrt();
        // Each stage of the diffuse return spreads energy over about
        // one centre-to-anchor transit. Use the nominal central strand.
        let transit = RATE * p.size * 0.0254 / c;
        self.echo.transit = (transit.round() as usize).clamp(1, ECHO_SAMPLES - 1);
        self.spread_rate = 1. - (-2. / transit).exp();
        for (lane, s) in self.lanes.iter_mut().enumerate() {
            let fraction = (lane as f32 + 0.5) / LANES as f32 - 0.5;
            let x = p.wire_offset_mm(fraction) / (12.7 * p.size);
            let reach = (1. - x * x).sqrt();
            let length = reach * p.size * 0.0254;
            let courant = c * (1. + 0.13 * fraction) * (POINTS - 1) as f32 / (length * RATE);
            s.travel = courant.min(0.9).powi(2);
            for (j, b) in s.shape.iter_mut().enumerate() {
                let y = reach * (2. * j as f32 / (POINTS - 1) as f32 - 1.);
                let r = x.hypot(y);
                let angle = y.atan2(x);
                let dipole = surface::basis(SNARE, 1, r, angle);
                let quad = surface::basis(SNARE, 2, r, angle);
                *b = [
                    surface::radial(SNARE, 0, r).1,
                    dipole[0],
                    dipole[1],
                    surface::radial(SNARE, 3, r).1,
                    quad[0],
                    quad[1],
                ];
            }
        }
        self.tone = [0.62, 0.58, 0.78, 0.25, 0.13][kind];
        // Estimate the low cutoff at ka ≈ 1 using the head radius.
        // This gives about 307 Hz on a 14-inch drum.
        self.shell_corner = 1. - (-placement::SOUND_SPEED / (p.size * 0.0127 * RATE)).exp();
        self.loss = 1. - (0.0018 + 0.004 * t) * (1.35 - self.tone);
        self.gain = (p.wires as f32 / 20.).sqrt() * (0.66 + 0.7 * t) * (1. - 0.72 * p.wire_choke());
        // Effective mobile fraction per strand, distributed over the cells.
        self.node_mass = 0.000095 * (p.size / 14.) * p.wires as f32 / (POINTS - 1) as f32;
        self.spring = 0.032 + 0.045 * self.tone;
        // Coiled wires have short-wavelength resonances below the
        // spacing of the discrete string. Their decay time is separate
        // from the loss of the moving bed and falls with strainer tension.
        // Wider beds have more overlapping coil returns. Use a bounded
        // loss ratio around the 20-strand reference, tapering back to
        // the choked loss as the strainer pins the wires to the head.
        let relative = (p.wires as f32 / 20.).clamp(0.65, 1.65);
        let decay = (0.00033 + 0.00017 * t) / relative.powf(0.6);
        self.tail = 1. - (decay + p.wire_choke() * (0.00090 - decay));
        if p.wires_engaged() {
            self.head_drag()
        } else {
            self.damp();
            0.
        }
    }
    // Residual drag from unresolved coil motion, separate from the
    // normal impulses of the four strings. Approximate the viscous
    // load with the strand loss scale. Project the local velocity
    // and its reaction through the same fundamental shape.
    fn head_drag(&self) -> f32 {
        let overlap: f32 = self
            .lanes
            .iter()
            .flat_map(|lane| &lane.shape)
            .map(|shape| shape[0].powi(2))
            .sum();
        overlap * self.node_mass * (1. - self.loss) / LANES as f32
    }

    // The hoop also shakes the two snare straps. Apply a velocity
    // impulse just inboard of the fixed ends. A stroke over one strap
    // drives that end harder, leaving the bed free to lift and return.
    pub fn shake_anchors(&mut self, angle: f32, impulse: f32) {
        let offset = 0.55 * angle.sin();
        for lane in &mut self.lanes {
            lane.speed[1] += impulse * (1. - offset);
            lane.speed[POINTS - 2] += impulse * (1. + offset);
        }
    }

    pub fn displacement_mm(&self) -> Positions {
        self.lanes
            .each_ref()
            .map(|lane| lane.position.map(|x| x * (1000. / RATE)))
    }
    pub fn damp(&mut self) {
        for s in &mut self.lanes {
            s.position.fill(0.);
            s.speed.fill(0.);
            s.load.fill(0.);
        }
        self.cavity.clear();
        self.peak = 0.;
        self.contact_power = 0.;
        self.scattered_power.fill(0.);
        self.echo.power.fill(0.);
        self.excursion = 0.;
        self.coil_power = 0.;
        self.colour = 0.;
        self.shell = 0.;
        self.shell_low = 0.;
        self.cavity_low = 0.;
        self.underside = [0.; 2];
        self.previous_coil = [0.; 2];
        self.coil = [0.; 2];
        self.last = 0.;
    }
    pub fn sound(&mut self, modes: &[Mode], bank: &mut Motion, grain: f32, turns: Pair) -> Pair {
        // Project the moving modes onto the bottom head using the same
        // coefficients as the underside mic and the reaction below.
        let q = |k: usize| {
            let m = &modes[k];
            bank.x
                .pair(k)
                .map(|x| x * m.underside * (RATE / TAU) / m.hz)
        };
        let shape = [
            q(0)[0] + q(14)[0],
            q(1)[0] + q(12)[0],
            q(1)[1] + q(12)[1],
            q(3)[0],
            q(2)[0],
            q(2)[1],
        ];
        let mut impact = 0.;
        let mut power = 0.;
        let mut reaction = Profile::default();
        for lane in &mut self.lanes {
            let (force, pulses) = lane.advance(shape, self.spring, self.loss, &mut reaction);
            impact += force;
            power += pulses;
        }
        // Apply the equal and opposite impulse through the same mode
        // shapes as the displacement interpolation.
        let reaction = reaction.map(|v| -v * self.node_mass / LANES as f32);
        for (k, normal, tangent) in [
            (0, reaction[0], 0.),
            (14, reaction[0], 0.),
            (1, reaction[1], reaction[2]),
            (12, reaction[1], reaction[2]),
            (3, reaction[3], 0.),
            (2, reaction[4], reaction[5]),
        ] {
            let gain = modes[k].underside * bank.inverse_mass[k];
            bank.y.add(k, gain, [normal, tangent]);
        }
        let (high, texture) = self.coils(impact, power);
        // A large excursion carries the bed away from the head. Fewer
        // fine turns can radiate through it until the bed settles back.
        // Use the recent central displacement as a proxy for contact
        // area, retaining the individual collision pulses and reaction.
        // Recovery ~4 ms, half the diffuse coupling at about 2.3 mm.
        self.excursion = shape[0].abs().max(0.995 * self.excursion);
        let coupled = texture / (1. + 0.009 * self.excursion);
        self.radiate(high, coupled, grain, turns)
    }

    fn coils(&mut self, impact: f32, power: f32) -> (f32, f32) {
        let high = impact - self.last;
        self.last += 0.24 * high;
        // Successive coil contacts overlap. The radiated texture rises
        // less than proportionally at high loads. Apply this at excitation
        // so a decaying stroke retains its own loss rate.
        let excitation = high.abs() * 1.57 / (1. + 0.34 * high.abs());
        self.peak = (self.peak * self.tail).max(excitation);
        // Each new collision excites a burst before the slower wash
        // develops. Smooth its power over ~0.58 ms at 48 kHz. Calibrate
        // their blend from close pairs, separately from the wire forces.
        let drive = (power / LANES as f32).sqrt();
        let transient = drive / (1. + 0.34 * drive);
        self.contact_power += 0.035 * (transient.powi(2) - self.contact_power);
        // Different turns can hit while an earlier collision rings.
        // Accumulate their power even below the peak load that sets
        // occupancy. The diffuse return has a slightly slower amplitude
        // decay. Square that retention factor for energy.
        let decay = 1. - 0.8 * (1. - self.tail);
        self.coil_power = self.coil_power * decay * decay + transient * transient;
        if self.contact_power < 1e-24 {
            self.contact_power = 0.;
        }
        if self.coil_power < 1e-24 {
            self.coil_power = 0.;
        }
        // Individual impacts stand out most on light strokes, before
        // many coils ring together. Fit the 15–30 ms burst relative to
        // the head. Both knees are empirical. The small power offset
        // leaves faint sympathetic motion near its original gain.
        let occupancy = 1. + 6.25 * self.peak.powi(2);
        let isolated = self.contact_power / (0.000025 + occupancy * self.contact_power);
        // Treat short bursts and scattered returns as incoherent.
        // The two radiation gains are fitted to top/bottom pairs.
        let burst = ((4.7 + 6.4 * isolated) * 1.22).powi(2) * self.contact_power;
        // A centre impact travels to an anchor and back in one full
        // strand transit. Keep that first return distinct. Fit its share
        // to the common motion of the lower and upper wire bands at
        // the underside mic. Only the remainder feeds the diffuse path.
        let first = 0.42 * burst;
        let delayed = self.echo.advance(first);
        let diffuse =
            self.spread_power((0.108 * 0.108 * self.coil_power + (burst - first)).min(16.));
        (high, (delayed + diffuse).min(16.).sqrt())
    }

    // Approximate the distribution of scatter times with a cascade of
    // unit-gain stages. Only the fine rattle builds up this way. Keep
    // mechanical impulses and their prompt sound at the instant of contact.
    fn spread_power(&mut self, mut power: f32) -> f32 {
        for stage in &mut self.scattered_power {
            *stage += self.spread_rate * (power - *stage);
            if *stage < 1e-24 {
                *stage = 0.;
            }
            power = *stage;
        }
        power
    }

    fn radiate(&mut self, high: f32, texture: f32, grain: f32, turns: Pair) -> Pair {
        self.colour += self.tone * (grain - self.colour);
        self.shell += (0.20 + 0.34 * self.tone) * (self.colour - self.shell);
        // Remove only the slow component of the diffuse shell path.
        // The collision pulses and the direct underside keep their spectrum.
        self.shell_low += self.shell_corner * (self.shell - self.shell_low);
        // The contact pulses excite the fine, unresolved coil resonances.
        // Keep the transient and the much shorter wavelength texture separate.
        // The near face hears individual coils with less screening by
        // the shell. Both views share the collisions and their envelope.
        // Broad coil resonance at 5.52 kHz (pole radius 0.8 at 48 kHz).
        // The cavity integrates a wider patch of turns than the close
        // capsule. Fit the shared fine pressure to the two direct paths,
        // without decorrelating the actual mechanical impulses.
        for (i, turn) in turns.into_iter().enumerate() {
            let previous = self.underside[i];
            self.underside[i] += (0.14 + 0.52 * self.tone) * (turn - previous);
            let drive = self.underside[i] - 0.20 * previous;
            let mode = drive + 1.20 * self.coil[i] - 0.64 * self.previous_coil[i];
            self.previous_coil[i] = self.coil[i];
            self.coil[i] = mode;
        }
        let coil = 0.09 * texture * self.coil[0];
        let through_air = self
            .cavity
            .transmit(0.20 * coil + 0.075 * texture * self.coil[1]);
        // Both paths radiate from the same finite batter head.
        self.cavity_low += self.shell_corner * (through_air - self.cavity_low);
        let through_air = through_air - self.cavity_low;
        [
            self.gain
                * (0.026 * high + 0.094 * texture * (self.shell - self.shell_low) + through_air),
            self.gain * (0.023 * high + coil),
        ]
    }
}

impl Strand {
    fn advance(
        &mut self,
        head: Profile,
        spring: f32,
        loss: f32,
        reaction: &mut Profile,
    ) -> (f32, f32) {
        let mut power = 0.;
        let mut total = 0.;
        for i in 1..POINTS - 1 {
            let x = self.position[i];
            let curvature = self.position[i - 1] + self.position[i + 1] - 2. * x;
            let b = self.shape[i];
            let surface: f32 = b.into_iter().zip(head).map(|(a, x)| a * x).sum();
            let force = spring * (surface - x).max(0.);
            self.speed[i] = self.speed[i] * loss + self.travel * curvature + force;
            for (j, v) in reaction.iter_mut().enumerate() {
                *v += b[j] * force;
            }
            // One part of the wire can strike the skin just as another
            // lifts. Count the new compression locally before summing.
            let delta = force - self.load[i];
            self.load[i] += 0.24 * delta;
            power += delta.max(0.).powi(2);
            total += force;
        }
        for (x, v) in self.position.iter_mut().zip(self.speed) {
            *x += v;
        }
        (total / LANES as f32, power)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_quadrupole_axes_push_the_wires_and_receive_their_reaction() {
        let p = Kit::default().pieces[SNARE];
        for axis in 0..2 {
            let mut v = Voice::new(SNARE, p);
            let bed = v.bed.as_mut().unwrap();
            let mode = v.modes[2];
            let mut displacement = [0.; 2];
            displacement[axis] = -0.1;
            v.bank.x.set(2, displacement);
            let motion = displacement[axis] * mode.underside * RATE / (TAU * mode.hz);
            let expected: f32 = bed
                .lanes
                .iter()
                .flat_map(|lane| &lane.shape[1..POINTS - 1])
                .map(|b| b[4 + axis] * bed.spring * (motion * b[4 + axis]).max(0.))
                .sum();
            let impulse = -expected * bed.node_mass / LANES as f32;
            bed.sound(&v.modes, &mut v.bank, 0., [0.; 2]);
            let response = v.bank.y.pair(2)[axis];
            assert!(response > 0.);
            assert!(
                (response / (impulse * mode.underside * v.bank.inverse_mass[2]) - 1.).abs() < 1e-5
            );
        }
    }

    #[test]
    fn split_bed_moves_the_contact_points_without_adding_wire_mass() {
        let mut p = Kit::default().pieces[SNARE];
        p.wires = 16;
        let mut bed = Bed::default();
        bed.configure(p);
        let solid = bed.clone();
        p.wire_gap = 17.;
        bed.configure(p);
        assert_eq!(bed.node_mass, solid.node_mass);
        for (split, single) in bed.lanes.iter().zip(&solid.lanes) {
            assert!(split.travel > single.travel);
            assert!(split.shape[POINTS / 2][0] < single.shape[POINTS / 2][0]);
        }
    }

    #[test]
    fn a_second_local_impact_adds_to_the_diffuse_wire_tail_below_peak_load() {
        let mut single = Bed::default();
        single.configure(Kit::default().pieces[SNARE]);
        single.coils(1., 1.);
        let mut repeated = single.clone();
        single.coils(1., 0.);
        repeated.coils(1., 0.25);
        assert_eq!(single.peak, repeated.peak);
        for _ in 0..2400 {
            single.coils(0., 0.);
            repeated.coils(0., 0.);
        }
        assert!(repeated.coil_power > single.coil_power);
        assert!(repeated.coils(0., 0.).1 > single.coils(0., 0.).1);
    }

    #[test]
    fn broad_coil_beds_sustain_the_tail_unless_choked() {
        let mut p = Kit::default().pieces[SNARE];
        let mut tail = |count, tension| {
            p.wires = count;
            p.wire_tension = tension;
            let mut bed = Bed::default();
            bed.configure(p);
            bed.coils(1., 1.);
            for _ in 0..7200 {
                bed.coils(0., 0.);
            }
            bed.coil_power.sqrt()
        };
        let narrow = tail(16, 0.55);
        let wide = tail(30, 0.55);
        assert!(wide > 1.4 * narrow);
        assert!(tail(30, 1.) < 0.2 * narrow);
        assert!(tail(42, 0.) < 0.4);
    }

    #[test]
    fn wire_return_crosses_the_shell_once_and_clears_when_released() {
        let mut p = Kit::default().pieces[SNARE];
        let mut bed = Bed::default();
        for depth in [3., 5.5, 8., 24.] {
            p.depth = depth;
            bed.configure(p);
            let arrival = (depth * 0.0254 * RATE / placement::SOUND_SPEED).round() as usize;
            for i in 0..arrival {
                assert_eq!(bed.cavity.transmit(f32::from(i == 0)), 0.);
            }
            assert!(bed.cavity.transmit(0.) > 0.);
            assert!((0..256).any(|_| bed.cavity.transmit(0.).abs() > 0.04));
            bed.damp();
            assert!((0..1024).all(|_| bed.cavity.transmit(0.) == 0.));
        }
    }

    #[test]
    fn wire_texture_reaches_the_low_mids_without_a_bass_rumble() {
        let p = Kit::default().pieces[SNARE];
        for v in [0.1, 0.76] {
            let mut a = Voice::new(SNARE, p);
            a.hit(p, 0.34, v, 0.);
            a.attack = 0.;
            let mut b = a.clone();
            b.noise = !a.noise;
            // Cancel the identical head and shell motion. Block averages
            // isolate progressively lower bands of the remaining wire sound.
            let wire: Vec<_> = (0..4800)
                .map(|_| a.frame(p, 0.)[1] - b.frame(p, 0.)[1])
                .collect();
            let power = |width| {
                wire[1440..]
                    .chunks_exact(width)
                    .map(|s| s.iter().sum::<f32>().powi(2) / width as f32)
                    .sum::<f32>()
            };
            let middle = power(16) / power(1);
            let bass = power(240) / power(1);
            assert!(middle > 0.10 && bass < 0.02, "mid {middle}, bass {bass}");
        }
    }

    #[test]
    fn wire_spray_stays_below_the_head_after_stick_and_brush_impacts() {
        // First differences emphasize unresolved wire brightness.
        // Bound 30–60 ms against the first 30 ms of unprocessed top
        // pressure, before mic placement, EQ or the room can mask it.
        for (stick, range) in [(0, 0.001..0.005), (BRUSH, 0.003..0.013)] {
            let mut p = Kit::default().pieces[SNARE];
            p.stick = stick;
            let mut v = Voice::new(SNARE, p);
            v.hit(p, 0.3, 0.73, 0.);
            let mut attack = 0.;
            let mut spray = 0.;
            let mut previous = 0.;
            for frame in 0..2880 {
                let [body, detail] = v.frame(p, 0.);
                if frame < 1440 {
                    attack += (body + detail).powi(2);
                } else {
                    spray += (v.wire_pressure - previous).powi(2);
                }
                previous = v.wire_pressure;
            }
            let ratio = spray / attack;
            assert!(range.contains(&ratio), "stick {stick}, wire ratio {ratio}");
        }
    }

    #[test]
    fn a_light_tap_exposes_more_wire_burst_relative_to_the_head() {
        let p = Kit::default().pieces[SNARE];
        let power = |velocity| {
            let mut voice = Voice::new(SNARE, p);
            voice.hit(p, 0.34, velocity, 0.);
            let mut head = 0.;
            let mut burst = 0.;
            for n in 0..1440 {
                head += voice.frame(p, 0.)[0].powi(2);
                if n >= 720 {
                    burst += voice.under_detail.powi(2);
                }
            }
            (head, burst)
        };
        let (soft, light) = power(0.08);
        let (hard, loud) = power(0.76);
        assert!(light < loud && soft < hard);
        let contrast = (light / soft) / (loud / hard);
        assert!((2.0..7.0).contains(&contrast), "burst contrast {contrast}");
    }

    #[test]
    fn recent_head_excursion_reduces_the_fine_wire_sound_until_release() {
        let p = Kit::default().pieces[SNARE];
        let mut bed = Bed::default();
        bed.configure(p);
        let mut voice = Voice::new(SNARE, p);
        bed.peak = 0.5;
        bed.coil_power = 0.5;
        let mut lifted = bed.clone();
        lifted.excursion = 0.002 * RATE;
        let quiet = lifted.sound(&voice.modes, &mut voice.bank, 0., [1.; 2])[1];
        let normal = bed.sound(&voice.modes, &mut voice.bank, 0., [1.; 2])[1];
        assert!(quiet > 0. && quiet < 0.7 * normal);
        lifted.damp();
        assert_eq!(lifted.excursion, 0.);
    }

    #[test]
    fn local_contact_is_audible_even_when_the_total_load_is_constant() {
        let mut held = Strand::default();
        held.position[1] = -1.;
        held.load[1] = 0.1;
        let mut rocking = held.clone();
        rocking.position.swap(1, 2);
        let step = |s: &mut Strand| s.advance(Profile::default(), 0.1, 1., &mut Profile::default());
        let (force, steady) = step(&mut held);
        let (same_force, burst) = step(&mut rocking);
        assert_eq!(force, same_force);
        assert_eq!(steady, 0.);
        assert!(burst > 0.);
        rocking.position.fill(1.);
        assert_eq!(step(&mut rocking), (0., 0.));
    }

    #[test]
    fn wire_scattering_preserves_energy_and_tracks_strand_travel_time() {
        let response = |size, wire_tension| {
            let mut bed = Bed::default();
            bed.configure(Piece {
                size,
                wire_tension,
                ..Kit::default().pieces[SNARE]
            });
            let mut sum = 0_f64;
            let mut moment = 0_f64;
            for n in 0..9600 {
                let power = bed.spread_power(if n == 0 { 1. } else { 0. }) as f64;
                sum += power;
                moment += n as f64 * power;
            }
            assert!((sum - 1.).abs() < 1e-5);
            moment / sum
        };
        let standard = response(14., 0.5);
        assert!(response(14., 0.9) < standard);
        assert!((response(12., 0.5) / standard - 12. / 14.).abs() < 0.005);
    }

    #[test]
    fn first_return_follows_wire_speed_without_retiming_a_previous_bounce() {
        let mut p = Kit::default().pieces[SNARE];
        let mut bed = Bed::default();
        bed.configure(p);
        let long = bed.echo.transit;
        assert_eq!(bed.echo.advance(1.), 0.);
        p.wire_tension = 1.;
        let mut taut = Bed::default();
        taut.configure(p);
        bed.retune(&taut, p);
        let short = bed.echo.transit;
        assert!(short < long);
        for n in 1..=long {
            let launch = if n == long - short { 0.5 } else { 0. };
            assert_eq!(bed.echo.advance(launch), if n == long { 1.5 } else { 0. });
        }
        assert!((0..ECHO_SAMPLES).all(|_| bed.echo.advance(0.) == 0.));
        bed.echo.advance(1.);
        bed.damp();
        assert!((0..ECHO_SAMPLES).all(|_| bed.echo.advance(0.) == 0.));
    }

    #[test]
    fn strainer_retune_preserves_scattering_in_flight() {
        let mut p = Kit::default().pieces[SNARE];
        let mut bed = Bed::default();
        bed.configure(p);
        assert_eq!(bed.coils(1., 0.2).0, 1.);
        let power = bed.scattered_power;
        let rate = bed.spread_rate;
        p.wire_tension *= 0.5;
        let mut prepared = Bed::default();
        prepared.configure(p);
        bed.retune(&prepared, p);
        assert_ne!(bed.spread_rate, rate);
        assert_eq!(bed.spread_rate, prepared.spread_rate);
        assert_eq!(bed.scattered_power, power);
    }

    #[test]
    fn damping_clears_both_individual_contacts_and_the_diffuse_tail() {
        let mut bed = Bed::default();
        bed.configure(Kit::default().pieces[SNARE]);
        bed.lanes[0].load[1] = 0.2;
        assert!(bed.coils(1., 0.2).1 > 0.);
        bed.damp();
        assert_eq!(bed.coils(0., 0.), (0., 0.));
        assert_eq!(bed.lanes[0].load, [0.; POINTS]);
    }
}
