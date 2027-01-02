//! A tempo edit moves beat-locked starts and optionally stretches the sound.
//! Keep raw tempo and the saved playback reference distinct from a user's
//! additional manual stretch, which is part of the effective source mapping.
use crate::{Clip, Clock, MAX_TIME, Project};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Anchor {
    /// Both position and duration are absolute seconds.
    #[default]
    Time,
    /// Hold the start beat while leaving the audio at its current speed.
    Beat,
    /// Hold both ends to the musical grid.
    Stretch,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ClipTempo {
    pub anchor: Anchor,
    pub source: Option<f64>,
    pub playback: Option<f64>,
}

impl ClipTempo {
    pub(crate) fn valid(self) -> bool {
        [self.source, self.playback]
            .into_iter()
            .flatten()
            .all(|bpm| bpm.is_finite() && bpm > 0.)
    }

    pub(crate) fn factor(self, project_bpm: f64) -> f64 {
        let target = self
            .playback
            .or((self.anchor == Anchor::Stretch).then_some(project_bpm));
        self.source
            .zip(target)
            .map_or(1., |(raw, target)| raw / target)
    }
}

// Only the initial BPM changes. After the first tempo marker, every
// timestamp shifts by the same offset. Avoid walking the map for each clip.
struct Change {
    ratio: f64,
    boundary: f64,
}

impl Change {
    fn new(clock: &Clock, bpm: f64) -> Self {
        Self {
            ratio: clock.bpm / bpm,
            boundary: clock
                .changes
                .first()
                .map_or(f64::INFINITY, |t| t.beat * 60. / clock.bpm),
        }
    }
    fn time(&self, t: f64) -> f64 {
        if t <= self.boundary {
            t * self.ratio
        } else {
            t + self.boundary * (self.ratio - 1.)
        }
    }

    fn map_clip(&self, c: &Clip) -> Result<(f64, f64), String> {
        if c.tempo.anchor == Anchor::Time {
            return Ok((c.start, c.stretch));
        }
        let start = self.time(c.start);
        let mut stretch = c.stretch;
        if c.tempo.anchor == Anchor::Stretch && c.start < self.boundary {
            if c.end() > self.boundary + 1e-9 {
                return Err(format!(
                    "Split {:?} at the first tempo change or anchor only its start.",
                    c.name
                ));
            }
            stretch *= self.ratio;
        }
        let end = start + c.duration * (stretch / c.stretch);
        if !(0.125..=8.).contains(&stretch) || start.abs().max(end.abs()) > MAX_TIME {
            return Err(format!(
                "This tempo would move {:?} outside the time or stretch limits.",
                c.name
            ));
        }
        Ok((start, stretch))
    }
}

impl Project {
    /// Retain source trims and envelope locations. Reject an unrepresentable
    /// change before mutating any earlier clip or label.
    pub fn set_bpm(&mut self, bpm: f64) -> Result<(), String> {
        if !(1. ..=2000.).contains(&bpm) {
            return Err("Unsupported tempo".into());
        }
        if self.clock.bpm == bpm {
            return Ok(());
        }
        let change = Change::new(&self.clock, bpm);
        let mapped = self
            .tracks
            .iter()
            .flat_map(|t| &t.clips)
            .map(|c| change.map_clip(c))
            .collect::<Result<Vec<_>, _>>()?;
        if self
            .labels
            .iter()
            .any(|l| change.time(l.start).abs().max(change.time(l.end).abs()) > MAX_TIME)
        {
            return Err("This tempo would move a label outside the timeline.".into());
        }
        for (c, (start, stretch)) in self
            .tracks
            .iter_mut()
            .flat_map(|t| &mut t.clips)
            .zip(mapped)
        {
            c.start = start;
            if c.stretch != stretch {
                c.tempo.source.get_or_insert(self.clock.bpm);
                c.tempo.playback = Some(bpm);
                c.set_stretch(stretch);
            }
        }
        for label in &mut self.labels {
            label.start = change.time(label.start);
            label.end = change.time(label.end);
        }
        self.clock.bpm = bpm;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Kind, Label, Point, Tempo};

    fn project() -> Project {
        let mut p = Project::new("Anchors", 48000);
        let id = p.add_track(Kind::Audio, "Test");
        let source = p.allocate();
        for (i, anchor) in [Anchor::Time, Anchor::Beat, Anchor::Stretch]
            .into_iter()
            .enumerate()
        {
            let mut clip = Clip::new(p.allocate(), source, "Take", i as f64 + 0.5, 1.);
            clip.tempo.anchor = anchor;
            clip.offset = 0.5;
            clip.fade(true, 0.1);
            clip.envelope.set(Point::new(0.5, 0.75));
            p.track_mut(id).unwrap().clips.push(clip);
        }
        p.labels.push(Label {
            start: 2.5,
            end: 3.5,
            title: "Linked".into(),
            lane: "Marks".into(),
            band: [None; 2],
        });
        p
    }

    #[test]
    fn three_anchors_retime_with_the_source_interval_unchanged() {
        let mut p = project();
        p.set_bpm(60.).unwrap();
        let clips = &p.tracks[0].clips;
        assert_eq!((clips[0].start, clips[0].duration), (0.5, 1.));
        assert_eq!((clips[1].start, clips[1].duration), (3., 1.));
        let c = &clips[2];
        assert_eq!((c.start, c.duration, c.stretch), (5., 2., 2.));
        assert_eq!((c.offset, c.source_end(), c.fade_in), (0.5, 1.5, 0.2));
        assert_eq!(c.envelope.points, [Point::new(0.5, 0.75)]);
        assert_eq!((p.labels[0].start, p.labels[0].end), (5., 7.));
        assert_eq!((c.tempo.source, c.tempo.playback), (Some(120.), Some(60.)));
        p.set_bpm(120.).unwrap();
        assert_eq!(p.tracks[0].clips[2].start, 2.5);
        p.validate().unwrap();
    }
    #[test]
    fn unrepresentable_tempo_edits_leave_the_earlier_rows_unchanged() {
        let mut p = project();
        let old = p.clone();
        assert!(p.set_bpm(10.).is_err());
        assert_eq!(p, old);
        p.clock.changes.push(Tempo {
            beat: 6.,
            bpm: 100.,
        });
        let old = p.clone();
        assert!(p.set_bpm(60.).is_err());
        assert_eq!(p, old);
        p.clock.changes[0].beat = 4.;
        p.set_bpm(60.).unwrap();
        let c = &p.tracks[0].clips[2];
        assert_eq!((c.start, c.duration), (4.5, 1.));
        assert_eq!((p.labels[0].start, p.labels[0].end), (4.5, 5.5));
    }
}
