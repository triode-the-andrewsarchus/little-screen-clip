//! Bowed plates. The calibrated model uses fitted or free-plate modes.
//! Custom blanks replace their frequencies, vectors and splitting as a unit.
use super::*;
use surface::construction::{CONTACT_BANDS, CONTACT_WAVES, CUP_START};
mod aperture;

#[derive(Clone, Copy, Default)]
pub(super) struct Blow {
    excitation: [f32; 3],
    bow: f32,
    cup: f32,
    treble: [f32; CONTACT_WAVES],
    shoulder: bool,
    edge_scatter: f32,
}
pub(super) use aperture::Aperture;
use aperture::HatMode;
mod solved;
#[cfg(test)]
mod validation;

// A one-shot grab releases on the next strike. A pressure sensor keeps
// the hand on the edge until the controller explicitly releases it.
#[derive(Clone, Default)]
pub(in super::super) struct Grip {
    held: u8,
    manual: bool,
    initial: f32,
    pub(super) scale: f32,
    pub loss: f32,
}

impl Grip {
    pub fn set(&mut self, pressure: u8) {
        if pressure > self.held {
            self.initial = 1.;
        }
        self.held = pressure;
    }
    pub fn grab(&mut self) {
        self.initial = 1.;
        self.manual = true;
    }
    pub fn advance(&mut self) {
        let force = if self.manual {
            1.
        } else {
            self.held as f32 / 127.
        };
        // Short, bright modes dissipate first. The remaining oscillations
        // couple less effectively to the gripped patch.
        self.loss = self.scale * force * (0.32 + 0.68 * self.initial);
        self.initial *= 0.99991;
    }
}

struct PlateMode {
    hz: f32,
    t60: f32,
    level: f32,
}
// A broader, heavier cup moves its strongest modes down in frequency.
// Contact with the felt washer dissipates more of those modes' energy.
fn cup_response(hz: f32, p: Piece) -> f32 {
    let diameter = p.size * p.plate.bell;
    let center = 7100. * (p.thickness / 1.4).sqrt() / (1. + (diameter / 5.04).powi(2));
    1. / (1. + ((hz - center) / (0.18 * center)).powi(2))
}

// Concentrate a cup strike around the stiff bell. On rides the
// second bending band also contributes to the initial metallic ping.
// The bell diameter shifts both bands without retuning the whole plate.
fn cup_contact(id: usize, hz: f32, p: Piece) -> f32 {
    let ping = cup_response(hz, p);
    if id == RIDE {
        let upper = cup_response(0.55 * hz, p);
        0.05 + 7.1 * ping.powi(2) + 4.6 * upper.powi(2)
    } else {
        0.078 + 6.5 * ping * ping.sqrt()
    }
}

// Relative venting fitted to crash demos, not open area percentages.
// Six and eight large cutouts remove comparable fractions of the disc.
// Dense bores vent the plate even near the cup.
const CRASH_VENTS: [f32; 5] = [0., 1., 1.1, 1.2, 2.5];

// Low-frequency motion cancels between the two faces of a free plate.
// Scale the displaced air to an 18-inch reference. Paired hats retain
// their low-frequency pulse from the air trapped between the plates.
fn radiation(id: usize, p: Piece, hz: f32, solved: bool) -> f32 {
    // Broad edge strikes radiate a low bending pulse before the wash.
    // Scale this shoulder with diameter, leaving the high bank alone.
    let shoulder = 1. / (1. + (hz * p.size / 18000.).powi(6));
    let (gain, cutoff) = match id {
        HAT => {
            // As contact releases, the middle register of the bow opens
            // up. Long waves radiate weakly while the edges still graze.
            // Keep the low note of a completely separated upper plate.
            let mid = 1. / (1. + ((hz * p.size / 14. - 2360.) / 970.).powi(4));
            (
                (0.94 - 0.56 * p.open + 0.18 * p.open.powi(8))
                    * (1. + (1.02 * p.open - 0.53) * mid),
                1140. * 14. / p.size * p.open * (1. - 0.77 * p.open.powi(6)),
            )
        }
        SPLASH if p.holes == 0 => {
            // The free disc uses a fixed observer. Its sparse low modes
            // project more strongly than the solved surface averages.
            let pulse = if solved { 1.25 } else { 0.5 };
            (1.06 * (1. + pulse * shoulder), 2180. * 18. / p.size)
        }
        SPLASH => (0.58, 2550. * 18. / p.size),
        CHINA if p.holes == 0 => {
            // The fitted flange has a much stronger long-wave ring than
            // the integrated pressure from the solved shell.
            let pulse = if solved { 0.40 } else { -0.44 };
            (0.94 * (1. + pulse * shoulder), 2750. * 18. / p.size)
        }
        CHINA => (0.70, 3150. * 18. / p.size),
        RIDE => (0.70, 500. * 21. / p.size),
        CRASH if p.holes == 0 => {
            // Broad dip between the low plate ring and the bright
            // wash, estimated from 16–20 inch solid crashes.
            let f = hz * (p.size / 18.);
            let mid = 1. / (1. + ((f - 1500.) / 725.).powi(4));
            (
                0.76 * (1. + 0.5 * shoulder) * (1. - 0.32 * mid) * (1. + 2.5 * crash_flex(hz, p)),
                1060. * 18. / p.size * (1. + p.plate.lip),
            )
        }
        _ => (
            0.8,
            940. * (18. / p.size) * (1. + p.plate.lip) * (1. + 0.75 * CRASH_VENTS[p.holes]),
        ),
    };
    gain * hz / (cutoff * cutoff + hz * hz).sqrt() * (p.size / 18.).powi(2)
}

// Solid crashes radiate a short, low bending pulse on an edge hit.
// Track the band with diameter, independent of the longer bow tone.
fn crash_flex(hz: f32, p: Piece) -> f32 {
    1. / (1. + ((hz * p.size / 18. - 445.) / 130.).powi(4))
}

// The bow and edge share the low bending band of the same ride.
fn ride_flex_hz(p: Piece) -> f32 {
    (425. * (21. / p.size) * (p.thickness / 1.4).sqrt()).clamp(180., 1100.)
}

fn ride_flex(hz: f32, p: Piece) -> f32 {
    if p.holes == PRACTICE {
        return 0.;
    }
    let center = ride_flex_hz(p);
    1. / (1. + ((hz / center - 1.) * 4.).powi(4))
}

fn fitted_resonance(id: usize, p: &Piece, k: usize, cut: f32) -> (f32, f32, f32) {
    let g = p.plate;
    let bottom = id == HAT && k % 2 == 1;
    let index = if id == HAT { k / 2 * 2 } else { k };
    let t = index as f32 / (PARTS - 1) as f32;
    let irregular = (index as f32 * 73.42).sin();
    let edge = (1. - t).powi(2);
    // Bending frequency scales as thickness / radius² and with the
    // square root of specific stiffness. Outer modes see thinner stock.
    let thickness = p.thickness * (1. - g.taper * edge);
    let shape = (0.84 + 0.34 * g.bow) * (1. - 0.65 * g.lip * edge);
    let base = 310. * thickness * (18. / p.size).powi(2) * [1., 1.06, 0.88, 0.95][p.material];
    let spread = 0.05 + 0.35 * g.hammer + cut;
    let ratio = 1. + t * (8. + 36. * t) + irregular * spread;
    let pair = if bottom { g.bottom_ratio } else { 1. };
    (base * shape * ratio * pair, t, irregular)
}

fn resonance(id: usize, p: Piece, k: usize) -> PlateMode {
    let cut = [0., 0.13, 0.19, 0.28, 0.47][p.holes];
    let (hz, t, irregular) = if surface::free_plate::applies(id) {
        surface::free_plate::resonance(k, &p, cut)
    } else {
        fitted_resonance(id, &p, k, cut)
    };
    let hz = (hz * [1., 0.87, 1.16, 0.94, 1.05][p.variant]).max(32.);
    response(id, p, hz, t, irregular, cut)
}

// Loss and broad contact weighting for the same 48 retained families
// in either model. The solved model has no synthetic casting perturbation.
fn response(id: usize, p: Piece, hz: f32, t: f32, irregular: f32, cut: f32) -> PlateMode {
    let g = p.plate;
    let center = if id == RIDE { 2700. } else { 5500. } * (0.72 + g.grooves * 0.5);
    let brightness = [1., 1.15, 0.88, 0.91][p.material];
    let efficiency = brightness * (0.95 + t.sqrt()) * 0.16 / (1. + (hz / center).powi(2));
    let level = efficiency * (1. + cut * irregular) * (1. + (g.grooves - 0.5) * t);
    // For hats store seconds per unit of sustain. The performer
    // controls the sustain while both modal banks keep vibrating.
    let sustain = if id == HAT { 1. } else { p.decay(id) };
    let t60 = sustain * (1. - 0.72 * t) * (1. + irregular * 0.43 * g.hammer);
    let near_mount = (g.bell * 4.).min(1.) * cup_response(hz, p);
    let t60 = t60 / (1. + near_mount * (2.7 + 7.5 * g.mount));
    let t60 = if id == CRASH && p.holes == 0 {
        t60 / (1. + 7.75 * crash_flex(hz, p))
    } else if id == RIDE {
        // The bow carries energy well after the local cup ping has
        // faded. Broad empirical weighting from the ride recordings.
        let bow = 1. / (1. + (hz / 2450.).powi(8));
        let sustain = if p.holes == PRACTICE { 0.64 } else { 0.82 };
        let sustained = sustain + 1.2 * near_mount + 0.72 * (hz / 1900.).min(1.).powi(2);
        // The stronger low motion also loses energy faster. Without
        // this loss it builds up into a drone in continuous playing.
        let coupled = ride_flex(hz, p);
        let waist = cup_response(1.58 * hz, p);
        t60 * (1. + bow * sustained)
            / (1. + 0.8 * near_mount.powi(2) + 1.85 * coupled + 0.78 * waist)
    } else if matches!(id, CHINA | SPLASH) && p.holes == 0 {
        // Longer waves survive the initial spray of short partials.
        let reach = if id == SPLASH { 2920. } else { 2300. };
        t60 * (1. + 1.19 / (1. + (hz / reach).powi(6)))
    } else {
        t60
    };
    PlateMode { hz, t60, level }
}

// For an N-hole ring, only angular pairs with N dividing 2m can
// split. Two rings can also couple through their common symmetry.
// First radial branch only. See drum-calibration.md for the flat
// annulus calculation with model::cutouts and its limitations.
fn plate_split(id: usize, k: usize, p: Piece) -> Pair {
    let index = if id == HAT { k / 2 } else { k };
    let cut = match (p.holes, index) {
        (1, 3) => -0.036,
        (1, 6) => 0.022,
        (2, 4) => -0.019,
        (3, 2) => -0.0016,
        (3, 6) => 0.004,
        _ => 0.,
    };
    // Holes lie half a pitch from x, so the perturbation is diagonal
    // in the cosine/sine basis. Hammering adds its own fixed axis.
    if (matches!(id, RIDE | HAT) || (matches!(id, CRASH | CHINA | SPLASH) && p.holes == 0))
        && surface::radial(id, k, 1.).0 != 0
    {
        let (s, c) = (k as f32 * 2.4).sin_cos();
        let split = p.plate.hammer
            * match id {
                HAT => 0.038,
                CRASH => 0.055,
                _ => 0.017,
            };
        [cut + split * c, split * s]
    } else {
        [cut, 0.]
    }
}

// Half-angle tangent parameterization for lossless two-wave scattering.
fn cayley(t: f32) -> Pair {
    [(1. - t * t) / (1. + t * t), 2. * t / (1. + t * t)]
}

