//! Auditions use the same articulation and voice state as individual hits.
//! Durations are in audio frames; the scheduler carries fractional error.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Stroke {
    #[default]
    Surface,
    Rimshot,
    CrossStick,
    Buzz(Buzz),
    Pedal,
    Shoulder,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Pattern {
    #[default]
    Backbeat,
    Shuffle,
    Pocket,
    Swing,
    TomRun,
    Tour,
    Repeat,
    Dynamics,
    Sweep,
    Doubles,
    Flam,
    Roll,
}

impl Pattern {
    pub const KIT: [Self; 6] = [
        Self::Backbeat,
        Self::Pocket,
        Self::Shuffle,
        Self::Swing,
        Self::TomRun,
        Self::Tour,
    ];
    pub const SOLO: [Self; 6] = [
        Self::Repeat,
        Self::Dynamics,
        Self::Sweep,
        Self::Doubles,
        Self::Flam,
        Self::Roll,
    ];
    pub fn description(self) -> &'static str {
        match self {
            Self::Backbeat => "Steady kick, snare and eighth notes on the hi-hat",
            Self::Pocket => {
                "Ghost notes between backbeats, with shoulder accents and light taps on the hat"
            }
            Self::Shuffle => "Backbeat with a triplet shuffle on the ride",
            Self::Swing => "Ride skip notes, pedal on two and four, soft kick and snare responses",
            Self::TomRun => "Sixteenths down the toms and back to the snare",
            Self::Tour => "Compare the hi-hat, crash, ride, splash and china in turn",
            Self::Dynamics => "Eight hits from soft to the selected velocity",
            Self::Sweep => "Eight surface hits from center to edge, regardless of articulation",
            Self::Doubles => "Two hits per hand, with a softer rebound",
            Self::Flam => "A soft grace stroke before each accent, alternating hands",
            Self::Roll => "32 alternating strokes, then a beat to hear the decay",
            Self::Repeat => "Repeat the current articulation once per beat",
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::Backbeat => "Backbeat",
            Self::Shuffle => "Shuffle",
            Self::Pocket => "Ghost pocket",
            Self::Swing => "Jazz swing",
            Self::TomRun => "Tom run",
            Self::Tour => "Cymbal tour",
            Self::Repeat => "Repeat selected",
            Self::Dynamics => "Soft to loud",
            Self::Sweep => "Center to edge",
            Self::Doubles => "Double strokes",
            Self::Flam => "Flams",
            Self::Roll => "Crescendo roll",
        }
    }
}

impl Play {
    pub fn repeat(self) -> Action {
        let velocity = self.strength;
        match (self.selected, self.stroke) {
            (SNARE, Stroke::Rimshot | Stroke::CrossStick) => Action::Rim {
                side: self.stroke == Stroke::CrossStick,
                velocity,
            },
            (SNARE, Stroke::Buzz(kind)) => {
                Action::Press(kind, self.radius[self.selected], velocity)
            }
            (HAT, Stroke::Shoulder) => Action::Shoulder(self.radius[HAT], velocity),
            (HAT, Stroke::Pedal) => Action::Foot(velocity),
            _ => Action::Hit(self.selected, self.radius[self.selected], velocity),
        }
    }
    fn practice(mut self, n: usize) -> (Action, f32, f32) {
        let quarter = RATE * 60. / self.bpm;
        let hand = |index: usize| if index.is_multiple_of(2) { -1. } else { 1. };
        let mut side = 0.;
        let frames = match self.groove {
            Pattern::Dynamics => {
                self.strength *= ((n % 8) + 1) as f32 / 8.;
                quarter
            }
            Pattern::Sweep => {
                self.stroke = Stroke::Surface;
                self.radius[self.selected] = 0.06 + (n % 8) as f32 * 0.13;
                quarter
            }
            Pattern::Doubles => {
                side = hand(n / 2);
                if n % 2 == 1 {
                    self.strength *= 0.68;
                }
                quarter * 0.25
            }
            Pattern::Flam => {
                let grace = self.flam_ms * 0.001 * RATE;
                side = hand(n / 2) * hand(n);
                if n.is_multiple_of(2) {
                    self.strength *= 0.35;
                    grace
                } else {
                    quarter - grace
                }
            }
            Pattern::Roll => {
                side = hand(n);
                self.strength *= 0.15 + 0.85 * (n % 32) as f32 / 31.;
                if n % 32 == 31 {
                    quarter * 1.125
                } else {
                    quarter * 0.125
                }
            }
            _ => quarter,
        };
        // Small tangential offset left and right of the chosen playing
        // point, retaining its distance from the rim for both hands.
        let angle = if self.selected == KICK {
            0.
        } else {
            side * 0.23
        };
        (self.repeat(), angle, frames)
    }
}

