//! Short, inharmonic resonances audible even with the snare wires off.
//! These are effective radiating modes of the assembled drum. A close
//! recording can't distinguish an individual hoop, head or shell path.
use super::*;

// Seven groups of three pairs. The final three lanes stay silent so that
// both four- and eight-wide vectors can span the whole bank.
const GROUPS: usize = 21_usize.next_multiple_of(8);

#[derive(Default, Clone)]
pub(super) struct Body {
    hz: [f32; GROUPS],
    weight: [f32; GROUPS],
    direction: Axes<GROUPS>,
    x: Axes<GROUPS>,
    y: Axes<GROUPS>,
    phase: Rotation<[f32; GROUPS]>,
    contact: [Resonator; 3],
    contact_left: u32,
    contact_span: u32,
    pub(super) transfer: f32,
    pub(super) scatter: f32,
    impact_phase: f32,
    snare: bool,
    coupling: f32,
    peak: f32,
    compression: f32,
    active: u32,
    outside: f32,
    port: Resonator,
    opening: f32,
    exterior: f32,
    pub(super) tip: Tip,
    kettle_path: Option<Box<Scatter<256>>>,
    path_index: usize,
    stick_load: Pair,
    pub(super) tip_ring: f32,
    tip_rate: f32,
    pub(super) beater_focus: f32,
    face_gain: f32,
}

// Contact noise has its own memory. In particular, the shell-less
// rototom already uses the voice's other filter for dipole radiation.
#[derive(Clone, Default)]
pub(super) struct Tip {
    coefficients: [f32; 3],
    texture: [Pair; 2],
}
impl Tip {
    // Low-pass frequency, gain, Q and duration of the contact band.
    // Shells and cymbals configure their own filters.
    pub(super) fn configure_attack(&mut self, id: usize, p: &Piece, hardness: f32) -> f32 {
        let (hz, gain, q, seconds) = match id {
            TIMP => (1900., 1., 1.2, 0.095),
            TAIKO => (1490., 2.4, 1.19, 0.117),
            // Twin-ply film suppresses the bright initial stick band.
            ROTO => (2500., if p.heads[0] == 2 { 0.1 } else { 1. }, 1.75, 0.019),
            2..=4 => return 0.0044,
            _ => return 0.009 + 0.012 * (1. - hardness.min(1.)),
        };
        self.configure(hz, gain, q);
        seconds
    }

    pub(super) fn configure(&mut self, hz: f32, gain: f32, q: f32) {
        let (sin, cos) = (2. * PI * hz / RATE).sin_cos();
        let scale = 1. / (1. + 0.5 * sin / q);
        self.coefficients = [
            gain * 0.5 * (1. - cos) * scale,
            2. * cos * scale,
            1. - 2. * scale,
        ];
    }

    pub(super) fn sample(&mut self, side: usize, sample: f32) -> f32 {
        let [gain, a, b] = self.coefficients;
        let state = &mut self.texture[side];
        let input = sample * gain;
        let out = input + state[0];
        *state = [2. * input + a * out + state[1], input + b * out];
        out
    }
}
impl Body {
    pub(super) fn retune(&mut self, prepared: &Self) {
        self.hz = prepared.hz;
        self.weight = prepared.weight;
        self.phase = prepared.phase;
        self.transfer = prepared.transfer;
        self.tip_rate = prepared.tip_rate;
        self.impact_phase = prepared.impact_phase;
        self.opening = prepared.opening;
        self.contact_span = prepared.contact_span;
        if self.opening == 0. {
            self.port = Resonator::default();
        } else {
            self.port.retune(&prepared.port);
        }
        for (contact, next) in self.contact.iter_mut().zip(&prepared.contact) {
            contact.retune(next);
        }
    }

