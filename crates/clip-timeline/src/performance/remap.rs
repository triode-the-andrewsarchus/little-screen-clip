//! Bring original channel gestures along when retuning or independent note
//! expression requires a different voice allocation. Only the source MPE
//! master continues to affect the entire output zone.
use super::{Curve, Event, Member, Note, State, Stream};
use crate::{Sequence, Shape, pitch::Bend};

#[derive(Default)]
pub(super) struct Channel {
    bend: Bend,
    wheel: Vec<(f64, f32)>,
    pressure: Vec<(f64, u8)>,
    timbre: Vec<(f64, u8)>,
    pedal: bool,
}

fn held<T: Copy>(values: &[(f64, T)], beat: f64, default: T) -> T {
    let i = values.partition_point(|p| p.0 <= beat);
    i.checked_sub(1).map_or(default, |i| values[i].1)
}

pub(super) fn route(s: &Sequence, stream: &mut Stream) -> [Channel; 16] {
    let mut channels: [Channel; 16] = Default::default();
    let mut sorted: Vec<_> = s.events.iter().collect();
    sorted.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    for event in sorted {
        let ch = usize::from(event.data[0] & 15);
        if (s.mpe && ch == 0) || !channels[ch].consume(event) {
            stream.0.push(event.clone());
        }
    }
    channels
}
impl Channel {
    fn consume(&mut self, e: &Event) -> bool {
        match e.data[..] {
            [0xd0..=0xdf, v] => self.pressure.push((e.beat, v)),
            [0xb0..=0xbf, 74, v] => self.timbre.push((e.beat, v)),
            [0xb0..=0xbf, 64, _] => self.pedal = true,
            [status, a, b] => {
                let Some(cents) = self.bend.update(status & 0xf0, a, b) else {
                    return false;
                };
                self.wheel.push((e.beat, cents));
                if status & 0xf0 == 0xb0 && a == 121 {
                    self.pressure.push((e.beat, 0));
                    self.timbre.push((e.beat, 64));
                    return false;
                }
            }
            _ => return false,
        }
        true
    }
    pub fn keys(
        &self,
        stream: &mut Stream,
        n: &Note,
        m: &Member,
        release: f64,
    ) -> Result<(), String> {
        // Local sustain must move to the assigned channel too. Preserve the
        // original release time and Lift instead of baking in a longer gate.
        if self.pedal && release > n.end() {
            stream.push(n.end(), &[0xb0 | m.channel, 64, 127])?;
            stream.push(release, &[0xb0 | m.channel, 64, 0])?;
        }
        stream.keys(n, m.channel, m.key)
    }
    pub fn sample(&self, m: &Member, n: &Note, beat: f64, t: f64) -> Result<State, String> {
        let channel = held(&self.wheel, beat, 0.);
        let held_note = n.sustained_at(beat);
        let pitch = held_note.map_or_else(|| n.pitch.at(t, 0.), |v| v.cents);
        let offset = f64::from(channel + n.cents + pitch) / 100.;
        let level = |sustained: Option<f32>, curve: &Curve, controls: &[(f64, u8)], default| {
            if let Some(v) = sustained {
                (127. * v).round().clamp(0., 127.) as u8
            } else if curve.points.is_empty() {
                held(controls, beat, default)
            } else {
                (127. * curve.at(t, 0.)).round().clamp(0., 127.) as u8
            }
        };
        Ok(State {
            bend: m.bend(offset)?,
            pressure: level(
                held_note.and_then(|v| v.pressure),
                &n.pressure,
                &self.pressure,
                0,
            ),
            timbre: level(
                held_note.and_then(|v| v.timbre),
                &n.timbre,
                &self.timbre,
                64,
            ),
        })
    }

    pub fn samples(
        &self,
        n: &Note,
        release: f64,
        remaining: &mut usize,
    ) -> Result<Vec<(f64, f64)>, String> {
        let mut times = vec![(n.beat, 0.)];
        for curve in [&n.pitch, &n.pressure, &n.timbre] {
            times.extend(
                curve
                    .points
                    .iter()
                    .map(|p| (n.beat + p.time * n.length, p.time)),
            );
        }
        if [&n.pitch, &n.pressure, &n.timbre]
            .iter()
            .any(|c| c.shape != Shape::Hold && c.points.len() > 1)
        {
            let steps = (n.length * 96.).ceil().min(8192.) as usize;
            for i in 1..steps {
                let phase = i as f64 / steps as f64;
                times.push((n.beat + phase * n.length, phase));
            }
        }
        times.extend(
            n.sustained
                .iter()
                .map(|p| (n.end() + p.after, 1.))
                .take_while(|p| p.0 < release),
        );
        steps(&mut times, n, release, &self.wheel);
        if n.pressure.points.is_empty() {
            steps(&mut times, n, release, &self.pressure);
        }
        if n.timbre.points.is_empty() {
            steps(&mut times, n, release, &self.timbre);
        }
        if times.len() > 65536 {
            return Err("Excessive MIDI expression points on a note".into());
        }
        *remaining = remaining
            .checked_sub(times.len())
            .ok_or("MPE automation exceeds the MIDI render budget")?;
        times.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        times.dedup_by(|a, b| a.0 == b.0);
        // Exclude the next attack's resets. The member remains reserved while held.
        times.retain(|p| p.0 < release);
        Ok(times)
    }
}