impl Voice {
    pub(super) fn cymbal(&mut self, p: Piece) {
        self.count = PARTS;
        self.wash.configure(self.id, p);
        if let Some(s) = &self.construction {
            self.wash.on_blank(self.id, p, s);
            if let Some(path) = &mut self.wash.scatter {
                path.tune_contact(self.id, s);
            }
        } else if let Some(scatter) = &mut self.wash.scatter {
            scatter.configure(self.id, p, &self.wash.bands, None);
        }
        // Linearized amplitude loss per sample, relative to a crash at
        // 100 dB/s. Larger, heavier plates retain more of their motion.
        let rate = match self.id {
            RIDE => 0.89,
            SPLASH => 1.9,
            CHINA => 1.12,
            _ => 1.,
        };
        self.grip.scale =
            rate * (18. / p.size).sqrt() * 100. * std::f32::consts::LN_10 / (20. * RATE);
        if self.id == HAT {
            // Low mechanical stand resonance and the short air pulse
            // between the plates. Both persist through a pedal rebound.
            self.rim_contact.configure(p);
            if let Some(s) = &self.construction {
                self.rim_contact.geometry(s, p);
            }
            // The top plate also loads the clutch. Scale its fitted band
            // down with diameter, independently of the foot linkage.
            let clutch = 235. * 14. / p.size;
            self.hoop[3].configure(clutch, 0.49, 0.15);
            self.hoop[4].configure(clutch * (1.48 + 0.48 * p.plate.mount), 0.31, 0.126);
            let vent = self.rim_contact.vent;
            // Approximate the thin air gap's first radial pressure mode.
            // Interpolate the first nonzero rigid (J1) and open (J0)
            // boundary roots using the seat and perforation leakage.
            let root = 3.83171 + (2.40483 - 3.83171) * vent;
            let radial = root * placement::SOUND_SPEED / (TAU * 0.0127 * p.size);
            self.rim_contact.air.configure(radial, 0.015, 0.011);
            // Foot motion also loads the lower stand through the linkage.
            // Opposite residues model relative motion at the clutch. The
            // low thump builds after impact as the two modes dephase.
            self.hoop[0].configure(61., 0.28, 0.484);
            self.hoop[2].configure(75., 0.28, -0.475);
            self.hoop[1].configure(
                (165. + 90. * vent) * 14. / p.size,
                0.147 - 0.024 * vent,
                0.33 - 0.06 * vent,
            );
        }
        // Effective bending mass. Integrating a linear radial taper
        // over the disc gives mean thickness h * (1 - 2*taper/3).
        let area = PI * (p.size * 0.0127).powi(2);
        let mass = area * p.thickness * 8.86 * (1. - 2. * p.plate.taper / 3.);
        // Free-plate shapes are scaled to this same area-mean square.
        let modal_mass = (mass * 0.14).max(0.03);
        if self.id == HAT {
            // Two small rotations around a compliant clutch. For a thin
            // disc I = MR²/4, so a unit-radius tip has lever R/sqrt(I).
            let mass = self.construction.as_ref().map_or(mass, |s| s.top.mass);
            let arm = 2. / mass.max(0.03).sqrt();
            let mount = p.plate.mount;
            self.hands
                .pivot
                .configure(18. + 16. * mount, 0.56 - 0.28 * mount, arm);
        }
        for (k, m) in self.modes.iter_mut().enumerate() {
            let ratio = if self.id == HAT && k % 2 == 1 {
                p.plate.bottom_ratio
            } else {
                1.
            };
            let hat = if let Some(solution) = &self.construction {
                solved::configure(&mut self.bank, m, k, self.id, p, solution)
            } else {
                self.bank.observer.set(k, [1., 0.42]);
                self.bank.inverse_mass[k] = 1. / (modal_mass * ratio);
                let mode = resonance(self.id, p, k);
                m.asymmetry = plate_split(self.id, k, p);
                m.configure(mode.hz, mode.t60, mode.level);
                self.bank.radiation[k] = radiation(self.id, p, m.hz, false);
                HatMode::new(mode, 1., 1.)
            };
            if let Some(gap) = &mut self.aperture {
                gap.modes[k] = hat;
            }
            self.bank.absorption[k] = 0.65 + 0.000118 * m.hz;
        }
        if let Some(paths) = &mut self.wash.scatter {
            paths.prepare_turns(self.id, p, &self.modes, self.construction.as_deref());
        }
        if let Some(gap) = &mut self.aperture {
            self.rim_contact
                .prepare(&self.bank, self.hands.pivot.params.weight);
            gap.tune(
                &mut self.modes,
                &mut self.bank,
                p,
                self.construction.is_some(),
                self.glide,
                false,
            );
        }
    }
    // Convert normal impulse to excitation of the unresolved partials.
    // Store the gains at strike time. The contact solver supplies the
    // impulse on every sample, including any subsequent tip contacts.
    pub(super) fn plate_excitation(&mut self, p: Piece, r: f32, v: f32, hardness: f32) {
        let bow = (r / p.plate.bell.max(0.01)).min(1.);
        let edge = if matches!(self.id, CHINA | SPLASH) {
            0.18 + 0.82 * bow * bow
        } else {
            1.
        };
        let rasp = (0.5 + 0.65 * r) * p.hardness().sqrt() * edge;
        let (attack, wash) = if self.id == HAT {
            // Even a light tap launches short waves. The pedal suppresses
            // much of the edge motion but the upper bow is still free.
            let drive = v.powf(1.15);
            let loose = 1. - self.wash.pair_contact;
            (
                0.45 + 0.55 * v,
                drive + (0.03 + 0.31 * loose) * (1. - drive).powi(2),
            )
        } else {
            (1., bow)
        };
        // Reference stroke at 7 m/s with a 16 g effective mass. The
        // thicker ride sends less energy into the diffuse wash.
        let response = if self.id == RIDE { 2. } else { 1.38 };
        let scale = 1. / (7. * response * (0.016 * p.stick_mass()).sqrt());
        let excitation = &mut self.hands.points[0].plate.excitation;
        *excitation = [hardness * attack, rasp, rasp * wash].map(|x| x * scale);
        // Sample incidence before drawing the per-mode surface texture.
        // A broader patch excites less top end. The spread is empirical.
        let tilt = if p.stick < 4 {
            (self.noise >> 4) as i16 as f32 / 32768.
        } else {
            0.
        };
        if self.id == RIDE {
            // Moving off the cup trades the short tap for rasp. The outer
            // bow also drives a slower wash that can survive the next hit.
            let rim = ((r - 0.70) / 0.26).clamp(0., 1.);
            let rim = rim * rim * (3. - 2. * rim);
            self.wash.bow_focus = surface::bow_pickup(self.listener, self.strike);
            self.wash.edge = rim;
            self.wash.bow = ((r - p.plate.bell) / 0.18).clamp(0., 1.) * (1. - rim * rim);
            // Perforated cups spread the impulse into the wash instead
            // of concentrating the contact sound in a dark ping.
            let cup = (1. - self.wash.fine) * (1. - bow);
            let rolloff = if self.wash.solved_ride { 0.24 } else { 0.32 };
            self.wash.tip_band = 0.77 - rolloff * cup + 0.12 * tilt * bow;
            // Solved cups already radiate a local ping through the modal
            // pickup. Leave less of the same contact in the diffuse path.
            let (cup_attack, cup_wash) = if self.wash.solved_ride {
                // The stiff cup radiates a more efficient transient
                // than the bow. Fit their relative levels before any
                // per-hit normalization. Taper into the flexing bow.
                excitation[0] *= 1. + 2.3 * (1. + bow) * cup;
                excitation[1] *= (1. - 1.2 * cup).max(0.);
                (0.27, 1. - 0.55 * cup)
            } else {
                (2.5, 1.)
            };
            excitation[0] *= (1. + 0.30 * rim) * (1. + cup_attack * cup);
            excitation[1] *= (1. - 0.78 * rim) * (0.1 + 0.9 * bow);
            // Gentle bow strokes excite fewer short wavelengths.
            let pressure = 1. - (1. - v) * self.wash.bow;
            self.wash.tip_band *= 0.77 + 0.23 * pressure;
            excitation[2] *= 0.61 + 0.39 * pressure;
            excitation[2] *= cup_wash;
            excitation[0] *= 1. + 0.21 * tilt;
            excitation[1] *= 1. + 0.06 * tilt;
            excitation[2] *= 1. + 0.21 * tilt;
            if self.wash.fine > 0. {
                excitation[2] *= 1. + 2. * (1. - bow) * self.wash.fine;
            }
        } else if self.id == HAT {
            self.hat_excitation(p, r, v, tilt);
        } else {
            self.edge_excitation(p, r, v, tilt);
        }
    }

    fn edge_excitation(&mut self, p: Piece, r: f32, v: f32, tilt: f32) {
        // Kinetic energy relative to the reference stick, with an
        // effective thickness correction. The surviving slow wash
        // helps the next contact scatter into short bending waves.
        // Only modify this blow, never rescale the existing tail.
        let incident = v * v * (p.stick_mass() / 0.016) * (0.90 / p.thickness).sqrt();
        let energy = incident + 0.06 * self.rasp.powi(2);
        let excitation = &mut self.hands.points[0].plate.excitation;
        // Fitted saturation curves. The tip is audible before the
        // slow wash develops, and the fastest band opens last.
        let [tip, slow, fast]: [f32; 3] = if self.id == CRASH {
            [0.15, 0.16, 0.26]
        } else {
            [0.40, 0.24, 0.38]
        };
        let fraction = |x: f32, knee: f32| x / (x + knee);
        excitation[0] *= 0.13 + 1.12 * fraction(energy, tip);
        excitation[1] *= 0.04 + 1.08 * fraction(energy.powi(2), slow.powi(2));
        excitation[2] *= 0.018 + 1.10 * fraction(energy.powi(4), fast.powi(4));
        // Only the free edge transfers most of the impulse into
        // a wash. The upturned China flange starts farther in.
        let (start, sensitivity) = if self.id == CRASH {
            (0.63, 0.978 - 0.04 * v)
        } else {
            (0.59 - 0.18 * p.plate.lip, 0.967 - 0.077 * v)
        };
        let rim = ((r - start) / 0.19).clamp(0., 1.);
        self.wash.bow = if p.holes == 0 {
            (1. - self.wash.drilled) * (1. - rim * rim * (3. - 2. * rim))
        } else {
            0.
        };
        let wash = 1. - self.wash.bow * sensitivity;
        excitation[0] *= 1. + 0.24 * tilt;
        excitation[1] *= wash * (1. - 0.18 * tilt);
        excitation[2] *= wash * (1. + 0.42 * tilt);
    }

    fn hat_excitation(&mut self, p: Piece, r: f32, v: f32, tilt: f32) {
        // Only a blow delivered against touching rims launches this
        // scatter. Closing over a free stroke must brake its motion.
        self.wash.rim_drive = self.wash.pair_contact * (1. - p.open);
        self.wash.pressure_loss = 0.;
        if p.tip == SHOULDER {
            self.wash.tip_band = 0.;
            return;
        }
        self.wash.tip_band = v + 0.12 * tilt;
        self.hands.points[0].plate.edge_scatter = (1. - self.wash.tip_band.clamp(0., 1.)).powi(2);
        if p.stick >= 4 {
            return;
        }
        let excitation = &mut self.hands.points[0].plate.excitation;
        // A glancing strike near the rim trades a sharp tick
        // for a wider patch of rubbing edges. The local angle
        // varies with the same incidence drawn for tip colour.
        let pressed = self.wash.rim_drive;
        // Clamping redirects energy into short contact waves. Fit
        // their level against whole-kit playback, where the solved
        // pair loses more coherent bow radiation than the simple pair.
        let contact = if self.construction.is_some() {
            1.14 + 1.07 * pressed
        } else {
            1. + 0.83 * pressed
        };
        for gain in excitation.iter_mut() {
            *gain *= contact;
        }
        let grazing = ((r - 0.45) * 2.5 + 0.68 * tilt).clamp(0., 1.);
        excitation[0] *= 1. - pressed * (0.10 + 0.48 * grazing);
        excitation[2] *= 1. - pressed * (0.25 + 0.12 * grazing);
        // A light tap leaves the contact patch clamped. Stronger
        // strikes briefly unload it, letting the shimmer carry.
        self.wash.pressure_loss = pressed * (0.00020 * (1. - grazing) + 0.00033 * (1. - v).powi(2));
    }

    pub(super) fn plate_contact(&mut self, p: Piece, impulse: f32, blow: Blow) {
        let [mut attack, mut rasp, mut wash] = blow.excitation;
        if self.id == RIDE {
            // The tip rebounds quickly on the bow. Separate its short
            // direct impulse from the quieter spray of bending waves.
            let bow = if p.holes == 0 { blow.bow } else { 0. };
            // The measured contact launches a packet even on the cup,
            // where there is little tangential stick noise. A turned edge
            // already drives a separate flexural swell.
            if self.wash.solved_ride
                && let Some(path) = &mut self.wash.scatter
                && path.path[0] != 0
            {
                let pulse = attack * impulse * (1. - self.wash.drilled);
                // The cup now carries part of the impact in local modes.
                // Divert new energy from long bow returns, preserving
                // waves already in flight from either hand.
                path.excite_treble(pulse * (1. - 0.24 * blow.cup), blow.treble);
                // Some of the bow impulse now leaves through the
                // short contact bands instead of broadband spray.
                let patch = bow * self.wash.bow_spread;
                rasp *= 1. - 0.4 * patch;
                let drive = pulse * (1. - 0.68 * blow.cup) * (3.2 - 1.8 * bow - 0.35 * patch);
                path.drive = (path.drive + drive * (1. - self.wash.edge)).min(4.);
            }
            // Retain the prompt accent of a hard cup strike.
            attack *= 1. + 0.22 * blow.cup;
            self.wash
                .bow_contact(attack * impulse * (1. + 0.57 * bow), wash * impulse);
            attack *= 1. - 0.55 * bow;
            rasp *= 1. - 0.62 * bow;
            wash *= 1. - 0.39 * bow;
        }
        let before = self.attack;
        self.attack = (before + attack * impulse).min(2.);
        // Only the newly admitted part of this tip belongs to the cup.
        // A simultaneous bow contact keeps its own stick texture.
        self.wash.cup_tip += (self.attack - before) * blow.cup;
        self.rasp = (self.rasp + rasp * impulse).min(1.65);
        if matches!(self.id, CRASH | CHINA | SPLASH) && p.holes == 0 {
            let bow = blow.bow;
            let (contact, ring) = match self.id {
                // The thin splash needs a short direct edge transient before
                // its faster wash. Preserve the original inner bow contact.
                SPLASH => (0.65 + 0.13 * bow, 0.26 + 0.49 * bow),
                CHINA => (0.10 + 1.20 * bow, 0.92 + 0.87 * bow),
                _ => (0.22 + 0.97 * bow, 0.67 + 0.52 * bow),
            };
            // Even well-vented plates have a local stick contact.
            // Only the dense practice surface fully diffuses it.
            let attack = attack * (1. - 0.78 * self.wash.drilled) * (1. - self.wash.fine);
            self.wash.directional = (self.wash.directional + contact * attack * impulse).min(1.5);
            self.wash.smooth = (self.wash.smooth + ring * attack * impulse).min(2.);
        }
        if blow.shoulder {
            self.wash.shoulder(wash * impulse, p.open);
        } else if self.id == HAT {
            if self.construction.is_some()
                && let Some(path) = &mut self.wash.scatter
            {
                // Divert part of this contact from the random spray into
                // the upper bow. Shoulder and foot impacts bypass the tip.
                let free = p.open * p.open * (1. - self.wash.drilled);
                path.excite_treble(attack * impulse * free, blow.treble);
                wash *= 1. - 0.10 * free;
            }
            // A clamped pair transmits some of the tap to the stand.
            // The vented squeeze pulse belongs to pedal closure only.
            let stand = &mut self.hoop[0];
            // A lightly seated top transfers less of the tip impulse
            // into the stand. Foot strikes use their own impact speed.
            let pulse = self.wash.pair_contact * impulse * attack * (1. - 0.62 * p.pedal_relief());
            // A rocking upper plate can still load the clutch without
            // transmitting the same impulse through the lower stand.
            let clutch = pulse + 0.75 * self.wash.grazing * (impulse * attack - pulse);
            stand.y[0] = (stand.y[0] + 0.23 * pulse).min(1.5);
            for upper in &mut self.hoop[PEDAL_RESONANCES..] {
                upper.impulse(clutch);
            }
            // Separate the short stick contact from flexural vibration.
            // A firmly seated pair gives a brighter prompt tick. Store
            // only this tip's share so pressing harder between blows
            // cannot manufacture another attack.
            let before = self.wash.directional;
            self.wash.directional = (before + attack * impulse).min(1.5);
            self.wash.tight_tip += (self.wash.directional - before) * p.rim_compression();
            // Only newly admitted waves can scatter at impact. A second
            // stick must not recolour the first hand's ringing wash.
            let loaded = self.wash.pair_contact * (1. - p.open);
            let admitted = (wash * impulse).min(1.5 - self.wash.hat_ring);
            self.wash.hat_ring += admitted;
            self.wash.hat_edge += admitted * blow.edge_scatter * loaded.powi(2);
        } else {
            self.wash.excite(wash * impulse);
        }
    }

    // Use the same contact for the impulse and feedback. Take the two
    // offsets from different bits without advancing the audio noise stream.
    fn tip_point(&self, p: Piece, mut r: f32, mut angle: f32) -> (f32, f32) {
        if p.stick < 4 {
            let radius = p.size * 0.0127;
            if self.id != HAT {
                let offset = self.noise as i32 as f32 / 2147483648.;
                r = (r + 0.005 * offset / radius).clamp(0., 1.);
            }
            // Resolve tangential spread on the actual blank. Taper the
            // 4 mm arc near the hub and project back onto playable metal.
            if self.construction.is_some() {
                let tangent = self.noise.rotate_left(13) as i32 as f32 / 2147483648.;
                angle += 0.004 * tangent / (r.max(0.1) * radius);
            }
        }
        self.metal_point(p, r, angle)
    }

