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
    SecondPedal,
    Shoulder,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Pattern {
    #[default]
    Backbeat,
    Shuffle,
    Pocket,
    Swing,
    Ballad,
    SideStick,
    TwinKicks,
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
    pub const KIT: [Self; 9] = [
        Self::Backbeat,
        Self::Pocket,
        Self::Shuffle,
        Self::Swing,
        Self::Ballad,
        Self::SideStick,
        Self::TwinKicks,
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
            Self::Ballad => {
                "One brush sweeps the snare under light taps from the other. Uses the selected brush width or a 95 mm fan"
            }
            Self::SideStick => "Rest the tip on the snare and strike the hoop on two and four",
            Self::TwinKicks => {
                "Alternating sixteenths with a half-time backbeat. Both pedals share one head on single-kick kits."
            }
            Self::TomRun => "Sixteenths down the toms and back to the snare",
            Self::Tour => "Compare all the cymbals on this kit in turn",
            Self::Dynamics => "Eight hits from soft to the selected velocity",
            Self::Sweep => "Eight surface hits from center to edge, regardless of articulation",
            Self::Doubles => "Two hits per hand, with a softer rebound",
            Self::Flam => "A soft grace stroke before each accent, alternating hands",
            Self::Roll => "32 alternating strokes, then a beat to hear the decay",
            Self::Repeat => "Repeat the current articulation once per beat",
        }
    }
    pub fn available(self, kit: &Kit) -> bool {
        match self {
            Self::TomRun => kit.bank(false).any(|i| tom(kit.role(i))),
            Self::Tour => kit
                .bank(false)
                .filter(|&i| metal(kit.role(i)))
                .nth(1)
                .is_some(),
            _ if Self::KIT.contains(&self) => kit.has(KICK) && kit.has(SNARE) && kit.has(HAT),
            _ => true,
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::Backbeat => "Backbeat",
            Self::Shuffle => "Shuffle",
            Self::Pocket => "Ghost pocket",
            Self::Swing => "Jazz swing",
            Self::Ballad => "Brush ballad",
            Self::SideStick => "Cross-stick",
            Self::TwinKicks => "Double kick",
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
            (KICK, Stroke::SecondPedal) => Action::SecondPedal(self.radius[KICK], velocity),
            _ => Action::Hit(self.selected, self.radius[self.selected], velocity),
        }
    }
    fn practice(mut self, n: usize) -> (Action, f32, f64) {
        let quarter = f64::from(RATE) * 60. / f64::from(self.bpm);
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
                let grace = f64::from(self.flam_ms) * 0.001 * f64::from(RATE);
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
        (self.repeat(), side * 0.23, frames)
    }
}