    pub(super) fn configure(&mut self, id: usize, p: Piece) {
        if id == TIMP {
            self.kettle(p);
            return;
        }
        let material = [1., 1.026, 0.963, 1.038, 1.014, 0.985][p.material];
        let diameter = 14. / p.size;
        // The lower band tracks diameter more strongly than the cluster
        // around 2 kHz. Vary that cluster with depth and local head pitch.
        // On the kick the old groups nearly coincided around 1 kHz,
        // leaving a pitched knock even after beater separation. Spread
        // them over the lower mids heard in close recordings.
        let (lower, second) = match id {
            SNARE => (840. * diameter, 1230.),
            KICK => (595. * (22. / p.size), 905.),
            _ => ((16200. / p.size).min(1410.), 1230.),
        };
        let structure = material * diameter.powf(0.12) * (8. / p.depth).powf(0.045);
        let head = (p.head_pitch(0) / 230.).powf(0.11);
        // Tighter toms have weaker ring and tip pressure relative to
        // the note. Fit these paths to area / tension, proportional
        // to 1 / tap² for the same film. The diffuse groups vary less,
        // so use the square root. Bound the empirical extrapolation.
        self.transfer = if (2..=4).contains(&id) {
            (185. / p.head_pitch(0)).clamp(0.63, 1.25)
        } else {
            1.
        };
        let (gain, time) = match id {
            SNARE => (0.000475, 0.415),
            KICK => (0.000029, 0.45),
            _ if tom(id) && !p.two_heads(id) => {
                (0.0011 * self.transfer, 0.39 * (12. / p.size).powf(0.5))
            }
            _ => (0.000094 * self.transfer, 0.405 * (12. / p.size).powf(0.8)),
        };
        let reference = if id == KICK { 0.40 } else { 0.19 };
        let loading = (1. + 2. * reference) / (1. + 2. * p.damping);
        // Residual tip texture loses energy into the same damping as
        // the contact modes. Preserve the envelope across live edits.
        self.tip_rate = 1. / (0.05 * RATE * loading);
        let time = time * loading * [1., 0.98, 0.80, 1.06, 1.][p.heads[0]];
        let brightness = if id == KICK { 0.65 } else { 0.34 };
        // Only the inharmonic structural groups above 1.5 kHz. Direction
        // from a matched-snare experiment. Relative levels are estimates.
        let upper = if id == SNARE {
            [0.84, 0.84, 0.84, 0.94, 1., 1.12][p.material]
        } else {
            1.
        };
        // The isolated lower and top groups were too concentrated in
        // one pair. Share energy with neighbouring modes, keeping the
        // sum of squared weights and the original decay. On the snare,
        // coupled head and hoop motion spreads across all three pairs.
        let cluster = |hz: f32, sustain, level: f32, center: f32| {
            let side = level * ((1. - center * center) * 0.5).sqrt();
            [
                (hz, sustain, level * center),
                (hz * 0.88, sustain, -side),
                (hz * 1.085, sustain, side),
            ]
        };
        let center = if id == SNARE { 0.70 } else { 0.8 };
        // Adjacent groups overlap more in the middle register. Stagger
        // a weaker pair roughly a semitone above or below each centre.
        let middle = [
            (1630. * structure.sqrt(), 1.04, 0.93 * upper),
            (1780. * material, 0.92, -0.85 * upper),
            (2040. * structure.sqrt(), 0.96, 0.98 * upper),
            (2460. * head, 0.99, -0.93),
            (2730. * material, 0.87, 0.88 * upper),
            (3490. * structure, 0.85, -brightness * upper),
        ]
        .into_iter()
        .enumerate()
        .flat_map(|(index, (hz, time, weight))| {
            let (ratio, polarity) = if index % 2 == 0 {
                (1.066, -1.)
            } else {
                (0.941, 1.)
            };
            [
                (hz, time, 0.8 * weight),
                (hz * ratio, time, 0.6 * polarity * weight),
            ]
        });
        // Carry the snare shell colour in both lower clusters. Their
        // split pairs follow peak compression and position, leaving
        // the single oval resonance for off-centre loading.
        let shell = if id == SNARE {
            SHELL_FACTOR[p.material]
        } else {
            1.
        };
        let bands = cluster(lower * material, 1.1, 2.2 * shell, center)
            .into_iter()
            .chain(cluster(second * head, 1., -1.91 * shell, center))
            .chain(middle)
            .chain(cluster(4360. * material, 0.75, brightness * upper, 0.8));
        // Let the splitting of the structural pairs vary with the
        // round-trip phase through the tom instead of spacing every
        // pair alike. The depth of this variation is a recording fit.
        let transit = if tom(id) {
            2. * p.depth * 0.0254 / placement::SOUND_SPEED
        } else {
            0.
        };
        for (i, (hz, sustain, level)) in bands.enumerate() {
            // Resolve each group as a pair instead of one whistling tone.
            let mut mode = Mode {
                asymmetry: [
                    0.,
                    0.026 + (16. + p.depth * 1.25) / hz + 0.010 * (TAU * hz * transit).sin(),
                ],
                ..Default::default()
            };
            mode.configure(hz, time * sustain, gain * level);
            self.hz[i] = mode.hz;
            self.weight[i] = mode.weight;
            self.phase.set(i, mode.rotation(1.));
        }
        self.configure_contact(id, p, head, structure, loading);
    }

    // The mallet also drives unresolved kettle and enclosed-air
    // resonances. Estimate spacing from a cylindrical cavity of the
    // same depth and mouth. The soft head is neither open nor rigid,
    // so these are band centres, not exact eigenfrequencies.
    fn kettle(&mut self, p: Piece) {
        let across = placement::SOUND_SPEED / (TAU * p.size * 0.0127);
        let axial = placement::SOUND_SPEED / (2. * p.depth * 0.0254);
        // Spread unresolved short waves across several traversals
        // of the bowl. Fixed 1.85–4.4 ms paths approximate a 26-inch
        // kettle. Actual resonances below track depth and diameter.
        self.kettle_path.get_or_insert_with(|| {
            Box::new(Scatter {
                gain: 0.57,
                wet: 1.,
                delays: [89, 119, 157, 211],
                ..Default::default()
            })
        });
        self.impact_phase = 1. / across;
        let roots = [1.841, 3.054, 3.832, 4.201, 5.318, 5.331, 6.416];
        for (i, root) in roots.into_iter().enumerate() {
            for j in 0..3 {
                let k = 3 * i + j;
                let hz = (across * root).hypot(axial * j as f32);
                let mut mode = Mode {
                    asymmetry: [0., 0.008 + 4. / hz],
                    ..Default::default()
                };
                mode.configure(hz, 1.42 / (1. + p.damping + hz / 1400.), 0.);
                self.hz[k] = hz;
                // Alternating lobes do not all reinforce at the mouth.
                let sign = if (i + j).is_multiple_of(2) { 1. } else { -1. };
                self.weight[k] = sign * 0.0015 / (1. + (hz / 630.).powi(2));
                self.phase.set(k, mode.rotation(1.));
            }
        }
    }