    pub(super) fn metal_hit(&mut self, p: Piece, r: f32, angle: f32, v: f32) {
        self.grip.manual = false;
        let (r, angle) = self.tip_point(p, r, angle);
        if p.holes != 0 || self.construction.is_some() {
            self.strike = [r, angle, v];
        }
        let g = p.plate;
        let bell = if g.bell > 0. {
            (1. - (r / g.bell).powi(2)).max(0.)
        } else {
            0.
        };
        self.shoulder = self.id == HAT && p.stick < 4 && p.tip == SHOULDER;
        self.hands.points[0].plate.bow = self.wash.bow;
        self.hands.points[0].plate.shoulder = self.shoulder;
        self.hands.points[0].stick = Stick::plate(p, v);
        if self.id == HAT {
            let (s, c) = angle.sin_cos();
            let lever = r * self.hands.pivot.params.weight;
            self.hands.points[0].arm = [lever * c, lever * s];
        }
        let hardness = p.hardness();
        // A finite tip patch averages short bending wavelengths. The
        // temporal rolloff comes from the actual contact in Voice::impact.
        let cutoff = 26000. * hardness;
        self.glide = 0.002 * v;
        if !self.load_solved_tip(p, cutoff, bell) {
            self.load_analytical_tip(p, r, angle, cutoff, bell);
        }
    }

