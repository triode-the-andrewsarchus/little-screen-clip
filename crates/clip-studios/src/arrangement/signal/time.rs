//! Track sample positions exactly through meter and tempo changes. The same
//! lookup works on loop and seek and on earlier times in a delayed insert.
use super::{Location, Mode};
use clip_timeline::Clock;

struct Anchor {
    frame: i64,
    beat: f64,
    tempo: f64,
    bar: i64,
    downbeat: f64,
    meter: [u8; 2],
}

pub(super) struct Transport {
    pub rate: u32,
    anchors: Vec<Anchor>,
    cycle: Option<(f64, f64)>,
    pub mode: Mode,
    parked: Option<i64>,
}

impl Transport {
    pub fn new(clock: &Clock, rate: u32, mode: Mode, cursor: f64) -> Self {
        let cycle = match mode {
            Mode::Monitor(c) => c,
            _ => None,
        };
        let mut beats = vec![0.];
        beats.extend(clock.meters.iter().map(|m| m.beat));
        beats.extend(clock.changes.iter().map(|t| t.beat));
        beats.sort_by(f64::total_cmp);
        beats.dedup();
        let mut anchors = Vec::with_capacity(beats.len());
        let mut tempo = clock.bpm;
        let mut meter = clock.meter;
        let mut signatures = clock.meters.iter().peekable();
        let mut tempos = clock.changes.iter().peekable();
        let (mut last, mut seconds) = (0., 0.);
        for beat in beats {
            seconds += (beat - last) * 60. / tempo;
            last = beat;
            if let Some(t) = tempos.next_if(|t| t.beat == beat) {
                tempo = t.bpm;
            }
            if let Some(m) = signatures.next_if(|m| m.beat == beat) {
                meter = m.meter;
            }
            if seconds > clip_timeline::MAX_TIME * 2. {
                break;
            }
            anchors.push(Anchor {
                frame: (seconds * rate as f64).round() as i64,
                beat,
                tempo,
                bar: clock.musical_position(beat).0 - 1,
                downbeat: clock.bar_at(beat).0,
                meter,
            });
        }
        Self {
            rate,
            anchors,
            mode,
            parked: matches!(mode, Mode::Input(_)).then_some((cursor * rate as f64).round() as i64),
            cycle: cycle.map(|(a, b)| (clock.beat(a), clock.beat(b))),
        }
    }

    pub fn packet(&self, frame: i64, max: usize) -> (Location, f64, usize) {
        let frame = self.parked.unwrap_or(frame);
        let i = self.anchors.partition_point(|a| a.frame <= frame);
        let a = &self.anchors[i.saturating_sub(1)];
        let n = self
            .anchors
            .get(i)
            .map_or(max, |next| max.min((next.frame - frame) as usize));
        let n = if self.parked.is_some() { max } else { n };
        let beat = a.beat + (frame - a.frame) as f64 * a.tempo / (60. * self.rate as f64);
        let measure = a.meter[0] as f64 * 4. / a.meter[1] as f64;
        let offset = ((beat - a.downbeat) / measure + 1e-10).floor();
        (
            Location {
                frame,
                beat,
                bar: a.bar + offset as i64,
                downbeat: a.downbeat + measure * offset,
                meter: a.meter,
                cycle: self.cycle,
                recording: matches!(self.mode, Mode::Record),
                playing: matches!(self.mode, Mode::Input(_)).then_some(false),
            },
            a.tempo,
            n,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clip_timeline::{MeterChange, Tempo};
    #[test]
    fn held_input_position_and_recording_are_distinct_from_playback() {
        let arm = super::super::Arm {
            track: 1,
            mode: clip_timeline::midi::InputMode::Lower,
            range: 48,
        };
        let parked = Transport::new(&Clock::default(), 48000, Mode::Input(arm), 1.5);
        let (pos, _, n) = parked.packet(96000, 512);
        assert_eq!(
            (pos.frame, pos.playing, pos.recording, n),
            (72000, Some(false), false, 512)
        );
        let roll = Transport::new(&Clock::default(), 48000, Mode::Record, 1.5);
        let (pos, _, _) = roll.packet(96000, 512);
        assert_eq!((pos.frame, pos.playing, pos.recording), (96000, None, true));
    }
    #[test]
    fn delayed_transport_at_pickup_and_fractional_tempo_boundaries() {
        let clock = Clock {
            bpm: 123.,
            changes: vec![Tempo { beat: 1., bpm: 80. }],
            meters: vec![MeterChange {
                beat: 3.,
                meter: [6, 8],
            }],
            ..Clock::default()
        };
        let t = Transport::new(
            &clock,
            48000,
            Mode::Monitor(Some((0., clock.seconds(6.)))),
            0.,
        );
        let (pre, _, n) = t.packet(-3, 512);
        assert!(pre.beat < 0.);
        assert_eq!((pre.bar, n), (-1, 3));
        let start = (clock.seconds(1.) * 48000.).round() as i64;
        assert_eq!(t.packet(start - 7, 512).2, 7);
        let (at, bpm, n) = t.packet(start, 512);
        assert_eq!((at.beat, bpm, n), (1., 80., 512));
        let (at, _, _) = t.packet(start + 5 * 36000, 512);
        assert_eq!((at.bar, at.downbeat, at.meter), (2, 6., [6, 8]));
        let (a, b) = at.cycle.unwrap();
        assert_eq!(a, 0.);
        assert!((b - 6.).abs() < 1e-10);
    }
}
