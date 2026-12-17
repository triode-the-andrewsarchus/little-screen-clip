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
    pub const KIT: [Self; 4] = [Self::Backbeat, Self::Shuffle, Self::TomRun, Self::Tour];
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
            Self::Dynamics => "Eight hits from soft to the selected velocity",
            Self::Sweep => "Eight surface hits from center to edge, regardless of articulation",
            Self::Doubles => "Two hits per hand, with a softer rebound",
            Self::Flam => "A soft grace stroke before each accent, alternating hands",
            Self::Roll => "32 alternating strokes, then a beat to hear the decay",
            _ => "Repeat the current articulation once per beat",
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::Backbeat => "Backbeat",
            Self::Shuffle => "Shuffle",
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

#[cfg(test)]
mod tests {
    use super::*;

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