    fn load_analytical_tip(&mut self, p: Piece, r: f32, angle: f32, cutoff: f32, bell: f32) {
        let g = p.plate;
        let flange = ((r - 1. + g.lip) / g.lip.max(0.001)).clamp(0., 1.);
        for k in 0..self.count {
            let scatter = self.rand();
            // The stick touches only the upper surface. Only rim
            // collisions can deliver that strike to the lower one.
            if self.id == HAT && k % 2 == 1 {
                continue;
            }
            let m = &mut self.modes[k];
            let bell_gain = bell * cup_contact(self.id, m.hz, p);
            let tip = 1. / (1. + (m.hz / cutoff).powi(2));
            let (order, spatial) = surface::radial(self.id, k, r);
            let edge = spatial * (1. - bell).powi(2) * (0.6 + r) * (1. + flange * 0.7);
            let texture = 1. + scatter * (g.hammer * 0.36 + flange * 0.4);
            // Flexural motion extends inward from the free edge. A
            // short tip hit also couples through the stiff cup.
            let flex = if self.id == RIDE {
                (1. - self.wash.edge) * (0.65 - 0.53 * bell) * ride_flex(m.hz, p)
            } else {
                0.
            };
            let edge = if self.id == RIDE && p.holes == 0 {
                // The simple radial shape favours circular modes too
                // strongly away from the edge. Broaden the bow response
                // in the measured 2–4 kHz region, retaining the low flex.
                let mobility = 1. / (1. + ((m.hz - 3500.) / 1530.).powi(4));
                let focus = (2.20 - 1.5 * g.hammer) * order.min(3) as f32 * mobility - 0.68;
                let upper = ((m.hz / ride_flex_hz(p) - 1.) * 2.).clamp(0., 1.);
                edge * (1. + self.wash.bow * focus * upper)
            } else if self.id == CRASH && p.holes == 0 {
                // A local tap couples less to the sharp higher modes
                // of the whole plate than a full edge deflection.
                let bow = self.wash.bow;
                let center = 625. * (18. / p.size) * p.thickness.sqrt();
                let low = 1. / (1. + ((m.hz / center - 1.) * 5.).powi(4));
                let pulse = 0.66 * (1. - bow) * crash_flex(m.hz, p);
                // The normalized free rim moves coherently. Reduce its
                // share of the impulse as the diffuse wash takes over.
                let motion =
                    (1. - 0.54 * bow) * edge + (pulse + (0.46 + 0.56 * bow) * low) * (1. - bell);
                (0.60 + 0.40 * bow) * motion
            } else {
                edge
            };
            let pressure = (edge + bell_gain + flex) * texture * tip;
            // Project and excite with the same coefficients. A plate
            // moving toward the tip compresses it more on a second hit.
            let level = pressure * m.weight;
            let (s, c) = (angle * order as f32).sin_cos();
            self.hands.points[0].tip.set(k, [level * c, level * s]);
        }
    }
    // Reduced, energy-preserving transfer between bending modes. A large
    // deformation opens more paths to upper partials. Use a Cayley rotation
    // of normalized velocities so repeated strikes cannot pump the bank.
    pub(super) fn scatter(&mut self, p: Piece) {
        let g = p.plate;
        let amount = (0.08 + g.taper * 0.5 + g.hammer * 0.28 + g.lip) / (p.thickness * p.thickness);
        if let Some(paths) = self.wash.scatter.as_deref().filter(|paths| paths.knee > 0.) {
            let freedom = if self.id == HAT { p.open * p.open } else { 1. };
            paths.turn_pairs(&mut self.bank, self.moving, self.noise, freedom);
        }
        let donors = self.moving.min(self.count.saturating_sub(8));
        for k in 0..donors {
            if self.modes[k + 8].weight == 0. {
                continue;
            }
            let t = (amount * self.bank.x.norm_squared(k)).min(0.24);
            // Tiny rotations of a passive receiver would eventually wake
            // the whole plate for sub-precision changes. Above this floor
            // both sides of the exchange must actually be stepped.
            if t < 1e-8 {
                continue;
            }
            self.moving = self.moving.max(k + 9);
            let [c, s] = cayley(t);
            for (i, axis) in [&mut self.bank.y.first, &mut self.bank.y.second]
                .into_iter()
                .enumerate()
            {
                // An axisymmetric basis has one coordinate. Never
                // transfer energy to an absent second partner.
                if i == 1
                    && self
                        .construction
                        .as_ref()
                        .is_some_and(|s| s.families[k].order == 0 || s.families[k + 8].order == 0)
                {
                    continue;
                }
                let (u, v) = (axis[k], axis[k + 8]);
                axis[k] = c * u - s * v;
                axis[k + 8] = s * u + c * v;
            }
        }
    }
    // Sample one point on the rim per frame. Use the existing roughness
    // sequence to avoid sweeping a fixed repetition tone around the edge.
    pub(super) fn hat_contact(&mut self, p: Piece) {
        let sector = &self.rim_contact.sectors[self.noise as usize % SECTORS];
        let noise = self.noise as i32 as f32 / 2147483648.;
        // Rubbing can keep driving the long bending waves while the
        // edges graze. As the pair separates, a broad shoulder stroke
        // loses more of this drive than a localized tip hit. Keep both
        // histories independent when alternating between articulations.
        let free = p.open.powi(10);
        let flex = self.wash.hat_ring * (1. - 0.14 * free) + self.wash.fast * (1. - 0.85 * free);
        // A shoulder hit also drags the bow as the rims graze. Drive
        // only the top from this unresolved motion. The lower plate
        // responds through the unilateral constraint below.
        let flex = noise
            * 0.006
            * (flex * (p.open.powi(2) + 0.5 * self.wash.grazing)
                + self.wash.radiated * (1. - free));
        let rough = noise * (self.wash.radiated + self.wash.hat_ring * 0.42);
        let pivot = &mut self.hands.pivot;
        pivot.step(1. - self.grip.loss);
        for (k, &normal) in sector.basis.iter().enumerate() {
            self.bank.y.add(2 * k, flex, normal);
        }
        let lost = sector.collide(&self.modes, &mut self.bank, pivot, p.open, rough);
        self.wash.rim_energy = (self.wash.rim_energy + lost).min(0.05);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeated_stick_hits_vary_the_contact_without_changing_the_played_velocity() {
        for id in [CRASH, RIDE] {
            let p = Kit::default().pieces[id];
            let mut v = Voice::new(id, p);
            v.hit(p, 0.68, 0.73, 0.);
            let initial = v.hands.points[0].plate.excitation;
            let speed = v.hands.points[0].stick.speed;
            for _ in 0..4800 {
                v.frame(p, 0.);
            }
            let mut replay = v.clone();
            for voice in [&mut v, &mut replay] {
                voice.hit(p, 0.68, 0.73, 0.);
                assert_eq!(voice.hands.points[0].stick.speed, speed);
                assert_eq!(voice.strike, [0.68, 0., 0.73]);
                assert_ne!(voice.hands.points[0].plate.excitation, initial);
            }
            assert_eq!(
                v.hands.points[0].plate.excitation,
                replay.hands.points[0].plate.excitation
            );
        }
    }

    #[test]
    fn pedal_loads_clutch_and_radial_pressure_on_collision_then_retunes_in_place() {
        let mut p = Kit::default().pieces[HAT];
        p.open = 0.;
        p.plate.tilt_deg = 0.;
        p.plate.seat = 0;
        p.holes = 0;
        let mut v = Voice::new(HAT, p);
        v.foot(0.9);
        for band in &v.hoop[PEDAL_RESONANCES..] {
            assert_eq!(band.y, [0.; 2]);
        }
        for _ in 0..96 {
            v.frame(p, 0.);
        }
        for band in &v.hoop[PEDAL_RESONANCES..] {
            assert_ne!(band.x, [0.; 2]);
        }
        let air = v.rim_contact.air;
        assert_ne!(air.x, [0.; 2]);
        for edit in [0, 1] {
            if edit == 0 {
                p.size += 2.;
            } else {
                p.plate.seat = 1;
            }
            let mut revised = Voice::new(HAT, p);
            let hz = revised.rim_contact.air.params.hz;
            assert!(hz < v.rim_contact.air.params.hz);
            v.retune(&mut revised, p);
            assert_eq!(v.rim_contact.air.params.hz, hz);
            assert_eq!(v.rim_contact.air.x, air.x);
            assert_eq!(v.rim_contact.air.y, air.y);
        }
    }

    #[test]
    fn clutch_follows_the_top_plate_on_stick_contact() {
        let mut p = Kit::default().pieces[HAT];
        p.open = 0.;
        let mut v = Voice::new(HAT, p);
        v.hit(p, 0.64, 0.73, 0.);
        for _ in 0..96 {
            v.frame(p, 0.);
        }
        let motion = v.hoop.map(|band| band.x);
        p.size += 2.;
        let mut revised = Voice::new(HAT, p);
        let hz = revised.hoop.map(|band| band.params.hz);
        for k in PEDAL_RESONANCES..v.hoop.len() {
            assert_ne!(motion[k], [0.; 2]);
            assert!(hz[k] < v.hoop[k].params.hz);
        }
        v.retune(&mut revised, p);
        for k in PEDAL_RESONANCES..v.hoop.len() {
            assert_eq!(v.hoop[k].x, motion[k]);
            assert_eq!(v.hoop[k].params.hz, hz[k]);
        }
    }

    #[test]
    fn a_closed_hat_tap_drives_the_stand_more_than_a_separated_pair() {
        let energy = [0., 1.].map(|open| {
            let p = Piece {
                open,
                ..Kit::default().pieces[HAT]
            };
            let mut voice = Voice::new(HAT, p);
            voice.hit(p, 0.64, 0.73, 0.);
            let mut sum = 0.;
            for _ in 0..960 {
                voice.frame(p, 0.);
                sum += voice.hoop[0].x[0].powi(2);
                assert_eq!(voice.hoop[1].x, [0.; 2]);
                assert_eq!(voice.hoop[2].x, [0.; 2]);
            }
            sum
        });
        assert!(energy[0] > 0.001 && energy[0] > 20. * energy[1]);
    }

    #[test]
    fn practice_cymbals_project_less_sound_but_keep_a_tail() {
        for id in [CRASH, SPLASH, CHINA, RIDE, HAT] {
            for simulate in [false, true] {
                let [solid, quiet] = [0, PRACTICE].map(|holes| {
                    let mut p = Kit::default().pieces[id];
                    p.holes = holes;
                    let mut v = Voice::new(id, p);
                    if simulate {
                        use surface::construction::Request;
                        let d = metalwork::Design::from_piece(p);
                        let solution = Request::new(id, p, d).solve(&|| false).unwrap();
                        p = solution.voicing(p);
                        v.install(Some(Arc::new(solution)), p);
                    }
                    v.hit(p, if id == RIDE { 0.55 } else { 0.82 }, 0.73, 0.);
                    let mut block = || {
                        (0..480)
                            .map(|_| {
                                let [body, detail] = v.frame(p, 0.);
                                (body + detail).powi(2) + (v.local[0] + detail).powi(2)
                            })
                            .sum::<f32>()
                    };
                    let early = (0..25).map(|_| block()).fold(0., f32::max);
                    for _ in 0..44 {
                        block();
                    }
                    let late = block();
                    (early, late)
                });
                let ratio = quiet.0 / solid.0;
                assert!((0.0003..0.03).contains(&ratio), "{id} {simulate}: {ratio}");
                if matches!(id, CRASH | CHINA) {
                    assert!(
                        quiet.1 > 0.002 * quiet.0,
                        "{id} {simulate}: {}",
                        quiet.1 / quiet.0
                    );
                }
                if id == RIDE && simulate {
                    assert!(quiet.1 > 0.0001 * quiet.0, "lost perforated ride tail");
                }
            }
        }
    }

    #[test]
    fn repeated_crash_china_and_splash_bow_taps_stand_out_above_the_wash() {
        for (id, radius) in [(CRASH, 0.61), (CHINA, 0.54), (SPLASH, 0.54)] {
            let p = Kit::default().pieces[id];
            let [bow, edge] = [radius, 0.92].map(|r| {
                let mut v = Voice::new(id, p);
                let mut contrast = 0.;
                for _ in 0..6 {
                    v.hit(p, r, 0.64, 0.);
                    let mut block = || (0..144).map(|_| v.frame(p, 0.)[1].powi(2)).sum::<f32>();
                    let peak = (0..8).map(|_| block()).fold(0., f32::max);
                    let body = (0..64).map(|_| block()).sum::<f32>() / 64.;
                    contrast = peak / body;
                }
                contrast
            });
            assert!(bow > 4. * edge && edge > 0., "{id} {bow}, {edge}");
        }
    }

    #[test]
    fn crash_cutouts_quicken_the_bright_wash_and_leave_a_quiet_ring() {
        let mut p = Kit::default().pieces[CRASH];
        let solid = Voice::new(CRASH, p);
        let low = radiation(CRASH, p, 600., false);
        let high = radiation(CRASH, p, 8000., false);
        for holes in 1..=3 {
            p.holes = holes;
            let cut = Voice::new(CRASH, p);
            assert!(cut.wash.transfer > solid.wash.transfer);
            assert!(cut.wash.fast_loss < solid.wash.fast_loss);
            assert!(cut.modes[0].loss >= solid.modes[0].loss);
            assert!(
                radiation(CRASH, p, 600., false) / low < radiation(CRASH, p, 8000., false) / high
            );
        }
    }

    #[test]
    fn closed_hat_tips_vary_the_tick_and_decay_at_fixed_strength() {
        let mut p = Kit::default().pieces[HAT];
        p.open = 0.;
        let mut v = Voice::new(HAT, p);
        // First differences of the stick signal emphasise the treble.
        // Compare attack and decay as shares of the same 20 ms burst
        // so a simple change in volume cannot supply the variation.
        let mut ratios = [[f32::MAX, 0.0_f32]; 2];
        for _ in 0..20 {
            v.hit(p, 0.58, 0.55, 0.);
            let mut previous = 0.;
            let mut energy = |ms| {
                let mut sum = 0.;
                for _ in 0..ms * 48 {
                    let sample = v.frame(p, 0.)[1];
                    sum += (sample - previous).powi(2);
                    previous = sample;
                }
                sum
            };
            let attack = energy(3);
            let reference = attack + energy(17);
            energy(20);
            let tail = energy(30);
            energy(110);
            for ([min, max], part) in ratios.iter_mut().zip([attack, tail]) {
                let share = part / reference;
                *min = min.min(share);
                *max = max.max(share);
            }
        }
        for ([min, max], lower) in ratios.into_iter().zip([1.5, 2.]) {
            assert!(max > lower * min && max < 10. * min, "{min} to {max}");
        }
    }

    #[test]
    fn closed_hat_stick_wash_spreads_above_the_lowest_treble_cluster() {
        for (tip, radius) in [(0, 0.58), (SHOULDER, 0.89)] {
            let mut p = Kit::default().pieces[HAT];
            p.open = 0.;
            p.tip = tip;
            let mut v = Voice::new(HAT, p);
            v.hit(p, radius, 0.64, 0.);
            // From 10 to 58 ms, project each 3 ms block onto the
            // first upper cluster. It should not sound like one note.
            let phase = TAU * v.wash.bands[0].params.hz / RATE;
            for _ in 0..480 {
                v.frame(p, 0.);
            }
            let mut band = 0.;
            let mut total = 0.;
            for _ in 0..16 {
                let mut z = [0.; 2];
                for i in 0..144 {
                    let [body, detail] = v.frame(p, 0.);
                    let x = body + detail;
                    let (s, c) = (phase * i as f32).sin_cos();
                    z[0] += c * x;
                    z[1] += s * x;
                    total += x * x;
                }
                band += 2. * dot(z, z) / 144.;
            }
            assert!(band < 0.03 * total, "{tip}: {band} vs {total}");
        }
    }

    #[test]
    fn repeated_ride_bow_strokes_spread_across_angular_modes() {
        for p in [Kit::default().pieces[RIDE], Kit::preset(1).pieces[RIDE]] {
            let mut voice = Voice::new(RIDE, p);
            let mut circular = 0.;
            let mut total = 0.;
            for (radius, angle, ms) in [
                (0.50, 0.1, 500),
                (0.60, -0.24, 340),
                (0.53, 0.2, 160),
                (0.57, -0.1, 160),
            ] {
                voice.hit(p, radius, 0.60, angle);
                for frame in 0..ms * 48 {
                    let [plate, wash] = voice.frame(p, 0.);
                    if (60 * 48..160 * 48).contains(&frame) {
                        // The first two upper circular modes have no
                        // angular nodes. Neither should dominate the bow.
                        for i in [8, 16] {
                            circular += (voice.bank.x.first[i] * voice.bank.radiation[i]).powi(2);
                        }
                        total += (plate + wash).powi(2);
                    }
                }
            }
            assert!(circular < 0.09 * total, "{circular} vs {total}");
        }
    }

    #[test]
    fn ride_bow_packet_spreads_past_first_contact_and_favors_the_near_mic() {
        let mut near = Kit::default().pieces[RIDE];
        near.azimuth = 0.;
        near.angle = 0.;
        near.close = 8.;
        let far = Piece {
            azimuth: 180.,
            ..near
        };
        let [mut a, mut b] = [near, far].map(|p| {
            let mut v = Voice::new(RIDE, p);
            v.hit(p, p.radial, 0.65, 0.);
            v
        });
        let mut packet = [0.; 3];
        let mut energy = [0.; 2];
        for i in 0..480 {
            assert_eq!(a.frame(near, 0.), b.frame(far, 0.));
            packet[if i < 48 {
                0
            } else if i < 144 {
                1
            } else {
                2
            }] += a.bow_onset.powi(2);
            energy[0] += a.local[0].powi(2);
            energy[1] += b.local[0].powi(2);
        }
        let [first, next, rest] = packet;
        assert!(next > first * 0.2 && rest < next, "{packet:?}");
        assert!(energy[0] > 1.5 * energy[1], "{energy:?}");
        a.configure(far);
        assert_eq!(a.wash.bow_focus, b.wash.bow_focus);
        a.wash.rest();
        assert_eq!(a.wash.bow_pressure, 0.);
    }

    #[test]
    fn hat_and_ride_tips_add_a_brief_treble_attack_before_the_ring() {
        for (id, open) in [(HAT, 0.), (HAT, 1.), (RIDE, 0.)] {
            let mut p = Kit::default().pieces[id];
            p.open = open;
            let mut v = Voice::new(id, p);
            v.hit(p, 0.58, 0.76, 0.);
            let mut previous = 0.;
            let mut treble = |frames| {
                let mut sum = 0.;
                for _ in 0..frames {
                    let [plate, tip] = v.frame(p, 0.);
                    let sample = plate + tip;
                    sum += (sample - previous).powi(2);
                    previous = sample;
                }
                sum / frames as f32
            };
            let first = treble(48);
            treble(144);
            let ring = treble(528);
            assert!(
                ring > 0. && first > 3. * ring,
                "{id} {open}: {first}, {ring}"
            );
        }
    }

    #[test]
    fn soft_hat_strokes_are_darker_and_open_plates_lose_the_sizzle_first() {
        for open in [0., 0.5, 1.] {
            let mut piece = Kit::default().pieces[HAT];
            piece.open = open;
            let [soft, hard] = [0.4, 1.].map(|velocity| {
                let mut voice = Voice::new(HAT, piece);
                voice.hit(piece, 0.64, velocity, 0.);
                let mut previous = 0.;
                let mut brightness = |frames| {
                    let mut changes = 0.;
                    let mut energy = 0.;
                    for _ in 0..frames {
                        let [body, detail] = voice.frame(piece, 0.);
                        let sample = body + detail;
                        changes += (sample - previous).powi(2);
                        energy += sample * sample;
                        previous = sample;
                    }
                    changes / energy
                };
                let attack = brightness(1440);
                if open == 1. {
                    brightness(19200);
                    let tail = brightness(4800);
                    assert!(tail < attack * 0.75, "attack {attack}, tail {tail}");
                }
                attack
            });
            assert!(hard > soft * 1.2, "gap {open}, soft {soft}, hard {hard}");
        }
    }

    #[test]
    fn a_light_tip_on_closed_hats_loses_more_shimmer_between_strokes() {
        let mut p = Kit::default().pieces[HAT];
        p.open = 0.;
        let [soft, loud] = [0.14, 0.72].map(|speed| {
            let mut voice = Voice::new(HAT, p);
            voice.hit(p, 0.66, speed, 0.);
            let mut previous = 0.;
            let mut energy = [0.; 7];
            for window in &mut energy {
                for _ in 0..480 {
                    let x = voice.frame(p, 0.)[1];
                    *window += (x - previous).powi(2);
                    previous = x;
                }
            }
            energy[4..].iter().sum::<f32>() / (energy[0] + energy[1])
        });
        assert!(soft > 0.01 && soft < 0.75 * loud, "{soft} vs {loud}");
    }

    #[test]
    fn quiet_loose_hat_keeps_short_waves_behind_the_attack() {
        let mut p = Kit::default().pieces[HAT];
        p.open = 0.23;
        let [soft, loud] = [0.07, 0.78].map(|speed| {
            let mut v = Voice::new(HAT, p);
            v.hit(p, 0.78, speed, 0.);
            let mut last = 0.;
            let mut power = 0.;
            let mut treble = 0.;
            for i in 0..3600 {
                let [body, detail] = v.frame(p, 0.);
                let x = body + detail;
                if i >= 256 {
                    power += x * x;
                    treble += (x - last).powi(2);
                }
                last = x;
            }
            (power, treble / power)
        });
        assert!(soft.0 < 0.01 * loud.0);
        assert!((0.2..0.8).contains(&(soft.1 / loud.1)), "{soft:?} {loud:?}");
    }

    #[test]
    fn pedal_replay_collects_the_contacts_and_a_stick_hit_clears_the_markers() {
        let mut p = Kit::default().pieces[HAT];
        p.open = 0.;
        let mut voice = Voice::new(HAT, p);
        voice.foot(0.9);
        voice.frame(p, 0.);
        assert_eq!(voice.pedal_rim, Some(1));
        for _ in 0..500 {
            voice.frame(p, 0.);
        }
        assert_eq!(voice.pedal_rim, Some(u16::MAX));
        voice.hit(p, 0.33, 0.6, 0.);
        assert_eq!(voice.pedal_rim, None);
    }
    #[test]
    fn retiring_mid_closure_cancels_delayed_impacts_and_air_pressure() {
        let mut p = Kit::default().pieces[HAT];
        p.plate.tilt_deg = 2.;
        p.open = 0.;
        for (gap, frames) in [(0.12, 0), (0., 16), (0., 960)] {
            let mut v = Voice::new(HAT, p);
            v.pedal(0.8, gap, 0.9);
            for _ in 0..frames {
                v.frame(p, 0.);
            }
            assert!(v.rim_contact.active || v.rim_contact.radiation > 0.);
            v.retire();
            assert!(v.pedal_rim.is_none());
            for _ in 0..1024 {
                // Keep the voice awake without applying another impulse.
                assert_eq!(v.frame(p, 0.01), [0.; 2]);
            }
            v.foot(0.7);
            v.frame(p, 0.);
            assert_eq!(v.pedal_rim, Some(1));
        }
    }

    #[test]
    fn seat_tilt_spreads_contact_and_a_rebound_cancels_pending_collisions() {
        let mut p = Kit::default().pieces[HAT];
        p.plate.tilt_deg = 0.;
        let mut flat = Voice::new(HAT, p);
        flat.foot(0.75);
        flat.rim_contact.advance(&flat.modes, &mut flat.bank, None);
        assert!(!flat.rim_contact.active);
        p.plate.tilt_deg = 2.;
        let mut tilted = Voice::new(HAT, p);
        tilted.foot(0.75);
        tilted
            .rim_contact
            .advance(&tilted.modes, &mut tilted.bank, None);
        assert!(tilted.rim_contact.active);
        assert!(tilted.rim_contact.level < flat.rim_contact.level);
        let bank = &tilted.bank;
        for k in (0..PARTS).step_by(2) {
            for y in [&bank.y.first, &bank.y.second] {
                let momentum = y[k] / bank.inverse_mass[k] + y[k + 1] / bank.inverse_mass[k + 1];
                assert!(momentum.abs() < 1e-6);
            }
        }
        tilted.pedal(0., 1., 1.);
        tilted
            .rim_contact
            .advance(&tilted.modes, &mut tilted.bank, None);
        assert!(!tilted.rim_contact.active);
    }
    #[test]
    fn foot_splash_keeps_upper_partials_after_the_first_collision() {
        let mut p = Kit::default().pieces[HAT];
        p.open = 0.;
        let mut v = Voice::new(HAT, p);
        v.foot(0.74);
        for _ in 0..480 {
            v.frame(p, 0.);
        }
        v.pedal(0., 1., 1.);
        p.open = 1.;
        v.configure(p);
        let mut previous = 0.;
        let mut total = 0.;
        let mut change = 0.;
        for n in 480..16320 {
            let [body, detail] = v.frame(p, 0.);
            let sample = body + detail;
            // A continuing one-sided load leaves a nearly pure low note
            // from 160 to 340 ms. A free pair still shimmers here.
            if n >= 7680 {
                total += sample * sample;
                change += (sample - previous).powi(2);
            }
            previous = sample;
        }
        assert!(change > total * 0.12, "{change} vs {total}");
    }

    #[test]
    fn air_release_changes_foot_chick_but_leaves_stick_excitation_alone() {
        let [plain, ports, ripple] = [0, 1, 2].map(|seat| {
            let mut p = Kit::default().pieces[HAT];
            p.plate.tilt_deg = 0.;
            p.plate.seat = seat;
            p.open = 0.;
            let mut v = Voice::new(HAT, p);
            let mut stick = v.clone();
            stick.hit(p, 0.6, 0.78, 0.);
            v.foot(0.78);
            let mut diff = 0.;
            let mut prev = 0.;
            let mut attack = 0.;
            for _ in 0..2400 {
                let sample = v.frame(p, 0.)[1];
                diff += (sample - prev).powi(2);
                prev = sample;
                attack += stick.frame(p, 0.)[1].abs();
            }
            (diff, attack)
        });
        assert!(ports.0 > ripple.0 && ripple.0 > plain.0);
        assert_eq!(plain.1, ports.1);
        assert_eq!(ports.1, ripple.1);
    }
    #[test]
    fn moving_plate_changes_the_force_and_a_felt_mallet_lingers() {
        let mut p = Kit::default().pieces[RIDE];
        let contact = |p: Piece, velocity: f32| {
            let mut v = Voice::new(RIDE, p);
            v.bank.y.first[0] = velocity;
            v.hit(p, 0.8, 0.72, 0.);
            assert_eq!(v.bank.y.first[0], velocity);
            let mut peak = 0f32;
            let mut ticks = 0;
            for _ in 0..700 {
                v.frame(p, 0.);
                assert!(v.force.is_finite() && v.force >= 0.);
                ticks += usize::from(v.force > 0.);
                peak = peak.max(v.force);
            }
            assert_eq!(v.force, 0.);
            (peak, ticks)
        };
        let (wood, quick) = contact(p, 0.);
        assert!(contact(p, -1.).0 > wood && wood > contact(p, 1.).0);
        p.stick = 5;
        let (felt, slow) = contact(p, 0.);
        assert!(quick > 1 && slow > quick * 3 && wood > felt * 2.);
    }

    #[test]
    fn plate_attack_receives_the_contact_impulse_and_the_stick_loses_energy() {
        for id in [HAT, RIDE, CRASH, SPLASH, CHINA] {
            let mut p = Kit::default().pieces[id];
            for stick in 0..BRUSH {
                p.stick = stick;
                let mut voice = Voice::new(id, p);
                voice.hit(p, 0.78, 0.76, 0.);
                assert_eq!((voice.attack, voice.rasp), (0., 0.));
                let incoming = voice.hands.points[0].stick.speed;
                let mut impulse = 0.;
                for _ in 0..480 {
                    voice.frame(p, 0.);
                    impulse += voice.force / RATE;
                }
                assert!(voice.attack > 0. && voice.rasp > 0.);
                let outgoing = voice.hands.points[0].stick.speed;
                let momentum = (incoming - outgoing) * p.stick_mass();
                assert!((momentum - impulse).abs() < 1e-5);
                assert!(outgoing.abs() < incoming * 0.85, "{id} {stick} {outgoing}");
            }
        }
    }

    #[test]
    fn harder_splash_stroke_has_a_shorter_contact() {
        // Acoustics 2023, doi:10.3390/acoustics5010010 figure 3.
        // Approximate vertical speeds from the motion capture plot.
        let mut p = Kit::default().pieces[SPLASH];
        p.size = 8.;
        let [soft, medium, hard] = [0.18, 0.46, 0.69].map(|speed| {
            let mut v = Voice::new(SPLASH, p);
            v.hit(p, 2. / 3., speed, 0.);
            let mut count = 0;
            for _ in 0..480 {
                v.frame(p, 0.);
                count += usize::from(v.force > 0.);
            }
            count as f32 * 1000. / RATE
        });
        assert!(
            soft > medium
                && medium > hard
                && (hard - 0.25).abs() < 0.045
                && (soft - 0.35).abs() < 0.045,
            "{soft} {medium} {hard}"
        );
    }

    #[test]
    fn rapid_strikes_on_extreme_plates_stay_finite() {
        for id in [RIDE, CRASH, SPLASH, HAT, CHINA] {
            let mut p = Kit::default().pieces[id];
            p.thickness = 0.4;
            p.plate.taper = 0.75;
            p.stick = 2;
            p.tip = 1;
            let mut v = Voice::new(id, p);
            for i in 0..32 {
                v.hit(p, [0.12, 0.46, 0.98][i % 3], 1., 0.3);
                for _ in 0..1800 {
                    let [a, b] = v.frame(p, 0.);
                    assert!(
                        a.abs() < 100. && b.abs() < 100. && v.force.abs() < 20000.,
                        "{id} {a} {b} {}",
                        v.force
                    );
                }
            }
        }
    }

    #[test]
    fn nonlinear_scattering_redistributes_without_creating_energy() {
        let p = Kit::default().pieces[CRASH];
        let mut v = Voice::new(CRASH, p);
        v.moving = 1;
        v.bank.x.set(0, [0.8, 0.3]);
        v.bank.y.set(0, [0.7, -0.4]);
        let energy = |v: &Voice| (0..PARTS).map(|i| v.bank.y.norm_squared(i)).sum::<f32>();
        let before = energy(&v);
        v.scatter(p);
        assert!(v.bank.y.first[8].abs() > 0.01);
        assert!(v.moving >= 9);
        for _ in 0..2000 {
            v.scatter(p);
        }
        assert!((energy(&v) - before).abs() < 0.0002);
    }

    #[test]
    fn large_cutouts_select_angular_pairs_and_reset_after_an_edit() {
        let mut p = Kit::default().pieces[CRASH];
        // Isolate the cutout pattern from independent hammer marks.
        p.plate.hammer = 0.;
        let mut voice = Voice::new(CRASH, p);
        for (pattern, split) in [
            (1, &[3, 6][..]),
            (2, &[4]),
            (3, &[2, 6]),
            (0, &[]),
            (PRACTICE, &[]),
        ] {
            p.holes = pattern;
            voice.configure(p);
            for k in 0..PARTS {
                assert_eq!(
                    voice.bank.phase.at(k).split != [0.; 2],
                    split.contains(&k),
                    "{pattern}: {k}"
                );
            }
        }
    }

    #[test]
    fn hammering_splits_angular_pairs_but_leaves_the_circular_mode_whole() {
        for id in [RIDE, CRASH] {
            let mut p = Kit::default().pieces[id];
            let mut v = Voice::new(id, p);
            assert_eq!(v.bank.phase.at(0).split, [0.; 2]);
            assert_ne!(v.bank.phase.at(1).split, [0.; 2]);
            p.plate.hammer = 0.;
            v.configure(p);
            assert_eq!(v.bank.phase.at(1).split, [0.; 2]);
        }
    }

    #[test]
    fn short_crash_waves_arrive_first_and_drilling_updates_their_travel() {
        let mut p = Kit::default().pieces[CRASH];
        let mut v = Voice::new(CRASH, p);
        let w = &mut v.wash;
        w.excite(1.);
        for _ in 0..480 {
            w.frame(1., 0., 1., 1., 0, 0.);
        }
        assert!(w.bright_out > w.radiated && w.radiated > 0.);
        p.holes = 1;
        let mut prepared = Voice::new(CRASH, p);
        v.retune(&mut prepared, p);
        assert_eq!(v.wash.dispersion, 1.);
    }

    #[test]
    fn crash_edge_flex_fades_while_the_bright_wash_grows() {
        let p = Kit::default().pieces[CRASH];
        let mut v = Voice::new(CRASH, p);
        v.hit(p, 0.92, 0.76, 0.);
        let mut energy = [[0.; 2]; 2];
        for i in 0..160 * 48 {
            let [plate, wash] = v.frame(p, 0.);
            let (slot, len) = match i / 48 {
                8..18 => (0, 10.),
                90..160 => (1, 70.),
                _ => continue,
            };
            energy[slot][0] += plate * plate / len;
            energy[slot][1] += wash * wash / len;
        }
        let [early, late] = energy;
        assert!(early[0] > 2. * late[0] && late[1] > early[1], "{energy:?}");
    }

    #[test]
    fn crash_reflections_follow_size_and_are_cleared_when_drilling() {
        let mut p = Kit::default().pieces[CRASH];
        let mut v = Voice::new(CRASH, p);
        let initial = v.wash.scatter.as_ref().unwrap().path;
        p.size += 2.;
        v.configure(p);
        let longer = v.wash.scatter.as_ref().unwrap().path;
        assert!(longer[0] > initial[0] && longer[0] > longer[3]);
        v.hit(p, 0.92, 0.8, 0.);
        for _ in 0..4800 {
            v.frame(p, 0.);
        }
        assert!(
            v.wash
                .scatter
                .as_ref()
                .unwrap()
                .memory
                .iter()
                .any(|s| *s != [0.; 4])
        );
        for holes in [1, 0] {
            p.holes = holes;
            v.configure(p);
            let scatter = v.wash.scatter.as_ref().unwrap();
            assert_eq!(scatter.path[0] == 0, holes != 0);
            assert!(scatter.memory.iter().all(|s| *s == [0.; 4]));
        }
    }

    #[test]
    fn ride_and_open_hat_wash_have_persistent_partials_without_a_single_strong_echo() {
        let kit = Kit::default();
        let mut hat = kit.pieces[HAT];
        hat.open = 0.74;
        for (id, p, radius) in [
            (RIDE, kit.pieces[RIDE], 0.57),
            (RIDE, Kit::preset(1).pieces[RIDE], 0.57),
            (HAT, hat, 0.78),
        ] {
            let mut v = Voice::new(id, p);
            v.hit(p, radius, 0.65, 0.2);
            for _ in 0..32 * 48 {
                v.frame(p, 0.);
            }
            // First differences emphasise the upper partials. In the next
            // 160 ms, look for many weak returns across 1–13.5 ms lags.
            let mut last = v.frame(p, 0.)[1];
            let treble = (1..160 * 48)
                .map(|_| {
                    let y = v.frame(p, 0.)[1];
                    let delta = y - last;
                    last = y;
                    delta
                })
                .collect::<Vec<_>>();
            let power: f32 = treble.iter().map(|x| x * x).sum();
            let mut sum = 0.;
            for lag in 48..650 {
                let corr = treble[lag..]
                    .iter()
                    .zip(&treble)
                    .map(|(a, b)| a * b)
                    .sum::<f32>()
                    / power;
                assert!(corr.abs() < 0.30, "{lag} {corr}");
                sum += corr * corr;
            }
            assert!(sum > 0.85, "{sum}");
        }
    }

    #[test]
    fn even_an_unclamped_ride_settles_continuously_before_voice_retirement() {
        let mut p = Kit::default().pieces[RIDE];
        p.damping = 0.;
        p.plate.mount = 0.;
        let mut v = Voice::new(RIDE, p);
        v.age = 400_000;
        v.ring = 1.4e-5;
        v.bank.x.first[0] = 1.;
        let mut last = 1.;
        for _ in 0..16_000 {
            let sample = v.frame(p, 0.);
            if v.age == u32::MAX {
                assert_eq!(sample, [0.; 2]);
                assert!(last < 0.0001);
                assert_eq!(v.field(), [[0.; 2]; PARTS]);
                return;
            }
            last = v.bank.motion_squared(0).sqrt();
        }
        panic!("ride did not settle");
    }

    #[test]
    fn tilted_rim_contacts_only_where_the_local_gap_closes() {
        let mut p = Kit::default().pieces[HAT];
        p.open = 0.25;
        p.plate.tilt_deg = 2.;
        let mut v = Voice::new(HAT, p);
        // 180 micrometres closes the near side but leaves the far side clear.
        v.bank.x.first[0] = 0.00018 * TAU * v.modes[0].hz;
        v.bank.y.first[0] = 1.;
        v.noise = (SECTORS / 2) as u32;
        v.hat_contact(p);
        assert_eq!(v.bank.y.pair(1), [0.; 2]);
        v.noise = SECTORS as u32;
        v.hat_contact(p);
        assert!(v.bank.y.first[1] > 0. && v.bank.y.first[3] > 0.);
        let energy: f32 = (0..PARTS)
            .map(|k| v.bank.y.norm_squared(k) / v.bank.inverse_mass[k])
            .sum();
        assert!(energy < 1. / v.bank.inverse_mass[0]);
    }

    #[test]
    fn residual_wash_bends_the_hat_until_the_voice_retires() {
        let mut p = Kit::default().pieces[HAT];
        p.open = 0.18;
        let mut v = Voice::new(HAT, p);
        v.begin(0.86, 0., 0.75);
        v.wash.shoulder(0.65, p.open);
        for _ in 0..4800 {
            v.frame(p, 0.);
        }
        assert!(v.bank.motion_squared(1) > 1e-6);
        v.settle();
        v.ring = 1.;
        for _ in 0..480 {
            assert_eq!(v.frame(p, 0.), [0.; 2]);
        }
    }

    #[test]
    fn closing_hat_transfers_velocity_and_respects_bottom_mass() {
        let mut p = Kit::default().pieces[HAT];
        p.open = 0.;
        let mut v = Voice::new(HAT, p);
        v.bank.x.set(0, [0.4, 0.]);
        v.bank.y.set(0, [1., 0.]);
        v.hat_contact(p);
        let a = v.bank.y.first[0];
        let b = v.bank.y.first[1];
        assert!(b > 0. && a < 1.);
        assert!((a + b * p.plate.bottom_ratio - 1.).abs() < 1e-6);
        assert!(a * a + b * b * p.plate.bottom_ratio < 1.);
    }
}

// Broad decay of the initial spray, from the low-volume recordings.
fn practice_loss(id: usize, size: f32) -> f32 {
    let seconds = match id {
        RIDE => 0.21,
        CRASH => 0.46 * size / 18.,
        _ => 0.35 * size / 18.,
    };
    (-1. / (RATE * seconds)).exp()
}

// Dense, unresolved partials of a thin bow or turned edge. Excitation
// moves into the wash over time. Repeated strokes add to the existing
// motion, including while the energy is still rising.
#[derive(Clone, Default)]
pub(super) struct Wash {
    bands: [Resonator; 4],
    solved_ride: bool,
    drilled: f32,
    pub(super) spray_loss: f32,
    pub(super) fine: f32,
    pub(super) edge_loss: f32,
    pub(super) output: f32,
    scatter: Option<Box<PlateScatter>>,
    transfer: f32,
    dispersion: f32,
    crossover: f32,
    pub(super) pair_contact: f32,
    edge: f32,
    pub(super) tip_band: f32,
    bow: f32,
    hat_ring: f32,
    hat_edge: f32,
    tight_tip: f32,
    pub(super) cup_tip: f32,
    hat_mobility: f32,
    pub(super) grazing: f32,
    rim_energy: f32,
    rim_radiation: f32,
    rim_drive: f32,
    pressure_loss: f32,
    pub(super) rebound: f32,
    directional: f32,
    pub(super) bow_focus: f32,
    bow_pressure: f32,
    bow_filter: Pair,
    bow_drive: [f32; 4],
    bow_spread: f32,
    moving: f32,
    radiated: f32,
    fast: f32,
    fast_loss: f32,
    smooth: f32,
    bright: f32,
    bright_out: f32,
    pedal_noise: f32,
}
impl Wash {
    pub fn new(id: usize) -> Self {
        // Switching between drilled and solid stock is a live control.
        Self {
            scatter: metal(id).then(|| {
                Box::new(PlateScatter {
                    turn: [0.; PARTS],
                    knee: 0.,
                    memory: [[0.; 4]; PATH_BUFFER],
                    reflection: 1.,
                    treble_loss: 0.012,
                    pulse_loss: 0.9975,
                    opening: 0.,
                    reflectivity: 0.,
                    path: [0; 4],
                    head: 0,
                    impulse: 0.,
                    bend: 0.,
                    treble: [Resonator::default(); CONTACT_WAVES],
                    ringing: false,
                    cup_ringing: false,
                    packet: [0.; 2],
                    drive: 0.,
                    phase: [[0.; 4]; 2],
                })
            }),
            ..Self::default()
        }
    }
    pub fn rest(&mut self) {
        if let Some(scatter) = &mut self.scatter {
            scatter.clear();
        }
        // Keep the configured frequencies and damping. An idle voice
        // must not restart the previous wash when the pedal opens.
        for m in &mut self.bands {
            m.x = [0.; 2];
            m.y = [0.; 2];
        }
        self.hat_ring = 0.;
        self.hat_edge = 0.;
        self.tight_tip = 0.;
        self.cup_tip = 0.;
        self.rim_energy = 0.;
        self.rim_radiation = 0.;
        self.rim_drive = 0.;
        self.pressure_loss = 0.;
        self.rebound = 0.;
        self.directional = 0.;
        self.bow_pressure = 0.;
        self.bow_filter = [0.; 2];
        self.bow_drive = [0.; 4];
        self.moving = 0.;
        self.radiated = 0.;
        self.fast = 0.;
        self.smooth = 0.;
        self.bright = 0.;
        self.bright_out = 0.;
        self.pedal_noise = 0.;
    }

