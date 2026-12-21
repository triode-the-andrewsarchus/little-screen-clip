//! Pre-fader stereo inserts. Parameters use physical/display units in saved
//! kits. Delay storage belongs to the playback console, never the snapshot.
mod editor;
mod process;
use Effect::*;
pub(super) use process::Rack;
use serde::{Deserialize, Serialize};

const SLOTS: usize = 4;
#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Debug)]
enum Effect {
    #[default]
    Empty,
    Gate,
    Trigger,
    Transient,
    Squeeze,
    Bands,
    Limit,
    Bell,
    LowPass,
    HighPass,
    Wah,
    Tape,
    Valve,
    Fuzz,
    Crush,
    Excite,
    Chorus,
    Flange,
    Phase,
    Tremolo,
    Echo,
    Dub,
    Hall,
    Plate,
    Inverse,
    Room,
}
const GROUPS: &[(&str, &[Effect])] = &[
    (
        "Dynamics",
        &[Gate, Trigger, Transient, Squeeze, Bands, Limit],
    ),
    ("Tone", &[Bell, LowPass, HighPass, Wah]),
    ("Colour", &[Tape, Valve, Fuzz, Crush, Excite]),
    ("Modulation", &[Chorus, Flange, Phase, Tremolo]),
    ("Space", &[Echo, Dub, Hall, Plate, Room, Inverse]),
];
#[derive(Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub(super) struct Chain {
    bypass: bool,
    slots: [Insert; SLOTS],
}
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
struct Insert {
    effect: Effect,
    bypass: bool,
    mix: f32,
    values: [f32; 4],
}
#[derive(Clone, Copy)]
struct Knob(&'static str, f32, f32, f32, &'static str);
impl Effect {
    fn name(self) -> &'static str {
        match self {
            Empty => "Add insert",
            Gate => "Noise gate",
            Trigger => "Attack gate",
            Transient => "Transient",
            Squeeze => "FET squeeze",
            Bands => "Two-band comp",
            Limit => "Peak limiter",
            Bell => "Peak EQ",
            LowPass => "Low pass",
            HighPass => "High pass",
            Wah => "Auto wah",
            Tape => "Tape",
            Valve => "Valve drive",
            Fuzz => "Fuzz",
            Crush => "Bit crusher",
            Excite => "Exciter",
            Chorus => "Chorus",
            Flange => "Flanger",
            Phase => "Phaser",
            Tremolo => "Tremolo",
            Echo => "Stereo delay",
            Dub => "Tape echo",
            Hall => "Hall",
            Plate => "Plate",
            Room => "Ambience",
            Inverse => "Inverse reverb",
        }
    }
    fn knobs(self) -> &'static [Knob] {
        const THRESH: Knob = Knob("Threshold", -80., 0., -38., " dB");
        const RELEASE: Knob = Knob("Release", 2., 800., 65., " ms");
        const ATTACK: Knob = Knob("Attack", 0.1, 50., 1., " ms");
        const DRIVE: Knob = Knob("Drive", 0., 48., 19., " dB");
        const TONE: Knob = Knob("Tone", 300., 18000., 6200., " Hz");
        const RATE: Knob = Knob("Rate", 0.05, 12., 0.7, " Hz");
        const DEPTH: Knob = Knob("Depth", 0., 100., 65., " %");
        const Q: Knob = Knob("Q", 0.3, 8., 0.8, "");
        const FB: Knob = Knob("Feedback", 0., 94., 38., " %");
        const GAIN: Knob = Knob("Makeup", -12., 30., 12., " dB");
        const RATIO: Knob = Knob("Ratio", 1., 20., 6., "×");
        const PRE: Knob = Knob("Pre-delay", 0., 120., 11., " ms");
        const TIME: Knob = Knob("Decay", 0.15, 7., 1.5, " s");
        const DAMP: Knob = Knob("Damping", 0., 95., 45., " %");
        match self {
            Empty => &[],
            Gate | Trigger => &[
                THRESH,
                ATTACK,
                Knob("Hold", 0., 1800., 180., " ms"),
                RELEASE,
            ],
            Transient => &[
                Knob("Attack", -18., 18., 5., " dB"),
                Knob("Body", -18., 18., -3., " dB"),
                RELEASE,
            ],
            Squeeze => &[THRESH, RATIO, RELEASE, GAIN],
            Bands => &[THRESH, RATIO, Knob("Split", 60., 8000., 240., " Hz"), GAIN],
            Limit => &[Knob("Ceiling", -24., 0., -1., " dB"), RELEASE],
            Bell => &[
                Knob("Centre", 30., 18000., 1100., " Hz"),
                Q,
                Knob("Gain", -18., 18., 4., " dB"),
            ],
            LowPass | HighPass => &[Knob("Cutoff", 20., 20000., 950., " Hz"), Q],
            Wah => &[
                Knob("Base", 60., 1500., 240., " Hz"),
                Q,
                Knob("Sensitivity", 0., 48., 24., " dB"),
                RELEASE,
            ],
            Tape | Valve | Fuzz | Excite => &[DRIVE, TONE, Knob("Output", -36., 12., -6., " dB")],
            Crush => &[
                Knob("Bits", 2., 16., 7., ""),
                Knob("Hold", 1., 64., 4., " samples"),
            ],
            Chorus | Flange | Phase => &[RATE, DEPTH, FB],
            Tremolo => &[RATE, DEPTH, Knob("Stereo", 0., 180., 90., "°")],
            Echo | Dub => &[
                Knob("Time", 10., 670., 285., " ms"),
                FB,
                TONE,
                Knob("Ping-pong", 0., 100., 75., " %"),
            ],
            Hall | Plate | Room => &[TIME, PRE, DAMP, Knob("Width", 0., 150., 100., " %")],
            Inverse => &[Knob("Rise", 50., 550., 320., " ms"), PRE, DAMP],
        }
    }
    fn insert(self) -> Insert {
        let mut values = [0.; 4];
        for (v, p) in values.iter_mut().zip(self.knobs()) {
            *v = p.3;
        }
        let mix = match self {
            Hall | Plate | Room | Inverse | Echo | Dub => 0.32,
            Chorus | Phase | Flange => 0.5,
            _ => 1.,
        };
        Insert {
            effect: self,
            bypass: false,
            mix,
            values,
        }
    }
}