impl Engine {
    pub(super) fn beat(&mut self) {
        let play = self.state.play;
        let n = self.step;
        let s = n % 16;
        let quarter = f64::from(RATE) * 60. / f64::from(play.bpm);
        let frames = match play.groove {
            Pattern::TwinKicks => {
                let left = !n.is_multiple_of(2);
                let velocity = play.strength * if left { 0.84 } else { 0.98 };
                if !left {
                    self.strike(KICK, 0.12, velocity);
                } else if let Some(id) = self.state.kit.second_kick() {
                    self.strike(id, 0.17, velocity);
                } else {
                    self.articulate(Action::SecondPedal(0.12, velocity), 0., false);
                }
                if s == 8 {
                    self.strike(SNARE, 0.29, play.strength);
                }
                if s.is_multiple_of(4) {
                    let cymbal = if n.is_multiple_of(32) && self.state.kit.has(CRASH) {
                        CRASH
                    } else {
                        HAT
                    };
                    self.strike(cymbal, 0.78, play.strength * 0.68);
                }
                quarter * 0.25
            }
            Pattern::TomRun => {
                let ids = self
                    .state
                    .kit
                    .bank(false)
                    .filter(|&i| tom(self.state.kit.role(i)))
                    .chain(self.state.kit.has(SNARE).then_some(SNARE));
                let id = ids
                    .clone()
                    .nth((n / 4) % ids.count().max(1))
                    .unwrap_or(SNARE);
                self.strike(
                    id,
                    play.radius[id],
                    play.strength * if s.is_multiple_of(2) { 1. } else { 0.54 },
                );
                quarter * 0.25
            }
            Pattern::Pocket => self.phrase(POCKET, quarter),
            Pattern::Swing => self.phrase(SWING, quarter),
            Pattern::SideStick => self.phrase(SIDE_STICK, quarter),
            Pattern::Ballad => {
                self.ballad(play.strength);
                quarter / BRUSH_STEPS as f64
            }
            Pattern::Tour => {
                let ids = self
                    .state
                    .kit
                    .bank(false)
                    .filter(|&i| metal(self.state.kit.role(i)));
                self.strike(
                    ids.clone().nth(n % ids.count().max(1)).unwrap_or(HAT),
                    0.76,
                    play.strength * 0.9,
                );
                quarter
            }
            Pattern::Backbeat | Pattern::Shuffle => self.backbeat(quarter),
            _ => {
                let (action, angle, duration) = play.practice(n);
                let piece = self.state.kit.pieces[play.selected];
                // Keep both hands on the chosen note field and the kick beater fixed.
                let fixed = piece.role(play.selected) == KICK || piece.zone_count() > 1;
                self.articulate(action, if fixed { 0. } else { angle }, false);
                duration
            }
        };
        self.next += frames;
        self.step = self.step.wrapping_add(1);
    }
    fn phrase(&mut self, notes: &[Beat], quarter: f64) -> f64 {
        let index = self.step % notes.len();
        let (tick, offset, touch, relative) = notes[index];
        let v = relative * self.state.play.strength;
        let stroke = match touch {
            Surface(id, r) => Action::Hit(if self.state.kit.has(id) { id } else { HAT }, r, v),
            Shoulder(r) => Action::Shoulder(r, v),
            Foot => Action::Foot(v),
            Rim => Action::Rim {
                side: true,
                velocity: v,
            },
        };
        self.articulate(stroke, offset, false);
        let next = notes.get(index + 1).map_or(8 * PPQ, |n| n.0);
        quarter * f64::from(next - tick) / f64::from(PPQ)
    }

    fn ballad(&mut self, strength: f32) {
        let tick = self.step % (8 * BRUSH_STEPS);
        let phase = std::f32::consts::PI * tick as f32 / BRUSH_STEPS as f32;
        self.articulate(Action::Circle { phase }, 0., false);
        // The tapping hand leaves space for the swish. The other
        // limbs feather the kick and close the hats on two and four.
        match tick {
            1 | 194 => self.strike(KICK, 0.12, 0.18 * strength),
            46 | 143 | 239 | 335 => self.articulate(Action::Foot(0.28 * strength), 0., false),
            _ => {
                if let Some(&(_, radius, angle, level)) = TAPS.iter().find(|t| t.0 == tick) {
                    let tap = Action::BrushTap {
                        radius,
                        velocity: level * strength,
                    };
                    self.articulate(tap, angle, false);
                }
            }
        }
    }

    fn backbeat(&mut self, quarter: f64) -> f64 {
        let play = self.state.play;
        let feel = play.feel * 0.01;
        let i = self.step % BACKBEAT.len();
        let (step, _, _, _, _, _) = BACKBEAT[i];
        let unison = feel == 0. && BACKBEAT.get(i + 1).is_some_and(|n| n.0 == step);
        let last = i + usize::from(unison);
        for &(_, _, id, radius, angle, velocity) in &BACKBEAT[i..=last] {
            let (piece, center, level) = match id {
                KICK => (KICK, 0.14, 1.),
                SNARE => (SNARE, 0.35, 1.),
                _ => {
                    let cymbal = if play.groove == Pattern::Shuffle && self.state.kit.has(RIDE) {
                        RIDE
                    } else {
                        HAT
                    };
                    (
                        cymbal,
                        0.58,
                        if step.is_multiple_of(4) { 0.78 } else { 0.48 },
                    )
                }
            };
            let r = center + feel * (radius - center);
            let v = play.strength * (level + feel * (velocity - level));
            self.articulate(Action::Hit(piece, r, v), angle * feel, false);
        }
        self.step = self.step.wrapping_add(usize::from(unison));
        let onset = |index: usize| {
            let Some(&(grid, ms, ..)) = BACKBEAT.get(index) else {
                return 8. * quarter;
            };
            // Keep the triplet offbeat and the kick halfway to the next beat.
            let swing = if play.groove == Pattern::Shuffle {
                [0., 1., 2., 1.][usize::from(grid % 4)] / 12.
            } else {
                0.
            };
            quarter * (f64::from(grid) / 4. + swing)
                + f64::from(ms) * f64::from(feel) * f64::from(RATE) / 1000.
        };
        onset(last + 1) - onset(i)
    }
}