impl Engine {
    pub(super) fn beat(&mut self) {
        let play = self.state.play;
        let n = self.step;
        let s = n % 16;
        let quarter = RATE * 60. / play.bpm;
        let frames = match play.groove {
            Pattern::TomRun => {
                let id = [2, 3, 4, SNARE][s / 4];
                self.strike(
                    id,
                    play.radius[id],
                    play.strength * if s.is_multiple_of(2) { 1. } else { 0.54 },
                );
                quarter * 0.25
            }
            Pattern::Pocket => self.phrase(POCKET, quarter),
            Pattern::Swing => self.phrase(SWING, quarter),
            Pattern::Tour => {
                self.strike(
                    [HAT, CRASH, RIDE, SPLASH, CHINA][n % 5],
                    0.76,
                    play.strength * 0.9,
                );
                quarter
            }
            Pattern::Backbeat | Pattern::Shuffle => {
                self.backbeat(s, play);
                quarter
                    * if play.groove == Pattern::Shuffle {
                        [1. / 3., 1. / 3., 1. / 6., 1. / 6.][s % 4]
                    } else {
                        0.25
                    }
            }
            _ => {
                let (action, angle, duration) = play.practice(n);
                self.articulate(action, angle, false);
                duration
            }
        };
        self.next += frames;
        self.step = self.step.wrapping_add(1);
    }
    fn phrase(&mut self, notes: &[Beat], quarter: f32) -> f32 {
        let index = self.step % notes.len();
        let (tick, offset, touch, relative) = notes[index];
        let v = relative * self.state.play.strength;
        let stroke = match touch {
            Surface(id, r) => Action::Hit(id, r, v),
            Shoulder(r) => Action::Shoulder(r, v),
            Foot => Action::Foot(v),
        };
        self.articulate(stroke, offset, false);
        let next = notes.get(index + 1).map_or(8 * PPQ, |n| n.0);
        quarter * f32::from(next - tick) / f32::from(PPQ)
    }

    fn backbeat(&mut self, s: usize, a: Play) {
        if [0, 6, 8, 11].contains(&s) {
            self.strike(KICK, 0.14, a.strength);
        }
        if s == 4 || s == 12 {
            self.strike(SNARE, 0.35, a.strength);
        }
        if s.is_multiple_of(2) {
            let id = if a.groove == Pattern::Shuffle {
                RIDE
            } else {
                HAT
            };
            self.strike(
                id,
                0.58,
                a.strength * if s.is_multiple_of(4) { 0.78 } else { 0.48 },
            );
        }
    }
}

// Two original, repeatable bars per phrase. Use onset ticks so each limb can
// lead or lag the beat without accumulating drift, including across the seam.
// The angle is relative to the player's current aim. Velocities are fractions
// of the selected strength, so these also work as quiet mixer comparisons.
#[derive(Clone, Copy)]
enum Touch {
    Surface(usize, f32),
    Shoulder(f32),
    Foot,
}
type Beat = (u16, f32, Touch, f32);
const PPQ: u16 = 480;
use Touch::{Foot, Shoulder, Surface};