    pub(super) fn scatter_kettle(&mut self, pressure: f32) -> f32 {
        let Some(path) = &mut self.kettle_path else {
            return pressure;
        };
        self.path_index = self.path_index.wrapping_add(1);
        path.phase(pressure, self.path_index)
    }

    // Short coupled motion of the batter, hoop and stick. Effective
    // bands estimated from early close-mic pressure.
    fn configure_contact(&mut self, id: usize, p: Piece, head: f32, structure: f32, loading: f32) {
        // First dipole root kR = 3.83171. Its pitch sets the
        // transverse phase gradient per Hz on the batter.
        self.snare = id == SNARE;
        // The full snare path exaggerated the differences between
        // neighbouring tom strokes. Estimate the shorter effective
        // path from successive hand strikes in recorded fills.
        let travel = if self.snare { 1. } else { 0.35 };
        self.impact_phase = if id == KICK {
            0.
        } else {
            3.83171 / p.head_pitch(0) * travel
        };
        if id != KICK {
            self.contact_span = (RATE * 0.6) as u32;
            let bands = if self.snare {
                // Signed pressure from the three contact groups. Estimate
                // polarity from the first 3 ms of close hits. Coherent
                // reinforcement at initial compression was too strong.
                // The upper groups remain audible after 35 ms even
                // with the wires off. The low bend releases sooner.
                [
                    (424. * structure, -56., 0.13),
                    (543. * head, 0.88 * 78., 0.155),
                    (701. * structure, 0.72 * 78., 0.155),
                ]
            } else {
                // A short pressure pulse near the first concentric
                // ring (5.52008 / 3.83171 times the dipole). Keep it
                // separate from the freely ringing head. Broad groups
                // above it approximate overlapping, unresolved modes.
                let area = (p.size / 16.).powi(2).min(1.2);
                [
                    (1.44 * p.head_pitch(0), 124. * area, 0.05),
                    (585. * head, 10., 0.026),
                    (900. * structure, -7.5, 0.026),
                ]
            };
            // The short contact path follows local compliance. At the
            // same film mass it falls with the square of the lug pitch.
            let scale = if self.snare {
                (174. / p.head_pitch(0)).powi(2).clamp(0.30, 1.)
            } else {
                1.
            };
            for (mode, (hz, gain, tail)) in self.contact.iter_mut().zip(bands) {
                mode.params.asymmetry = [0., 0.14];
                mode.configure(hz, tail * loading, gain * scale);
            }
        }
    }

    pub(super) fn configure_port(&mut self, p: Piece, air_hz: f32) {
        self.opening = (p.port / 5.).clamp(0., 1.);
        // A vent adds Helmholtz motion without replacing the short waves
        // inside the shell. Resolve the first axial, axisymmetric radial
        // (J0′ zero) and mixed groups in the kick's unused contact bank.
        let axial = placement::SOUND_SPEED / (2. * p.depth * 0.0254);
        let radial = 3.83171 * placement::SOUND_SPEED / (TAU * p.size * 0.0127);
        let groups = [(axial, 1.), (radial, 0.7), (axial.hypot(radial), 0.65)];
        // Effective pressure gains and losses from the close pair. Limit
        // the extrapolation to very shallow shells and lightly damped heads.
        let time = (0.48 * 1.8 / (1. + 2. * p.damping)).min(0.6);
        // Allow two T60 intervals before discarding residual pressure.
        self.contact_span = (2. * RATE * time) as u32;
        for (mode, (hz, level)) in self.contact.iter_mut().zip(groups) {
            let scale = (axial / hz).min(1.);
            mode.configure(hz, time * scale.sqrt(), 0.32 * level * scale);
        }
        if self.opening == 0. {
            self.port = Resonator::default();
            return;
        }
        // Effective pressure pickup, not another moving head. The vent
        // and resonant head contribute restoring forces. The coefficients
        // below are fitted to paired inside/outside kick captures.
        let hz = air_hz.hypot(p.head_pitch(1) / 1.593);
        let mass =
            PI * (p.size * 0.0127).powi(2) * surface::mass_fraction(KICK, 0) * p.head_mass(KICK, 0);
        self.port
            .configure(hz, 0.12, self.opening / mass.max(0.016));
    }