// Sixteenth, offset in ms, limb, radius, angle, level. The right hand
// leans into the downstrokes and lifts between them. Keep the beater on
// its patch. These are authored strokes, independent of the audio RNG.
const BACKBEAT: &[(u8, i8, usize, f32, f32, f32)] = &[
    (0, 0, KICK, 0.14, 0., 1.),
    (0, 6, HAT, 0.80, 0.09, 0.86),
    (2, 14, HAT, 0.52, -0.10, 0.34),
    (4, 3, HAT, 0.74, 0.12, 0.76),
    (4, 11, SNARE, 0.19, -0.21, 0.96),
    (6, -8, KICK, 0.135, 0., 0.77),
    (6, -2, HAT, 0.55, -0.09, 0.42),
    (8, -4, KICK, 0.14, 0., 0.93),
    (8, 1, HAT, 0.78, 0.07, 0.80),
    (10, 12, HAT, 0.47, -0.17, 0.29),
    (11, -7, KICK, 0.132, 0., 0.72),
    (12, -1, HAT, 0.71, 0.08, 0.70),
    (12, 4, SNARE, 0.25, 0.17, 0.91),
    (14, 8, HAT, 0.57, -0.14, 0.40),
    (16, 0, KICK, 0.14, 0., 0.99),
    (16, 2, HAT, 0.83, 0.16, 0.88),
    (18, 7, HAT, 0.54, -0.08, 0.38),
    (20, 3, SNARE, 0.14, -0.14, 1.),
    (20, 7, HAT, 0.73, 0.09, 0.72),
    (22, -7, HAT, 0.48, -0.13, 0.31),
    (22, 4, KICK, 0.135, 0., 0.81),
    (24, -9, KICK, 0.14, 0., 0.95),
    (24, -2, HAT, 0.78, 0.14, 0.82),
    (26, 11, HAT, 0.51, -0.06, 0.37),
    (27, -11, KICK, 0.134, 0., 0.68),
    (28, -4, HAT, 0.75, 0.07, 0.77),
    (28, 8, SNARE, 0.29, 0.19, 0.95),
    (30, -9, HAT, 0.60, -0.03, 0.53),
];

// Two original, repeatable bars per phrase. Use onset ticks so each limb can
// lead or lag the beat without accumulating drift, including across the seam.
// The angle is relative to the player's current aim. Velocities are fractions
// of the selected strength, so these also work as quiet mixer comparisons.
#[derive(Clone, Copy)]
enum Touch {
    Surface(usize, f32),
    Shoulder(f32),
    Foot,
    Rim,
}
type Beat = (u16, f32, Touch, f32);
const PPQ: u16 = 480;
use Touch::{Foot, Rim, Shoulder, Surface};

const SIDE_STICK: &[Beat] = &[
    (0, 0., Surface(KICK, 0.13), 0.85),
    (6, 0.12, Surface(HAT, 0.56), 0.42),
    (244, -0.12, Surface(HAT, 0.48), 0.19),
    (478, -0.19, Surface(HAT, 0.54), 0.29),
    (486, 0.18, Rim, 0.86),
    (729, 0.1, Surface(HAT, 0.62), 0.26),
    (957, 0., Surface(KICK, 0.11), 0.82),
    (961, -0.1, Surface(HAT, 0.55), 0.41),
    (1204, 0.15, Surface(HAT, 0.51), 0.16),
    (1442, 0.09, Surface(HAT, 0.56), 0.31),
    (1450, -0.28, Rim, 0.95),
    (1677, 0., Surface(KICK, 0.12), 0.49),
    (1687, 0.22, Surface(HAT, 0.45), 0.17),
    (1920, 0., Surface(KICK, 0.13), 0.8),
    (1925, -0.16, Surface(HAT, 0.64), 0.44),
    (2168, 0.06, Surface(HAT, 0.51), 0.22),
    (2400, -0.17, Surface(HAT, 0.53), 0.25),
    (2404, 0.28, Rim, 0.83),
    (2649, 0.09, Surface(HAT, 0.53), 0.22),
    (2877, 0., Surface(KICK, 0.14), 0.81),
    (2886, 0.21, Surface(HAT, 0.63), 0.41),
    (3127, -0.13, Surface(HAT, 0.51), 0.2),
    (3358, 0.05, Surface(HAT, 0.65), 0.37),
    (3367, -0.08, Rim, 1.0),
    (3602, 0.04, Surface(HAT, 0.47), 0.19),
    (3725, -0.34, Rim, 0.24),
];