const POCKET: &[Beat] = &[
    (0, 0., Surface(KICK, 0.14), 1.),
    (4, -0.15, Shoulder(0.85), 0.6),
    (244, 0.17, Surface(HAT, 0.57), 0.27),
    (363, -0.35, Surface(SNARE, 0.51), 0.11),
    (482, 0.11, Surface(HAT, 0.72), 0.48),
    (486, -0.19, Surface(SNARE, 0.24), 0.97),
    (715, 0., Surface(KICK, 0.13), 0.62),
    (721, 0.04, Surface(HAT, 0.61), 0.35),
    (849, 0.35, Surface(SNARE, 0.44), 0.17),
    (960, -0.08, Shoulder(0.84), 0.66),
    (965, 0., Surface(KICK, 0.14), 0.91),
    (1085, -0.33, Surface(SNARE, 0.56), 0.09),
    (1207, 0.23, Surface(HAT, 0.62), 0.28),
    (1311, 0., Surface(KICK, 0.15), 0.75),
    (1443, -0.24, Surface(SNARE, 0.21), 1.),
    (1445, -0.15, Surface(HAT, 0.75), 0.52),
    (1676, 0.08, Surface(HAT, 0.59), 0.42),
    (1804, 0.29, Surface(SNARE, 0.52), 0.14),
    (1918, 0., Surface(KICK, 0.14), 0.95),
    (1920, -0.12, Shoulder(0.86), 0.62),
    (2166, 0.13, Surface(HAT, 0.56), 0.22),
    (2274, 0., Surface(KICK, 0.13), 0.52),
    (2405, -0.18, Surface(SNARE, 0.28), 0.92),
    (2406, -0.11, Surface(HAT, 0.70), 0.51),
    (2639, 0.23, Surface(HAT, 0.60), 0.28),
    (2644, -0.27, Surface(SNARE, 0.54), 0.15),
    (2759, -0.39, Surface(SNARE, 0.58), 0.07),
    (2875, 0., Surface(KICK, 0.14), 0.88),
    (2882, -0.17, Shoulder(0.83), 0.58),
    (3116, 0., Surface(KICK, 0.15), 0.68),
    (3120, 0.18, Surface(HAT, 0.59), 0.32),
    (3363, -0.15, Surface(SNARE, 0.23), 1.),
    (3366, -0.06, Surface(HAT, 0.72), 0.55),
    (3602, 0.25, Surface(HAT, 0.65), 0.45),
    (3717, 0., Surface(KICK, 0.14), 0.39),
];