    pub fn excite(&mut self, impulse: f32) {
        self.fast = (self.fast + impulse * (1. - 0.68 * self.edge)).min(1.65);
        if self.edge > 0. {
            let drive = impulse * self.edge;
            self.moving = (self.moving + drive).min(1.65);
            if !self.solved_ride {
                self.bands[0].y[0] = (self.bands[0].y[0] + drive).clamp(-2., 2.);
                self.bands[1].y[0] = (self.bands[1].y[0] - drive).clamp(-2., 2.);
            }
        }
    }
    // Keep the lateral onset independent from the ringing plate. A bell
    // hit during a bow strike must not re-pan the previous tail.
    pub fn bow_contact(&mut self, attack: f32, wash: f32) {
        let transient = 0.94 * attack + 0.63 * wash * (1. - 0.68 * self.edge);
        self.directional = (self.directional + transient * self.bow).min(2.8);
    }

    // Sub-millisecond contact on the ride bow or the upper hi-hat.
    fn contact(&mut self, loss: f32) -> f32 {
        self.directional *= loss;
        if self.directional < 1e-9 {
            self.directional = 0.;
        }
        self.directional
    }

    pub fn ride(
        &mut self,
        body: f32,
        hiss: f32,
        ring: f32,
        loss: f32,
        loss_rate: f32,
        local: &mut f32,
    ) -> Pair {
        let mut out = [hiss * ring, 0.];
        if let Some(scatter) = self.scatter.as_mut().filter(|s| s.path[0] > 0) {
            // The patch radiates efficiently at short wavelengths.
            // Shape its initial wave packet, not the returning waves or
            // the long-lived modal bank. At 48 kHz two samples separate
            // opposite phases around 12 kHz. The weaker second difference
            // broadens this band and retains some low-frequency motion.
            let amount = self.bow_spread;
            let packet = hiss - 0.5 * amount * (self.bow_drive[1] - 0.4 * self.bow_drive[3]);
            self.bow_drive.rotate_right(1);
            self.bow_drive[0] = hiss;
            let pulse = scatter.pulse(self.directional, packet, loss);
            let [plate, bright] = if self.solved_ride {
                scatter.ride_packet(pulse, body, self.bow, loss, loss_rate)
            } else {
                scatter.reflect(pulse, loss, 0.91 * loss_rate, [0.54], 0.)
            };
            let amount = if self.solved_ride { 1. - self.fine } else { 0. };
            out[0] += 1.22 * (1. - 0.3 * amount) * plate;
            // Short waves mostly cancel across the whole plate. A spot
            // mic samples a smaller area. Its existing distance-dependent
            // focus blends back to the far field. These two gains are
            // calibrated radiation weights, not extra energy in the loop.
            out[1] = (1. - 0.68 * amount) * bright + scatter.treble_sound(loss, Some(body));
            *local += 3.6 * amount * bright;
        }
        out
    }