    pub(super) fn pressure(&mut self, force: f32, loss: f32, inside: bool, local: &mut Pair) {
        let m = &mut self.port;
        if self.opening == 0. {
            return;
        }
        m.y[0] += force / RATE;
        m.step(loss);
        // Different pressure and velocity contributions on either side
        // of the vent produce frequency-dependent phase, even at equal gain.
        let [x, y] = [m.x[0], m.y[0]];
        if inside {
            local[0] += m.params.weight * (0.82 * y - 0.15 * x);
        }
        local[1] = (1. - 0.57 * self.opening) * local[1] + m.params.weight * (1.38 * y + 0.92 * x);
        if x.abs() + y.abs() < 1e-20 {
            m.x[0] = 0.;
            m.y[0] = 0.;
        }
    }

    pub(super) fn beater(&mut self, variant: usize, velocity: f32) {
        // Tip stiffness governs the force pulse. The upper bands radiated
        // by the assembled kick depend on face material as well. Model
        // that separately, with approximate levels and a Q=1 low pass.
        let (hz, gain) = [
            (4250., 0.82),
            (6500., 1.),
            (4600., 0.37),
            (4400., 0.32),
            (4000., 1.),
        ][variant];
        self.face_gain = gain;
        self.coupling *= gain;
        if matches!(variant, 1..=3) {
            self.coupling *= 0.5 + 1.6 * velocity * velocity;
        }
        self.tip.configure(hz, gain, 1.);
    }

    pub(super) fn tom_tip(&mut self, hardness: f32, velocity: f32) {
        // Approximate the upper contact band from isolated tom strikes.
        // A less yielding tip and a faster impact excite shorter waves.
        let hz = (3100. + 2800. * velocity.sqrt()) * (0.70 + 0.30 * hardness).clamp(0.75, 1.18);
        self.tip.configure(hz, 1., 1.55);
    }

    pub(super) fn rimshot(&mut self, strike: [f32; 3], load: f32, flex: f32) {
        self.orient(1., strike[1], RIM_AXIS);
        self.excite(61. * load);
        self.orient(strike[0], strike[1], 0.);
        self.tip.configure(5000. * flex.sqrt(), 1., 1.25);
    }

    pub(super) fn cross_stick(&mut self, strike: [f32; 3], hardness: f32) {
        // The shaft hits the hoop directly. Use the shell bank even
        // though the tip is resting on the head and produces no impact.
        // Finish an interrupted tap at its own orientation. This
        // releases the old contact without clearing the ringing modes.
        self.release_tip();
        self.silence_tip();
        self.orient(strike[0], strike[1], RIM_AXIS);
        self.tip.configure(5350. * hardness.sqrt(), 1., 1.85);
        self.excite(100. * strike[2] * hardness.sqrt());
    }

    pub(super) fn tom_click(&mut self, grain: f32, attack: f32, force: f32, strength: f32) -> f32 {
        self.tip_ring += (attack - self.tip_ring) * self.tip_rate;
        let ring = grain * self.tip_ring;
        // The contact band takes a couple of milliseconds to build.
        // Load the same resonances across rebounds and overlapping strokes.
        let load = force.max(0.);
        let pressure = load / (load + 18. * strength + 0.2);
        let mut drive = attack * (1. + 1.1 * pressure);
        for stage in &mut self.stick_load {
            *stage += 0.047 * (drive - *stage);
            drive = *stage;
        }
        self.scatter = (0.0033 * grain * attack + 0.015 * ring) * self.transfer;
        self.tip.sample(0, grain * drive * 0.34 + ring * 0.31) * self.transfer.powi(2)
    }

    pub(super) fn silence_tip(&mut self) {
        self.stick_load = [0.; 2];
        self.tip_ring = 0.;
        self.tip.texture = [[0.; 2]; 2];
    }

    // A close capsule hears the moving patch before the load spreads
    // over the head. Reject the slow force component already carried by
    // the low modes, including sustained pressure from a buried beater.
    pub(super) fn knock(&mut self, force: f32, ring: f32, click: f32) -> f32 {
        let load = &mut self.stick_load[0];
        *load += (2. * PI * 200. / RATE) * (force - *load);
        if load.abs() < 1e-20 {
            *load = 0.;
        }
        // The close tap already receives the beater through detail.
        // Only add the excess texture local to the contact patch.
        self.beater_focus * (0.012 * self.face_gain * (*load - force) + 6.8 * ring + 0.34 * click)
    }

    pub(super) fn beater_click(&mut self, scatter: f32, low: f32, attack: f32) -> Pair {
        self.exterior += 0.40 * (scatter - self.exterior);
        let rear =
            (0.111 + 0.185 * self.opening) * self.exterior + (0.019 + 0.027 * self.opening) * low;
        let mut click = [
            self.tip.sample(0, 0.30 * low) * attack,
            self.tip.sample(1, rear) * attack,
        ];
        click[1] += (1.45 - 0.65 * self.opening) * self.outside;
        // Odd axial orders have opposite pressure at the far head.
        let [axial, radial, mixed] = &self.contact;
        click[1] += 1.5 * (radial.y[0] - axial.y[0] - mixed.y[0]);
        click
    }

