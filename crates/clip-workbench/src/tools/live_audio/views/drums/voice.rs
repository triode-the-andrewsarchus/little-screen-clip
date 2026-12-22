//! Reduced-order instrument model. Mode positions start from membrane or
//! plate families. Loading, contact losses and shell colour are estimates.
//! A strike adds momentum to the live bank; it never restarts a sample.
mod body;
mod brush;
mod gel;
mod hands;
mod percussion;
mod pickup;
mod plate;
pub(super) mod pressure;
pub(super) use pickup::Projection;
mod tuning;
mod wires;
use super::surface::construction::Solution;
use super::{
    model::*,
    surface::{self, Field, HEAD_PARTS, PARTS, Pair, Stick, dot},
};
use little_clip_core::audio::modal::{Axes, Bank, Rotation};
use std::f32::consts::{PI, TAU};
use std::sync::Arc;
pub use wires::Positions;
type Motion = Bank<PARTS>;

pub const RATE: f32 = super::super::stereo::RATE as f32;
// Head radiation at the microphone. Calibrated with a lossy kick face.
const KICK_RESPONSE: f32 = 1.;
// Fitted shell frequency and colour relative to maple, in SHELLS order.
const SHELL_FACTOR: [f32; SHELLS.len()] = [1., 1.11, 0.85, 1.18, 1.69, 1.42];
// A lateral blow drives mostly the second axis of the split modes.
// Fitted to the buildup of the first few ms in cross-stick recordings.
const RIM_AXIS: f32 = 1.21;
// Two stand modes and the air pulse between the plates.
const PEDAL_RESONANCES: usize = 3;

// Four short Schroeder allpasses for unresolved propagation paths
// inside a drum and out to the microphones.
#[derive(Clone)]
pub(super) struct Scatter<const LEN: usize = 32> {
    pub(super) history: [[f32; LEN]; 4],
    pub(super) gain: f32,
    pub(super) wet: f32,
    pub(super) delays: [usize; 4],
}
impl<const LEN: usize> Default for Scatter<LEN> {
    fn default() -> Self {
        Self {
            history: [[0.; LEN]; 4],
            gain: 0.,
            wet: 0.,
            delays: [0; 4],
        }
    }
}

impl<const LEN: usize> Scatter<LEN> {
    pub(super) fn clear(&mut self) {
        self.history.fill([0.; LEN]);
    }

    pub(super) fn phase(&mut self, input: f32, pos: usize) -> f32 {
        if self.wet == 0. {
            return input;
        }
        let mut sample = input;
        for (buf, lag) in self.history.iter_mut().zip(self.delays) {
            let prev = buf[pos.wrapping_sub(lag) % LEN];
            let next = self.gain * sample + prev;
            buf[pos % LEN] = sample - self.gain * next;
            sample = next;
        }
        input + self.wet * (sample - input)
    }
}
const TOM_RESPONSE: f32 = 1.55;

#[derive(Default, Clone, Copy)]
struct Mode {
    strip_drag: Pair,
    participation: f32,
    // Fraction of modal restoring energy stored in tensioned film.
    // Distinct from displacement at the batter and underside pickups.
    film: f32,
    strain_loss: f32,
    underside: f32,
    asymmetry: Pair,
    hz: f32,
    loss: f32,
    weight: f32,
}

fn auxiliary(id: usize, k: usize) -> bool {
    matches!(k, 10 | 11) || (!matches!(id, TIMP | SNARE | KICK) && (12..=13).contains(&k))
}

impl Mode {
    fn configure(&mut self, hz: f32, t60: f32, weight: f32) {
        self.hz = hz.clamp(18., 19000.);
        self.participation = 1.;
        self.film = 0.;
        self.weight = if hz < 19500. { weight } else { 0. };
        self.loss = Self::loss(t60);
    }
    fn loss(t60: f32) -> f32 {
        (-6.908 / (RATE * t60.max(0.015))).exp()
    }
    fn membrane(&mut self, hz: f32, t60: f32, weight: f32) {
        self.configure(hz, t60, weight);
        self.film = 1.;
    }

    // x is angular frequency times displacement. Average the potential
    // portion over a cycle so the control rate cannot alias upper modes
    // into low-frequency pitch modulation.
    fn strain_energy(&self, bank: &Motion, k: usize) -> f32 {
        0.5 * self.film * bank.motion_squared(k) / bank.inverse_mass[k].max(1.)
    }

    fn retuned(&self, glide: f32, plate: bool) -> Rotation {
        // For a fractional increase in tension dT/T = (1+glide)^2 - 1,
        // only the membrane stiffness changes. Plate stiffening is an
        // independent, impact-dependent effect.
        let scale = if plate || self.film == 1. {
            1. + glide
        } else {
            (1. + self.film * glide * (2. + glide)).sqrt()
        };
        if self.strain_loss == 0. {
            return self.rotation(scale);
        }
        // Excess drag under stretch is a rate. Apply it continuously
        // between control ticks, without steps in displacement or velocity.
        let loss = self.loss / (1. + self.strain_loss * glide / RATE);
        Rotation::new(TAU * self.hz * scale / RATE, loss, self.asymmetry)
    }

    fn head_radiation(
        &mut self,
        id: usize,
        k: usize,
        p: &Piece,
        area: f32,
        load: f32,
    ) -> (f32, f32) {
        self.asymmetry = surface::split(id, k, p, self.participation);
        if self.hz <= 0. {
            return (0., 1.);
        }
        let mass = area * p.head_mass(id, 0) * surface::mass_fraction(id, k);
        let inverse_mass = 1. / mass.max(0.0004);
        // Displacement falls as 1/omega for the same momentum.
        let response = match id {
            TIMP => match k {
                // Radiating gains of the preferred family. The short
                // in-phase copy (12) must not drown out the sustained
                // principal tone or double the leading pressure step.
                0..=4 => [3.8, 0.26, 1., 2.1, 4.][k],
                5 => 0.65,
                6..=9 => 2.4,
                12 => 0.07,
                _ => 1.,
            },
            // Inward motion sends a rarefaction toward the batter mic.
            // The higher modes retain their fitted mixed polarities.
            SNARE if matches!(k, 0 | 1 | 12) => -1.1,
            SNARE => 1.1,
            // On larger two-head drums the translating fundamental
            // radiates less strongly than the higher contact groups.
            2..=4 if k == 0 && p.two_heads(id) => TOM_RESPONSE * (12. / p.size).clamp(0.7, 1.),
            2..=4 => TOM_RESPONSE,
            KICK => KICK_RESPONSE,
            TAIKO => 0.14,
            _ => 3.15,
        };
        // Shell and air resonances receive their weight in head_hit.
        let radiation = if auxiliary(id, k) {
            1.
        } else {
            response * mass / load * (p.pitch(id) / self.hz).min(1.) * self.weight
        };
        (inverse_mass, radiation)
    }

    // Stationary pillow against the lower part of one or both heads.
    // Average the squared mode over a broad patch. Non-axisymmetric
    // modes also average sin² or cos² over the contact arc. Resistance
    // dissipates energy proportional to local normal velocity squared.
    fn muffle(&mut self, k: usize, p: &Piece, inverse_mass: f32) {
        self.strip_drag = [0.; 2];
        if self.film == 0. {
            return;
        }
        let motion = [self.participation.powi(2), self.underside.powi(2)];
        if p.felt.active() {
            let load = dot(motion, p.felt.heads.map(f32::from));
            // Felt follows slow excursions more readily than short waves.
            // Fit the loss per area to the bass note and the much stronger
            // loss in the 110–190 Hz ring of a single-ply resonant head.
            let f2 = (self.hz / 68.).powi(2);
            let resistance = 15. * (1. + f2) / (1. + f2 / 12.);
            let drag = -resistance * load * inverse_mass / RATE;
            self.strip_drag =
                surface::strip_overlap(p.felt, p.size, k).map(|area| 1. - (drag * area).exp());
        }
        if p.liner == [0.; 2] {
            return;
        }
        let resistance = dot(motion, p.liner);
        let [(order, a), (_, b), (_, c)] = [0.50, 0.67, 0.84].map(|r| surface::radial(KICK, k, r));
        let overlap = (a * a + b * b + c * c) / if order == 0 { 3. } else { 6. };
        let rate = 0.5 * inverse_mass * overlap * resistance;
        self.loss *= (-rate / RATE).exp();
    }

    fn rotation(&self, scale: f32) -> Rotation {
        Rotation::new(TAU * self.hz * scale / RATE, self.loss, self.asymmetry)
    }
}

// Short independent banks (stick, shell, hoop and wash filters) have no
// spatial pickup or distributed contact. They use the same phase update.
#[derive(Clone, Copy, Default)]
struct Resonator {
    params: Mode,
    x: Pair,
    y: Pair,
    tip: Pair,
    phase: Rotation,
}
impl Resonator {
    fn configure(&mut self, hz: f32, t60: f32, weight: f32) {
        self.params.configure(hz, t60, weight);
        self.phase = self.params.rotation(1.);
    }

    fn impulse(&mut self, force: f32) {
        self.y[0] = (self.y[0] + self.params.weight * force).clamp(-1.5, 1.5);
    }

    fn step(&mut self, loss: f32) {
        (self.x, self.y) = self.phase.advance(self.x, self.y, loss);
    }
}

#[derive(Clone)]
pub struct Voice {
    modes: [Mode; PARTS],
    bank: Motion,
    emission: [pickup::Emission; PARTS],
    listener: placement::Footprint,
    hands: Box<hands::Pool>,
    hoop: [Resonator; 5],
    pub(super) cross_stick: bool,
    body: Option<Box<body::Body>>,
    brush: brush::Brush,
    rub: Option<Box<percussion::friction::Rub>>,
    soft_impact: Option<Box<percussion::Impact>>,
    sweeper: Option<Box<brush::Sweeper>>,
    pads: Box<[gel::Pad; 2]>,
    wash: plate::Wash,
    aperture: Option<Box<plate::Aperture>>,
    pub(super) construction: Option<Arc<Solution>>,
    pub grip: plate::Grip,
    rim_contact: plate::RimContact,
    count: usize,
    moving: usize,
    id: usize,
    noise: u32,
    attack: f32,
    attack_decay: f32,
    glide: f32,
    filtered_note: f32,
    dipole: [f32; 3],
    kick_load: f32,
    dipole_load: f32,
    age: u32,
    // Wrapping control clock for every active sample. Unlike strike age,
    // this advances for passive receivers and is never reset by a flam.
    control_clock: u8,
    ring: f32,
    rasp: f32,
    bed: Option<Box<wires::Bed>>,
    low: f32,
    head_tip: body::Tip,
    filtered: [f32; 2],
    contact: f32,
    pub local: Pair,
    pub under_detail: f32,
    pub wire_pressure: f32,
    pub bow_onset: f32,
    pub(super) kick_overtones: f32,
    pub strike: [f32; 3],
    pub patch: f32,
    pub shoulder: bool,
    pub serial: u32,
    pub pedal_rim: Option<u16>,

    pub force: f32,
}
impl Voice {
    #[cfg(test)]
    pub fn new(slot: usize, p: Piece) -> Self {
        Self::built(slot, p, None)
    }

    pub fn built(slot: usize, p: Piece, construction: Option<Arc<Solution>>) -> Self {
        Self::placed(slot, p, construction, placement::Footprint::pair(p))
    }

    pub(super) fn placed(
        slot: usize,
        p: Piece,
        construction: Option<Arc<Solution>>,
        spots: [placement::Footprint; 2],
    ) -> Self {
        let id = p.role(slot);
        let mut v = Self {
            modes: [Mode::default(); PARTS],
            bank: Motion::default(),
            emission: [pickup::Emission::default(); PARTS],
            listener: spots[0],
            hands: Box::default(),
            hoop: [Resonator::default(); 5],
            cross_stick: false,
            body: (id < HAT || id == TIMP).then(Box::default),
            brush: Default::default(),
            rub: None,
            soft_impact: None,
            sweeper: (id == SNARE).then(Box::default),
            pads: Box::default(),
            wash: plate::Wash::new(id),
            aperture: (id == HAT).then(|| Box::new(plate::Aperture::new())),
            construction,
            grip: Default::default(),
            rim_contact: Default::default(),
            count: 0,
            moving: 0,
            id,
            noise: 7361 + slot as u32,
            attack: 0.,
            attack_decay: 0.,
            glide: 0.,
            filtered_note: 0.,
            dipole: [0.; 3],
            kick_load: 0.,
            dipole_load: 0.,
            // Only a direct strike starts the stick and wire attack envelopes.
            age: u32::MAX,
            control_clock: 0,
            ring: 0.,
            rasp: 0.,
            bed: (id == SNARE).then(Box::default),
            low: 0.,
            head_tip: Default::default(),
            filtered: [0.; 2],
            contact: 0.,
            local: [0.; 2],
            under_detail: 0.,
            wire_pressure: 0.,
            bow_onset: 0.,
            kick_overtones: 0.,
            serial: 0,
            pedal_rim: None,

            strike: [0.; 3],
            patch: 0.,
            shoulder: false,
            force: 0.,
        };
        if let Some(b) = p.build {
            v.prepare_extra(p, b, spots);
        } else {
            v.configure_at(p, spots);
        }
        v
    }
    fn reset_mode(&mut self, k: usize) {
        self.modes[k] = Mode::default();
        self.bank.x.set(k, [0.; 2]);
        self.bank.y.set(k, [0.; 2]);
        for h in &mut self.hands.points {
            h.tip.set(k, [0.; 2]);
        }
    }
    #[cfg(test)]
    fn install(&mut self, solution: Option<Arc<Solution>>, p: Piece) {
        // Isolated reset fixture. Live changes use sound::exchange.
        self.retire();
        self.construction = solution;
        self.configure(p);
    }

    fn metal_point(&self, p: Piece, r: f32, a: f32) -> (f32, f32) {
        match &self.construction {
            Some(s) => s.top.sheet.nearest(r, a),
            None => nearest_metal(p.holes, r, a),
        }
    }

    #[cfg(test)]
    pub fn configure(&mut self, p: Piece) {
        self.configure_at(p, placement::Footprint::pair(p));
    }