    // Fast contact launches a short packet of bending waves. It takes
    // about half a millisecond to build up. Difference the two smoothed
    // tip velocities to emphasize the tick without a fixed ringing note.
    fn bow_sound(&mut self, noise: f32, loss: f32) -> f32 {
        // Broaden the initial click as energy travels away from the
        // stick. This path is local, distinct from the long plate echo.
        let w = self.bow_spread;
        let wave = self.contact(loss * (0.964 + 0.012 * w));
        self.bow_filter[0] += 0.56 * (self.smooth - self.bow_filter[0]);
        self.bow_filter[1] += 0.44 * (self.bow_filter[0] - self.bow_filter[1]);
        self.bow_pressure = loss * (0.986 * self.bow_pressure + 0.036 * wave);
        if self.bow_pressure < 1e-9 {
            self.bow_pressure = 0.;
        }
        let motion = self.bow_filter[0] - self.bow_filter[1];
        (1. - 0.25 * w) * (0.71 * wave * noise + 6.1 * (1. - 0.5 * w) * self.bow_pressure * motion)
    }

    pub fn ping(&mut self, noise: f32, attack: f32, loss: f32, loss_rate: f32) -> Pair {
        self.smooth += self.tip_band * (noise - self.smooth);
        let tap = self.decay_tip(loss);
        let mut ping = (tap * 0.38 + 0.86 * attack) * self.smooth;
        let drive = noise * (tap + 0.36 * attack);
        // On the bow, leave space around the lower contact band
        // for the coherent waves. Colour the new input only.
        let spread = self.bow_spread * self.bow;
        let weights = [1. - 0.25 * spread, 1. + 0.8 * spread];
        for (m, amount) in self.bands[2..].iter_mut().zip(weights) {
            m.y[0] += m.params.weight * drive * amount;
            m.step(loss);
            ping += m.x[0];
        }
        // On solved rides more of the local impulse now launches short
        // waves. Keep the tick and its directional pickup in proportion.
        let contact = (1. - 0.55 * self.bow_spread) * self.bow_sound(noise, loss);
        ping += contact;
        let onset = 1.6 * contact;
        if self.moving.max(self.radiated) < 1e-6 {
            return [ping, onset];
        }
        self.bands[0].step(loss);
        self.bands[1].step(loss);
        let flex = self.bands[0].x[0] + self.bands[1].x[0];
        self.moving *= (1. - 0.92 * loss_rate) * loss;
        self.radiated = loss * (self.radiated + self.transfer * (self.moving - self.radiated));
        self.bright += 0.58 * (noise - self.bright);
        self.bright_out += 0.58 * (self.bright - self.bright_out);
        [
            ping + 0.69 * flex + 2.63 * self.bright_out * self.radiated,
            onset,
        ]
    }
    fn decay_tip(&mut self, loss: f32) -> f32 {
        self.fast *= loss * self.fast_loss;
        self.fast
    }
    // A shoulder strike rocks the pair. The short attack still comes
    // from the stick, but a wider band of rubbing follows the impact.
    // The moving and radiated envelopes otherwise serve unpaired plates.
    pub fn shoulder(&mut self, impulse: f32, open: f32) {
        self.moving = (self.moving + impulse * 1.24 * (1. - open * open)).min(1.6);
        self.excite(impulse * (0.22 + 1.28 * open));
    }

    fn shoulder_noise(&mut self, hiss: f32, loss: f32) -> f32 {
        if self.moving < 1e-8 && self.radiated < 1e-8 {
            self.moving = 0.;
            self.radiated = 0.;
            return 0.;
        }
        // The edges lose contact as motion subsides. Foot pressure
        // and gripping the plates damp previously stored energy too.
        let contact = self.pair_contact;
        let tail = (1. - self.moving * 8.).max(0.);
        let relaxation = 0.000034 + 0.00016 * contact * contact + tail * 0.000039 * (1. - contact);
        self.moving *= (1. - relaxation) * (loss + 0.00027).min(1.);
        self.radiated += (self.moving - self.radiated) * 0.0024;
        self.radiated * ((hiss - self.smooth * 0.8) * (2.10 - 0.72 * contact))
    }

    // Scatter the energy lost in rim impacts over short waves. Smooth
    // their power over ~10 ms and apply pressure loss to existing
    // motion too. No return to the mechanical bank from this path.
    fn rim_sound(&mut self, loss: f32, hiss: f32) -> f32 {
        self.rim_energy *= loss * loss * (0.9995 - 2. * self.pressure_loss);
        self.rim_radiation += 0.002 * (self.rim_energy - self.rim_radiation);
        if self.rim_radiation < 1e-24 && self.rim_energy < 1e-24 {
            self.rim_energy = 0.;
            self.rim_radiation = 0.;
            return 0.;
        }
        // Weak contacts rub, sharper impacts excite shorter waves.
        // The crossover at 3.6 mJ and radiation gain are estimates.
        let hard = self.rim_radiation / (self.rim_radiation + 0.0036);
        let grain = hard * hiss + (0.6 - hard) * self.smooth;
        5. * self.rim_radiation.sqrt() * grain
    }

    pub fn hat(
        &mut self,
        hiss: f32,
        ring: f32,
        loss: f32,
        p: &Piece,
        burst: f32,
        movement: f32,
    ) -> (Pair, f32) {
        let open = p.open;
        // The two plates rub and rattle in contact. When separated the
        // short wavelengths die away first, exposing a darker wash.
        // At the end of the pedal travel the plates separate completely.
        // Stick attack survives even as the rubbing sound disappears.
        let free = open.powi(10);
        // Return more short-wave energy as the moving bow redirects
        // reflections. Fixed paths need less to sustain their partials.
        let lift = open * open * (1. - self.fine) * (0.5 + 0.5 * self.hat_mobility);
        // Both rims unload together on a foot splash. The short waves
        // radiate without continuing to bend just the upper plate.
        self.rebound *= loss * self.fast_loss;
        let sizzle = (self.decay_tip(loss) * (1. - 0.48 * free)
            + self.rebound * (1. - 0.65 * free))
            .min(1.4);
        let foot_noise = 0.75 * hiss + 0.25 * self.pedal_noise;
        self.pedal_noise = hiss;
        let smoothing = 0.38;
        self.smooth += smoothing * (hiss - self.smooth);
        self.bright += 0.38 * (self.smooth - self.bright);
        // Intermittent rubbing drives longer bow waves. Narrow only
        // this contribution, leaving the prompt tip and rim spray alone.
        self.bright_out += (0.38 - 0.20 * self.grazing) * (self.bright - self.bright_out);
        // The loose pair sustains more midrange than a tight tick.
        let loose = 4. * open * (1. - open).powi(2);
        let shoulder = self.shoulder_noise(hiss, loss);
        let tip_loss = 0.976 * loss;
        let tip = self.contact(tip_loss);
        self.tight_tip = (self.tight_tip * tip_loss).min(tip);
        let contact = self.pair_contact * (1. - open);
        // Tight contact dissipates short waves already on the plate.
        // Fit this extra loss to tight vs ordinary closed tip strikes.
        let retained = (1. - 0.00022 * p.rim_compression() * contact)
            * self.fast_loss
            * loss
            * (1. - 0.00006 * self.pair_contact - self.pressure_loss * contact);
        self.hat_ring *= retained;
        // Unloading the rims can remove scatter. Closing them again
        // cannot retrospectively launch it from a free stroke.
        self.hat_edge = (self.hat_edge * retained).min(self.hat_ring * contact.powi(2));
        let touch = self.tip_band.clamp(0., 1.);
        let spray =
            (self.hat_ring + 1.76 * self.hat_edge) * (1. - 0.16 * free) * (1. - 0.08 * contact);
        let tip_drive = 1.32 * spray + (1.85 + 1.25 * contact) * tip;
        let stick_drive = tip_drive + 0.91 * self.radiated;
        let drive = hiss * (stick_drive * (1. - 0.08 * contact) + 0.86 * sizzle);
        let mut impacts = self.rim_sound(loss, hiss);
        if let Some(path) = &mut self.scatter {
            impacts += path.treble_sound(loss * (1. - 0.00055 * contact), None);
        }
        // The clamped tip still has a prompt attack before the rims
        // transfer any appreciable energy to the travelling waves.
        let grain = foot_noise + (hiss - foot_noise) * (2.48 * touch - 0.81);
        let attack = contact * tip * (grain - self.smooth)
            + 2.5 * contact * self.tight_tip * (hiss - self.smooth);
        // The foot and stick excite the same upper bending clusters.
        // Keep the rim response out of the stick hardness filter.
        let rim = 0.29 * burst * hiss;
        // The lowest group of bending waves is constrained by the
        // other plate. Its short-wave neighbours remain mobile.
        self.bands[0].y[0] -= self.bands[0].params.weight * 0.83 * contact * hiss * stick_drive;
        self.bands[1].y[0] -= self.bands[1].params.weight * 0.33 * contact * hiss * tip_drive;
        let mut paired = 0.;
        let mut pedal = 0.;
        for m in &mut self.bands {
            m.y[0] += m.params.weight * drive;
            m.y[1] += m.params.weight * rim;
            m.step(loss);
            paired += m.x[0];
            pedal += m.x[1];
        }
        // Let the wash make repeated trips across the upper plate.
        // As the clutch lifts, return more of the same short waves and
        // replace less of the sound with new, uncorrelated excitation.
        // Pressure on the pedal also damps energy from earlier strikes.
        let mut returned = [0.; 2];
        let mut reflected = 0.;
        if let Some(scatter) = self.scatter.as_mut().filter(|s| s.path[0] != 0) {
            let travel = (1. - contact) * (0.67 + 0.33 * open);
            // Even with closed rims, part of the bending wave returns
            // across the bow. A hard clamp costs energy on every pass.
            let damping =
                0.00024 * (1. - 0.922 * lift) + (0.00030 + 4. * self.pressure_loss) * contact;
            let edge = contact * (0.31 * tip + 0.047 * spray);
            let bow = (0.017 - 0.0055 * lift) * travel * (spray + 0.5 * sizzle);
            // A free plate launches short waves at contact. Continuing
            // to drive them with broadband friction after the rims clear
            // keeps renewing the treble long after the tip has left.
            // Touching rims constrain long waves at launch. Subtract
            // only the previous part of the smoothed spray so the first
            // sample of a fresh tap survives. Both return paths share
            // this impulse. Leave waves in flight and pedal bursts alone.
            self.rim_drive = self.rim_drive.min(contact);
            let feed = hiss
                + lift * (0.44 * self.smooth - hiss)
                + self.rim_drive * (smoothing * hiss - self.smooth);
            // Rim impacts launch travelling waves as well as local sound.
            let force =
                scatter.pulse(edge + bow, feed, loss) + 0.06 * impacts + lift * 0.59 * tip * hiss;
            let sensitivity = 900. * lift / (1. + 5.4 * lift) + 640. * self.rim_drive;
            let motion = sensitivity * movement * self.hat_mobility;
            returned = scatter.reflect(force, loss, 0.91 * damping, [0.54; 2], motion);
            reflected = 0.58 * travel + 0.34 * contact;
        }
        let diffuse = 1. - reflected;
        let stick = shoulder
            + (0.25 + 0.42 * reflected) * returned[0]
            + (1. - 0.34 * lift) * diffuse.sqrt() * paired
            + (hiss - 0.74 * self.smooth)
                * (diffuse * (sizzle + 1.14 * spray) + (3.4 + 2.4 * contact) * tip)
            // Rubbing ceases as the rims separate. Leave a small diffuse
            // residue instead of renewing the midrange on every cycle.
            + (1. - 0.90 * open * open) * (0.85 + 1.30 * open.powi(4) + 0.14 * loose)
                * (self.bright_out - 0.4 * self.bright)
                * ring;
        // Clamped rims suppress the longer waves of the stick spray.
        // Leave the resolved motion, clutch and pedal paths intact.
        // Track the bow even when open so closing uses the live history.
        self.bow_filter[0] += 0.49 * (stick - self.bow_filter[0]);
        let stick = stick - contact * self.bow_filter[0];
        // A harder tap launches more short waves. Take their share
        // out of the sustained spray as the gap opens.
        let tick = 4. * touch * (hiss - self.smooth) * tip * lift.powi(2) * (0.35 + 0.65 * free);
        let wash = 1. - 0.19 * lift;
        let onset = contact * tip * foot_noise * (7. - 3.8 * touch);
        (
            [
                stick * wash,
                pedal
                    + tick
                    + 0.72 * burst * (foot_noise - 1.2 * self.smooth)
                    + attack
                    + impacts
                    + (1.65 + 2.5 * reflected) * wash * returned[1],
            ],
            onset,
        )
    }