    pub(super) fn place(&mut self, id: usize, [radius, angle, strength]: [f32; 3]) {
        // Near the bearing edge the tip can see a large reaction force
        // despite moving very little film. Use the overlap of the first
        // axisymmetric mode for the head path, plus a weaker hoop path.
        let (_, overlap) = surface::radial(id, 0, radius);
        self.coupling = (0.10 + 1.18 * overlap.powi(2)).min(1.);
        // The contact groups already receive the stick force.
        // Add a weaker dependence on stroke speed than at the tip.
        if (2..=4).contains(&id) {
            self.coupling *= (2. * strength).powf(0.75);
        } else if id == TIMP {
            // Felt compresses as speed rises. More of the short
            // contact pulse reaches the kettle on loud strokes.
            self.coupling *= 2.5 * strength.powi(4);
        }
        self.orient(radius, angle, 0.);
        if id == KICK {
            let radial = libm::j0(3.83171 * radius as f64) as f32;
            for mode in &mut self.contact[1..] {
                mode.tip = [radial, 0.];
            }
        }
    }

    fn orient(&mut self, radius: f32, angle: f32, axis: f32) {
        // Rotate the incoming impulse only. Moving the next strike
        // cannot turn the existing vibration or the receiver with it.
        let phase_per_hz = self.impact_phase * radius * angle.sin();
        let orient = |hz: f32, travel: f32| {
            let (sin, cos) = (hz * phase_per_hz * travel + axis).sin_cos();
            [cos, sin]
        };
        for (i, hz) in self.hz.iter().enumerate() {
            self.direction.set(i, orient(*hz, 1.));
        }
        // The low contact bands vary less between matched strokes
        // than the short-wavelength shell groups.
        for mode in &mut self.contact {
            mode.tip = orient(mode.params.hz, 0.45);
        }
    }

    pub(super) fn rest(&mut self) {
        self.port.x = [0.; 2];
        self.port.y = [0.; 2];
        self.active = 0;
        self.contact_left = 0;
        self.scatter = 0.;
        self.compression = 0.;
        self.peak = 0.;
        self.silence_tip();
        if let Some(path) = &mut self.kettle_path {
            path.clear();
        }
        self.x.clear(GROUPS);
        self.y.clear(GROUPS);
        for mode in &mut self.contact {
            mode.x = [0.; 2];
            mode.y = [0.; 2];
        }
    }

    // The two lowest structural clusters move the head and hoop together.
    // Estimate their shared loss into the strainer with a 50 g effective
    // mass. Apply once to fresh rotations, never to the ringing state.
    pub(super) fn load_strainer(&mut self, drag: f32) {
        let retention = 1. / (1. + drag / 0.050);
        for k in 0..6 {
            self.phase.sin[k] *= retention;
            self.phase.cos[k] *= retention;
        }
    }

    fn excite(&mut self, force: f32) {
        for i in 0..GROUPS {
            self.y
                .add(i, self.weight[i] * force, self.direction.pair(i));
        }
        self.active = RATE as u32 * 2;
    }

    fn release_tip(&mut self) {
        if self.peak > 0. {
            self.excite(self.peak.min(300.) * self.coupling * (1. - self.compression));
            if self.snare {
                self.compression = 1.;
            }
        }
        self.peak = 0.;
    }

    pub(super) fn sample(&mut self, force: f32, loss: f32) -> f32 {
        // The Hertz tangent stiffness rises with the cube root of force.
        // Estimate a weaker dependence for the radiated component.
        // Centre the bounded gain on a typical first compression peak.
        let force = if self.snare && force > 0. {
            force * (1. + 0.38 * (force - 33.) / (force + 33.))
        } else {
            force
        };
        // A flexing stick can briefly lose contact at peak pressure.
        // Let the effective contact patch recover during flight (estimated
        // 0.6 ms time constant). One free sample is not a fresh stroke.
        if force == 0. && self.compression > 0. {
            self.compression *= 0.965;
            if self.compression < 1e-5 {
                self.compression = 0.;
            }
        }
        // The compression peak drives a short impulse. A second contact
        // adds to the running bank, including each bounce of a press roll.
        if self.peak > force {
            self.release_tip();
            // Ignore force fluctuations until the tip actually lifts.
            self.peak = -1.;
        }
        if force == 0. || self.peak >= 0. {
            self.peak = force;
        }
        self.outside = 0.;
        let mut sum = self.contact_motion(force, loss);
        if self.active == 0 {
            return sum;
        }
        self.active -= 1;
        // The other axis of each pair radiates through the far head.
        [sum, self.outside] = self.phase.ring(&mut self.x, &mut self.y, loss, [sum, 0.]);
        if self.active == 0 {
            self.rest();
        }
        sum
    }