    fn configure_at(&mut self, p: Piece, spots: [placement::Footprint; 2]) {
        if metal(self.id) {
            self.cymbal(p);
        } else {
            self.drum(p);
            if self.id != TIMP {
                for k in self.count..15 {
                    self.reset_mode(k);
                }
                self.count = HEAD_PARTS;
                for k in 15..self.count {
                    let ratio = surface::ratio(k - 5);
                    // The thick hide carries a much stronger and longer-lived
                    // group of upper partials than a light kit head.
                    let (time, gain) = if self.id == TAIKO {
                        (1. + 0.12 * (ratio - 1.), 6.0)
                    } else {
                        (ratio, 0.52 / ratio)
                    };
                    self.modes[k].membrane(p.pitch(self.id) * ratio, p.decay(self.id) / time, gain);
                }
            }
        }
        let wire_drag = self.bed.as_mut().map_or(0., |bed| bed.configure(p));
        if let Some(body) = &mut self.body {
            body.configure(self.id, p);
            if self.id == KICK {
                body.configure_port(p, self.modes[11].hz);
            } else if wire_drag > 0. {
                body.load_strainer(wire_drag);
            }
        }
        self.configure_radiation(p, wire_drag);
        self.aim(
            p,
            &Projection::prepare(self.id, None, spots, self.construction.as_deref()),
        );
        for (pad, gel) in self.pads.iter_mut().zip(p.gels) {
            pad.configure(
                self.id,
                p.size,
                gel,
                &self.modes[..self.count],
                &self.bank,
                self.construction.as_deref(),
            );
        }
    }
    fn configure_radiation(&mut self, p: Piece, wire_drag: f32) {
        let area = PI * (p.size * 0.0127).powi(2);
        let load = 0.016 + 0.06 * area;
        let double = p.two_heads(self.id);
        let ratio = if double {
            (p.head_mass(self.id, 0) / p.head_mass(self.id, 1)).sqrt()
        } else {
            1.
        };
        let corner = if self.id == KICK {
            placement::SOUND_SPEED / (TAU * p.size * 0.0127)
        } else {
            0.
        };
        let lower = self.modes[0].participation;
        let upper = self.modes[14].participation;
        let batter = self.modes[1].participation;
        let resonant = self.modes[12].participation;

        for (k, m) in self.modes[..self.count].iter_mut().enumerate() {
            if !metal(self.id) {
                (self.bank.inverse_mass[k], self.bank.radiation[k]) =
                    m.head_radiation(self.id, k, &p, area, load);
            }
            m.underside = match (double, k) {
                (true, 0) => ratio * upper,
                (true, 14) => -ratio * lower,
                (true, 1) if matches!(self.id, SNARE | KICK) => ratio * resonant,
                (true, 12) if matches!(self.id, SNARE | KICK) => -ratio * batter,
                (true, _) => 0.32,
                _ => 1.,
            };
            // Both branches share the same radial profile. The loss
            // follows kinetic energy on the snare side, independent
            // of polarity or the position of the bottom microphone.
            if wire_drag > 0. && matches!(k, 0 | 14) {
                m.loss /= 1. + wire_drag * m.underside.powi(2) * self.bank.inverse_mass[k];
            }
            // The projection of each mode is fixed until the next edit.
            let bottom = self.bank.radiation[k] * m.underside;
            self.bank.radiation[k] *= m.participation;
            self.emission[k] = pickup::Emission {
                front: self.bank.radiation[k],
                back: bottom,
                ring: [0.; 2],
            };
            if self.id == KICK {
                // Distant listeners hear cancellation between opposite
                // lobes of both dipoles. Keep local pickup independent.
                if matches!(k, 1 | 12) {
                    self.bank.radiation[k] /= 1_f32.hypot(corner / m.hz);
                }
                m.muffle(k, &p, self.bank.inverse_mass[k]);
            }
            self.bank
                .phase
                .set(k, m.retuned(self.glide, metal(self.id)));
        }
        self.configure_ring_pressure(&p, area, load, ratio, corner);
    }

    // Add the spatial mean only after both local patches are resolved.
    fn configure_ring_pressure(
        &mut self,
        p: &Piece,
        area: f32,
        load: f32,
        ratio: f32,
        corner: f32,
    ) {
        let response = match self.id {
            KICK => KICK_RESPONSE,
            // Like the snare fundamental, inward motion of a ring
            // sends a rarefaction towards the batter microphone.
            SNARE => -0.65,
            2..=4 => TOM_RESPONSE,
            _ => return,
        };
        // A close capsule also hears the net air displaced by the
        // concentric rings, even when it sits over a nodal circle.
        // Use the fundamental's pickup pattern for that broad field.
        let patch = self.body.as_ref().map_or(1., |b| b.transfer.powi(2));
        let scale = response * area * p.head_mass(self.id, 0) / load * patch;
        // The kick's broad pressure field rises with frequency below
        // ka ≈ 1. Apply the absolute one-pole magnitude, as at far-field
        // emission. Normalizing to the much lower note gave every ring
        // extra gain as the drum was tuned down.
        for (k, m) in self.modes[..self.count].iter().enumerate() {
            let gain = scale * surface::ring_mean(self.id, k);
            if gain == 0. {
                continue;
            }
            self.bank.radiation[k] += gain;
            let pressure = gain / 1_f32.hypot(corner / m.hz);
            // The broad cavity pressure acts on both heads. The local
            // patch attenuation is inappropriate for this shared load.
            let transfer = if self.id == KICK { ratio } else { m.underside };
            self.emission[k].ring = [pressure, pressure * transfer];
        }
    }
    fn kettle_ratios(p: Piece, pitch: f32) -> [f32; 10] {
        // Christian et al. (1984), first preferred family at 0.14 m³
        // and half volume. Scale shape by depth relative to radius.
        let shallow = (0.62 * p.size / p.depth - 1.).clamp(0., 1.);
        let spread = 1. + 0.055 * shallow;
        // The symmetric mode compresses kettle air. Effective area
        // and moving mass use the (0,1) membrane shape and an
        // estimated entrained air mass per area proportional to radius.
        let mass = p.head_mass(TIMP, 0) + 0.85 * p.size * 0.0127;
        let air =
            1.4 * 101325. * 0.432_f32.powi(2) / (0.2695 * mass * p.depth * 0.0254 * TAU * TAU);
        let piston = (0.54_f32.powi(2) + air / pitch.powi(2)).sqrt();
        [
            1.,
            1.5 * spread,
            1.97 * spread,
            2.45 * spread,
            2.91 * spread,
            piston,
            3.4,
            3.94,
            4.6,
            5.52,
        ]
    }
    fn rototom_dipole(p: Piece, pitch: f32, r: f32, tail: f32) -> (f32, f32) {
        // Relative air loading (Marogna & Avanzini, eqs. 13–14).
        // The specified fundamental already includes its air load.
        let radius = p.size * 0.0127;
        let cutoff = placement::SOUND_SPEED / (4. * PI * radius);
        // A freely vented frame entrains less air than a baffled piston.
        // Half loading fits the measured 287 → 462 Hz pair more closely.
        let air = 0.5 * 8. * 1.2 * radius / (3. * PI);
        let loaded = |f: f32| p.head_mass(ROTO, 0) + air * (cutoff / f).min(1.).powi(2);
        // Avoid crossing the next partial on oversized thin heads.
        let shift = (loaded(pitch) / loaded(pitch * r)).sqrt().min(1.2);
        // Opposite lobes largely cancel at the central support.
        // Keep the global practice mute on both modes.
        let free = if p.variant == 3 {
            tail
        } else {
            Piece { variant: 0, ..p }.decay(ROTO)
        };
        (pitch * r * shift, free)
    }
    fn membrane(&mut self, p: Piece, pitch: f32, tail: f32) {
        let i = self.id;
        // J_m roots relative to J_0's first zero. Higher radial modes
        // contribute strongly to the initial attack away from the centre.
        let ratios = match i {
            TIMP => Self::kettle_ratios(p, pitch),
            TAIKO => [1., 1.54, 2.14, 2.27, 2.59, 3.11, 3.46, 3.89, 4.28, 4.76],
            _ => [
                1., 1.593, 2.136, 2.296, 2.653, 2.918, 3.156, 3.50, 3.60, 3.647,
            ],
        };
        let concert = tom(i) && !p.two_heads(i);
        let column = if concert {
            p.concert_ratio() / 1.593
        } else {
            1.
        };
        let mass = p.relative_mass(i, 0);
        for (k, r) in ratios.into_iter().enumerate() {
            let strength = match (i, k) {
                (_, 0) => 1.,
                // Above the coupled dipole, head_radiation already
                // converts velocity to displacement. A second 1/r
                // rolloff left the concentric pressure too exposed.
                (SNARE, 2..) => 0.55 / mass.sqrt(),
                // The two dipole branches divide this velocity weight
                // by participation in coupled_dipoles.
                (KICK, 1) => 1. / mass.sqrt(),
                // The first diametric pair cancels more strongly than
                // the short waves. Offset the remaining 1/omega only
                // above that pair, keeping the open-shell fit separate.
                (2..=4, 1) if !concert => 0.55 / mass.sqrt(),
                (2..=4, _) if !concert => 0.55 * r / mass.sqrt(),
                _ => 0.55 / (r * mass.sqrt()),
            };
            let (strength, sustained) = match (i, k) {
                (KICK, 3) => (strength, 0.70),
                (TIMP, 0..=4) => (strength, [0.63, 1.05, 1.20, 1.1, 1.][k]),
                // The dipole and quadrupole move less air through the
                // cavity and can outlast the wire-loaded central mode.
                (SNARE, 1..=2) => (strength, 1.28),
                // The single-head strokes have a prominent longer-lived
                // ring near three times the note, especially off centre.
                (2..=4, 2) if concert => (strength * 9., 1.1),
                (2..=4, 1..=5) if concert => (strength * 1.5, 0.85),
                // The twin-ply reference retains a strong late dipole.
                // On the open single film the fundamental wins out.
                // Higher orders lose energy faster on both constructions.
                (ROTO, 1) if p.heads[0] == 2 => (strength * 1.1, 1.8),
                (ROTO, 1) => (strength * 0.27, 0.75 * mass.clamp(0.7, 1.4)),
                (ROTO, 2..=5) => (strength * 1.2, 0.56 * 2.136 / r),
                (TAIKO, 1) => (strength * 1.1, 0.80),
                (TAIKO, 2..=3) => (strength * 12., 1.),
                (TAIKO, 4..) => (3.0 / mass.sqrt(), 1. / (1. + 0.12 * (r - 1.))),
                _ => (strength, 1. / r),
            };
            // The diametric mode displaces little net air. Its pitch
            // follows the batter lug taps even as the other head moves.
            let (hz, tail) = match (i, k) {
                (_, 1) if tom(i) => (p.head_pitch(0), tail),
                // Scale from the tap rather than the air-loaded lowest
                // note. Higher orders carry progressively less air.
                (_, 2..) if concert => {
                    let correction = 1. + 0.38 * (column - 1.) * (r - 1.593).min(1.);
                    (pitch * r * column * correction, tail)
                }
                (ROTO, 1) => Self::rototom_dipole(p, pitch, r, tail),
                _ => (pitch * r, tail),
            };
            self.modes[k].membrane(hz, tail * sustained, strength);
        }
    }

    // Resolve the two (1,1) shapes in mass-normalized coordinates.
    // The tap pitches set the diagonal. A diametric pressure field has
    // zero mean and couples more weakly as the heads move apart. Estimate
    // its reach from the first rigid-wall transverse root (kR = 1.841).
    fn coupled_dipoles(&mut self, p: Piece, tail: f32) {
        let a = p.head_pitch(0);
        let b = p.head_pitch(1);
        let coupling = 0.48 * (-1.841 * 2. * p.depth / p.size).exp();
        let difference = b * b - a * a;
        let split = difference.hypot(2. * coupling * a * b);
        let share = (0.5 + 0.5 * difference / split).clamp(0., 1.);
        let sum = a * a + b * b;
        // The batter dipole can outlast the fundamental on an open
        // snare. Even light muffling suppresses that late note. Fit the
        // transition to open and damped hits (drum-calibration.md).
        let free = 1. / (1. + (p.damping / 0.04).powi(2));
        let strength = self.modes[1].weight;
        for (k, square, fraction) in [(1, sum - split, share), (12, sum + split, 1. - share)] {
            let mode = &mut self.modes[k];
            let hz = (0.5 * square).sqrt();
            let (sustain, gain) = if self.id == KICK {
                // Compare patch velocities as for the translating pair.
                // Undo the displacement rolloff before applying the
                // far-field cancellation. The nearly volume-neutral
                // lobes sustain through the early cavity decay.
                (1. - 0.1 * fraction, (hz / p.pitch(KICK)).max(1.))
            } else {
                // The two lobes of each snare dipole move opposite ways.
                // Approximate pressure cancellation below ka = 1 by the
                // magnitude of a first-order high pass at each eigenfrequency.
                // This weights radiation only. Both films still drive the wires.
                let circumference = TAU * p.size * 0.0127;
                let cancellation = 1_f32.hypot(placement::SOUND_SPEED / (circumference * hz));
                (
                    0.8 + (0.25 + 2.13 * free) * fraction,
                    (0.78 + 1.62 * fraction * free) / cancellation,
                )
            };
            mode.membrane(hz, tail * sustain, strength * gain);
            mode.participation = fraction.sqrt();
        }
        self.reset_mode(13);
    }

    // The open frame exposes both faces of a single membrane. On a snare
    // or paired tom the heads translate together at the fundamental.
    // Approximate cancellation by a translating sphere of head radius with
    // H(s) = s² / (s² + 2qs + 2q²), q = sound speed / radius.
    fn dipole_filter(id: usize, pitch: f32, radius: f32, paired: bool) -> [f32; 3] {
        // Limit compensation on slack film. Open concert shells need
        // less transient emphasis than a pair of coupled heads.
        let (limit, level) = match id {
            ROTO => (0.74, 1.),
            2..=4 if paired => (2.5, 0.67),
            SNARE..=4 => (1.75, 0.84),
            _ => return [0.; 3],
        };
        let note = (PI * pitch / RATE).tan();
        let k = (placement::SOUND_SPEED / (2. * RATE * radius)).min(limit * note);
        let norm = 1. / (1. + 2. * k + 2. * k * k);
        let gain = 1_f32.hypot(2. * (k / note).powi(2));
        [
            level * gain * norm,
            (2. - 4. * k * k) * norm,
            (2. * k - 1. - 2. * k * k) * norm,
        ]
    }

    fn drum(&mut self, p: Piece) {
        let i = self.id;
        let pitch = p.pitch(i);
        let tail = p.decay(i);
        self.membrane(p, pitch, tail);
        if i == TAIKO {
            // In the nagado recordings a hard stroke loses the group
            // just above twice the note sooner than a tap. Fit excess
            // losses per unit pitch excursion to the moving hide.
            self.modes[1].strain_loss = 750.;
            self.modes[2].strain_loss = 2025.;
            self.modes[3].strain_loss = 2025.;
        }
        self.dipole = Self::dipole_filter(i, pitch, p.size * 0.0127, p.two_heads(i));
        self.count = 10;
        if i == ROTO {
            return;
        }
        let wood = match i {
            TIMP => [1.2, 0.88, 1.35, 1.24, 1.55][p.variant],
            TAIKO => [1.15, 1.18, 1., 0.84, 0.94][p.variant],
            _ => SHELL_FACTOR[p.material],
        };
        self.modes[10].configure(
            9200. * wood / p.size,
            0.19 * wood / (1. + p.damping),
            if i == TIMP { 0.025 } else { 0.14 } * wood,
        );
        self.count = 11;
        if (2..=4).contains(&i) {
            self.modes[10].configure(
                9200. * wood / p.size * [1., 1.4, 0.75, 1., 0.85][p.variant],
                if p.two_heads(i) { 0.17 } else { 0.34 } * wood,
                [0.15, 0.23, 0.18, 0.33, 0.05][p.variant],
            );
            self.dipole_load = 0.;
            if !p.two_heads(i) {
                return;
            }
            // Estimate the weak-signal dipole loss from the late ring.
            // Limit the reduction to preserve damping on muffled heads.
            let dipole = &mut self.modes[1];
            let rate = 1. - dipole.loss;
            self.dipole_load = (0.7 * rate).min((rate - 0.00003).clamp(0., 0.000092));
            dipole.loss += self.dipole_load;
        }
        if i == TIMP {
            self.kettle(p, pitch, tail);
            return;
        }
        let vent = if i == KICK { p.port * 0.0127 } else { 0. };
        let air = if vent > 0. {
            placement::SOUND_SPEED / TAU
                * (PI * vent * vent / (p.volume() * 0.001 * (0.003 + 1.7 * vent))).sqrt()
        } else {
            placement::SOUND_SPEED / (2. * 0.0254 * p.depth)
        };
        let mut air_time = tail * 0.46;
        if (2..=4).contains(&i) {
            // A long-lived head needn't sustain the axial air mode for
            // as long. Bound Q on shallow toms. Deep floor toms retain
            // their lower, broader note. See drum-calibration.md.
            let max_q = 150. * (900. / air).max(1.);
            air_time = air_time.min(6.908 * max_q / (PI * air));
        }
        // The kick's axial pressure has its own force-driven path, even
        // when the vent is closed. Only the vent gets a lumped impulse.
        let weight = if i == KICK {
            0.45 * (p.port / 5.).min(1.)
        } else {
            0.12
        };
        self.modes[11].configure(air, air_time, weight);
        if matches!(i, SNARE | KICK) {
            self.coupled_dipoles(p, tail);
        } else {
            self.modes[12].membrane(
                p.head_pitch(1),
                tail * 0.8,
                0.22 * p.relative_mass(i, 1).sqrt().recip(),
            );
            if (2..=4).contains(&i) {
                // The actual batter dipole above replaces this auxiliary tone.
                self.reset_mode(13);
            } else {
                self.modes[13].membrane(p.head_pitch(0), tail * 0.64, 0.21);
            }
        }
        self.coupled_heads(p, pitch, tail);
    }