    pub(super) fn retune(&mut self, prepared: &Self) {
        for (band, next) in self.bands.iter_mut().zip(&prepared.bands) {
            band.retune(next);
        }
        self.solved_ride = prepared.solved_ride;
        self.drilled = prepared.drilled;
        self.spray_loss = prepared.spray_loss;
        self.fine = prepared.fine;
        self.edge_loss = prepared.edge_loss;
        self.output = prepared.output;
        self.transfer = prepared.transfer;
        self.dispersion = prepared.dispersion;
        self.crossover = prepared.crossover;
        self.pair_contact = prepared.pair_contact;
        self.hat_mobility = prepared.hat_mobility;
        self.grazing = prepared.grazing;
        self.bow_spread = prepared.bow_spread;
        self.fast_loss = prepared.fast_loss;
        if let (Some(s), Some(next)) = (&mut self.scatter, &prepared.scatter) {
            for (m, prepared) in s.treble.iter_mut().zip(&next.treble) {
                m.retune(prepared);
            }
            s.turn = next.turn;
            s.knee = next.knee;
            s.reflection = next.reflection;
            s.treble_loss = next.treble_loss;
            s.pulse_loss = next.pulse_loss;
            s.opening = next.opening;
            s.reflectivity = next.reflectivity;
            if s.path != next.path {
                s.path = next.path;
                s.clear();
            }
        }
    }

    pub fn configure(&mut self, id: usize, p: Piece) {
        self.solved_ride = false;
        self.bow_spread = 0.;
        self.drilled = 0.;
        // Separate the longer bow response from the short edge spray.
        // The second band straddles both regions on small or flanged stock.
        self.crossover = 0.;
        self.spray_loss = 1.;
        self.fine = if p.holes == PRACTICE { 1. } else { 0. };
        self.edge_loss = 0.;
        self.output = 1.;
        self.dispersion = 1.;
        if id == HAT {
            self.pair_contact = 1. / (1. + (p.open * 13.).powi(2));
            // Fitted fraction of intermittent rim loading. A clamped pair
            // moves together and a separated pair no longer rubs. Keep
            // both endpoint responses and their neighbourhoods intact.
            self.grazing = (4. * p.open * (1. - p.open)).powi(8);
            // In the calibrated bank, unresolved roughness also drives
            // the low modes. Use the free-rim fraction to avoid steering
            // the wave paths with that noise while the plates graze.
            self.hat_mobility = p.open.powi(10);
            self.configure_bands(id, p);
            self.fast_loss = 1. - 0.000032 - 0.00006 * (p.open.powi(2) + p.damping);
            return;
        }
        self.configure_spread(id, p);
        if id == RIDE {
            // Fit the initial low ridge of edge strikes on 20–22 inch rides.
            // Opposed kicks in a split pair give a swell before the hiss.
            let hz = ride_flex_hz(p);
            self.bands[0].configure(hz - 7., 0.535, 1.);
            self.bands[1].configure(hz + 7., 0.535, 1.);
            // Two unresolved groups of higher partials colour the
            // tip sound. Scale them with the plate, as for the edge.
            let center = (hz / 425.).clamp(0.64, 1.3);
            self.bands[2].configure(5120. * center, 0.030, 1.);
            self.bands[3].configure(11300. * center, 0.016, 1.);
            for (m, g) in self.bands[2..].iter_mut().zip([0.34, 0.25]) {
                m.params.weight = (2. * (1. - m.params.loss * m.params.loss)).sqrt() * g;
            }
        } else {
            self.configure_bands(id, p);
            if matches!(id, CRASH | SPLASH) && p.holes == 0 {
                let [a, b, c, d] = self.bands.each_ref().map(|m| m.params.hz);
                self.dispersion = 1.1 * ((c + d) / (a + b)).sqrt();
            } else if self.crossover > 0. {
                self.dispersion = 1.14;
            }
        }
    }

    fn configure_spread(&mut self, id: usize, p: Piece) {
        let g = p.plate;
        let travel = (p.size / 18.).powi(2) / p.thickness;
        // The cutout crashes bloom earlier but shed their brightest
        // partials sooner than the low plate ring.
        let vent = CRASH_VENTS[p.holes];
        let rise = match id {
            RIDE => 0.23,
            SPLASH => 0.026,
            CRASH if p.holes == 0 => 0.038,
            CRASH => 0.035 / (1. + vent),
            _ => 0.015 + 0.022 * g.lip,
        };
        self.transfer = 1. / (RATE * rise * travel.clamp(0.25, 3.));
        // High partials shed energy more rapidly than the lower shimmer.
        // Impacts replenish the short-lived band without restarting its clock.
        self.fast_loss = if p.holes == PRACTICE {
            practice_loss(id, p.size)
        } else {
            let seconds = match (id, p.holes) {
                (RIDE, _) => 0.10,
                (CRASH, 0) => 0.42 / (1. + g.hammer),
                (CRASH, _) => 0.65 / (1. + g.hammer + 0.80 * vent),
                _ => {
                    let (duration, spray, crossover) = match (id, p.holes) {
                        (SPLASH, 0) => (0.48, 0.66, 0.5),
                        (CHINA, 0) => {
                            // A flexing flange scatters the loud packet more
                            // strongly than the quiet midrange left behind.
                            // Scale encounter rate by bending travel time.
                            self.edge_loss = 1.45 * (g.lip / Plate::factory(CHINA).lip)
                                / (RATE * travel.clamp(0.25, 3.));
                            (0.39, 0.64, 0.64)
                        }
                        _ => (0.59, 1., 0.),
                    };
                    self.spray_loss = spray;
                    self.crossover = crossover;
                    duration * (p.size / 18.) / (1. + 1.8 * g.hammer + p.holes as f32 * 0.45)
                }
            };
            (-1. / (RATE * seconds)).exp()
        };
    }

    fn configure_bands(&mut self, id: usize, p: Piece) {
        // Relative band centers and gains fitted to edge recordings by
        // diameter. The turned China flange shifts less with diameter.
        let g = p.plate;
        let (exponent, ratios, gains, q_factor) = match id {
            HAT => {
                // Two clusters of upper bending modes on each plate.
                // Pressure across the edges broadens both pairs.
                let bottom = g.bottom_ratio;
                let q = 2.5 + 13.5 * p.open;
                (
                    1.,
                    [0.28, 0.39 * bottom, 0.86, bottom],
                    [0.24, 0.21, 0.165, 0.15],
                    q,
                )
            }
            SPLASH if p.holes == 0 => (
                1.30,
                [0.28, 0.80, 0.87, 1.15],
                [0.13, 0.30, 0.77, 0.48],
                1.1,
            ),
            CHINA if p.holes == 0 => (
                0.78,
                [0.35, 0.75, 1.03, 1.55],
                [0.42, 0.52, 0.525, 0.37],
                0.66,
            ),
            SPLASH => (
                1.30,
                [0.46, 0.84, 0.96, 1.32],
                [0.11, 0.40, 0.84, 0.39],
                1.65,
            ),
            CHINA => (
                0.78,
                [0.49, 0.86, 1.12, 1.64],
                [0.23, 0.50, 0.68, 0.33],
                1.35,
            ),
            CRASH if p.holes == 0 => (
                1.34,
                [0.37, 0.605, 0.88, 1.38],
                [0.23, 0.60, 0.59, 0.36],
                0.75,
            ),
            _ => (1.65, [0.46, 0.84, 1.22, 1.78], [0.29, 0.39, 0.66, 0.42], 1.),
        };
        let q = q_factor * (6. - 3.5 * g.hammer) * (1. + 0.3 * g.bow);
        let center = (5450.
            * (18. / p.size).powf(exponent)
            * (1.1 - 0.5 * g.lip)
            * (0.8 + 0.42 * g.grooves)
            * p.thickness.sqrt())
        .clamp(780., 9500.);
        for (i, m) in self.bands.iter_mut().enumerate() {
            // Small splashes have a very bright initial spray. Limit the
            // long tail separately so its center can fall as the tip dies.
            let hz = (center.min(if i < 2 { 6800. } else { 9500. }) * ratios[i]).min(16200.);
            // Apply Q directly as a decay rate, including very short
            // unresolved resonances below the main bank's 15 ms floor.
            m.params.hz = hz;
            m.params.loss = (-PI * hz / (q * RATE)).exp();
            m.phase = m.params.rotation(1.);
            m.params.weight = (2. * (1. - m.params.loss * m.params.loss)).sqrt() * gains[i];
        }
    }

    pub fn frame(
        &mut self,
        excitation: f32,
        noise: f32,
        loss: f32,
        bright_loss: f32,
        seed: u32,
        motion: f32,
    ) -> f32 {
        self.moving = (self.moving + self.transfer * (excitation - self.moving)) * loss;
        self.radiated = (self.radiated + self.transfer * (self.moving - self.radiated)) * loss;
        let fast = self.decay_tip(bright_loss);
        // Short bending waves travel faster. A solid crash has
        // distinct low and high rise times even on a single strike.
        let travel = self.transfer * self.dispersion;
        self.bright = (self.bright + travel * (fast - self.bright)) * bright_loss;
        self.bright_out =
            (self.bright_out + travel * (self.bright - self.bright_out)) * bright_loss;
        // The tip attack and its nearby bending waves subside before
        // the diffuse edge wash. Subsequent strikes replenish each.
        let tap = self.contact(0.957 * bright_loss);
        self.smooth *= 0.99984 * bright_loss;
        if self.smooth < 1e-9 {
            self.smooth = 0.;
        }
        let mut total = 4.7 * tap * noise;
        let amplitudes = [
            self.radiated,
            self.radiated + self.crossover * (self.bright_out - self.radiated),
            self.bright_out,
            self.bright_out,
        ];
        let scatter = self.scatter.as_mut().filter(|s| s.path[0] != 0);
        let returns = scatter.map(|s| {
            if s.opening > 0. {
                // Retain a lower contact component where an opening
                // interrupts the initial broad-band tip pulse.
                self.bow_filter[0] += 0.17 * (noise - self.bow_filter[0]);
                self.bow_filter[1] += 0.17 * (self.bow_filter[0] - self.bow_filter[1]);
                total += 4.7 * tap * 0.6 * s.opening * (3. * self.bow_filter[1] - noise);
            }
            s.diffuse(
                seed,
                amplitudes,
                self.smooth,
                self.moving,
                bright_loss,
                motion,
            )
        });
        for (i, m) in self.bands.iter_mut().enumerate() {
            m.y[0] += match &returns {
                Some(input) => m.params.weight * input[i],
                None => m.params.weight * noise * (amplitudes[i] + 0.45 * self.smooth),
            };
            m.step(loss);
            total += m.x[0];
        }
        total
    }
}

// Model an unresolved band with a return path across the plate and
// back. Each reflection scatters into all four bands. Delay, unlike
// the envelope, depends on the group speed of the bending waves.
const PATH_BUFFER: usize = 1024;

#[derive(Clone)]
struct PlateScatter {
    turn: [f32; PARTS],
    knee: f32,
    reflection: f32,
    treble_loss: f32,
    pulse_loss: f32,
    opening: f32,
    reflectivity: f32,
    memory: [[f32; 4]; PATH_BUFFER],
    path: [usize; 4],
    head: usize,
    impulse: f32,
    phase: [[f32; 4]; 2],
    bend: f32,
    treble: [Resonator; CONTACT_WAVES],
    ringing: bool,
    cup_ringing: bool,
    packet: Pair,
    drive: f32,
}

impl PlateScatter {
    fn clear(&mut self) {
        self.memory.fill([0.; 4]);
        self.impulse = 0.;
        self.phase = [[0.; 4]; 2];
        self.bend = 0.;
        self.packet = [0.; 2];
        self.drive = 0.;
        self.ringing = false;
        self.cup_ringing = false;
        for m in &mut self.treble {
            m.x = [0.; 2];
            m.y = [0.; 2];
        }
    }

    fn configure(&mut self, id: usize, p: Piece, bands: &[Resonator; 4], plate: Option<&Solution>) {
        let (mut thickness, mut flight) = (p.thickness, [0.; 4]);
        self.reflection = 1.;
        self.treble_loss = if id == RIDE && plate.is_some() {
            0.030
        } else {
            0.012
        };
        self.pulse_loss = 0.9975;
        self.opening = 0.;
        if let Some(s) = plate {
            let finish = &s.top.finish;
            thickness *= finish.speed.powi(2);
            self.reflection = (-1.9 * finish.vents).exp();
            // The hi-hat uses coupled rim returns, below, and does
            // not have the diffuse-path transit table.
            if id != HAT {
                self.opening = finish.coarse;
            }
            flight = s.top.flight.map(|x| x / finish.speed);
        }
        // A turned flange interrupts coherent returns. Keep a common
        // network as openings are added instead of switching to fresh
        // noise on intact splash and China cymbals.
        self.reflectivity = 0.90 - 0.46 * p.plate.lip;
        let path = if p.holes == 0 {
            std::array::from_fn(|i| {
                // Thin plate estimate, sqrt(D / areal mass) ≈ 1.085 m²/s
                // per mm of bronze. Vary the chord lengths around the bell.
                let speed = 2. * (TAU * bands[i].params.hz * 1.085 * thickness).sqrt();
                let distance = 2. * 0.0254 * p.size * [1.04, 0.89, 1.18, 0.98][i];
                let long = distance * RATE / speed;
                let short = flight[i] * RATE / bands[i].params.hz.max(1.).sqrt();
                (long + 0.3 * self.opening * (short - long))
                    .round()
                    .clamp(10., (PATH_BUFFER - 1) as f32) as usize
            })
        } else {
            [0; 4]
        };
        if path != self.path {
            self.path = path;
            self.clear();
        }
    }

    // Re-use the four return paths. Dispersion is an all-pass pair,
    // and the scatter matrix is orthogonal. Split the envelope between
    // input and output to limit excess treble as the high band decays.
    fn diffuse(
        &mut self,
        seed: u32,
        amplitudes: [f32; 4],
        smooth: f32,
        moving: f32,
        loss: f32,
        motion: f32,
    ) -> [f32; 4] {
        // Convert the common plate signal to a small scattering angle.
        // This sensitivity and the band weights are fitted to edge strikes.
        let mix = self.moving_returns(440. * motion);
        let w = self.opening;
        let quiet = self.reflectivity + w * (0.72 - self.reflectivity);
        let fb = (quiet - (0.3 - 0.15 * w) * moving).clamp(0.1, 0.95)
            * (self.reflection + w * (1. - self.reflection));
        let feed = (1. - fb * fb).sqrt();
        let levels = amplitudes.map(|a| (1.24 * a + 0.45 * smooth).max(0.).sqrt());
        let dispersion = [0.47 + 0.08 * w, 0.73 - 0.3835 * w];
        let next = std::array::from_fn(|i| {
            let fresh = (seed.to_le_bytes()[i] as f32 - 127.5) / 128.;
            let wave = mix[i] * 0.5 * fb * loss;
            self.disperse(i, wave, dispersion) + feed * fresh * levels[i]
        });
        self.advance(next);
        std::array::from_fn(|i| next[i] * levels[i])
    }

    fn disperse<const N: usize>(&mut self, i: usize, mut wave: f32, coeffs: [f32; N]) -> f32 {
        for (phase, a) in self.phase.iter_mut().zip(coeffs) {
            let y = phase[i] - a * wave;
            phase[i] = wave + a * y;
            wave = y;
        }
        wave
    }