fn steps<T>(times: &mut Vec<(f64, f64)>, n: &Note, release: f64, events: &[(f64, T)]) {
    let i = events.partition_point(|e| e.0 <= n.beat);
    times.extend(
        events[i..]
            .iter()
            .take_while(|e| e.0 < release)
            .take(65537usize.saturating_sub(times.len()))
            .map(|e| (e.0, n.phase(e.0))),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Kind, Point, Project, Tuning, midi, pitch::Bends};
    use std::sync::atomic::AtomicBool;

    #[test]
    fn retuned_channels_keep_independent_wheels_and_pressure_through_midi_file() {
        let mut project = Project::new("Offsets", 48000);
        let track = project.add_track(Kind::Instrument, "Bent");
        let mut n = Note::new(project.allocate(), 0., 2., 70, 0.5);
        n.channel = 7;
        n.cents = 4.;
        n.release = 41;
        n.pitch.set(Point::new(0., 3.));
        let mut other = Note::new(project.allocate(), 0., 2., 64, 0.7);
        other.channel = 3;
        let seq = &mut project.track_mut(track).unwrap().sequence;
        seq.tuning = Tuning::equal(19);
        seq.notes = vec![n, other];
        seq.events = vec![
            Event {
                beat: 0.,
                data: vec![0xb7, 101, 0],
            },
            Event {
                beat: 0.,
                data: vec![0xb7, 100, 0],
            },
            Event {
                beat: 0.,
                data: vec![0xb7, 6, 7],
            },
            Event {
                beat: 0.,
                data: vec![0xb7, 38, 50],
            },
            Event {
                beat: 0.25,
                data: vec![0xe7, 0, 96],
            },
            Event {
                beat: 0.5,
                data: vec![0xd7, 91],
            },
            Event {
                beat: 0.5,
                data: vec![0xb3, 74, 13],
            },
            Event {
                beat: 1.,
                data: vec![0xe3, 0, 32],
            },
            Event {
                beat: 2.,
                data: vec![0xe7, 0, 64],
            },
        ];
        let cancel = AtomicBool::new(false);
        let data = midi::export(&project, &cancel).unwrap();
        let saved = midi::import(&data, "", &cancel).unwrap();
        let source = &project.tracks[0].sequence;
        let seq = &saved.tracks[0].sequence;
        assert_eq!(seq.notes.len(), 2);
        assert_eq!(seq.notes[0].release, 41);
        let (a, b) = (Bends::new(source), Bends::new(seq));
        for (n, m) in source.notes.iter().zip(&seq.notes) {
            for at in [0., 0.125, 0.25, 0.99, 1., 1.5, 2.] {
                let input = a.pitch(source, n, at);
                let output = b.pitch(seq, m, at);
                assert!((input - output).abs() < 0.004, "{at}: {input} vs {output}");
            }
        }
        assert_eq!(seq.notes[0].pressure.at(0.5, 0.), 91. / 127.);
        assert_eq!(seq.notes[1].timbre.at(0.5, 0.), 13. / 127.);
    }

    #[test]
    fn master_bend_survives_once_and_local_pedal_follows_the_voice() {
        let mut row = crate::Track::new(1, Kind::Instrument, "");
        row.sequence.mpe = true;
        let mut n = Note::new(2, 0., 1., 60, 1.);
        n.channel = 9;
        n.release = 37;
        row.sequence.notes.push(n);
        row.sequence.events = vec![
            Event {
                beat: 0.,
                data: vec![0xe0, 0, 96],
            },
            Event {
                beat: 0.25,
                data: vec![0xb9, 64, 120],
            },
            Event {
                beat: 2.,
                data: vec![0xb9, 64, 0],
            },
        ];
        let events = crate::performance::messages(&row).unwrap();
        let count = |bytes: &[u8]| events.iter().filter(|e| e.data == bytes).count();
        assert_eq!(count(&[0xe0, 0, 96]), 1);
        assert_eq!(count(&[0xe1, 0, 64]), 1);
        assert_eq!(count(&[0xb1, 64, 127]), 1);
        assert_eq!(count(&[0xb1, 64, 0]), 1);
        assert_eq!(count(&[0x81, 60, 37]), 1);
    }
}