    fn coupled_heads(&mut self, p: Piece, pitch: f32, tail: f32) {
        let i = self.id;
        // Antisymmetric companion of the loaded fundamental. For two
        // membranes, cavity compression adds a rank-one stiffness matrix.
        // Effective radiating area and moving mass use the (0,1) shape.
        let area = PI * (p.size * 0.0127).powi(2);
        let k = 1.4 * 101325. * (area * 0.432).powi(2) / (p.volume() * 0.001);
        let stiff = |side| k / (0.2695 * area * p.head_mass(i, side) * TAU * TAU);
        let a = stiff(0);
        let b = stiff(1);
        let [batter, resonant] = [0, 1].map(|side| (p.head_pitch(side) / 1.593).powi(2));
        let delta = batter - resonant;
        let split = (a - b + delta).hypot(2. * (a * b).sqrt());
        let companion = (pitch * pitch + split).sqrt();
        // Both kick and tom branches move the same patch of film. For this pair
        // compare velocities, cancelling the 1/f displacement scaling
        // in head_radiation. Keep each head's participation below.
        let weight = if matches!(i, KICK | 2..=4) {
            companion / pitch
        } else {
            0.23
        };
        self.modes[14].configure(companion, tail * 0.35, weight);
        // Eigenvectors of the two mass-normalised heads. The companion
        // compresses the cavity, so its far head moves in the opposite direction.
        let top = (0.5 * (1. - (a - b + delta) / split.max(1e-6))).clamp(0., 1.);
        let (u, v) = (top.sqrt(), (1. - top).sqrt());
        // Project the diagonal membrane springs and rank-one cavity
        // spring on the same eigenvectors. Apply their ratio to the
        // calibrated resting pitches, which include empirical air loading.
        for (slot, x, y) in [(0, u, v), (14, v, -u)] {
            let film = batter * x * x + resonant * y * y;
            let air = (a.sqrt() * x - b.sqrt() * y).powi(2);
            self.modes[slot].participation = x;
            self.modes[slot].film = film / (film + air);
        }
        self.count = 15;
    }
    // The Berlin array captures a fast initial drop and a much longer,
    // quieter pitched tail. A short radiating mode shares the main pitch.
    fn kettle(&mut self, p: Piece, pitch: f32, tail: f32) {
        // Keep the soft-felt reference radiation fixed. Contact stiffness,
        // patch size and texture depend on the current mallet at impact.
        let hardness = 0.14;
        for (k, m) in self.modes[..10].iter_mut().enumerate() {
            m.weight = match k {
                0 => 0.145 + hardness * 0.1,
                1 => 0.23 + hardness * 0.45,
                2..=4 => (0.32 + hardness * 0.24) * (2. / k as f32),
                // The axisymmetric mode rapidly loses energy to
                // radiation. The near-harmonic family sustains the pitch.
                5 => 0.21,
                _ => 0.08 + hardness * 0.32,
            };
        }
        // In the axisymmetric piston the film and compressed kettle
        // air act in parallel. Only the former tracks changes of tension.
        self.modes[5].film = (0.54 * pitch / self.modes[5].hz).powi(2);
        self.modes[5].loss = (-6.908 / (RATE * 0.55)).exp();
        self.modes[11].configure(
            placement::SOUND_SPEED / (4. * p.depth * 0.0254),
            0.32,
            0.003,
        );
        self.modes[12].membrane(pitch, tail * 0.15, 1.03);
        // Short upper membrane partials carry mallet hardness. Their
        // relative response increases near the edge.
        for (k, ratio) in [4.8, 5.52, 6.43, 9.82, 12.4, 14.7, 17.3]
            .into_iter()
            .enumerate()
        {
            self.modes[13 + k].membrane(
                pitch * ratio,
                (if k == 1 { 0.36 } else { 1.6 }) / (1. + p.damping),
                0.50 + 0.95 * hardness,
            );
        }
        self.count = 20;
    }
    fn rand(&mut self) -> f32 {
        self.noise ^= self.noise << 13;
        self.noise ^= self.noise >> 17;
        self.noise ^= self.noise << 5;
        (self.noise as i32) as f32 / 2147483648.
    }
    fn begin(&mut self, r: f32, angle: f32, v: f32) {
        self.pedal_rim = None;
        if self.cross_stick {
            // Lift the palm before the next head stroke, even in a flam.
            self.contact = 0.;
            self.cross_stick = false;
        }
        self.moving = self.count;
        self.age = 0;
        self.serial = self.serial.wrapping_add(1);
        self.strike = [r, angle, v];
        self.patch = 0.;
        self.shoulder = false;
        self.ring = 1.;
    }
    pub fn hit(&mut self, p: Piece, r: f32, v: f32, angle: f32) {
        if let Some(b) = p.build {
            self.hit_extra(b, r, v, angle);
            return;
        }
        let (r, angle) = if metal(self.id) {
            self.metal_point(p, r, angle)
        } else {
            (r, angle)
        };
        let pedal = (self.id == KICK && p.buried && p.beater.pressure > 0.).then(|| {
            let (s, c) = angle.sin_cos();
            ([r * c, r * s], p.beater.patch_mm / (p.size * 12.7))
        });
        self.hands.enter(&mut self.bank, self.count, pedal);
        self.begin(r, angle, v);
        self.brush = brush::Brush::default();
        if let Some(span) = p.brush_span()
            && !matches!(self.id, KICK | TIMP | TAIKO)
        {
            if let Some(body) = &mut self.body {
                body.place(self.id, self.strike);
            }
            self.place_brush(span);
            self.brush.tap(v, p.pitch(self.id), self.id);
            return;
        }
        let hardness = match self.id {
            KICK => [0.39, 0.7, 1., 1.1, 0.2][p.variant],
            TIMP => [0.18, 0.37, 0.65, 0.84][p.mallet],
            TAIKO => [0.62, 0.42, 0.76, 0.94][p.mallet],
            // Effective local stiffness on a taut snare batter.
            SNARE => (0.65 + r * r * 0.26) * p.hardness(),
            _ if metal(self.id) => (0.48 + r * 0.45) * p.hardness(),
            _ => (0.44 + r * r * 0.47) * p.hardness(),
        };
        if metal(self.id) {
            self.plate_excitation(p, r, v, hardness);
            self.metal_hit(p, r, angle, v);
        } else {
            self.head_hit(p, r, v, angle, hardness);
            self.head_attack(v, hardness, p.stick);
        }
        let seconds = self.head_tip.configure_attack(self.id, &p, hardness);
        self.attack_decay = (-1. / (RATE * seconds)).exp();
    }
    fn head_attack(&mut self, v: f32, hardness: f32, stick: usize) {
        // Felt compresses gradually. Its short fibre noise is quieter
        // than the hard stick contact on a kit drum.
        let texture = match self.id {
            // At low speed the felt envelops the contact patch. The
            // unresolved stick band rises steeply on accented strokes.
            TIMP => 5. * v.powi(7),
            ROTO => 5. * v,
            // Short waves grow faster than the underlying head motion.
            SNARE => 0.48 * v,
            TAIKO => 1. + 0.15 * (v - 0.73),
            // Including the speed factor below, the short-wave amplitude
            // rises cubically. Keep individual rod tips audible even as
            // the bundle flexes. Fitted to soft through accented hits.
            2..=4 => {
                v.powi(2)
                    * match stick {
                        4 => 9.,
                        5 => 5.76,
                        _ => 3.6,
                    }
            }
            // The beater click grows much faster than the low drum note.
            // Yielding felt changes more with impact speed than hard tips.
            KICK => 1.40 * (v / 0.73).powf(3. - hardness),
            _ => 1.,
        };
        // Keep hard beaters and tom tips distinct from felt on accents.
        let limit = if self.id == ROTO {
            6.
        } else if (self.id == KICK && hardness >= 0.7) || (2..=4).contains(&self.id) {
            4.
        } else {
            2.
        };
        self.attack = (self.attack + v * hardness * texture).min(limit);
    }
    fn head_hit(&mut self, p: Piece, r: f32, v: f32, angle: f32, hardness: f32) {
        // A pivoted shaft contributes less than its scale weight to the
        // effective striking mass. Allow for a head-heavy assembly.
        let mass = match self.id {
            KICK => p.beater.grams * 0.00072,
            TIMP => 0.028,
            TAIKO => [0.055, 0.034, 0.068, 0.090][p.mallet],
            _ => p.stick_mass(),
        };
        let radius = if self.id == KICK {
            // Empirical extra loss after a hard attack. A quiet follow-up
            // adds to the remaining load without erasing the first stroke.
            self.kick_load += (1. - self.kick_load) * v.min(1.).powi(2);
            p.beater.patch_mm * 0.0005
        } else {
            0.006 + (1. - hardness.min(1.)) * 0.013
        };
        if let Some(body) = &mut self.body {
            body.place(self.id, self.strike);
            if self.id == KICK {
                body.beater(p.variant, v);
                body.beater_focus = surface::beater_pickup(p, self.listener, self.strike);
            } else if (2..=4).contains(&self.id) {
                body.tom_tip(p.hardness(), v);
            }
        }
        self.hands.points[0].stick = match self.id {
            KICK => Stick::beater(hardness, v, mass, RATE),
            SNARE..=4 => Stick::kit_stick(self.id, p, hardness, v),
            TAIKO => Stick::bachi(hardness, v, mass),
            _ => Stick::new(hardness, v, mass),
        };
        let patch = radius / (p.size * 0.0127);
        self.patch = patch;
        for (k, m) in self.modes[..self.count].iter_mut().enumerate() {
            let rolloff = 1. / (1. + (patch * m.hz / p.pitch(self.id)).powi(2));
            if self.id == SNARE && k == 10 {
                // Approximate the lowest oval shell motion by its radial
                // envelope. A centred stroke loads opposite lobes equally.
                // The tip feels the same motion it drives during contact.
                self.hands.points[0]
                    .tip
                    .set(k, [m.weight * (r * r) * rolloff, 0.]);
                continue;
            }
            let spot = surface::basis(self.id, k, r.min(1. - 0.5 * patch), angle);
            self.hands.points[0]
                .tip
                .set(k, spot.map(|x| x * m.participation * rolloff));
            if auxiliary(self.id, k) {
                self.bank.y.first[k] =
                    (self.bank.y.first[k] + v * m.weight * (0.18 + r * 0.38)).min(2.);
            }
        }
        if self.id == TIMP {
            self.kettle_contact(hardness, v, mass);
        }
    }

    // The first local compression of the mallet excites short waves
    // before the slower, distributed contact handled by Hands. Use the
    // same patch to sense motion and to apply the reaction impulse.
    fn kettle_contact(&mut self, hardness: f32, strength: f32, mass: f32) {
        let hand = &mut self.hands.points[0];
        let mut patch = Axes::default();
        let cutoff = 880. + 1100. * hardness;
        for k in 13..self.count {
            // Fitted short-wave participation. The lowest partial also
            // has substantial overlap with the distributed contact.
            let weight = if k == 13 { 0.375 } else { 3. };
            let response = weight / (1. + (self.modes[k].hz / cutoff).powi(3));
            patch.set(k, hand.tip.pair(k).map(|x| x * response));
        }
        let [speed, mobility] = self.bank.contact(self.count, &patch);
        // A fraction of the inelastic impulse can only dissipate relative
        // kinetic energy. The regular solver inherits the reduced speed.
        let fraction = (0.35 * (1. + hardness) * strength.powi(3)).clamp(0., 1.);
        let impulse = fraction * hand.stick.yield_impulse(speed, mobility);
        hand.stick.speed -= impulse / mass;
        self.bank.impulse(self.count, &patch, impulse);
    }

    pub fn buzz(&mut self, p: Piece, r: f32, v: f32, angle: f32, buzz: surface::Buzz) {
        self.hit(p, r, v, angle);
        if p.brush_span().is_none() {
            self.hands.points[0].pressed = true;
            self.hands.points[0].stick.press(buzz, RATE);
        }
    }

    pub fn rim(&mut self, p: Piece, side: bool, v: f32, angle: f32) {
        // In a rimshot the tip contacts the head and the shoulder
        // simultaneously excites the hoop. A cross-stick rests on the
        // head, transferring little normal momentum and damping it.
        if side {
            self.rest_stick(p, v, angle);
        } else {
            let r = p.rim_tip * 0.01;
            self.hit(p, r, v, angle);
            if p.brush_span().is_none() {
                self.shoulder = true;
                self.hands.points[0]
                    .stick
                    .load_shoulder((1. - r) * p.size * 0.0127);
            }
        }
        self.excite_hoop(p, side, v, angle);
    }

    fn rest_stick(&mut self, p: Piece, v: f32, angle: f32) {
        // Replace the playing contact without silencing the wire bed or
        // resetting the other hand's brush sweep.
        self.hands.clear();
        self.brush = brush::Brush::default();
        self.begin(0.98, angle, v);
        self.force = 0.;
        self.cross_stick = true;
        self.contact = 2.;
        if let Some(body) = &mut self.body {
            body.cross_stick(self.strike, p.hardness());
        }
        // The resting tip loads the batter. Rocking the hoop at one
        // point also drives the lower head across a diameter. Use both
        // branches of each coupled pair, including the signed far side.
        // Relative impulses fitted to close recordings (drum-calibration).
        for k in [0, 14] {
            self.bank.y.first[k] += 0.65 * self.modes[k].participation * (1. - p.damping) * v;
        }
        let (sin, cos) = angle.sin_cos();
        for k in [1, 12] {
            self.bank
                .y
                .add(k, 0.5 * self.modes[k].underside * v, [cos, sin]);
        }
        // The oval shell mode can now ring past the first millisecond.
        self.bank.y.first[10] += 0.035 * v;
        self.attack = 0.34 * v * p.hardness();
        self.attack_decay = (-1. / (RATE * 0.016)).exp();
    }