// At 35 BPM the next coordinate still arrives before the 42 ms
// gesture timeout. One full ellipse spans two quarter notes.
const BRUSH_STEPS: usize = 48;
const TAPS: &[(usize, f32, f32, f32)] = &[
    (0, 0.39, 0.12, 0.54),
    (33, 0.48, -0.29, 0.13),
    (49, 0.32, 0.05, 0.83),
    (80, 0.44, 0.28, 0.25),
    (97, 0.34, -0.11, 0.45),
    (146, 0.36, 0.11, 0.72),
    (177, 0.52, -0.36, 0.09),
    (193, 0.40, 0.08, 0.56),
    (226, 0.42, -0.27, 0.19),
    (242, 0.33, 0.14, 0.9),
    (273, 0.45, 0.22, 0.37),
    (304, 0.5, -0.37, 0.18),
    (337, 0.36, 0.24, 0.78),
    (353, 0.41, -0.17, 0.26),
    (369, 0.53, 0.07, 0.12),
];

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
    fn backbeat_feel_keeps_every_stroke_and_returns_to_the_grid() {
        for groove in [Pattern::Backbeat, Pattern::Shuffle] {
            for feel in [0., 70., 100.] {
                let mut state = Setup::default();
                state.play.groove = groove;
                state.play.bpm = 137.;
                state.play.feel = feel;
                state.play.looping = true;
                let mut engine = Engine::new(state, Default::default());
                let mut elapsed = 0.;
                for bar in 1..=16 {
                    let mut notes = 0;
                    while engine.step < bar * BACKBEAT.len() / 2 {
                        engine.contacts.begin(&engine.state);
                        engine.frame();
                        let simultaneous = engine.lights.swap(0, Relaxed).count_ones();
                        if feel > 0. {
                            assert_eq!(simultaneous, 1);
                        }
                        notes += simultaneous;
                        let skip = engine.next.ceil();
                        assert!(skip >= 0.);
                        engine.next -= skip;
                        elapsed += 1. + skip;
                    }
                    assert_eq!(notes, 14);
                    let expected = bar as f64 * 4. * 60. * f64::from(RATE) / 137.;
                    assert!((elapsed - expected).abs() < 1.01);
                }
            }
        }
    }

    #[test]
    fn two_bar_phrases_keep_independent_attacks_and_return_on_time() {
        for (groove, notes) in [
            (Pattern::Pocket, POCKET),
            (Pattern::Swing, SWING),
            (Pattern::SideStick, SIDE_STICK),
        ] {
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
                    engine.contacts.begin(&engine.state);
                    engine.frame();
                    assert_eq!(engine.lights.swap(0, Relaxed).count_ones(), 1);
                    let skip = engine.next.ceil();
                    engine.next -= skip;
                    frame += 1. + skip;
                }
            }
        }
    }

    #[test]
    fn the_second_brush_moves_under_the_tap_and_relaxes_when_playback_stops() {
        let mut state = Setup::default();
        state.play.groove = Pattern::Ballad;
        state.play.bpm = 35.;
        state.play.looping = true;
        state.play.selected = KICK;
        let mut engine = Engine::new(state, Default::default());
        engine.frame();
        let snare = &engine.voices[SNARE];
        let tap = snare.strike;
        let start = snare.sweep_patch().unwrap();
        assert!(snare.brushing());
        for _ in 0..1800 {
            engine.frame();
            assert!(engine.voices[SNARE].sweep_patch().is_some());
        }
        let snare = &engine.voices[SNARE];
        assert_ne!(snare.sweep_patch().unwrap(), start);
        assert_eq!(snare.strike, tap);
        assert!(engine.state.kit == state.kit);
        state.play.looping = false;
        engine.apply(state, false);
        for _ in 0..7200 {
            engine.frame();
        }
        assert!(engine.voices[SNARE].sweep_patch().is_none());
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
            elapsed += 1. + skip;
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