    // Integrate the reaction force through release. Two strokes with
    // the same peak but different contact times excite different modes.
    fn contact_motion(&mut self, force: f32, loss: f32) -> f32 {
        if force > 0. && self.contact[0].params.weight != 0. {
            self.contact_left = self.contact_span;
        }
        if self.contact_left == 0 {
            return 0.;
        }
        self.contact_left -= 1;
        let impulse = force * self.coupling / RATE;
        // Diffuse contact has less coherent area than a single
        // compression. It cannot trigger another impact or extend it.
        let scatter = std::mem::take(&mut self.scatter);
        let mut velocity = 0.;
        for (mode, spread) in self.contact.iter_mut().zip([15., 10., -7.5]) {
            let drive = mode.params.weight * impulse + spread * scatter;
            mode.y[0] += drive * mode.tip[0];
            mode.y[1] += drive * mode.tip[1];
            mode.step(loss);
            velocity += mode.y[0];
            if self.contact_left == 0 {
                mode.x = [0.; 2];
                mode.y = [0.; 2];
            }
        }
        velocity
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kettle_air_bands_track_depth_and_retune_without_clearing_motion() {
        let mut p = Kit::default().pieces[TIMP];
        let mut body = Body::default();
        body.configure(TIMP, p);
        body.place(TIMP, [0.66, 0., 0.73]);
        body.sample(45., 1.);
        body.sample(0., 1.);
        let prior = body.hz;
        let mut shallow = Body::default();
        p.depth *= 0.7;
        shallow.configure(TIMP, p);
        body.retune(&shallow);
        assert_eq!(body.hz, shallow.hz);
        assert_eq!(body.hz[0], prior[0]);
        assert!(body.hz[1] > prior[1]);
        assert!((0..480).map(|_| body.sample(0., 1.).powi(2)).sum::<f32>() > 0.001);
    }

    #[test]
    fn kettle_spreads_pressure_across_strokes_without_adding_energy() {
        let p = Kit::default().pieces[TIMP];
        let mut body = Body::default();
        body.configure(TIMP, p);
        let mut response = body.scatter_kettle(1.).powi(2);
        assert!(response < 0.02);
        body.place(TIMP, [0.5, 0., 0.45]);
        for _ in 0..8000 {
            response += body.scatter_kettle(0.).powi(2);
        }
        assert!((response - 1.).abs() < 0.0001, "{response}");
        body.scatter_kettle(1.);
        body.rest();
        assert!((0..512).all(|_| body.scatter_kettle(0.) == 0.));
    }

    #[test]
    fn releasing_the_strainer_unloads_the_lower_structural_pairs() {
        let mut p = Kit::default().pieces[SNARE];
        let mut voice = Voice::new(SNARE, p);
        let decay = |v: &Voice, k: usize| {
            let phase = &v.body.as_ref().unwrap().phase;
            phase.cos[k].hypot(phase.sin[k])
        };
        let loaded = decay(&voice, 0);
        voice.configure(p);
        assert_eq!(decay(&voice, 0), loaded);
        let overtone = decay(&voice, 6);
        p.released = true;
        let mut open = Voice::new(SNARE, p);
        voice.retune(&mut open, p);
        assert!(decay(&voice, 0) > loaded);
        assert_eq!(decay(&voice, 0), decay(&open, 0));
        assert_eq!(decay(&voice, 6), overtone);
    }

    #[test]
    fn brief_snare_lift_does_not_trigger_a_second_full_shell_impulse() {
        let mut body = Body::default();
        body.configure(SNARE, Kit::default().pieces[SNARE]);
        body.place(SNARE, [0.25, 0., 0.72]);
        body.sample(50., 1.);
        body.sample(0., 1.);
        let response = |gap| {
            let mut struck = body.clone();
            for _ in 0..gap {
                struck.sample(0., 1.);
            }
            let mut ringing = struck.clone();
            struck.sample(50., 1.);
            struck.sample(0., 1.);
            for _ in 0..2 {
                ringing.sample(0., 1.);
            }
            (struck.y.first[0] - ringing.y.first[0]).abs()
        };
        let full = response(480);
        assert!(response(1) < 0.1 * full);
        assert!((0.5..0.8).contains(&(response(28) / full)));
        assert!(response(160) > 0.99 * full);
    }

    #[test]
    fn tip_pressure_after_the_peak_changes_the_ring_without_a_second_impact() {
        for id in [SNARE, 2, 4] {
            let mut short = Body::default();
            short.configure(id, Kit::default().pieces[id]);
            short.place(id, [0.3, 0., 0.5]);
            short.sample(70., 1.);
            let mut long = short.clone();
            for _ in 0..32 {
                short.sample(0., 1.);
                long.sample(35., 1.);
            }
            assert_eq!(short.x.pair(0), long.x.pair(0));
            assert!((short.sample(0., 1.) - long.sample(0., 1.)).abs() > 0.01);
            long.rest();
            assert_eq!(long.sample(0., 1.), 0.);
        }
    }

    #[test]
    fn tom_tip_pressure_builds_before_the_bright_peak_and_stops_on_choke() {
        let response = |hardness, velocity, hz: f32, force| {
            let mut body = Body::default();
            body.configure(2, Kit::default().pieces[2]);
            body.tom_tip(hardness, velocity);
            let mut power = [0.; 4];
            for n in 0..192 {
                let grain = (TAU * hz * n as f32 / RATE).sin();
                let attack = (-(n as f32) / (RATE * 0.0044)).exp();
                power[n / 48] += body.tom_click(grain, attack, force, velocity).powi(2);
            }
            body.silence_tip();
            assert_eq!(body.tom_click(1., 0., 0., velocity), 0.);
            power
        };
        let wood = response(1., 0.8, 5000., 35.);
        assert!(wood[2] > wood[0] * 3.);
        assert!(wood[2] > response(1., 0.8, 5000., 0.)[2] * 2.);
        assert!(wood[2] > response(1., 0.8, 11000., 35.)[2] * 10.);
        assert!(wood[2] > response(0.25, 0.1, 5000., 35.)[2] * 2.);
    }

    #[test]
    fn tom_contact_follows_batter_pitch_and_scatters_only_once() {
        let mut p = Kit::default().pieces[3];
        let mut body = Body::default();
        p.edge[0] = 165.;
        body.configure(3, p);
        let low = body.contact[0].params.hz;
        let gain = body.transfer;
        p.edge[0] = 250.;
        body.configure(3, p);
        assert!(body.contact[0].params.hz > 1.45 * low);
        assert!(body.transfer.powi(2) < 0.6 * gain.powi(2));
        body.place(3, [0.28, 0., 0.75]);
        body.sample(50., 1.);
        let mut quiet = body.clone();
        body.scatter = 0.02;
        assert_ne!(body.sample(0., 1.), quiet.sample(0., 1.));
        assert_eq!(body.scatter, 0.);
        assert_eq!(body.contact_left, quiet.contact_left);
        assert_eq!(body.y.pair(0), quiet.y.pair(0));
    }

    #[test]
    fn placement_rotates_the_next_stroke_without_moving_the_previous_one() {
        for id in [SNARE, 2, 4] {
            let p = Kit::default().pieces[id];
            let mut body = Body::default();
            body.configure(id, p);
            body.place(id, [0.34, 0., 0.5]);
            body.sample(70., 1.);
            body.sample(0., 1.);
            let mut second = body.clone();
            second.place(id, [0.34, 0.23, 0.5]);
            second.configure(id, p);
            for i in 0..GROUPS {
                assert!((second.direction.norm_squared(i) - 1.).abs() < 1e-5);
            }
            for mode in &second.contact {
                assert!((dot(mode.tip, mode.tip) - 1.).abs() < 1e-5);
            }
            for _ in 0..64 {
                assert_eq!(body.sample(0., 1.), second.sample(0., 1.));
            }
            assert_ne!(body.sample(70., 1.), second.sample(70., 1.));
            body.sample(0., 1.);
            second.sample(0., 1.);
            assert_ne!(body.y.pair(0), second.y.pair(0));
        }
    }

    #[test]
    fn local_beater_pressure_follows_the_patch_and_rejects_static_load() {
        let mut p = Kit::default().pieces[KICK];
        p.radial = 0.48;
        p.angle = 0.;
        p.azimuth = 90.;
        let strike = [p.radial, PI * 0.5, 0.76];
        let near = surface::beater_pickup(p, p.into(), strike);
        p.azimuth = -90.;
        assert!(near > 3. * surface::beater_pickup(p, p.into(), strike));
        p.azimuth = 90.;
        p.inside = Some(0.55);
        assert!(near > 6. * surface::beater_pickup(p, p.close_mic().into(), strike));

        let mut body = Body {
            beater_focus: near,
            ..Default::default()
        };
        body.beater(0, strike[2]);
        assert!(body.knock(20., 0., 0.) < -0.2);
        for _ in 0..960 {
            body.knock(20., 0., 0.);
        }
        assert!(body.knock(20., 0., 0.).abs() < 1e-5);
        body.rest();
        assert_eq!(body.knock(0., 0., 0.), 0.);
    }

    #[test]
    fn kick_tips_attenuate_the_top_octave_on_both_mics() {
        for variant in 0..5 {
            let [click, treble] = [4000., 10000.].map(|hz| {
                let mut body = Body::default();
                body.beater(variant, 0.73);
                let mut power = [0.; 2];
                for n in 0..480 {
                    let x = (TAU * hz * n as f32 / RATE).sin();
                    let [inside, outside] = body.beater_click(x, x, 1.);
                    power[0] += inside * inside;
                    power[1] += outside * outside;
                }
                power
            });
            for (low, high) in click.into_iter().zip(treble) {
                assert!(high > 0. && high < 0.2 * low, "{variant}: {high} / {low}");
            }
        }
    }

    #[test]
    fn vented_kick_air_tracks_geometry_and_strike_without_restarting() {
        let mut p = Kit::default().pieces[KICK];
        let mut shell = Body::default();
        shell.configure(KICK, p);
        shell.configure_port(p, 42.);
        let [axial, radial, mixed] = shell.contact.map(|m| m.params.hz);
        assert!((axial * (2. * p.shell_cm() / 100.) - placement::SOUND_SPEED).abs() < 0.001);
        assert_eq!(mixed, axial.hypot(radial));
        shell.place(KICK, [2.40483 / 3.83171, 0., 0.6]);
        shell.sample(60., 1.);
        assert!(shell.contact[0].y[0] > 0.);
        assert!(shell.contact[1].y[0].abs() < 1e-8);
        let vibrating = shell.contact[0].y;
        shell.place(KICK, [0.91, 0., 0.6]);
        assert_eq!(shell.contact[0].y, vibrating);
        assert!(shell.contact[1].tip[0] < 0.);
        p.depth *= 0.5;
        shell.configure_port(p, 51.);
        assert_eq!(shell.contact[0].params.hz, 2. * axial);
        assert_eq!(shell.contact[1].params.hz, radial);
        p.port = 0.;
        shell.configure_port(p, 0.);
        assert_eq!(shell.contact[0].y, vibrating);
        assert!(shell.contact.iter().all(|m| m.params.weight > 0.));
        assert_eq!(shell.port.params.weight, 0.);
        shell.rest();
        assert_eq!(shell.sample(0., 1.), 0.);
    }

    #[test]
    fn port_tracks_impulses_and_resets_when_the_opening_is_closed() {
        let mut p = Kit::default().pieces[KICK];
        let mut shell = Body::default();
        p.port = 5.;
        shell.configure_port(p, 42.);
        let mut pair = [0.; 2];
        shell.pressure(60., 1., true, &mut pair);
        assert!(pair[1] > pair[0] && pair[0] > 0.);
        let mut outside = shell.clone();
        let mut far_only = [0.; 2];
        let mut second = [0.; 2];
        outside.pressure(0., 1., false, &mut far_only);
        shell.pressure(0., 1., true, &mut second);
        assert_eq!(far_only, [0., second[1]]);
        assert!(second[0] > 0.);
        p.port = 0.;
        shell.configure_port(p, 0.);
        let mut dry = [0.31, -0.5];
        shell.pressure(60., 1., true, &mut dry);
        assert_eq!(dry, [0.31, -0.5]);
        p.port = 5.;
        shell.configure_port(p, 42.);
        let mut silent = [0.; 2];
        shell.pressure(0., 1., true, &mut silent);
        assert_eq!(silent, [0.; 2]);
        outside.rest();
        outside.pressure(0., 1., true, &mut silent);
        assert_eq!(silent, [0.; 2]);
    }

    #[test]
    fn upper_modes_keep_ringing_between_impacts_and_stop_at_rest() {
        let mut body = Body::default();
        body.configure(KICK, Kit::default().pieces[KICK]);
        body.place(KICK, [0.1, 0., 0.5]);
        assert_eq!(body.sample(60., 1.), 0.);
        body.sample(55., 1.);
        let mut free = body.clone();
        for f in [52., 57., 53., 0.] {
            assert_eq!(body.sample(f, 1.), free.sample(0., 1.));
        }
        body.sample(60., 1.);
        free.sample(0., 1.);
        let mut new_hit = Body::default();
        new_hit.configure(KICK, Kit::default().pieces[KICK]);
        new_hit.place(KICK, [0.1, 0., 0.5]);
        new_hit.sample(60., 1.);
        for _ in 0..256 {
            let expected = free.sample(0., 1.) + new_hit.sample(0., 1.);
            assert!((body.sample(0., 1.) - expected).abs() < 1e-5);
        }
        body.rest();
        assert_eq!(body.sample(0., 1.), 0.);
    }

    fn upper_energy(id: usize, piece: Piece, radius: f32, velocity: f32, start: usize) -> f32 {
        let mut voice = Voice::new(id, piece);
        voice.hit(piece, radius, velocity, 0.);
        for _ in 0..start {
            voice.frame(piece, 0.);
        }
        let mut body = voice.body.unwrap();
        (0..2400).map(|_| body.sample(0., 1.).powi(2)).sum()
    }

    #[test]
    fn unwired_drums_retain_short_bright_modes_that_respond_to_damping() {
        for id in 0..HAT {
            let mut piece = Kit::default().pieces[id];
            piece.wires = 0;
            let [open, damped] = [0.12, 0.82].map(|damping| {
                piece.damping = damping;
                upper_energy(id, piece, 0.27, 0.73, 4800)
            });
            assert!(open > 1e-7 && open > damped * 3., "{id}: {open} {damped}");
        }
    }

    #[test]
    fn larger_edge_forces_do_not_overdrive_the_upper_resonances() {
        let piece = Kit::default().pieces[SNARE];
        let [center, outer] = [0.3, 0.7].map(|r| upper_energy(SNARE, piece, r, 1., 1440));
        assert!(
            outer > center * 0.025 && outer < center,
            "{outer} / {center}"
        );
    }
}