    fn excite_hoop(&mut self, p: Piece, side: bool, v: f32, angle: f32) {
        let wood = [1., 0.91, 1.11, 1.15, 0.84, 0.72, 0.85, 0.8][p.stick];
        let shell = [1., 1.04, 0.94, 1.13, 1.36, 1.24][p.material];
        let base = (14. / p.size).powf(1.4) * shell;
        // The free end bends faster on a shallow ping. Include a compliant
        // span behind the rim rather than treating it as a rigid clamp.
        let span = (1. - self.strike[0]) * p.size * 0.0127;
        let flex = if side {
            1.
        } else {
            (0.39 / (0.30 + span)).powi(2)
        };
        // From low to high: head/hoop coupling, shell and stick bending.
        // Each split pair beats as the hoop absorbs the initial crack.
        let hz = [
            1.67 * p.pitch(SNARE),
            430. * base,
            1150. * wood * flex,
            1880. * wood * flex,
            3340. * wood * flex,
        ];
        let bearing = (span / 0.15).min(1.);
        // On a classic shot the shaft bears against the hoop while
        // the tip loads the head. Favour the short coupled motion over
        // free stick flex. A deep shot moves the bearing point off the
        // taper, while a glancing ping barely loads the head. Interpolate
        // the measured stroke balance over the exposed length of stick.
        let taper = (1. - span / 0.095).max(0.).powi(2);
        let joint = ((0.15 - span) / (0.15 - 0.095)).clamp(0., 1.) * (1. - taper);
        let (decay, strength) = if side {
            (
                [0.21, 0.18, 0.192, 0.145, 0.127],
                [0.10, 0.075, 0.13, 0.16, 0.085],
            )
        } else {
            let coupled = bearing * (1. + 0.50 * joint);
            let ring = 1. - 0.45 * joint;
            let shaft = 1. - 0.53 * joint;
            (
                [
                    0.36 * ring,
                    0.41 * ring,
                    0.13,
                    0.12 + 0.42 * taper,
                    0.10 + 0.22 * taper,
                ],
                [
                    0.62 * coupled,
                    0.46 * coupled,
                    0.22 * shaft,
                    0.26 * shaft + 0.45 * taper,
                    0.26 * shaft + 0.55 * taper,
                ],
            )
        };
        let impulse = v * p.hardness().sqrt();
        if self.shoulder {
            // The broadband crack at the rim remains audible even when
            // very little of the head moves under a shallow stroke.
            if let Some(body) = &mut self.body {
                body.rimshot(self.strike, impulse * bearing, flex);
            }
            if p.wires_engaged()
                && let Some(bed) = &mut self.bed
            {
                bed.shake_anchors(angle, 1.8 * impulse * bearing);
            }
            self.attack = (0.55 - 0.30 * joint + taper) * impulse;
            self.attack_decay = (-1. / (RATE * 0.006)).exp();
        }
        for (i, m) in self.hoop.iter_mut().enumerate() {
            m.params.asymmetry = [-0.01, [0.08, 0.12, 0.11, 0.12, 0.10][i]];
            m.configure(hz[i], decay[i] / (1. + 2. * p.damping), 1.);
            // Successive circular harmonics resolve the shoulder position.
            let (sin, cos) = (angle * i.max(1) as f32 + if side { RIM_AXIS } else { 0. }).sin_cos();
            m.y[0] = (m.y[0] + impulse * strength[i] * cos).clamp(-1.8, 1.8);
            m.y[1] = (m.y[1] + impulse * strength[i] * sin).clamp(-1.8, 1.8);
        }
    }

    pub fn pedal_covers(&self, speed: f32) -> bool {
        // A tiny CC4 correction near the bottom can carry virtually no
        // impulse. Only a substantial recent press can substitute for a note.
        self.contact >= 0.38 * speed
    }
    pub fn foot(&mut self, speed: f32) {
        // GM pedal notes can arrive without a separate controller stream.
        // A press still collides at the edge even if the resting gap is zero.
        self.pedal(0.82, 0., speed);
    }
    pub fn pedal(&mut self, old: f32, new: f32, speed: f32) {
        // Gap movement well away from the bottom of the pedal travel
        // should not trigger a chick. Integrate through the contact zone
        // so a single foot note and a series of CC4 steps both work.
        let close = ((1. - new).powi(5) - (1. - old).powi(5)).max(0.);
        for m in &mut self.hoop[..PEDAL_RESONANCES] {
            m.impulse(close * speed);
        }
        let release = (new - old).max(0.);
        // Only residual vibration and rim pressure can feed a rebound.
        // The idle countdown can outlive an audible chick by seconds.
        let energy = self.rasp.min(1.);
        // Pressure damps stored energy. A fast rebound excites the upper
        // plate while the two edges are still in contact.
        self.contact = (self.contact + close * speed).min(1.);
        let spring = 0.018 * (1. - old).powi(3);
        let splash = 0.58 * release * speed * (spring + self.contact + energy * 0.5).min(1.);
        // Mark the contact or separation once for the replay. Starting a
        // new capture must not reset the second plate or previous oscillation.
        if (old > 0.05 && new <= 0.05) || (old < 0.18 && new >= 0.18) {
            let ring = self.ring;
            self.begin(1., 0., speed);
            self.pedal_rim = Some(0);
            self.ring = ring;
        }
        // Partial CC4 travel can load the stand and schedule a rim
        // contact without crossing the replay marker threshold.
        if close * speed > 0. || splash > 0. {
            self.moving = self.count;
        }
        self.rim_contact.press(close * speed, release, speed);
        self.rasp = (self.rasp + splash).min(1.65);
        self.wash.rebound = (self.wash.rebound + 1.44 * splash).min(1.65);
        self.ring = self.ring.max(splash).max(close * speed);
        if splash > 0. {
            for k in 0..self.count {
                let scatter = self.rand();
                let m = &mut self.modes[k];
                self.bank.y.first[k] =
                    (self.bank.y.first[k] + 1.26 * scatter * m.weight * splash).clamp(-2., 2.);
            }
        }
    }
    pub fn choke(&mut self) {
        if let Some(tip) = &mut self.soft_impact {
            tip.cancel();
        }
        if let Some(rub) = &mut self.rub {
            rub.lift();
        }
        if let Some(hand) = &mut self.sweeper {
            hand.brush = Default::default();
        }
        self.brush = brush::Brush::default();
        if metal(self.id) {
            self.grip.grab();
            return;
        }
        self.cross_stick = false;
        self.shoulder = false;
        self.contact = 2.;
        self.hands.clear();
        if let Some(bed) = &mut self.bed {
            bed.damp();
        }
        self.attack = 0.;
        if (2..=4).contains(&self.id)
            && let Some(body) = &mut self.body
        {
            body.silence_tip();
        }
    }
    fn impact(&mut self, p: Piece) {
        if self.hands.idle() {
            return;
        }
        let hits = self
            .hands
            .step(&mut self.bank, self.count, p, self.kick_load);
        for (i, impulse) in hits.into_iter().enumerate() {
            if impulse <= 0. {
                continue;
            }
            self.force += impulse * RATE;
            let h = &self.hands.points[i];
            if metal(self.id) {
                self.plate_contact(p, impulse, h.plate);
            } else if h.pressed && h.elapsed > 481 {
                // The first strike already excites the tip. On each
                // rebound approximate compression work by positive
                // tip speed times impulse. A small impulse term radiates
                // even as the head pushes the tip back. Both gains are
                // fitted to wires-off strokes, normalized to 7 m/s.
                let speed = h.stick.tip_speed().max(0.) / 7.;
                let dv = impulse / (7. * p.stick_mass());
                let texture = p.hardness() * dv * (0.065 + 0.65 * speed);
                self.attack = (self.attack + texture).min(2.);
            }
        }
    }