const SWING: &[Beat] = &[
    (0, 0., Surface(KICK, 0.11), 0.32),
    (7, -0.08, Surface(RIDE, 0.64), 0.68),
    (303, -0.17, Surface(SNARE, 0.43), 0.15),
    (457, -0.28, Surface(SNARE, 0.34), 0.55),
    (478, 0., Foot, 1.),
    (483, 0.12, Surface(RIDE, 0.58), 0.83),
    (784, 0.28, Surface(RIDE, 0.69), 0.38),
    (952, 0., Surface(KICK, 0.12), 0.27),
    (959, 0.03, Surface(RIDE, 0.63), 0.64),
    (1272, -0.36, Surface(SNARE, 0.41), 0.39),
    (1435, 0., Foot, 0.89),
    (1441, -0.14, Surface(RIDE, 0.55), 0.75),
    (1740, 0.08, Surface(RIDE, 0.64), 0.33),
    (1753, 0.34, Surface(SNARE, 0.48), 0.18),
    (1916, 0., Surface(KICK, 0.11), 0.40),
    (1923, -0.12, Surface(RIDE, 0.61), 0.69),
    (2398, 0., Foot, 0.96),
    (2402, 0.15, Surface(RIDE, 0.56), 0.87),
    (2696, -0.30, Surface(SNARE, 0.36), 0.66),
    (2703, 0.21, Surface(RIDE, 0.67), 0.36),
    (2880, 0.11, Surface(RIDE, 0.63), 0.59),
    (2885, 0.23, Surface(SNARE, 0.42), 0.14),
    (3185, 0., Surface(KICK, 0.13), 0.57),
    (3337, -0.16, Surface(SNARE, 0.31), 0.46),
    (3355, 0., Foot, 1.),
    (3361, -0.08, Surface(RIDE, 0.57), 0.81),
    (3669, 0.19, Surface(RIDE, 0.68), 0.40),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_bar_phrases_keep_independent_attacks_and_return_on_time() {
        for (groove, notes) in [(Pattern::Pocket, POCKET), (Pattern::Swing, SWING)] {
            assert_eq!(notes[0].0, 0);
            assert!(notes.windows(2).all(|w| w[0].0 < w[1].0));
            assert!(
                notes
                    .iter()
                    .all(|&(tick, _, _, v)| tick < 8 * PPQ && v > 0. && v <= 1.)
            );
            let mut state = Setup::default();
            state.play.groove = groove;
            state.play.bpm = 137.;
            state.play.looping = true;
            let mut engine = Engine::new(state, Default::default());
            let mut frame = 0.;
            for bar_pair in 0..12 {
                for &(tick, _, _, _) in notes {
                    let time = f64::from(8 * bar_pair) + f64::from(tick) / f64::from(PPQ);
                    assert!((frame - time * 60. * RATE as f64 / 137.).abs() < 1.05);
                    engine.contacts = Contacts::default();
                    engine.frame();
                    assert_eq!(engine.lights.swap(0, Relaxed).count_ones(), 1);
                    let skip = engine.next.ceil();
                    engine.next -= skip;
                    frame += 1. + f64::from(skip);
                }
            }
        }
    }

    #[test]
    fn flams_keep_the_grace_gap_and_carry_fractional_beats() {
        let play = Play {
            groove: Pattern::Flam,
            bpm: 137.,
            flam_ms: 21.,
            looping: true,
            ..Play::default()
        };
        let mut engine = Engine::new(
            Setup {
                play,
                ..Default::default()
            },
            Arc::default(),
        );
        // Skip silent time between scheduled events, preserving subframe error.
        let mut elapsed = 0.;
        for n in 0..256 {
            let expected =
                (n / 2) as f64 * 60. * RATE as f64 / 137. + (n % 2) as f64 * 0.021 * RATE as f64;
            assert!((elapsed - expected).abs() < 1.1);
            engine.frame();
            assert_eq!(engine.step, n + 1);
            let skip = engine.next.ceil();
            elapsed += 1. + skip as f64;
            engine.next -= skip;
        }
    }

    #[test]
    fn doubles_alternate_hands_and_rebounds_are_softer() {
        let play = Play {
            groove: Pattern::Doubles,
            stroke: Stroke::CrossStick,
            ..Play::default()
        };
        for i in 0..4 {
            let (
                Action::Rim {
                    side: true,
                    velocity,
                },
                angle,
                _,
            ) = play.practice(i)
            else {
                panic!()
            };
            assert_eq!(angle < 0., i < 2);
            assert_eq!(velocity < play.strength, i % 2 == 1);
        }
    }

    #[test]
    fn practice_preserves_the_articulation_except_when_sweeping_the_surface() {
        let mut play = Play {
            groove: Pattern::Dynamics,
            stroke: Stroke::Pedal,
            selected: HAT,
            ..Play::default()
        };
        for i in 0..8 {
            let (Action::Foot(v), _, _) = play.practice(i) else {
                panic!()
            };
            assert_eq!(v, play.strength * (i + 1) as f32 / 8.);
        }
        play.groove = Pattern::Sweep;
        let mut last = 0.;
        for i in 0..8 {
            let (Action::Hit(HAT, r, _), _, _) = play.practice(i) else {
                panic!()
            };
            assert!(r > last && r <= 1.);
            last = r;
        }
        assert!(matches!(play.repeat(), Action::Foot(_)));
    }
}