impl Chain {
    pub fn empty(&self) -> bool {
        self.slots.iter().all(|s| s.effect == Empty) && !self.bypass
    }
    pub fn valid(&self) -> bool {
        self.slots.iter().all(|s| {
            (0.0..=1.).contains(&s.mix)
                && s.values.iter().all(|v| v.is_finite())
                && s.effect
                    .knobs()
                    .iter()
                    .zip(s.values)
                    .all(|(p, v)| (p.1..=p.2).contains(&v))
        })
    }
    pub fn gated() -> Self {
        // Key the gate from the unprocessed return. The FET and space
        // inserts must not drive their own detector and hold it open.
        let mut slots = [
            Squeeze.insert(),
            Plate.insert(),
            Trigger.insert(),
            Insert::default(),
        ];
        slots[0].values = [-46., 10., 92., 20.];
        slots[1].values = [1.25, 6., 36., 115.];
        slots[1].mix = 0.55;
        slots[2].values = [-49., 0.5, 245., 36.];
        Self {
            slots,
            bypass: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_insert_survives_recall_and_silence_and_processes_stereo() {
        let mut rack = Rack::default();
        for &effect in GROUPS.iter().flat_map(|p| p.1) {
            let mut chain = Chain::default();
            chain.slots[0] = effect.insert();
            assert!(chain.valid());
            let json = serde_json::to_string(&chain).unwrap();
            assert!(serde_json::from_str::<Chain>(&json).unwrap() == chain);
            rack.set(&chain);
            for _ in 0..128 {
                assert_eq!(rack.run([0.; 2]), [0.; 2], "{effect:?}");
            }
            let mut err = 0.;
            for n in 0..48000 {
                let x = if n < 7200 {
                    [(n as f32 * 0.13).sin(), (n as f32 * 0.23).cos()]
                } else {
                    [0.; 2]
                };
                let y = rack.run(x);
                assert!(
                    y.iter().all(|v| v.is_finite() && v.abs() < 20.),
                    "{effect:?}"
                );
                err += (y[0] - x[0]).abs();
            }
            assert!(err > 0.1, "{effect:?}");
            chain.bypass = true;
            rack.set(&chain);
            assert_eq!(rack.run([0.2, -0.7]), [0.2, -0.7]);
        }
    }

    #[test]
    fn gate_on_the_return_closes_over_a_ringing_plate_and_reopens() {
        let mut rack = Rack::default();
        let mut chain = Chain::gated();
        rack.set(&chain);
        let mut energy = [0.; 6];
        for n in 0..28800 {
            let x = if !(960..24000).contains(&n) {
                0.18 * (0.034 * n as f32).sin()
            } else {
                0.
            };
            energy[n / 4800] += rack.run([x; 2])[0].powi(2);
        }
        assert!(
            energy[1] > 0.005 && energy[4] < energy[1] * 0.0005 && energy[5] > 1.,
            "{energy:?}"
        );
        chain.slots[2].values[2] = f32::NAN;
        assert!(!chain.valid());
    }
}