    pub fn pressed(&self) -> bool {
        self.hands.points[0].pressed
    }
    pub fn field(&self) -> Field {
        let mut field = [[0.; 2]; PARTS];
        let pitch = self.modes[0].hz;
        for (k, (q, m)) in field.iter_mut().zip(&self.modes[..self.count]).enumerate() {
            let hz = self
                .construction
                .as_ref()
                .map_or([m.hz; 2], |s| s.families[k].frequencies());
            let x = self.bank.x.pair(k);
            *q = std::array::from_fn(|i| x[i] * m.participation * pitch / hz[i].max(1.));
        }
        field
    }
    pub fn wire_positions(&self) -> Option<Positions> {
        self.bed.as_ref().map(|bed| bed.displacement_mm())
    }
    pub fn stick_pose(&self) -> Option<[f32; 2]> {
        ((self.id == SNARE || tom(self.id) || metal(self.id))
            && self.hands.points[0].stick.active()
            && !self.brush.active())
        .then(|| {
            [
                (-1000. * self.hands.points[0].stick.compression).max(0.),
                self.hands.points[0].stick.bend_mm(),
            ]
        })
    }
    pub fn tip_speed(&self) -> f32 {
        self.hands.points[0].stick.tip_speed()
    }
    pub fn age(&self) -> u32 {
        self.age
    }
    fn membrane_stretch(&self, p: Piece, pair: bool) -> f32 {
        let batter = p.tension(self.id, 0);
        let area = PI * (0.0127 * p.size).powi(2);
        let load = (area * batter).max(1.);
        let strain = self.modes[..self.count]
            .iter()
            .enumerate()
            .map(|(k, m)| m.strain_energy(&self.bank, k))
            .sum::<f32>();
        if pair {
            // For a given modal energy, a slack head covers more distance.
            // The fractional change in restoring force also depends on the
            // preload of the pair. Bound the fit outside measured tunings.
            let preload = (batter * p.tension(self.id, 1)).sqrt();
            return strain * 64. * (1170. / preload).clamp(0.6, 2.4) / load;
        }
        let stretch = match self.id {
            KICK => 56.,
            2..=4 | ROTO => 150.,
            TAIKO => 52.,
            TIMP => 400.,
            SNARE => 155.,
            _ => 510.,
        };
        strain * stretch / load
    }
    fn bend(&mut self, p: Piece) {
        let pair = tom(self.id) && p.two_heads(self.id);
        if metal(self.id) {
            if self.glide == 0. {
                return;
            }
            self.glide *= 0.943;
            if self.glide < f32::EPSILON * 0.5 {
                self.glide = 0.;
            }
        } else {
            let stretch = self.membrane_stretch(p, pair);
            let target = (1. + stretch.min(0.85)).sqrt() - 1.;
            self.glide += (target - self.glide) * 0.22;
        }
        let plate = metal(self.id);
        for (k, mode) in self.modes[..self.count].iter().enumerate() {
            if plate || mode.film > 0. {
                self.bank.phase.set(k, mode.retuned(self.glide, plate));
            }
        }
    }
    pub fn modes(&self) -> impl Iterator<Item = (f32, f32)> + '_ {
        self.modes[..self.count]
            .iter()
            .filter(|m| m.hz > 0.)
            .flat_map(|m| {
                let depth = dot(m.asymmetry, m.asymmetry).sqrt();
                let shifted = |delta: f32| (m.hz * (1. + delta).sqrt(), m.weight);
                std::iter::once(shifted(depth)).chain((depth > 1e-6).then(|| shifted(-depth)))
            })
    }
    pub(super) fn ringing(&self) -> bool {
        self.moving > 0 || self.ring >= 0.00001 || self.contact >= 0.001
    }
    pub(super) fn retire(&mut self) {
        self.ring = 0.;
        self.contact = 0.;
        self.settle();
    }

    fn settle(&mut self) {
        self.force = 0.;
        // An idle voice sends no more samples. Invalidate its capture
        // clock so a stale last frame can never be queued repeatedly.
        if self.moving != 0 {
            if let Some(rub) = &mut self.rub {
                rub.lift();
            }
            if let Some(tip) = &mut self.soft_impact {
                tip.cancel();
            }
            self.bank.x.clear(self.moving);
            self.bank.y.clear(self.moving);
            if let Some(bed) = &mut self.bed {
                bed.damp();
            }
            if let Some(body) = &mut self.body {
                body.rest();
            }
            for pad in &mut *self.pads {
                pad.rest();
            }
            self.wash.rest();
            for m in &mut self.hoop {
                m.x = [0.; 2];
                m.y = [0.; 2];
            }
            self.attack = 0.;
            self.rasp = 0.;
            self.filtered = [0.; 2];
            self.filtered_note = 0.;
            self.head_tip = Default::default();
            if let Some(gap) = &mut self.aperture {
                gap.settle(&mut self.bank);
                self.rim_contact.rest();
                self.rasp = 0.;
                self.pedal_rim = None;
            }
            self.moving = 0;
            self.kick_load = 0.;
            self.control_clock = 0;
            if self.glide != 0. {
                self.glide = 0.;
                for (k, mode) in self.modes[..self.count].iter().enumerate() {
                    self.bank.phase.set(k, mode.rotation(1.));
                }
            }
            self.hands.clear();
            self.age = u32::MAX;
            self.cross_stick = false;
        }
        self.local = [0.; 2];
        self.under_detail = 0.;
        self.wire_pressure = 0.;
        self.bow_onset = 0.;
        self.kick_overtones = 0.;
    }
    fn damping(&self, p: Piece, drive: f32) -> f32 {
        let loss = if self.contact > 1. && !self.cross_stick {
            0.984
        } else if self.id == KICK {
            // Loud strokes lose energy to short waves even on an open,
            // lightly damped shell. Keep the quiet-limit decay separate.
            1. - 0.00022 * (0.85 + 0.375 * p.damping.min(0.4)) * self.kick_load
        } else if (2..=4).contains(&self.id) && p.two_heads(self.id) {
            // Small excess loss during large excursions. Because glide
            // tracks the running strain, a soft tap cannot reset it.
            1. - 0.00024 * self.glide
        } else if tom(self.id) {
            1. - 0.0030 * self.glide
        } else if self.id == TIMP {
            // Larger excursions transfer energy out of the pitched family
            // fastest during the attack. Leave the small-signal tail intact.
            1. - 0.02 * self.glide.powi(2)
        } else if self.id == HAT {
            // Contact falls rapidly as a tightly pressed pair opens. The
            // correction vanishes at both ends and never adds energy.
            let pressure = 1. - p.open;
            let clamp = pressure.powi(4) * (0.00027 - 0.0012 * p.open * pressure.powi(3));
            // Approximate sticking at low relative speeds. The running
            // short-wave envelope proxies slip, so another blow can
            // unload the rims without restarting a decay timer.
            let sticking = 1. / (1. + (10. * self.rasp).powi(4));
            // Sliding friction acts over a wider range of gaps than
            // clutch rocking and falls with the remaining normal load.
            let slip = 4. * p.open * pressure;
            // Light contact still damps through the weight of the top
            // plate. Reducing preload changes future losses only.
            1. - clamp * (1. - 0.85 * p.pedal_relief())
                - 0.00032 * pressure * slip.powi(2) * sticking
        } else {
            1.
        };
        // Fade mechanical motion through the final fraction of the idle
        // countdown. Even a very lightly clamped ride must settle before
        // the callback discards its state. Coupling can keep the voice live.
        if self.ring < 1.4e-5 && drive.abs() < 1e-6 {
            loss * 0.9992
        } else {
            loss
        }
    }
    // Passive ringing never restarts this 120 ms window.
    pub(super) fn onset(&self) -> f32 {
        1. - (self.age as f32 / (0.12 * RATE)).min(1.)
    }

    pub fn frame(&mut self, p: Piece, drive: f32) -> [f32; 2] {
        if self.ring < 0.00001 && self.contact < 0.001 && drive.abs() < 1e-6 {
            self.settle();
            return [0.; 2];
        }
        if let Some(b) = p.build {
            return self.extra_frame(b, drive);
        }
        self.force = 0.;
        if self.brush.active() {
            self.stroke_brush(p);
        }
        self.impact(p);
        let sweep = self.stroke_sweeper(p);
        if self.control_clock.is_multiple_of(64) {
            self.bend(p);
        }
        self.control_clock = self.control_clock.wrapping_add(1);
        self.age = self.age.saturating_add(1);
        self.ring = (self.ring * 0.999973).max(drive.abs().min(1.));
        // About 385 ms for the excess kick loss to fall by a factor of e.
        self.kick_load *= 0.999946;
        let loss = self.damping(p, drive);
        self.contact *= if self.contact > 1. { 0.9995 } else { 0.99972 };
        if let Some(gap) = self.aperture.as_mut() {
            gap.advance(&mut self.bank);
            let (touches, load) =
                self.rim_contact
                    .advance(&self.modes, &mut self.bank, self.construction.as_deref());
            // The linkage moves on pedal travel. The reaction at the
            // clutch arrives only as the plates actually meet.
            if load > 0. {
                for upper in &mut self.hoop[PEDAL_RESONANCES..] {
                    upper.impulse(-2. * load);
                }
            }
            if let Some(mask) = &mut self.pedal_rim {
                *mask |= touches;
            }
            self.hat_contact(p);
        }
        self.grip.advance();
        if metal(self.id) && self.control_clock.is_multiple_of(8) {
            self.scatter(p);
        }
        if self.id == KICK {
            self.exchange_rings(p);
        }
        self.apply_dampers(p);
        let body = self.radiate(loss);
        self.output(p, loss, body, sweep)
    }

    // The two lowest concentric shapes can exchange energy when the
    // force differs on inward and outward excursions. A held beater
    // makes that asymmetry stronger. Use signed displacement / radius
    // so the exchange vanishes on quiet tails. Rotate mass-normalized
    // velocities only. This is a fitted coupling, not an extra oscillator.
    fn exchange_rings(&mut self, p: Piece) {
        let a = self.bank.inverse_mass[0];
        let b = self.bank.inverse_mass[3];
        let ratio = (b / a).sqrt();
        let excursion = self.bank.x.first[0];
        let slope = excursion / (TAU * self.modes[0].hz * p.size * 0.0127);
        let held = if self.hands.supported() {
            p.beater.pressure
        } else {
            0.
        };
        let t = (-(0.012 + 0.068 * held) * slope).clamp(-0.004, 0.004);
        let c = (1. - t * t) / (1. + t * t);
        let s = 2. * t / (1. + t * t);
        let y = &mut self.bank.y.first;
        let (u, v) = (y[0], y[3]);
        y[0] = c * u - s * v / ratio;
        y[3] = s * u * ratio + c * v;
    }

    fn damp_batter(&mut self) {
        // Project velocity onto the batter and subtract drag only along
        // that direction. Each pair shares a modal mass and the batter
        // vector is unit length, so this cannot add kinetic energy.
        const DRAG: f32 = 0.007;
        for axis in [&mut self.bank.y.first, &mut self.bank.y.second] {
            for (i, j) in [(0, 14), (1, 12)] {
                let a = self.modes[i].participation;
                let b = self.modes[j].participation;
                let drag = DRAG * (a * axis[i] + b * axis[j]);
                axis[i] -= a * drag;
                axis[j] -= b * drag;
            }
            // The remaining batter modes have no separate far branch.
            for velocity in &mut axis[2..10] {
                *velocity *= 1. - DRAG;
            }
        }
    }

    fn apply_dampers(&mut self, p: Piece) {
        if self.cross_stick && self.contact > 1. {
            self.damp_batter();
        }
        for pad in &mut *self.pads {
            pad.advance(&mut self.bank, self.count);
        }
        if self.moving < self.count {
            self.moving = self.moving.max(self.driven_modes(p));
        }
        if self.id == KICK && p.felt.active() {
            for (i, mode) in self.modes[..self.moving].iter().enumerate() {
                self.bank.y.first[i] *= 1. - mode.strip_drag[0];
                self.bank.y.second[i] *= 1. - mode.strip_drag[1];
            }
        }
    }

    fn strike_texture(&mut self, noise: f32) -> f32 {
        self.attack *= self.attack_decay;
        let detail = self.low * self.attack * 0.45;
        match self.id {
            KICK => 0.,
            SNARE if self.cross_stick => self.body.as_mut().map_or(detail, |body| {
                let ramp = (self.age as f32 / (RATE * 0.0018)).min(1.);
                body.tip.sample(0, self.low * self.attack * ramp)
            }),
            SNARE if self.shoulder => self.body.as_mut().map_or(detail, |body| {
                body.tip
                    .sample(0, (self.low * 0.62 + noise * 0.38) * self.attack)
            }),
            ROTO | TAIKO | TIMP => self.head_tip.sample(0, detail),
            RIDE if self.wash.cup_tip > 0. => {
                // The solved bell already radiates this contact through
                // ping and the local modes. Exclude its share from the
                // second, low-passed copy of the same noise.
                let tip = (self.wash.cup_tip * self.attack_decay).min(self.attack);
                self.wash.cup_tip = if tip < 1e-12 { 0. } else { tip };
                self.low * (self.attack - tip) * 0.45
            }
            SNARE if self.brush.active() => detail + 0.006 * self.low * self.force.min(100.),
            // The hard bead radiates a brief crack near peak compression.
            // Keep the diffuse return separate so quiet rebounds can still
            // excite the head and wires without another full-strength click.
            SNARE => {
                let grain = self.low + 0.25 * (noise - self.low);
                detail + 0.00002376 * grain * self.force.min(100.).powi(2)
            }
            2..=4 => self.body.as_mut().map_or(detail, |body| {
                body.tom_click(self.low, self.attack, self.force, self.strike[2])
            }),
            _ => detail,
        }
    }
    // The batter hears the wires through the cavity. The reverse path
    // carries a fraction of the head and hoop noise to the snare side.
    fn snare_pressure(
        &mut self,
        p: &Piece,
        resonance: f32,
        hoop: f32,
        sweep: f32,
    ) -> Option<[f32; 2]> {
        let bed = self.bed.as_mut()?;
        // Use the low bits of the same uniform draw for diffuse
        // underside noise. Mic changes must not advance the generator.
        let scatter = self.noise as i16 as f32 / 32768.;
        let [top, bottom] = if p.wires_engaged() {
            // Keep diffuse wire energy between the low head partials.
            // The bed sets its own radiation cutoff from drum size.
            // Two views of the fine coils across the bed. Use another
            // bit window of the same draw for the interior radiation.
            let interior = (self.noise >> 10) as i16 as f32 / 32768.;
            bed.sound(&self.modes, &mut self.bank, self.low, [scatter, interior])
        } else {
            [0.; 2]
        };
        self.wire_pressure = bottom;
        // The shell transmits the hoop crack more readily than
        // the diffuse tip noise from the opposite head.
        let transfer = if self.cross_stick || self.shoulder {
            0.08
        } else {
            0.02
        };
        let under = bottom
            + 0.28 * resonance
            + 0.5 * hoop
            + transfer * scatter * self.attack
            + 0.35 * (self.brush.sound + sweep);
        Some([top, under])
    }
    fn output(&mut self, p: Piece, loss: f32, mut body: f32, sweep: f32) -> [f32; 2] {
        let noise = self.rand();
        self.low += 0.42 * (noise - self.low);
        let hiss = noise - self.low;
        let mut detail = self.strike_texture(noise);
        if metal(self.id) {
            detail = self.metal_detail(p, body, detail, hiss, loss);
            body *= 0.92;
        }
        let mut hoop = 0.;
        if matches!(self.id, SNARE | HAT) {
            for mode in &mut self.hoop {
                mode.step(if self.id == HAT { loss } else { 1. });
                hoop += mode.x[0];
            }
        }
        let impact = if self.brush.active() {
            self.brush.normal
        } else {
            self.force
        };
        // A hand on the head absorbs much less of the shell motion.
        let shell_loss = if self.cross_stick { 0.99925 } else { loss };
        let resonance = self
            .body
            .as_mut()
            .map_or(0., |shell| shell.sample(impact, shell_loss));
        // Open shells have less low-frequency reinforcement. Use the
        // same pressure change for the direct feed and both close mics.
        if tom(self.id) && !p.two_heads(self.id) {
            detail *= 12.;
            body *= 0.91;
            self.local = self.local.map(|x| 0.91 * x);
        }
        detail += resonance + hoop + self.brush.sound + sweep;
        detail = self
            .body
            .as_mut()
            .map_or(detail, |shell| shell.scatter_kettle(detail));
        self.under_detail =
            if let Some([top, under]) = self.snare_pressure(&p, resonance, hoop, sweep) {
                detail += top;
                under
            } else if self.id == KICK
                && let Some(shell) = &mut self.body
            {
                shell.pressure(impact, loss, p.inside.is_some(), &mut self.local);
                let scatter = self.noise as i16 as f32 / 32768.;
                let [inner, outer] = shell.beater_click(scatter, self.low, self.attack);
                self.local[0] += shell.knock(impact, resonance, inner);
                detail += inner;
                outer
            } else {
                detail
            };
        if metal(self.id) && (p.holes == PRACTICE || self.wash.fine > 0.) {
            self.practice_output(body, detail)
        } else {
            [body, detail]
        }
    }
    // Closely spaced bores vent both faces. Reduce all radiation paths
    // without muting the plate motion or the stick's rebound.
    fn practice_output(&mut self, body: f32, detail: f32) -> [f32; 2] {
        let (pressure, fine) = if self.construction.is_some() {
            (self.wash.output, self.wash.fine)
        } else {
            (0.077, 1.)
        }; // About 22 dB below solid.
        let plate = if self.id == HAT {
            pressure
        } else {
            pressure * (0.22 + 0.78 * (1. - fine))
        };
        self.local = self.local.map(|x| x * plate);
        self.under_detail *= pressure;
        self.bow_onset *= pressure;
        [body * plate, detail * pressure]
    }
    // A pressure projection marks its last excited mode. Local devices
    // can transfer motion further even when the stick is absent.
    // Never drop a moving partial when a pad or beater is removed.
    fn driven_modes(&self, p: Piece) -> usize {
        if self.id == HAT
            || (self.id == KICK && p.buried && self.serial != 0)
            || p.gels.iter().any(|gel| gel.grams > 0.)
        {
            self.count
        } else if self.id == KICK {
            // The fundamental can also wake the first overtone.
            4
        } else if self.id == SNARE {
            // The wire bed also reacts on the upper coupled head mode.
            15
        } else {
            2
        }
    }
    fn radiate(&mut self, loss: f32) -> f32 {
        if self.dipole_load > 0. {
            // Restore the usual strong-strike loss as the first two
            // modes build up. The receiving mic never enters this estimate.
            let power = |k: usize| self.bank.motion_squared(k) * self.bank.radiation[k].powi(2);
            let movement = power(0) + power(1);
            let gain = 1. - self.dipole_load * movement / (movement + 0.0016);
            for axis in [&mut self.bank.x, &mut self.bank.y] {
                axis.first[1] *= gain;
                axis.second[1] *= gain;
            }
        }
        let dipole = self.dipole[0] != 0. && self.moving > 0;
        let seed = if dipole {
            // Filter only the fundamental pressure. Stick contact and the
            // wires still see its actual motion, including across strikes.
            self.bank.step(0, loss);
            let [gain, a, b] = self.dipole;
            let v = gain * self.bank.y.first[0];
            let out = v + self.filtered[0];
            self.filtered = [self.filtered[1] - 2. * v + a * out, v + b * out];
            self.filtered_note = out;
            self.bank.project(0, [out, self.bank.y.second[0]])
        } else {
            [0.; 3]
        };
        let [body, near, far] = self.bank.render(
            usize::from(dipole)..self.moving,
            loss,
            self.grip.loss,
            metal(self.id),
            seed,
        );
        let mut local = [near, far];
        if metal(self.id) {
            // Direct sound from the nearest patch plus diffuse plate radiation.
            local = local.map(|patch| body * 0.82 + patch * 0.32);
        }
        if self.id == KICK {
            // Split the normal velocity before either close-mic projection.
            self.kick_overtones =
                body - dot(self.bank.y.pair(0), [1., 0.42]) * self.bank.radiation[0];
        }
        self.local = local;
        body
    }
    fn wash_loss(id: usize, p: Piece, practice: bool) -> f32 {
        let base_loss = match id {
            CRASH => 0.000019,
            RIDE => 0.000032,
            CHINA => 0.000034,
            _ => 0.000030,
        };
        let extra = if practice {
            0
        } else {
            p.ring_damping_index(id)
        };

        base_loss * (18. / p.size).max(1.) + 0.000035 * extra as f32 + 0.00006 * p.damping
    }
    fn metal_detail(&mut self, p: Piece, body: f32, mut detail: f32, hiss: f32, loss: f32) -> f32 {
        // On dense plates less of the low stick sound projects. The
        // quiet diffuse band still rings after the bright attack.
        let practice = p.holes == PRACTICE && self.id != HAT;
        if practice {
            detail = 0.3 * detail + 0.68 * hiss * self.attack;
        } else if self.wash.fine > 0. && self.id != HAT {
            detail += self.wash.fine * (0.68 * hiss * self.attack - 0.7 * detail);
        }
        let pressure = if self.id == HAT { 1. - p.open } else { 0. };
        let mut loss_rate = Self::wash_loss(self.id, p, practice);
        if self.wash.edge_loss > 0. {
            // Scattered short waves deplete the loud wash first.
            // Preserve the ringing modes as the stroke dies away.
            loss_rate += self.wash.edge_loss * (self.rasp / (self.rasp + 0.12));
        }
        let bright_loss = loss * (1. - 2.05 * self.grip.loss);
        let loss = loss * (1. - self.grip.loss);
        // With resolved ride contacts, short waves persist in the
        // plate returns instead of a long independent noise tail.
        self.rasp *= loss * (1. - self.wash.spray_loss * loss_rate);
        if matches!(self.id, CHINA | SPLASH | CRASH) {
            let wash = self.wash.frame(
                self.rasp.min(1.4),
                hiss + self.low,
                loss,
                bright_loss,
                self.noise,
                body,
            );
            return wash * (0.49 + 0.25 * p.plate.hammer)
                + detail * if self.id == CRASH { 0.53 } else { 1.30 };
        }
        let clash =
            (1. + p.plate.lip * 2.6) * (0.62 + 0.8 * p.plate.hammer + 0.20 * p.plate.grooves);
        let ring = self.rasp.min(1.4) + body.abs() * (0.41 + pressure * 0.32);
        let ([spray, direct], hat_onset) = if self.id == HAT {
            let [burst, air] = self.rim_contact.sound(loss, hiss + self.low);
            let ([spray, direct], onset) = self.wash.hat(hiss, ring, bright_loss, &p, burst, body);
            // Pressure from closure bypasses the stick hardness filter.
            ([spray, direct + air], onset)
        } else {
            (
                self.wash
                    .ride(body, hiss, ring, bright_loss, loss_rate, &mut self.local[0]),
                0.,
            )
        };
        detail += clash * spray;
        let rate = if self.id == RIDE {
            if practice {
                0.54
            } else {
                0.38 + 0.16 * self.wash.fine
            }
        } else {
            0.37 + 0.10 * self.wash.tip_band + 0.24 * p.open
        };
        let mut stick = p;
        if self.shoulder {
            stick.tip = SHOULDER;
        }
        let mut rate = rate * (0.7 + 0.55 * p.plate.grooves) * stick.hardness().sqrt();
        if self.shoulder {
            rate += (0.10 + 0.09 * self.strike[2]) * self.wash.pair_contact;
        }
        let rate = rate.min(0.98);
        self.filtered[0] += rate * (detail - self.filtered[0]);
        self.filtered[1] += rate * (self.filtered[0] - self.filtered[1]);
        let [ping, onset] = if self.id == RIDE {
            let pair = self
                .wash
                .ping(hiss + 0.56 * self.low, self.attack, bright_loss, loss_rate);
            self.local[0] += self.wash.bow_focus * pair[1];
            pair
        } else {
            [0., hat_onset]
        };
        self.bow_onset = onset;
        self.filtered[1] * 1.55 + ping + direct
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kick_capsule_hears_rings_at_a_nodal_circle_without_boosting_overheads() {
        let mut p = Kit::default().pieces[KICK];
        // At the first zero of J0 on the (0,2) mode the local
        // patch is stationary. Isolate the broad pressure path.
        p.radial = 2.40483 / 5.52008;
        p.angle = 0.;
        let v = Voice::new(KICK, p);
        let pickup = surface::pickup(KICK, 0, p.into())[0];
        let area = PI * (p.size * 0.0127).powi(2);
        let mean =
            surface::ring_mean(KICK, 3) * area * p.head_mass(KICK, 0) / (0.016 + 0.06 * area);
        let ratio = v.bank.mic.first[3] / (mean * pickup);
        let ka = TAU * p.size * 0.0127 * v.modes[3].hz / placement::SOUND_SPEED;
        let expected = ka / ka.hypot(1.);
        assert!((ratio - expected).abs() < 1e-4, "{ratio} vs {expected}");
        let transfer = (p.head_mass(KICK, 0) / p.head_mass(KICK, 1)).sqrt();
        assert!((v.emission[3].ring[1] - transfer * mean * expected).abs() < 1e-5);
        // The ordinary modal radiation and signed mean have opposite signs.
        assert!(v.bank.radiation[3] < 0. && v.bank.radiation[3] > mean);
    }

    #[test]
    fn a_soft_press_cannot_turn_a_weaker_rebound_into_a_loud_stick_click() {
        let mut p = Kit::default().pieces[SNARE];
        p.wires = 0;
        for kind in [
            surface::Buzz::Short,
            surface::Buzz::Medium,
            surface::Buzz::Long,
        ] {
            let mut voice = Voice::new(SNARE, p);
            voice.buzz(p, 0.3, 0.4, 0., kind);
            let first = voice.attack;
            let mut peak = 0_f32;
            let mut rebounds = 0.;
            for tick in 0..4800 {
                voice.frame(p, 0.);
                if tick > 960 {
                    peak = peak.max(voice.attack);
                    rebounds += voice.force;
                }
            }
            assert!(rebounds > 0.);
            assert!(
                (0.25 * first..1.3 * first).contains(&peak),
                "{kind:?} {peak} / {first}"
            );
        }
    }

    #[test]
    fn snare_rings_radiate_their_signed_area_at_a_local_node() {
        let mut p = Kit::default().pieces[SNARE];
        p.radial = 2.40483 / 5.52008;
        p.angle = 0.;
        let v = Voice::new(SNARE, p);
        let broad = |k: usize| v.bank.radiation[k] - v.emission[k].front;
        // The two concentric overtones have opposite area means.
        // Neither the fundamental nor angular modes get another copy.
        assert!(broad(3) > 0. && broad(8) < 0.);
        for k in [0, 1, 2, 12, 14] {
            assert_eq!(broad(k), 0.);
        }
        let pickup = surface::pickup(SNARE, 0, p.into())[0];
        assert!((v.bank.mic.first[3] - broad(3) * pickup).abs() < 1e-5);
    }

    #[test]
    fn kick_dipoles_follow_both_taps_without_a_spurious_center_hit() {
        let mut p = Kit::preset(1).pieces[KICK];
        for taps in [[115., 135.], [135., 115.], [126., 126.]] {
            p.edge = taps;
            let mut v = Voice::new(KICK, p);
            let [a, b] = [v.modes[1], v.modes[12]];
            assert!(a.hz < taps[0].min(taps[1]) && b.hz > taps[0].max(taps[1]));
            assert!((a.participation * a.underside + b.participation * b.underside).abs() < 1e-5);
            // For the same local velocity, swapping the higher tap
            // between heads must not attenuate it a second time.
            let local = |k: usize| v.emission[k].front / v.modes[k].participation;
            assert!((local(1) / local(12) - 1.).abs() < 1e-5);
            for k in [1, 12] {
                let ka = TAU * p.size * 0.0127 * v.modes[k].hz / placement::SOUND_SPEED;
                let far = v.bank.radiation[k];
                assert!(far > 0. && far < v.emission[k].front);
                assert!((far / v.emission[k].front - ka / ka.hypot(1.)).abs() < 1e-5);
            }
            v.hit(p, 0., 0.8, 0.);
            for _ in 0..1200 {
                v.frame(p, 0.);
            }
            for k in [1, 12, 13] {
                assert_eq!(v.bank.motion_squared(k), 0.);
            }
        }
    }

    #[test]
    fn snare_shell_follows_tip_contact_instead_of_a_fixed_strike_impulse() {
        let p = Kit::default().pieces[SNARE];
        let shell = |r| {
            let mut voice = Voice::new(SNARE, p);
            voice.hit(p, r, 0.73, 0.);
            assert_eq!(voice.bank.motion_squared(10), 0.);
            let mut peak = 0_f32;
            for _ in 0..240 {
                voice.frame(p, 0.);
                peak = peak.max(voice.bank.motion_squared(10));
            }
            let before = voice.bank.y.pair(10);
            voice.hit(p, r, 0.65, 0.);
            assert_eq!(voice.bank.y.pair(10), before);
            peak
        };
        assert_eq!(shell(0.), 0.);
        let inner = shell(0.3);
        assert!(inner > 0. && shell(0.7) > inner);
    }

    #[test]
    fn snare_dipole_cancellation_scales_with_radius_over_wavelength() {
        let pair = |size, tap| {
            let drum = Piece {
                size,
                depth: 0.4 * size,
                edge: [tap; 2],
                ..Kit::default().pieces[SNARE]
            };
            let v = Voice::new(SNARE, drum);
            [1, 12].map(|k| v.modes[k].weight)
        };
        // Equal taps give equal participation. Only radiation should
        // favour the higher branch. Similar drums at equal ka agree.
        let low = pair(12., 200.);
        let high = pair(12., 250.);
        let wide = pair(15., 200.);
        assert!(low[0] < low[1]);
        for k in 0..2 {
            assert!(low[k] < high[k]);
            assert!((wide[k] - high[k]).abs() < 1e-6);
        }
    }

    #[test]
    fn strainer_drag_follows_resonant_motion_and_releases_without_residual_loss() {
        let mut p = Kit::default().pieces[SNARE];
        let mut v = Voice::new(SNARE, p);
        let loaded = v.modes;
        p.released = true;
        let mut free = Voice::new(SNARE, p);
        v.retune(&mut free, p);
        let mut drag = [0.; 2];
        for (value, k) in drag.iter_mut().zip([0, 14]) {
            let mode = loaded[k];
            assert!(mode.loss < v.modes[k].loss);
            assert_eq!(v.modes[k].loss, free.modes[k].loss);
            *value = (v.modes[k].loss / mode.loss - 1.) / mode.underside.powi(2);
        }
        assert!((drag[0] - drag[1]).abs() < 0.002 * drag[0]);
        assert_eq!(loaded[1].loss, v.modes[1].loss);
        p.released = false;
        v.configure(p);
        v.configure(p);
        for k in [0, 14] {
            assert_eq!(v.modes[k].loss, loaded[k].loss);
        }
    }

    #[test]
    fn snare_dipoles_exchange_energy_across_the_cavity() {
        let p = Kit::default().pieces[SNARE];
        let pair = |depth| {
            let drum = Piece {
                depth,
                edge: [280.; 2],
                ..p
            };
            let v = Voice::new(SNARE, drum);
            let (a, b) = (&v.modes[1], &v.modes[12]);
            assert!(a.hz < 280. && b.hz > 280.);
            assert!((a.participation.powi(2) + b.participation.powi(2) - 1.).abs() < 1e-5);
            // A normal impulse on the batter initially leaves the lower
            // face at rest. Transfer follows as the phases separate.
            assert!((a.participation * a.underside + b.participation * b.underside).abs() < 1e-5);
            b.hz - a.hz
        };
        assert!(pair(4.) > pair(9.));
        let mut bottom = p;
        bottom.offsets[1][2] = 25;
        let v = Voice::new(SNARE, bottom);
        assert!(v.modes[12].asymmetry[0].abs() > v.modes[1].asymmetry[0].abs());
    }

    #[test]
    fn open_snare_keeps_a_batter_ring_and_the_striking_stick_flexes() {
        let mut p = Kit::preset(1).pieces[SNARE];
        p.edge = [275., 340.];
        p.damping = 0.;
        let mut v = Voice::new(SNARE, p);
        let muted = Voice::new(SNARE, Piece { damping: 0.19, ..p });
        assert!(v.modes[1].loss > muted.modes[1].loss);
        v.hit(p, 0.27, 0.76, 0.);
        let mut flex = 0_f32;
        for _ in 0..240 {
            v.frame(p, 0.);
            flex = flex.max(v.stick_pose().unwrap()[1].abs());
        }
        assert!(flex > 0.01);
        for _ in 0..300 {
            v.frame(p, 0.);
        }
        assert!(v.stick_pose().is_none());
        assert!(v.bank.motion_squared(1) > 0.);
    }

    #[test]
    fn both_faces_radiate_the_same_translating_note_with_opposite_polarity() {
        for id in [SNARE, 2, 3, 4] {
            let mut v = Voice::new(id, Kit::default().pieces[id]);
            v.moving = 1;
            v.bank.y.first[0] = 0.01;
            let ratio = v.emission[0].back / v.emission[0].front;
            for _ in 0..64 {
                let front = v.radiate(1.);
                let rear = v.rear_pressure(front);
                assert!((rear + ratio * front).abs() < 1e-6, "{id}: {front} {rear}");
            }
            v.retire();
            assert_eq!(v.rear_pressure(0.), 0.);
        }
    }

    #[test]
    fn tom_beads_flex_and_unload_without_rapid_contact_chatter() {
        for id in 2..=4 {
            let p = Kit::default().pieces[id];
            for speed in [0.35, 0.65, 0.95] {
                let mut v = Voice::new(id, p);
                v.hit(p, 0.27, speed, 0.);
                let mut flex = 0_f32;
                let mut peak = 0_f32;
                let mut previous = 0.;
                let mut variation = 0.;
                for _ in 0..540 {
                    v.frame(p, 0.);
                    if let Some([_, bend]) = v.stick_pose() {
                        flex = flex.max(bend.abs());
                    }
                    peak = peak.max(v.force);
                    variation += (v.force - previous).abs();
                    previous = v.force;
                }
                // Each complete load/unload contributes twice its peak.
                // Allow secondary contacts, but reject a train of full
                // strength impacts within one stroke.
                assert!(
                    variation < 8. * peak,
                    "{id} @ {speed}: {variation} / {peak}"
                );
                assert!(flex > 0.01 && v.stick_pose().is_none());
            }
        }
    }

    #[test]
    fn centered_stick_cannot_directly_drive_either_snare_dipole() {
        let p = Piece {
            released: true,
            ..Kit::default().pieces[SNARE]
        };
        for radius in [0., 0.45] {
            let mut v = Voice::new(SNARE, p);
            v.hit(p, radius, 0.78, 0.7);
            for _ in 0..120 {
                v.frame(p, 0.);
            }
            for i in [1, 12] {
                assert_eq!(v.bank.motion_squared(i) > 1e-12, radius > 0.);
            }
            assert_eq!(v.modes[13].weight, 0.);
        }
    }

    fn rimshot_at(rim_tip: f32) -> (Voice, Piece) {
        let p = Piece {
            rim_tip,
            ..Kit::default().pieces[SNARE]
        };
        let mut voice = Voice::new(SNARE, p);
        voice.rim(p, false, 0.82, 0.3);
        (voice, p)
    }

    #[test]
    fn rimshot_depth_loads_the_shaft_and_changes_the_balance_of_the_head_and_crack() {
        let strike = |rim_tip| {
            let (mut voice, p) = rimshot_at(rim_tip);
            assert!(voice.shoulder);
            assert!((voice.strike[0] * 100. - rim_tip).abs() < 1e-4);
            let speed = voice.tip_speed();
            let mut power = [0.; 2];
            for _ in 0..2400 {
                let frame = voice.frame(p, 0.);
                for i in 0..2 {
                    power[i] += frame[i].powi(2);
                }
            }
            let tone = voice.hoop[3].params.hz;
            voice.hit(p, 0.3, 0.5, 0.);
            assert!(!voice.shoulder);
            (speed, tone, power[0] / power[1])
        };
        let deep = strike(6.);
        let classic = strike(48.);
        let ping = strike(86.);
        assert!(deep.0 > classic.0 && classic.0 > ping.0);
        assert!(deep.1 < classic.1 && classic.1 < ping.1);
        assert!(deep.2 > 2. * ping.2);
    }

    #[test]
    fn classic_rimshot_loads_the_low_pair_briefly_without_suppressing_shallow_pings() {
        let strike = |rim_tip| {
            let (voice, _) = rimshot_at(rim_tip);
            let power = |m: &Resonator| dot(m.y, m.y);
            let low: f32 = voice.hoop[..2].iter().map(power).sum();
            let upper: f32 = voice.hoop[2..].iter().map(power).sum();
            (low / upper, voice.hoop[0].params.loss)
        };
        let (deep, free) = strike(6.);
        let (classic, loaded) = strike(48.);
        let (ping, _) = strike(86.);
        assert!(loaded < free);
        assert!(classic > 3. * deep && ping < 0.1);
    }

    #[test]
    fn cross_stick_preserves_a_ringing_wire_bed_until_an_explicit_choke() {
        let p = Kit::default().pieces[SNARE];
        let mut voice = Voice::new(SNARE, p);
        voice.hit(p, 0.32, 0.75, 0.);
        for _ in 0..480 {
            voice.frame(p, 0.);
        }
        let ringing = voice.wire_positions().unwrap();
        assert!(ringing.iter().flatten().any(|x| x.abs() > 1e-6));
        for angle in [0., 1.2] {
            voice.rim(p, true, 0.8, angle);
            assert_eq!(voice.wire_positions().unwrap(), ringing);
        }
        voice.choke();
        assert!(
            voice
                .wire_positions()
                .unwrap()
                .iter()
                .flatten()
                .all(|&x| x == 0.)
        );
    }

    #[test]
    fn cross_stick_damps_only_the_batter_projection_of_coupled_pairs() {
        let p = Kit::default().pieces[SNARE];
        let mut voice = Voice::new(SNARE, p);
        voice.rim(p, true, 0.8, 0.72);
        let before = voice.bank.y.clone();
        voice.damp_batter();
        for (i, j) in [(0, 14), (1, 12)] {
            let project = |bank: &Axes<PARTS>, a: f32, b: f32| {
                [
                    bank.first[i] * a + bank.first[j] * b,
                    bank.second[i] * a + bank.second[j] * b,
                ]
            };
            let [a, b] = [i, j].map(|k| voice.modes[k].participation);
            let far = project(&before, b, -a);
            let near = project(&before, a, b);
            if i == 0 {
                assert!(near[0] > 0. && far[0].abs() < 1e-6);
            } else {
                assert!(far.iter().all(|x| x.abs() > 0.01));
                assert!(near.iter().all(|x| x.abs() < 1e-6));
            }
            let after = project(&voice.bank.y, b, -a);
            assert!((after[0] - far[0]).abs() < 1e-6 && (after[1] - far[1]).abs() < 1e-6);
        }
        assert!(voice.bank.y.first[0] < before.first[0]);
        assert_eq!(voice.bank.y.first[10], before.first[10]);
    }

    #[test]
    fn cross_stick_releases_the_batter_when_the_next_stroke_lands() {
        let p = Kit::default().pieces[SNARE];
        let mut voice = Voice::new(SNARE, p);
        voice.rim(p, true, 0.8, 0.);
        for _ in 0..480 {
            voice.frame(p, 0.);
        }
        assert!(voice.contact > 1.);
        let hoop = voice.hoop[2].x;
        assert_ne!(hoop, [0.; 2]);
        voice.hit(p, 0.32, 0.75, 0.);
        assert_eq!(voice.contact, 0.);
        assert_eq!(voice.hoop[2].x, hoop);
    }

    #[test]
    fn a_light_snare_brush_tap_has_more_rustle_relative_to_head_load() {
        let mut p = Kit::default().pieces[SNARE];
        p.stick = BRUSH;
        let [soft, firm] = [0.08, 0.8].map(|speed| {
            let mut v = Voice::new(SNARE, p);
            v.hit(p, 0.34, speed, 0.);
            let (mut rustle, mut load) = (0., 0.);
            for _ in 0..1920 {
                v.frame(p, 0.);
                rustle += v.brush.sound.powi(2);
                load += v.brush.normal.powi(2);
            }
            (rustle, rustle / load)
        });
        assert!(soft.0 < firm.0);
        assert!(soft.1 > 4. * firm.1);
    }

    #[test]
    fn tom_tip_texture_falls_quickly_and_keeps_a_quieter_ring() {
        for id in 2..=4 {
            let mut p = Kit::default().pieces[id];
            let [wood, rods, felt] = [0, 4, 5].map(|stick| {
                p.stick = stick;
                let mut voice = Voice::new(id, p);
                voice.hit(p, 0.25, 0.73, 0.);
                let start = voice.attack;
                for _ in 0..960 {
                    voice.frame(p, 0.);
                }
                assert!(voice.attack < 0.03 * start);
                let tail = voice.body.as_ref().unwrap().tip_ring;
                let pressure = voice.filtered;
                assert!((0.02 * start..0.15 * start).contains(&tail));
                voice.hit(p, 0.34, 0.35, 0.5);
                assert_eq!(voice.body.as_ref().unwrap().tip_ring, tail);
                voice.choke();
                assert_eq!(voice.body.as_ref().unwrap().tip_ring, 0.);
                assert_ne!(pressure, [0.; 2]);
                assert_eq!(voice.filtered, pressure);
                start
            });
            assert!(rods > wood && felt < 0.5 * wood);
        }
    }

    #[test]
    fn harder_floor_strokes_bend_and_brighten_then_settle() {
        let p = Kit::default().pieces[4];
        let hit = |velocity| {
            let mut v = Voice::new(4, p);
            v.hit(p, 0.27, velocity, 0.);
            let mut glide = 0.;
            let mut head = 0.;
            let mut detail = 0.;
            for _ in 0..3360 {
                let [_, high] = v.frame(p, 0.);
                glide += v.glide;
                head += v.local[0].powi(2);
                detail += high.powi(2);
            }
            for _ in 3360..21600 {
                v.frame(p, 0.);
            }
            (glide / 3360., detail / head, v.glide)
        };
        let soft = hit(0.26);
        let hard = hit(1.);
        assert!(soft.0 < 0.03 && (0.07..0.20).contains(&hard.0));
        assert!(hard.1 > 5. * soft.1);
        assert!(hard.2 < 0.02);
    }

    #[test]
    fn a_floor_tom_radiates_the_first_ring_and_the_compression_mode() {
        let p = Kit::default().pieces[4];
        let mut voice = Voice::new(4, p);
        voice.hit(p, 0.27, 0.73, 0.);
        let mut energy = [0.; 3];
        for _ in 0..4320 {
            voice.frame(p, 0.);
            for (e, k) in energy.iter_mut().zip([0, 3, 14]) {
                *e += dot(voice.bank.y.pair(k), voice.bank.mic.pair(k)).powi(2);
            }
        }
        assert!(energy[0] > 0.);
        for partial in &energy[1..] {
            assert!((0.002..0.25).contains(&(partial / energy[0])));
        }
    }

    #[test]
    fn tom_strain_changes_membrane_stiffness_without_bending_the_air_or_shell() {
        let mut p = Kit::default().pieces[4];
        p.edge = [116., 100.];
        let mut v = Voice::new(4, p);
        v.bank.x.first[10] = 30.;
        v.bank.x.first[11] = 30.;
        v.bend(p);
        assert_eq!(v.glide, 0.);
        v.bank.x.first[0] = 4.;
        let loose = v.membrane_stretch(p, true);
        v.bank.x.first[0] = 0.;
        v.bank.y.first[0] = 4.;
        assert_eq!(loose, v.membrane_stretch(p, true));
        v.bend(p);
        let frequency = |k| {
            let phase = v.bank.phase.at(k);
            phase.sin.atan2(phase.cos) * RATE / TAU
        };
        for k in 10..12 {
            assert!((frequency(k) - v.modes[k].hz).abs() < 0.001);
        }
        let rise = |k| frequency(k).powi(2) - v.modes[k].hz.powi(2);
        assert!(rise(0) > 1.);
        // A detuned pair need not store the same fraction of its
        // restoring energy in the film. Compare fractional shifts after
        // removing the projected contribution of the cavity.
        let stiffness = |k: usize| v.modes[k].hz.powi(2) * v.modes[k].film;
        assert!((rise(0) / stiffness(0) - rise(14) / stiffness(14)).abs() < 1e-5);
        assert!(v.modes[0].film > v.modes[14].film);
        p.edge[1] = 156.;
        assert!(loose > 1.3 * v.membrane_stretch(p, true));
    }

    #[test]
    fn shell_and_air_neither_stretch_nor_follow_the_membranes() {
        for i in [KICK, SNARE, 2, 4, TIMP, TAIKO, ROTO] {
            let p = Kit::default().pieces[i];
            for variant in [0, 3] {
                let p = Piece { variant, ..p };
                let mut v = Voice::new(i, p);
                for k in [10, 11] {
                    if v.modes[k].hz > 0. {
                        v.bank.x.first[k] = 100.;
                        v.bank.y.first[k] = 100.;
                    }
                }
                v.bend(p);
                assert_eq!(v.glide, 0., "piece {i}, variant {variant}");
                let initial = v.bank.phase;
                v.bank.x.first[0] = 10.;
                v.bend(p);
                assert!(v.glide > 0.);
                assert_ne!(initial.sin[0], v.bank.phase.sin[0]);
                for k in [10, 11] {
                    assert_eq!(initial.sin[k], v.bank.phase.sin[k]);
                    assert_eq!(initial.cos[k], v.bank.phase.cos[k]);
                }
                if p.two_heads(i) {
                    assert!((0.0..1.).contains(&v.modes[14].film));
                }
            }
        }
    }

    #[test]
    fn kettle_short_waves_spend_mallet_energy_on_quiet_and_moving_heads() {
        let mut p = Kit::default().pieces[TIMP];
        let energy = |v: &Voice| {
            (13..v.count)
                .map(|k| v.modes[k].strain_energy(&v.bank, k))
                .sum::<f32>()
        };
        for mallet in 0..4 {
            p.mallet = mallet;
            for r in [0., 0.25, 0.66, 0.98] {
                let mut v = Voice::new(TIMP, p);
                for (strength, angle) in [(1., 0.8), (0.4, 0.8), (0.73, -0.6)] {
                    let before = energy(&v) + 0.014 * (7.0_f32 * strength).powi(2);
                    v.hit(p, r, strength, angle);
                    let after = energy(&v) + 0.014 * v.hands.points[0].stick.speed.powi(2);
                    assert!(after <= before + 1e-6, "{mallet} {r} {before} {after}");
                    assert!(energy(&v) > 0.);
                }
            }
        }
    }

    #[test]
    fn kettle_short_waves_cannot_pull_a_separating_mallet() {
        let p = Kit::default().pieces[TIMP];
        let mut v = Voice::new(TIMP, p);
        v.hit(p, 0.66, 1., 0.8);
        let ring = v.bank.y.clone();
        v.hit(p, 0.66, 0.01, 0.8);
        for k in 13..v.count {
            assert_eq!(ring.pair(k), v.bank.y.pair(k));
        }
    }

    #[test]
    fn kettle_piston_keeps_its_air_stiffness_as_tension_rises() {
        let p = Kit::default().pieces[TIMP];
        let v = Voice::new(TIMP, p);
        let piston = v.modes[5];
        let phase = piston.retuned(0.15, false);
        let shifted = phase.sin.atan2(phase.cos) * RATE / TAU;
        let change = shifted.powi(2) - piston.hz.powi(2);
        let expected = (0.54 * p.pitch(TIMP)).powi(2) * (1.15_f32.powi(2) - 1.);
        assert!((change / expected - 1.).abs() < 1e-4);
    }

    #[test]
    fn tom_air_ring_is_limited_separately_from_the_heads() {
        for id in 2..=4 {
            let p = Kit::default().pieces[id];
            let v = Voice::new(id, p);
            let air = &v.modes[11];
            let time = -6.908 / (RATE * air.loss.ln());
            let head_limit = 0.46 * p.decay(id);
            assert!((air.hz - placement::SOUND_SPEED / (2. * 0.0254 * p.depth)).abs() < 0.01);
            if id == 4 {
                assert!((time - head_limit).abs() < 0.002);
            } else {
                assert!(
                    time < head_limit && time > 0.28 && time < 0.45,
                    "{id} {time}"
                );
            }
            assert_eq!(v.modes[1].hz, p.head_pitch(0));
        }
    }

    #[test]
    fn the_quiet_tom_dipole_decays_slowly_but_remains_passive() {
        let retention = |level: f32, damping| {
            let mut p = Kit::default().pieces[2];
            p.damping = damping;
            let mut voice = Voice::new(2, p);
            voice.moving = 2;
            voice.bank.y.first[1] = level;
            for _ in 0..13440 {
                voice.radiate(1.);
            }
            voice.bank.x.first[1].hypot(voice.bank.y.first[1]) / level
        };
        let quiet = retention(0.001, 0.19);
        assert!((0.35..0.8).contains(&quiet), "{quiet}");
        assert!(retention(10., 0.19) < quiet * 0.6);
        assert!(retention(0.001, 0.9) < quiet * 0.6);
    }

    #[test]
    fn nagado_accents_lose_the_second_partial_faster_than_taps() {
        let p = Kit::default().pieces[TAIKO];
        let [quiet, loud] = [0.4, 1.].map(|speed| {
            let mut v = Voice::new(TAIKO, p);
            v.hit(p, 0.35, speed, 0.);
            let mut band = [0.; 2];
            for t in 0..14400 {
                v.frame(p, 0.);
                if t >= 6720 {
                    for (power, k) in band.iter_mut().zip([0, 2]) {
                        *power += v.bank.motion_squared(k) * v.bank.radiation[k].powi(2);
                    }
                }
            }
            band[1] / band[0]
        });
        assert!(loud > 0. && quiet > 2. * loud, "{quiet} {loud}");
    }

    #[test]
    fn nagado_preserves_the_note_and_radiates_upper_partials_at_two_tunings() {
        let mut p = Kit::default().pieces[TAIKO];
        for hz in [103., 133.] {
            p.transpose(TAIKO, hz);
            let mut v = Voice::new(TAIKO, p);
            v.hit(p, 0.35, 0.73, 0.);
            for _ in 0..4800 {
                v.frame(p, 0.);
            }
            let power = |n: usize| {
                (v.bank.x.first[n].powi(2) + v.bank.y.first[n].powi(2))
                    * v.bank.radiation[n].powi(2)
            };
            let second = power(2) / power(0);
            let third = power(5) / power(0);
            assert!(second > 0.05 && second < 1., "{hz} {second}");
            assert!(third > 0.015 && third < 1., "{hz} {third}");
        }
    }

    #[test]
    fn kick_rings_radiate_across_a_pickup_node_and_keep_moving_between_hits() {
        let p = Piece {
            inside: Some(0.5),
            ..Kit::default().pieces[KICK]
        };
        let mut voice = Voice::new(KICK, p);
        let pickup = surface::pickup(KICK, 3, p.close_mic().into())[0];
        assert!(pickup.abs() < 0.01);
        assert!(voice.bank.mic.first[3] < -0.05);
        assert!(voice.bank.mic.first[8] > 0.);
        voice.hit(p, 0.14, 0.73, 0.);
        for _ in 0..2400 {
            voice.frame(p, 0.);
        }
        let ring = (voice.bank.x.pair(3), voice.bank.y.pair(3));
        assert!(ring.0[0].hypot(ring.1[0]) > 0.01);
        voice.hit(p, 0.23, 0.4, 0.);
        assert_eq!(voice.bank.x.pair(3), ring.0);
        assert_eq!(voice.bank.y.pair(3), ring.1);
    }

    #[test]
    fn kick_ring_exchange_preserves_energy_and_only_loads_a_supported_head() {
        let p = Kit::default().pieces[KICK];
        let mut voice = Voice::new(KICK, p);
        let exchange = |v: &mut Voice, displacement| {
            let energy = |v: &Voice| {
                [0, 3]
                    .map(|k| v.bank.motion_squared(k) / v.bank.inverse_mass[k])
                    .iter()
                    .sum::<f32>()
            };
            v.bank.x.first[0] = displacement;
            v.bank.y.first[0] = 1.;
            v.bank.y.first[3] = 0.;
            let before = energy(v);
            v.exchange_rings(p);
            assert!((energy(v) / before - 1.).abs() < 1e-6);
            v.bank.y.first[3]
        };
        assert_eq!(exchange(&mut voice, 0.), 0.);
        let free = exchange(&mut voice, 1.);
        assert!(free != 0.);
        assert_eq!(exchange(&mut voice, -1.), -free);
        voice.hit(p, 0.12, 0.8, 0.);
        assert_eq!(exchange(&mut voice, 1.), free);
        for _ in 0..3600 {
            voice.frame(p, 0.);
        }
        assert!(exchange(&mut voice, 1.).abs() > free.abs());
        let released = Piece { buried: false, ..p };
        voice.frame(released, 0.);
        assert_eq!(exchange(&mut voice, 1.), free);
    }

    #[test]
    fn a_held_beater_raises_the_sounding_note_until_release() {
        let pitch = |buried, pressure| {
            let mut p = Kit::default().pieces[KICK];
            p.buried = buried;
            p.beater.pressure = pressure;
            let mut voice = Voice::new(KICK, p);
            voice.hit(p, 0.14, 0.5, 0.);
            let mut crossings = Vec::new();
            for n in 0..10080 {
                let before = voice.bank.x.first[0];
                voice.frame(p, 0.);
                if n >= 5280 && before < 0. && voice.bank.x.first[0] >= 0. {
                    crossings.push(n);
                }
            }
            let cycles = crossings.len() - 1;
            RATE * cycles as f32 / (crossings[cycles] - crossings[0]) as f32
        };
        let free = pitch(false, 0.55);
        let held = pitch(true, 0.55);
        assert_eq!(free, pitch(true, 0.));
        assert!((1.05..1.14).contains(&(held / free)), "{held} / {free}");
    }

    #[test]
    fn felt_compression_transfers_momentum_without_a_train_of_bounces() {
        let p = Kit::default().pieces[KICK];
        let mut voice = Voice::new(KICK, p);
        voice.hit(p, 0.14, 0.76, 0.);
        let momentum = voice.tip_speed() * p.beater.grams * 0.00072;
        let mut impulse = 0.;
        let mut contacts = 0;
        for _ in 0..1440 {
            let touching = voice.force > 0.;
            voice.frame(p, 0.);
            if !touching && voice.force > 0. {
                contacts += 1;
            }
            impulse += voice.force / RATE;
        }
        // Brief separations are possible while waves cross the head.
        assert!((1..=3).contains(&contacts), "{contacts} separate contacts");
        assert!(impulse > momentum && impulse < 2. * momentum);
        assert!((momentum - impulse - voice.tip_speed() * p.beater.grams * 0.00072).abs() < 1e-4);
    }

    #[test]
    fn a_soft_beater_unloads_before_the_held_foot_takes_over() {
        for material in [0, 4] {
            let mut p = Kit::default().pieces[KICK];
            p.variant = material;
            let mut v = Voice::new(KICK, p);
            v.hit(p, 0.14, 0.22, 0.);
            let mut last = 0.;
            let mut frames = 0;
            while v.hands.points[0].stick.active() {
                v.frame(p, 0.);
                if v.force > 0. {
                    last = v.force;
                }
                frames += 1;
                assert!(frames < 2400);
            }
            assert!(frames > 480 && last < 1., "{frames} frames, {last} N");
            assert!(v.tip_speed() <= 0.);
        }
    }

    #[test]
    fn a_new_kick_releases_the_previous_constraint_without_resetting_the_film() {
        let p = Kit::default().pieces[KICK];
        let mut voice = Voice::new(KICK, p);
        voice.hit(p, 0.14, 1., 0.);
        for _ in 0..3000 {
            voice.frame(p, 0.);
        }
        assert!(voice.hands.points[0].deflection.abs() > 1e-6);
        let prior = (voice.bank.x.pair(0), voice.bank.y.pair(0));
        voice.hit(p, 0.14, 0.34, 0.);
        assert_eq!(voice.hands.points[0].deflection, 0.);
        assert_eq!(voice.bank.x.pair(0), prior.0);
        assert_eq!(voice.bank.y.pair(0), prior.1);
    }

    #[test]
    fn a_soft_double_preserves_the_first_kick_load_without_exceeding_the_limit() {
        let p = Kit::default().pieces[KICK];
        let mut voice = Voice::new(KICK, p);
        voice.hit(p, 0.1, 1., 0.);
        for _ in 0..4800 {
            voice.frame(p, 0.);
        }
        let remaining = voice.kick_load;
        assert!(remaining > 0.5 && remaining < 1.);
        voice.hit(p, 0.1, 0.2, 0.);
        assert!(voice.kick_load > remaining && voice.kick_load < 1.);
        voice.hit(p, 0.1, 1., 0.);
        assert_eq!(voice.kick_load, 1.);
        voice.settle();
        assert_eq!(voice.kick_load, 0.);
    }

    fn incident(v: &Voice, p: Piece) -> pressure::Coupling {
        let g = placement::Geometry::new(&Kit::default());
        let receiver = g.instruments[v.id];
        let mut source = g.instruments[KICK];
        source.center = receiver.center + placement::Point::new(0.11, 0.22, 0.38);
        pressure::Receiver::new(v, p).project(
            &source,
            &receiver,
            placement::Ray::direct(source.center, receiver.center),
            false,
            [1.; 3],
        )
    }

    #[test]
    fn airborne_excitation_matches_the_full_bank_through_a_direct_strike() {
        for (id, p) in Kit::default().pieces.into_iter().enumerate() {
            let mut receiver = Voice::new(id, p);
            let mut reference = receiver.clone();
            let pressure = incident(&receiver, p);
            reference.moving = reference.count;
            for tick in 0..1800 {
                if tick == 1000 {
                    assert_ne!(receiver.field(), [[0.; 2]; PARTS]);
                    for v in [&mut receiver, &mut reference] {
                        v.hit(p, 0.56, 0.81, 0.6);
                    }
                }
                let drive = (tick as f32 * 0.02).cos() * 0.02;
                pressure.excite(&mut receiver, [drive, 0.], [0.; 2]);
                pressure.excite(&mut reference, [drive, 0.], [0.; 2]);
                assert_eq!(
                    receiver.frame(p, drive),
                    reference.frame(p, drive),
                    "piece {id} at {tick}"
                );
                assert_eq!(receiver.local, reference.local);
            }
        }
    }

    #[test]
    fn passive_receivers_run_nonlinear_updates_without_a_direct_attack() {
        for id in [4, CRASH] {
            let p = Kit::default().pieces[id];
            let mut v = Voice::new(id, p);
            let rate = TAU * v.modes[0].hz / RATE;
            let pressure = incident(&v, p);
            for t in 0..4099 {
                let drive = (t as f32 * rate).cos();
                pressure.excite(&mut v, [drive, 0.], [0.; 2]);
                v.frame(p, drive);
                assert_eq!(v.onset(), 0.);
            }
            assert_eq!(v.control_clock, 3);
            assert_eq!(v.age(), u32::MAX);
            assert_eq!(v.serial, 0);
            if metal(id) {
                assert!(v.moving > 8 && v.bank.motion_squared(8) > 0.);
            } else {
                assert!(v.glide > 0.);
            }
            v.hit(p, 0.5, 0.56, 0.1);
            assert_eq!(v.age(), 0);
            assert_eq!(v.control_clock, 3);
            v.retire();
            assert_eq!(v.control_clock, 0);
            assert_eq!(v.age(), u32::MAX);
        }
    }

    #[test]
    fn unstruck_surface_settles_without_leaving_frozen_motion() {
        let p = Kit::default().pieces[CRASH];
        let mut receiver = Voice::new(CRASH, p);
        incident(&receiver, p).excite(&mut receiver, [0.002, 0.], [0.; 2]);
        receiver.frame(p, 0.002);
        assert_ne!(receiver.field(), [[0.; 2]; PARTS]);
        receiver.ring = 0.;
        receiver.frame(p, 0.);
        assert_eq!(receiver.field(), [[0.; 2]; PARTS]);
    }

    #[test]
    fn tom_profiles_keep_the_note_while_the_batter_partial_moves() {
        let mut tom = Kit::default().pieces[3];
        tom.offsets[0][2] = 36;
        for profile in 0..4 {
            tom.tune(3, 110., profile);
            assert!((tom.pitch(3) - 110.).abs() < 0.001);
            let v = Voice::new(3, tom);
            assert_eq!(v.modes[1].hz, tom.head_pitch(0));
            assert_eq!(v.modes[13].weight, 0.);
        }
        tom.offsets = [[0; 12]; 2];
        tom.edge = [185., 240.];
        assert!((tom.pitch(3) - 124.).abs() < 2.);
        let mut voice = Voice::new(3, tom);
        tom.edge[1] = 185.;
        voice.configure(tom);
        assert_eq!(voice.modes[1].hz, 185.);
    }

    #[test]
    fn kettle_depth_moves_the_central_mode_without_retuning_the_principal() {
        let mut p = Kit::default().pieces[TIMP];
        p.transpose(TIMP, 145.);
        let full = Voice::new(TIMP, p);
        p.depth *= 0.5;
        let shallow = Voice::new(TIMP, p);
        assert!((full.modes[0].hz - 145.).abs() < 0.1);
        assert_eq!(shallow.modes[0].hz, full.modes[0].hz);
        assert!((125.0..131.0).contains(&full.modes[5].hz));
        assert!(shallow.modes[5].hz > full.modes[5].hz + 20.);
        assert!(shallow.modes[1].hz > full.modes[1].hz);
        assert!(full.modes[5].loss < full.modes[0].loss);
        assert!(full.modes[0].loss < full.modes[1].loss);
        assert!(full.modes[1].loss < full.modes[2].loss);
    }

    #[test]
    fn rototom_radiation_rejects_slow_motion_but_preserves_the_played_note() {
        for hz in [142., 221., 440.] {
            let [gain, a, b] = Voice::dipole_filter(ROTO, hz, 0.1016, false);
            let power = |f: f32| {
                let w = TAU * f / RATE;
                let numerator = gain * 2. * (1. - w.cos());
                let real = (1. - b) * w.cos() - a;
                let imag = (1. + b) * w.sin();
                numerator.powi(2) / (real.powi(2) + imag.powi(2))
            };
            assert!((power(hz) - 1.).abs() < 0.005);
            assert!(power(30.) < 0.01);
        }
    }

    #[test]
    fn rototom_air_loading_keeps_the_note_and_a_heavier_dipole_rings_longer() {
        let mut p = Kit::default().pieces[ROTO];
        p.transpose(ROTO, 287.);
        let clear = Voice::new(ROTO, p);
        p.heads[0] = 2;
        let twin = Voice::new(ROTO, p);
        assert_eq!(twin.modes[0].hz, clear.modes[0].hz);
        assert!((460.0..485.0).contains(&twin.modes[1].hz));
        assert!(twin.modes[1].loss > clear.modes[1].loss);
        assert_eq!(twin.modes[2].loss, clear.modes[2].loss);
        p.variant = 1;
        let muted = Voice::new(ROTO, p);
        assert!(muted.modes[0].loss < twin.modes[0].loss);
        assert_eq!(muted.modes[1].loss, twin.modes[1].loss);
    }

    #[test]
    fn open_frame_tip_and_dipole_have_independent_histories() {
        let mut p = Kit::default().pieces[ROTO];
        let [clear, twin] = [0, 2].map(|head| {
            p.heads[0] = head;
            let mut v = Voice::new(ROTO, p);
            v.hit(p, 0.5, 0.73, 0.);
            let mut texture = 0.;
            for _ in 0..4800 {
                let [tone, detail] = v.frame(p, 0.);
                assert!(tone.is_finite());
                texture += detail * detail;
            }
            let partial = |i: usize| v.bank.motion_squared(i) * v.bank.radiation[i].powi(2);
            (texture, partial(1) / partial(0))
        });
        assert!(twin.0 > 0. && clear.0 > 10. * twin.0, "{clear:?} {twin:?}");
        assert!(clear.1 > 0. && twin.1 > clear.1 * 5., "{clear:?} {twin:?}");
    }

    #[test]
    fn even_lug_changes_move_pitch_without_splitting_or_adding_a_direction() {
        let mut p = Kit::default().pieces[ROTO];
        let uniform = p.pitch(ROTO);
        p.offsets[0].fill(100);
        let v = Voice::new(ROTO, p);
        assert!((v.modes[0].hz / uniform - 2_f32.powf(1. / 12.)).abs() < 1e-5);
        for k in 0..v.count {
            assert_eq!(v.bank.phase.at(k).split, [0.; 2]);
        }
    }

    #[test]
    fn rotating_a_pair_of_tight_lugs_swaps_the_fast_and_slow_dipoles() {
        let mut p = Kit::default().pieces[ROTO];
        p.lugs = 8;
        let [mut a, mut b] = [0, 2].map(|n| {
            let mut q = p;
            q.offsets[0][n] = 100;
            q.offsets[0][n + 4] = 100;
            Voice::new(ROTO, q)
        });
        assert!(a.bank.phase.at(1).split[0] < 0. && b.bank.phase.at(1).split[0] > 0.);
        for v in [&mut a, &mut b] {
            v.bank.y.set(1, [1., 1.]);
            for _ in 0..1500 {
                v.bank.step(1, 1.);
            }
        }
        let (x, y) = (a.bank.x.pair(1), b.bank.x.pair(1));
        assert!((x[0] - x[1]).abs() > 0.01);
        assert!((x[0] - y[1]).abs() < 0.0001);
        assert!((x[1] - y[0]).abs() < 0.0001);
        assert!((a.bank.motion_squared(1) - 2. * a.modes[1].loss.powi(3000)).abs() < 0.0005);
    }
    #[test]
    fn old_kits_have_no_contact_and_new_kits_validate_both_sides() {
        let mut kit = Kit::default();
        let mut old = serde_json::to_value(kit.pieces[KICK]).unwrap();
        old.as_object_mut().unwrap().remove("liner");
        old.as_object_mut().unwrap().remove("felt");
        assert!(serde_json::from_value::<Piece>(old).unwrap() == kit.pieces[KICK]);
        kit.pieces[KICK].liner = [2., 0.3];
        kit.pieces[KICK].felt.heads = [false, true];
        assert!(kit.valid());
        assert!(serde_json::from_value::<Kit>(serde_json::to_value(kit).unwrap()).unwrap() == kit);
        for bad in [-1., 8.1, f32::NAN, f32::INFINITY] {
            kit.pieces[KICK].liner = [1., bad];
            assert!(!kit.valid());
        }
        kit.pieces[KICK].liner = [0., 1.];
        kit.pieces[SNARE].liner = [0., 1.];
        assert!(!kit.valid());
    }
    #[test]
    fn pressing_each_head_shortens_its_own_tap_and_leaves_shell_air_alone() {
        let mut p = Kit::default().pieces[KICK];
        let loss = |p| Voice::new(KICK, p).modes.map(|m| m.loss);
        let initial = loss(p);
        p.liner = [2., 0.];
        let top = loss(p);
        p.liner = [0., 2.];
        let front = loss(p);
        p.liner = [2., 2.];
        let both = loss(p);
        assert!(front[12] < top[12]);
        assert!(top[1] < front[1]);
        assert!(both[0] < front[0] && both[0] < top[0]);
        for k in [10, 11] {
            assert_eq!(initial[k], both[k]);
        }
        let mut v = Voice::new(KICK, p);
        v.hit(p, 0.10, 0.80, 0.);
        for _ in 0..1000 {
            v.frame(p, 0.);
        }
        let xy = (v.bank.x.pair(0), v.bank.y.pair(0));
        p.close = 13.;
        v.configure(p);
        assert_eq!(xy, (v.bank.x.pair(0), v.bank.y.pair(0)));
        assert_eq!(v.modes.map(|m| m.loss), both);
        p.liner = [0., 0.];
        v.configure(p);
        assert_eq!(v.modes.map(|m| m.loss), initial);
    }
    #[test]
    fn felt_strip_follows_its_chord_and_the_chosen_head() {
        let mut p = Kit::default().pieces[KICK];
        p.felt.heads = [false, true];
        let mut v = Voice::new(KICK, p);
        // Each dipole now moves both films, predominantly its own.
        assert!(v.modes[12].strip_drag[0] > v.modes[1].strip_drag[0]);
        assert!(v.modes[1].strip_drag[0] > 0.);
        let off_center = v.modes[0].strip_drag[0];
        p.felt.offset = 0.;
        p.felt.heads = [true, false];
        v.configure(p);
        assert!(v.modes[0].strip_drag[0] > off_center);
        let [across, along] = v.modes[1].strip_drag;
        assert!(along > across);
        assert!(across > v.modes[12].strip_drag[0]);
        assert!(v.modes[12].strip_drag[0] > 0.);
        p.felt = Felt::default();
        v.configure(p);
        assert!(v.modes.iter().all(|m| m.strip_drag == [0.; 2]));
        p.felt.width = f32::NAN;
        assert!(!p.felt.valid(KICK));
    }
    #[test]
    fn internal_resistance_is_passive_and_finite_at_extremes() {
        for size in [6., 22., 30.] {
            let mut p = Kit::default().pieces[KICK];
            p.size = size;
            p.gels[0] = Gel {
                xy: [0.35, 0.],
                grams: 10.,
            };
            for damp in [0., 1.] {
                p.damping = damp;
                p.liner = [0.; 2];
                let base = Voice::new(KICK, p);
                p.liner = [8.; 2];
                p.felt = Felt {
                    heads: [true; 2],
                    width: 4.,
                    offset: 90.,
                };
                let mut v = Voice::new(KICK, p);
                for k in 0..v.count {
                    if base.modes[k].hz == 0. {
                        // No liner or strip may reactivate a retired oscillator.
                        assert_eq!(v.modes[k].hz, 0.);
                        assert_eq!(v.modes[k].loss, 0.);
                        assert_eq!(v.modes[k].strip_drag, [0.; 2]);
                    } else {
                        assert!(v.modes[k].loss > 0. && v.modes[k].loss <= base.modes[k].loss);
                    }
                }
                for t in 0..20000 {
                    if t % 4300 == 0 {
                        v.hit(p, 0.10, 1., 0.);
                    }
                    assert!(v.frame(p, 0.).into_iter().all(f32::is_finite));
                }
            }
        }
    }
}