    fn returns(&self) -> [f32; 4] {
        let [a, b, c, d] = std::array::from_fn(|i| {
            self.memory[(self.head + PATH_BUFFER - self.path[i]) % PATH_BUFFER][i]
        });
        // Hadamard scattering. Each feedback path supplies the 1/2
        // normalization needed to preserve energy.
        [a + b + c + d, a - b + c - d, a + b - c - d, a - b - c + d]
    }
    // A short spray of bending waves follows a bow contact. Return the
    // same waves on subsequent passes, even across changes of articulation.
    fn pulse(&mut self, contact: f32, hiss: f32, loss: f32) -> f32 {
        self.impulse = (self.impulse * self.pulse_loss + contact * 0.036).min(1.5) * loss;
        if self.impulse < 1e-9 {
            self.impulse = 0.;
        }
        0.35 * self.impulse * hiss
    }

    fn excite_treble(&mut self, pulse: f32, patch: [f32; CONTACT_WAVES]) {
        for (index, (m, gain)) in self.treble.iter_mut().zip(patch).enumerate() {
            let kick = m.params.weight * gain * pulse;
            self.ringing |= kick != 0.;
            self.cup_ringing |= index >= CUP_START && kick != 0.;
            m.y[0] = (m.y[0] + kick).clamp(-2., 2.);
        }
    }

    // Scatter the contact waves on the same moving surface as the longer
    // returns. These coordinates have unit modal mass. Rotating velocities
    // preserves kinetic energy and leaves displacement continuous.
    fn scatter_contact(&mut self, motion: f32) {
        let [c, s] = cayley(motion.clamp(-0.30, 0.30));
        let (first, second) = self.treble[..CUP_START].split_at_mut(CONTACT_BANDS);
        for (a, b) in first.iter_mut().zip(second) {
            if b.params.weight != 0. {
                let (u, v) = (a.y[0], b.y[0]);
                a.y[0] = c * u - s * v;
                b.y[0] = s * u + c * v;
            }
        }
    }

    fn treble_sound(&mut self, loss: f32, ride_motion: Option<f32>) -> f32 {
        if !self.ringing {
            return 0.;
        }
        let count = if let Some(motion) = ride_motion {
            self.scatter_contact(motion);
            if self.cup_ringing {
                CONTACT_WAVES
            } else {
                CUP_START
            }
        } else {
            CONTACT_BANDS
        };
        self.ringing = false;
        let mut out = 0.;
        for m in &mut self.treble[..count] {
            m.step(loss);
            self.ringing |= m.x[0].abs() + m.y[0].abs() > 1e-10;
            out += m.y[0];
        }
        self.cup_ringing &= self.ringing;
        out
    }

    // The solved bank resolves the patch and its loading. Share part
    // of the attack with the unresolved waves instead of driving the
    // return exclusively with hiss. The cup launches shorter waves.
    fn ride_packet(&mut self, pulse: f32, body: f32, bow: f32, loss: f32, rate: f32) -> Pair {
        self.packet[0] += 0.62 * (std::mem::take(&mut self.drive) - self.packet[0]);
        self.packet[1] += (0.16 + 0.26 * (1. - bow)) * (self.packet[0] - self.packet[1]);
        if self.packet[0].abs() + self.packet[1].abs() < 1e-12 {
            self.packet = [0.; 2];
        }
        let force = self.packet[0] - self.packet[1] + 0.38 * pulse;
        self.reflect(force, loss, 0.31 * rate, [0.81, 0.36], 520. * body)
    }

    fn redirect([a, b, c, d]: [f32; 4], motion: f32) -> [f32; 4] {
        // Orthogonal even when the angle changes on every sample.
        let t = motion.clamp(-0.23, 0.23);
        let [cos, sin] = cayley(t);
        [
            a * cos - b * sin,
            b * cos + a * sin,
            c * cos + d * sin,
            d * cos - c * sin,
        ]
    }

    fn moving_returns(&mut self, motion: f32) -> [f32; 4] {
        // Slow plate motion changes how a returning packet splits.
        // Use the common modal projection, independent of microphone
        // position. Limit the angle rather than the returning amplitude.
        self.bend += 0.012 * (motion - self.bend);
        let mut mix = self.returns();
        if self.bend.abs() < 1e-12 {
            self.bend = 0.;
        } else {
            mix = Self::redirect(mix, self.bend);
        }
        mix
    }

    fn reflect<const N: usize>(
        &mut self,
        force: f32,
        loss: f32,
        loss_rate: f32,
        dispersion: [f32; N],
        motion: f32,
    ) -> Pair {
        let mix = self.moving_returns(motion);
        let previous = self.memory[(self.head + PATH_BUFFER - 1) % PATH_BUFFER];
        let attenuation = loss_rate + (1. - loss);
        let next = std::array::from_fn(|i| {
            // Apply the per-sample loss over a whole traversal. A short
            // allpass delays longer waves more than the fast treble.
            let feedback = (1. - attenuation * self.path[i] as f32).max(0.);
            let wave = 0.5 * mix[i] * feedback;
            let incident = self.disperse(i, wave, dispersion);
            // Lose a little high end at each reflection.
            incident + self.treble_loss * (previous[i] - incident) + [1., 1., -1., -1.][i] * force
        });
        self.advance(next);
        // Use different projections for the filtered and direct sound.
        [1.67 * mix[0], 0.27 * mix[3]]
    }

    fn advance(&mut self, input: [f32; 4]) {
        self.memory[self.head] = input;
        self.head = (self.head + 1) % PATH_BUFFER;
    }
}

// Estimate the contact sequence around a tilted hat. Delays use the height
// from the first touching point and an effective closing velocity, allowing
// for the clutch rocking into alignment. Sector loads are projected onto
// both plates with opposite impulse. A stick hit has its own excitation.
use surface::construction::SECTORS;
#[derive(Clone, Copy, Default)]
struct Sector {
    // First three bending families on the rim, in the plate frame.
    basis: [Pair; 3],
    lower: [Pair; 3],
    arm: Pair,
    effective_mass: f32,
    edge: usize,
    distance: f32,
    pending: f32,
    countdown: u32,
}
impl Sector {
    fn collide(
        &self,
        modes: &[Mode; PARTS],
        bank: &mut Motion,
        pivot: &mut Resonator,
        open: f32,
        rough: f32,
    ) -> f32 {
        // Mode coordinates store angular frequency times displacement.
        // Estimate the local gap in metres, including clutch tilt and
        // residual travel of the unresolved modes. These are effective
        // clearances, not calibrated pedal distances.
        let mut closing = dot(self.arm, pivot.y);
        let mut approach = dot(self.arm, pivot.x) / pivot.params.hz;
        for (k, n) in self.basis.iter().enumerate() {
            let top = 2 * k;
            let bottom = top + 1;
            let under = self.lower[k];
            closing += dot(*n, bank.y.pair(top)) - dot(under, bank.y.pair(bottom));
            approach += dot(*n, bank.x.pair(top)) / modes[top].hz
                - dot(under, bank.x.pair(bottom)) / modes[bottom].hz;
        }
        // Allow a free top to rock through an ordinary hit at full
        // pedal travel. Retain fine control at the first point of contact.
        let lift = open * open * (0.0014 + 0.004 * open.powi(4)) + self.distance * open * 0.065;
        let overlap = approach / TAU + rough * 0.0013 - lift;
        // Unresolved ripples can bring the rims together, but only
        // closing motion supplies work. Project the impulse back with
        // the same signed shapes used to measure the relative speed.
        if overlap <= 0. || closing <= 0. {
            return 0.;
        }
        let fraction = (0.12 + 1200. * overlap).min(1.3);
        let impulse = self.effective_mass * fraction * closing;
        for (k, (&upper, &lower)) in self.basis.iter().zip(&self.lower).enumerate() {
            let i = k * 2;
            bank.y.add(i, -impulse * bank.inverse_mass[i], upper);
            bank.y.add(i + 1, impulse * bank.inverse_mass[i + 1], lower);
        }
        pivot.y[0] -= impulse * self.arm[0];
        pivot.y[1] -= impulse * self.arm[1];
        // Loss in resolved kinetic energy, J v - J²/(2 m_eff).
        // The fitted fraction is below 2 even at maximum restitution.
        impulse * closing * (1. - 0.5 * fraction)
    }
}

#[derive(Clone, Default)]
pub(super) struct RimContact {
    air: Resonator,
    sectors: [Sector; SECTORS],
    vent: f32,
    level: f32,
    burst: f32,
    radiation: f32,
    speed: f32,
    active: bool,
}
impl RimContact {
    pub(super) fn rest(&mut self) {
        self.active = false;
        self.level = 0.;
        self.burst = 0.;
        self.radiation = 0.;
        self.speed = 0.;
        self.air.x = [0.; 2];
        self.air.y = [0.; 2];
        for sector in &mut self.sectors {
            sector.countdown = 0;
            sector.pending = 0.;
        }
    }

    pub(super) fn retune(&mut self, prepared: &Self) {
        self.vent = prepared.vent;
        self.air.retune(&prepared.air);
        for (s, next) in self.sectors.iter_mut().zip(&prepared.sectors) {
            *s = Sector {
                pending: s.pending,
                countdown: s.countdown,
                ..*next
            };
        }
    }

    fn configure(&mut self, p: Piece) {
        let slope = p.plate.tilt_deg.to_radians().tan() * p.size * 0.0127;
        let outlet = [0., 0.89, 0.72][p.plate.seat];
        let leak = (slope * 165. + 0.24 * p.holes as f32).min(1.);
        self.vent = outlet + (1. - outlet) * leak;
        for (i, s) in self.sectors.iter_mut().enumerate() {
            let ripple = if p.plate.seat == 2 && i % 2 == 1 {
                0.0012
            } else {
                0.
            };
            let (sin, cos) = (TAU * i as f32 / SECTORS as f32).sin_cos();
            s.basis = [
                [1., 0.],
                [cos, sin],
                [cos * cos - sin * sin, 2. * cos * sin],
            ];
            s.lower = s.basis;
            s.arm = [cos, sin];
            s.distance = slope * (1. - cos) + ripple;
        }
    }
    fn geometry(&mut self, solution: &Solution, p: Piece) {
        let Some(bottom) = &solution.bottom else {
            return;
        };
        let top = &solution.top;
        let slope = p.plate.tilt_deg.to_radians().tan() * p.size * 0.0127;
        let vents = top.sheet.removed + bottom.sheet.removed;
        // Convert drilled area to the equivalent gap around the rim.
        let contacts = solution.contacts(p.plate.tilt_deg);
        let gap = vents * top.sheet.radius_mm / TAU + contacts.air_gap_mm;
        self.vent = 1. - (-gap / 0.54).exp() * (1. - (165. * slope).min(1.));

        for (s, edge) in self.sectors.iter_mut().zip(contacts.points) {
            let rim = &solution.rim[edge];
            s.edge = edge;
            s.distance = (rim.height_mm - contacts.seat_mm) * 0.001 + slope * (1. - rim.x);
            s.arm = [rim.x, rim.radius * rim.angle.sin()];
            let field = &rim.field;
            for k in 0..3 {
                let (a, b) = (field[2 * k], field[2 * k + 1]);
                s.basis[k] = a;
                s.lower[k] = b;
            }
        }
    }

    fn prepare(&mut self, bank: &Motion, lever: f32) {
        for s in &mut self.sectors {
            s.arm = s.arm.map(|x| x * lever);
            let mut mobility = dot(s.arm, s.arm);
            for (k, (&top, &bottom)) in s.basis.iter().zip(&s.lower).enumerate() {
                mobility += dot(top, top) * bank.inverse_mass[2 * k]
                    + dot(bottom, bottom) * bank.inverse_mass[2 * k + 1];
            }
            s.effective_mass = mobility.recip();
        }
    }

    pub fn press(&mut self, force: f32, release: f32, speed: f32) {
        if force > 0. {
            self.speed = speed;
        }
        for s in &mut self.sectors {
            if release > 0. {
                s.pending *= (1. - release * 6.).max(0.);
            }
            if force > 0. {
                if s.pending == 0. {
                    s.countdown = (RATE * s.distance / (0.55 + 0.89 * force)) as u32;
                }
                s.pending = (s.pending + force).min(1.5);
                self.active = true;
            }
        }
    }
    pub fn advance(
        &mut self,
        modes: &[Mode; PARTS],
        bank: &mut Motion,
        solution: Option<&Solution>,
    ) -> (u16, f32) {
        if !self.active {
            return (0, 0.);
        }
        let mut touched = 0;
        let mut load = 0.;
        self.active = false;
        for (i, s) in self.sectors.iter_mut().enumerate() {
            if s.pending == 0. {
                continue;
            }
            if s.countdown != 0 {
                s.countdown -= 1;
                self.active = true;
                continue;
            }
            touched |= 1 << i;
            let strength =
                std::mem::take(&mut s.pending) * (0.46 + 0.54 * self.vent) / SECTORS as f32;
            load += strength;
            self.level = (self.level + strength).min(1.7);
            let phi = TAU * i as f32 / SECTORS as f32;
            for (k, top) in modes.iter().enumerate().step_by(2) {
                let [upper, lower] = if let Some(solved) = solution {
                    [solved.rim[s.edge].field[k], solved.rim[s.edge].field[k + 1]]
                } else {
                    [surface::basis(HAT, k, 1., phi); 2]
                };
                // A wide region of contact moves the lower bending
                // families coherently. Short waves lose phase around the rim.
                let drive = strength * top.weight * (0.66 + 4.3 / (1. + (top.hz / 1150.).powi(4)));
                for (j, axis) in [&mut bank.y.first, &mut bank.y.second]
                    .into_iter()
                    .enumerate()
                {
                    axis[k] -= drive * upper[j];
                    axis[k + 1] +=
                        drive * lower[j] * bank.inverse_mass[k + 1] / bank.inverse_mass[k];
                }
            }
        }
        (touched, load)
    }
    pub fn sound(&mut self, loss: f32, flow: f32) -> Pair {
        if self.level + self.burst + self.radiation == 0. {
            return [0.; 2];
        }
        // Plate contact builds over several milliseconds as the rim
        // sectors meet. Faster closures brighten the burst and exhaust
        // the contact energy sooner. Leave a slower, quieter tail.
        let rate = 0.00008
            + (0.00034 + 0.00077 * self.speed + 0.00015 * self.vent) * (104. * self.level).min(1.);
        self.level *= loss * (1. - rate);
        self.burst =
            loss * (self.burst + rate * (self.level * (2.0 + 5.0 * self.speed) - self.burst));
        // The first few sectors move locally before the whole rim
        // radiates. Smooth over another 10 ms, also during retriggers.
        self.radiation = loss * (self.radiation + 0.0021 * (self.burst - self.radiation));
        // Squeeze flow builds as the rim seals, ahead of the diffuse
        // wash. Reuse the same turbulence for the radial pressure band.
        self.air.y[0] += self.air.params.weight * self.burst * flow;
        self.air.step(loss);
        [self.radiation * (1.22 + 0.10 * self.vent), self.air.x[0]]
    }
}
