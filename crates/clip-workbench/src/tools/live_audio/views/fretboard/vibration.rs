//! Modal model of a stopped steel string. Lengths in metres except at the
//! pickup boundary. See docs/workbench-instruments-dev.md for sources and limits.
use super::{Neck, Position, model::Wrap};
use std::f32::consts::PI;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Site {
    pub layout: super::Layout,
    pub wire: usize,
    pub fan: f32,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct StringModel {
    pub site: Site,
    pub mm: f32,
    pub hz: f32,
    pub tension: f32,
    bending: f32,
    axial: f32,
    sensitivity: f32,
    friction: f32,
    bending_loss: f32,
    bass: bool,
    fret: i32,
}

#[derive(Clone, Copy)]
pub(super) struct Mode {
    pub hz: f32, // Settled frequency, including dispersion
    pub phase: f32,
    pub level: f32, // Signed pickup level
    pub decay: f32, // Amplitude loss in nepers per second
    pub glide: f32, // Fractional frequency offset just after release
}

impl StringModel {
    pub fn new(neck: &Neck, pos: Position, reference: f32) -> Self {
        let wire = neck.wires[pos.wire];
        let inches = neck.length(pos.wire);
        let length = 0.0254 * inches * 2f32.powf(-pos.fret as f32 / 12.);
        // Fretting changes the vibrating length, not the open-string load.
        let tension = wire.pounds(neck.layout.bass, inches, reference) * 4.44822;
        // Estimate the steel core, since outer gauge alone cannot determine
        // the winding geometry. The effective diameter includes wrap stiffness.
        let core = match wire.wrap {
            Wrap::Plain => wire.gauge,
            // Multiple wraps on a bass add mass without a proportionally
            // thicker core. At .132 this approximates Kemp's .028 hex core
            // (across flats) by a round core of similar cross-section.
            _ if neck.layout.bass => (10. + 0.147 * wire.gauge).min(0.65 * wire.gauge),
            _ => (9. + 0.20 * wire.gauge).min(0.65 * wire.gauge),
        };
        let d = core * 0.0000254;
        let effective = if wire.wrap == Wrap::Plain {
            d
        } else {
            d * 1.09
        };
        let young = 207e9;
        let ei = young * PI * effective.powi(4) / 64.;
        // Illustrative loss factors and magnetic coupling. The wrap is
        // less effective than the core. These are not measured pickup volts.
        let (friction, bending_loss, coupling) = match wire.wrap {
            Wrap::Plain => (0.00018, 0.001, 1.),
            Wrap::Round => (0.00032, 0.003, 0.75),
            Wrap::Flats => (0.00085, 0.007, 0.42),
        };
        Self {
            site: Site {
                layout: neck.layout,
                wire: pos.wire,
                fan: (neck.length(0) - neck.length(neck.layout.count - 1))
                    * 25.4
                    * 2f32.powf(-neck.neutral as f32 / 12.),
            },
            mm: length * 1000.,
            hz: wire.hz(pos.fret, reference),
            tension,
            bending: PI * PI * ei / (tension * length * length),
            axial: young * PI * d * d / 4.,
            sensitivity: ((core + (wire.gauge - core) * coupling) / 10.).powf(0.75),
            friction,
            bending_loss,
            bass: neck.layout.bass,
            fret: pos.fret,
        }
    }

    // Solve the small-slope static stretch of the two string segments.
    // Extra load x satisfies x (T + x)^2 = EA F² p(1-p) / 2.
    fn extra_load(self, p: f32, force: f32) -> f32 {
        let rhs = 0.5 * self.axial * force * force * p * (1. - p);
        let mut x = rhs.cbrt();
        for _ in 0..7 {
            let t = self.tension + x;
            x -= (x * t * t - rhs) / (t * (self.tension + 3. * x));
        }
        x.max(0.)
    }

    fn loss(self, flex: f32) -> f32 {
        self.friction + self.bending_loss * flex / (1. + flex)
    }

    fn bass_damping(self, hz: f32, flex: f32) -> f32 {
        let loss = self.loss(flex);
        // Interpolate decay rate vs frequency squared through the 600 Hz
        // and 8 kHz T60 targets of Kemp's bass simulations. Scale the losses
        // for other wraps. Fade toward the shorter high-fret sustain.
        let high = ((self.fret - 12) as f32 / 9.).clamp(0., 1.);
        let low_rate = 1. / (13. - 3. * high);
        let fraction = (hz * hz - 600f32.powi(2)) / (8000f32.powi(2) - 600f32.powi(2));
        let rate = (low_rate + (2.5 - low_rate) * fraction) * 1000f32.ln();
        let round = 0.00032 + 0.003 * flex / (1. + flex);
        rate * (1. + (loss / round - 1.) * hz / (hz + 400.))
    }

    pub fn modes(self, p: f32, force: f32) -> impl Iterator<Item = Mode> {
        let extra = self.extra_load(p, force);
        let load = self.tension + extra;
        let length = self.mm * 0.001;
        let velocity = 4. * length * force / (PI * load);
        // The mean stretching energy is half the initial potential energy.
        // Limit extrapolation on unrealistically slack custom setups.
        let stretch = (0.5 * extra / self.tension).min(0.1);
        // Fit to dry guitar recordings. The effective mode number grows
        // with fret as the speaking length shortens. Normalize excitation
        // to preserve the first mode even high up the neck.
        let ratio = 2f32.powf(self.fret as f32 / 12.);
        let scale = ratio.powi(3);
        // Bass DIs support more harmonics at release, then roll off
        // more steeply. Keep the frequency-based bass losses underneath.
        let (knee, slope, damping, limit) = if self.bass {
            (20_f32, 0.65, 0.009, 14_f32)
        } else {
            (9_f32, 0.35, 0.025, 12_f32)
        };
        let rolloff = move |x2: f32| 1. + (x2 / knee.powi(2)).powi(2);
        // Open notes on the nut retain more high-frequency energy.
        // Ease into the stopped-string response over the first few frets.
        let contact = if self.bass {
            1.
        } else {
            (0.2 + 0.27 * self.fret as f32).min(1.)
        };
        let first = rolloff(scale);
        (1..=if self.bass { 192 } else { 128 })
            .map(move |i| {
                let n = i as f32;
                let flex = self.bending * n * n;
                let hz = n * self.hz * ((1. + flex) / (1. + self.bending)).sqrt();
                // Project a 1.2 mm wide pluck on the pinned string modes.
                // Displacement is static force divided by modal stiffness.
                // Multiplication by angular frequency gives pickup velocity.
                let width = PI * n * 0.0006 / length;
                let excitation = (PI * n * p).sin() * (width.sin() / width);
                let stiffness = 1. + flex * self.tension / load;
                let level = velocity * hz * excitation / (n * n * stiffness);

                // Approximate finite pick release and cap the additional
                // damping for very short waves. See the dry DI comparisons
                // in docs/workbench-instruments-dev.md.
                let x2 = scale * (1. + contact * (n * n - 1.));
                let release = (first / rolloff(x2)).powf(slope);
                let material = if self.bass {
                    // The wrap-dependent term already shortens the ring
                    // of flatwounds. Avoid counting that loss twice.
                    self.bass_damping(hz, flex).max(0.58)
                } else {
                    0.58 + 0.06 * (ratio - 1.) + PI * hz * self.loss(flex)
                };
                let decay = material + damping * (x2 - 1.) / (1. + x2 / limit.powi(2));
                Mode {
                    hz,
                    phase: 0.,
                    level: 0.45 * self.sensitivity * level * release,
                    decay,
                    glide: (1. + stretch / (1. + flex)).sqrt() - 1.,
                }
            })
            .take_while(|m| m.hz <= 20000.)
    }
}

#[cfg(test)]
mod tests {
    use super::super::Layout;
    use super::*;

    #[test]
    fn tuning_anchors_the_first_mode_and_fretting_preserves_load() {
        let neck = Neck::new(Layout {
            bass: false,
            count: 6,
        });
        let at = |fret| StringModel::new(&neck, Position { wire: 0, fret }, 440.);
        let open = at(0);
        let octave = at(12);
        assert_eq!(open.tension, octave.tension);
        assert!((octave.bending / open.bending - 4.).abs() < 0.001);
        let mut waves = open.modes(0.19, 1.);
        assert_eq!(waves.next().unwrap().hz, open.hz);
        assert!(waves.next().unwrap().hz > 2. * open.hz);
        let force = |f| open.modes(0.19, f).next().unwrap();
        assert!(force(2.).glide > force(1.).glide);
        assert!(force(2.).level > force(1.).level);
        let mut lower = neck;
        lower.wires[0].note -= 12;
        let slack = StringModel::new(&lower, Position { wire: 0, fret: 0 }, 440.);
        assert!((slack.tension / open.tension - 0.25).abs() < 1e-5);
        assert!(slack.modes(0.19, 1.).next().unwrap().glide > force(1.).glide);
    }

    #[test]
    fn guitar_preserves_the_fundamental_but_sheds_treble_faster_up_the_neck() {
        let neck = Neck::new(Layout {
            bass: false,
            count: 6,
        });
        let pair = |fret| {
            let model = StringModel::new(&neck, Position { wire: 0, fret }, 440.);
            let mut modes = model.modes(0.19, 1.);
            (modes.next().unwrap(), modes.nth(6).unwrap())
        };
        let (open, eighth) = pair(0);
        let (high, upper) = pair(19);
        assert!((high.level / open.level - 1.).abs() < 0.01);
        assert!(open.decay < 1. && eighth.decay > 1.5 * open.decay);
        assert!(upper.level.abs() < 0.35 * eighth.level.abs());
        assert!(upper.decay > eighth.decay);
        assert!(high.decay > open.decay && high.decay < upper.decay);
    }

    #[test]
    fn bass_keeps_the_low_modes_and_damps_the_upper_partials() {
        let neck = Neck::new(Layout {
            bass: true,
            count: 4,
        });
        let mut modes =
            StringModel::new(&neck, Position { wire: 0, fret: 0 }, 440.).modes(0.19, 1.);
        let first = modes.next().unwrap();
        let eighth = modes.nth(6).unwrap();
        let sixteenth = modes.nth(7).unwrap();
        assert!(first.decay < 0.7 && eighth.decay > first.decay + 0.3);
        assert!(sixteenth.decay > eighth.decay);
        assert!(sixteenth.level.abs() > 0.001 * first.level.abs());
    }

    #[test]
    fn low_b_uses_bass_core_and_decay_targets_and_flats_use_their_own_mass() {
        let mut neck = Neck::new(Layout {
            bass: true,
            count: 5,
        });
        let pos = Position { wire: 0, fret: 0 };
        let bass = StringModel::new(&neck, pos, 440.);
        assert!((bass.tension / 4.44822 - 34.4).abs() < 0.1);
        assert!(bass.modes(0.19, 1.).count() > 128);
        for (hz, seconds) in [(600., 13.), (8000., 0.4)] {
            assert!((1000f32.ln() / bass.bass_damping(hz, 0.1) - seconds).abs() < 0.01);
        }
        neck.wires[0].wrap = Wrap::Flats;
        let flat = StringModel::new(&neck, pos, 440.);
        assert_eq!(bass.hz, flat.hz);
        assert!(flat.tension > bass.tension);
        assert!(flat.bass_damping(2000., 0.1) > bass.bass_damping(2000., 0.1));
        neck.wires[0].gauge = 100.;
        neck.wires[0].note = 28;
        assert!((neck.wires[0].pounds(true, 34., 440.) - 38.4).abs() < 0.1);
    }
}
