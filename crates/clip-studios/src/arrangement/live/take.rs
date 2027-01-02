//! The first audio block that reaches the output supplies the origin. Ignore
//! MIDI messages before that point and trim pre-roll without rewriting PCM.
use super::{InputEvent, Instant, Kind, Playback, Studio, capture};
use clip_timeline::{
    Audio, Clock, Id, MAX_TIME, Sequence,
    midi::{Capture, RecordedPart},
};
use std::sync::Arc;

pub(super) enum Held {
    Notes {
        row: Id,
        part: Box<RecordedPart>,
    },
    Audio {
        row: Id,
        audio: Arc<Audio>,
        start: f64,
        offset: f64,
        duration: f64,
        warning: Option<String>,
    },
}

enum Source {
    Notes(Box<Capture>),
    Mic(capture::Recording),
}

pub(super) struct Pass {
    pub row: Id,
    pub span: (f64, f64),
    clock: Clock,
    time_warp: Option<clip_timeline::timewarp::TimeWarp>,
    source: Source,
    began: Option<Instant>,
    pub ending: bool,
    pub status: String,
    pub peaks: Vec<f32>,
}

fn quantity(n: usize, singular: &str) -> String {
    format!("{n} {singular}{}", if n == 1 { "" } else { "s" })
}

impl Pass {
    pub fn preview(&self, at: f64, seq: &Sequence) -> Option<Sequence> {
        let Source::Notes(capture) = &self.source else {
            return None;
        };
        (capture.note_count() > 0)
            .then(|| capture.preview(self.clock.beat(at.min(self.span.1)), seq))
    }
    pub fn sync(&mut self, playback: Option<&Playback>) {
        if self.began.is_none() {
            self.began = playback.and_then(Playback::started);
        }
    }
    pub fn push(&mut self, event: &InputEvent) -> Result<(), String> {
        let (Source::Notes(capture), Some(origin)) = (&mut self.source, self.began) else {
            return Ok(());
        };
        if let Some(elapsed) = event.at.checked_duration_since(origin) {
            let elapsed = elapsed.as_secs_f64();
            let t = self
                .time_warp
                .as_ref()
                .map_or(self.span.0 + elapsed, |warp| {
                    warp.source_at(warp.wall_at(self.span.0) + elapsed)
                });
            if t < self.span.1 {
                capture.push(self.clock.beat(t), &event.bytes)?;
                self.status = format!(
                    "{}   ·   {}",
                    quantity(capture.note_count(), "note"),
                    quantity(capture.event_count(), "message")
                );
            }
        }
        Ok(())
    }
    fn notes(self, end: f64) -> Result<Held, String> {
        let Source::Notes(capture) = self.source else {
            unreachable!()
        };
        let last = self.clock.beat(end.min(self.span.1));
        let part = capture.finish(last)?;
        Ok(Held::Notes {
            row: self.row,
            part: Box::new(part),
        })
    }

    fn audio(self, take: capture::Take) -> Held {
        let origin = self.began.unwrap_or(take.first_sample);
        let late = take
            .first_sample
            .saturating_duration_since(origin)
            .as_secs_f64();
        let early = origin
            .saturating_duration_since(take.first_sample)
            .as_secs_f64();
        let duration = (take.audio.duration() - early).min(self.span.1 - self.span.0 - late);
        let (start, offset, duration, warning) = if duration > 0. {
            (self.span.0 + late, early, duration, take.warning)
        } else {
            (
                self.span.0,
                0.,
                take.audio.duration(),
                Some("The take did not overlap playback. Kept all input at the cue.".into()),
            )
        };
        Held::Audio {
            row: self.row,
            audio: Arc::new(take.audio),
            start,
            offset,
            duration,
            warning,
        }
    }
    fn levels(&mut self, s: capture::Status) {
        self.status = if self.ending {
            "Finishing take…".into()
        } else if s.first_sample.is_some() {
            format!(
                "{:.1} s   ·   {} Hz   ·   {} ch",
                s.frames as f64 / s.rate.max(1) as f64,
                s.rate,
                s.channels
            )
        } else {
            "Opening input…".into()
        };
        self.peaks.resize(s.channels, 0.);
        for (value, peak) in self.peaks.iter_mut().zip(s.peak) {
            *value = (*value * 0.85).max(peak);
        }
    }
}

impl Studio {
    pub(in crate::arrangement) fn toggle_record(&mut self) {
        if self.live.recording() {
            self.stop();
            return;
        }
        if let Err(e) = self.begin_pass() {
            self.warning = Some(e);
            self.live.shown = true;
        }
    }
    fn begin_pass(&mut self) -> Result<(), String> {
        if self.live.unplaced() {
            return Err("Place or discard the previous take in I/O first.".into());
        }
        if self.writes_pending() || self.files.busy() {
            return Err("Wait for the current edit to finish.".into());
        }
        self.stop();
        self.doc.finish()?;
        let p = self.doc.project();
        let row = self
            .track
            .and_then(|id| p.track(id))
            .ok_or("Select a recording track")?;
        if self.live.armed != Some(row.id) {
            return Err("Arm the selected track in I/O before recording.".into());
        }
        let span = self
            .selection
            .unwrap_or((self.cursor, (self.cursor + 3600.).min(MAX_TIME)));
        if span.0 >= span.1 {
            return Err("Choose a recording range.".into());
        }
        let source = match row.kind {
            Kind::Audio if p.playback_warp().is_some()=>return Err("Disable the time track before recording a microphone take. MIDI recording follows the time track.".into()),
            Kind::Audio => Source::Mic(capture::Recording::start(self.live.input.clone())?),
            Kind::Instrument => {
                let ports = self
                    .live
                    .ports
                    .as_ref()
                    .filter(|p| p.status().input.is_some())
                    .ok_or("Connect a MIDI or OSC input.")?;
                ports.drain_input();
                ports.take_dropped_input();
                Source::Notes(Box::new(Capture::new(self.live.mode, self.live.bend)))
            }
            Kind::Bus => return Err("Record onto an audio or instrument track.".into()),
        };
        self.warning = None;
        self.live.pass = Some(Pass {
            row: row.id,
            span,
            clock: p.clock.clone(),
            time_warp: p.playback_warp().cloned(),
            source,
            began: None,
            ending: false,
            status: "Ready".into(),
            peaks: vec![],
        });
        self.home = span.0;
        self.cursor = self.home;
        if row.kind == Kind::Instrument {
            self.play();
        }
        Ok(())
    }
    pub(in crate::arrangement) fn finish_pass(&mut self) {
        let Some(pass) = &mut self.live.pass else {
            return;
        };
        if pass.ending {
            return;
        }
        pass.sync(self.player.as_ref());
        if let Source::Mic(recording) = &pass.source {
            pass.ending = true;
            recording.stop();
            return;
        }
        if let Err(error) = self.live.drain() {
            self.warning = Some(error);
        }
        let pass = self.live.pass.take().unwrap();
        let stop = self.player.as_ref().map_or(self.cursor, Playback::cursor);
        match pass.notes(stop) {
            Ok(part) => self.place_take(part),
            Err(e) => self.warning = Some(e),
        }
    }
    pub(super) fn poll_audio(&mut self) {
        let Some(pass) = &mut self.live.pass else {
            return;
        };
        let Source::Mic(source) = &mut pass.source else {
            return;
        };
        let status = source.status();
        let result = source.poll();
        let ready = !pass.ending && self.player.is_none() && status.first_sample.is_some();
        pass.levels(status);
        if let Some(result) = result {
            let pass = self.live.pass.take().unwrap();
            self.stop();
            match result {
                Ok(take) => self.place_take(pass.audio(take)),
                Err(e) => self.warning = Some(e),
            }
        } else if ready {
            self.play();
        }
    }
    pub(super) fn place_take(&mut self, take: Held) {
        if let Err(error) = self.doc.finish().and_then(|()| self.insert_take(&take)) {
            self.doc.cancel();
            self.live.held = Some(take);
            self.live.shown = true;
            self.warning = Some(error);
        }
    }

    fn insert_take(&mut self, take: &Held) -> Result<(), String> {
        match take {
            Held::Notes { row, part } => {
                let p = &mut self.doc.edit().project;
                let target = if p.track(*row).is_some_and(|t| t.kind == Kind::Instrument) {
                    *row
                } else {
                    p.add_track(Kind::Instrument, "MIDI take")
                };
                let dest = part.place(p, target)?;
                self.doc.finish()?;
                self.status = format!("Recorded {}", quantity(part.note_count(), "note"));
                if dest != *row {
                    self.follow_take(*row, dest);
                }
            }
            Held::Audio {
                row,
                audio,
                start,
                offset,
                duration,
                warning,
            } => {
                let label = format!("Take {}", self.doc.id());
                let session = self.doc.edit();
                let id = session.append(audio.clone(), &label, *start, Some(*row));
                let clip = session.project.clip_mut(id).unwrap();
                clip.offset = *offset;
                clip.duration = *duration;
                self.doc.finish()?;
                self.warning.clone_from(warning);
                self.status = format!("{label}   ·   {duration:.2} s");
                self.clip = Some(id);
            }
        }
        Ok(())
    }

    fn follow_take(&mut self, old: Id, new: Id) {
        let p = self.doc.project();
        if let (Some(a), Some(b)) = (p.track(old), p.track(new)) {
            for (src, dest) in a.rack.iter().zip(&b.rack) {
                if let Some(auth) = self
                    .runtime
                    .approved
                    .get(&src.id)
                    .filter(|auth| auth.matches(dest))
                {
                    self.runtime.approved.insert(dest.id, auth.clone());
                }
            }
        }
        if self.live.armed == Some(old) {
            self.live.armed = Some(new);
        }
        if self.track == Some(old) {
            self.select_track(new);
        }
        self.status
            .push_str("   ·   Separate take to keep controllers independent");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clip_timeline::{Audio, midi::InputMode};
    use std::time::Duration;
    fn pass(row: Id, at: Instant) -> Pass {
        Pass {
            row,
            span: (2., 2.5),
            clock: Clock::default(),
            time_warp: None,
            source: Source::Notes(Box::new(Capture::new(InputMode::Lower, 48))),
            began: Some(at),
            ending: false,
            status: String::new(),
            peaks: vec![],
        }
    }
    #[test]
    fn recorded_notes_land_in_warped_project_time() {
        use clip_timeline::timewarp::{Interpolation, RatePoint, TimeWarp};
        let at = Instant::now();
        let mut s = Studio::blank(Default::default());
        let mut take = pass(s.doc.project().tracks[1].id, at);
        take.time_warp = Some(
            TimeWarp::new(Interpolation::Linear, &[RatePoint { time: 0., rate: 2. }]).unwrap(),
        );
        for (ms, data) in [(100, vec![0x91, 64, 100]), (200, vec![0x81, 64, 64])] {
            take.push(&InputEvent {
                at: at + Duration::from_millis(ms),
                bytes: data,
            })
            .unwrap();
        }
        s.live.pass = Some(take);
        s.cursor = 2.5;
        s.stop();
        let n = &s.doc.project().tracks[1].sequence.notes[0];
        assert!((n.beat - 4.4).abs() < 1e-6 && (n.end() - 4.8).abs() < 1e-6);
    }
    #[test]
    fn arming_is_explicit_and_a_pending_take_guards_close() {
        let mut studio = Studio::blank(".".into());
        studio.toggle_record();
        assert!(studio.live.shown && !studio.live.recording());
        assert!(!studio.writes_pending() && !studio.has_unsaved_changes());
        let id = studio.doc.project().tracks[1].id;
        studio.live.pass = Some(pass(id, Instant::now()));
        assert!(studio.has_unsaved_changes() && studio.writes_pending());
        let plan = studio.plan();
        assert_eq!(plan.range, (2., 2.5));
        assert!(plan.recording && !plan.repeat && !plan.include_tails);
        studio.stop();
        assert!(!studio.writes_pending() && !studio.has_unsaved_changes());
    }
    #[test]
    fn midi_punch_stays_unquantized_and_becomes_one_edit() {
        let mut s = Studio::blank(".".into());
        let at = Instant::now();
        let id = s.doc.project().tracks[1].id;
        let mut p = pass(id, at);
        for (ms, data) in [
            (0, vec![0xc2, 2]),
            (107, vec![0x91, 61, 97]),
            (310, vec![0xe1, 0, 80]),
            (681, vec![0x91, 72, 64]),
        ] {
            p.push(&InputEvent {
                at: at + Duration::from_millis(ms),
                bytes: data,
            })
            .unwrap();
        }
        s.live.pass = Some(p);
        s.cursor = 2.5;
        s.stop();
        let seq = &s.doc.project().tracks[1].sequence;
        assert_eq!(seq.notes.len(), 1);
        assert!((seq.notes[0].beat - 4.214).abs() < 1e-6);
        assert!((seq.notes[0].end() - 5.).abs() < 1e-6);
        assert!(seq.notes[0].expressive());
        assert!(seq.events.iter().any(|e| e.data == [0xc2, 2]));
        s.doc.undo();
        assert!(s.doc.project().tracks[1].sequence.is_empty());
    }
    #[test]
    fn recording_with_a_conflicting_master_can_be_recovered_after_freeing_a_row() {
        let mut studio = Studio::blank(".".into());
        studio.add_track(Kind::Instrument);
        let id = studio.track.unwrap();
        let p = &mut studio.doc.edit().project;
        let n = clip_timeline::Note::new(p.allocate(), 4., 1., 60, 1.);
        p.track_mut(id).unwrap().sequence.notes.push(n);
        while p.tracks.len() < clip_timeline::MAX_TRACKS {
            p.add_track(Kind::Audio, "Empty");
        }
        studio.doc.finish().unwrap();
        studio.live.armed = Some(id);
        let mut pass = pass(id, Instant::now());
        let Source::Notes(notes) = &mut pass.source else {
            panic!()
        };
        notes.push(4., &[0x91, 60, 120]).unwrap();
        studio.place_take(pass.notes(2.5).unwrap());
        assert!(studio.live.unplaced() && studio.live.shown && studio.has_unsaved_changes());
        assert!(studio.begin_pass().unwrap_err().contains("previous take"));
        studio.doc.edit().project.tracks.pop();
        studio.doc.finish().unwrap();
        let held = studio.live.held.take().unwrap();
        studio.place_take(held);
        let dest = studio.track.unwrap();
        assert_ne!(id, dest);
        assert_eq!(studio.live.armed, Some(dest));
        assert!(!studio.live.unplaced());
        let project = studio.doc.project();
        assert_eq!(project.track(id).unwrap().sequence.notes.len(), 1);
        assert!(project.track(dest).unwrap().sequence.mpe);
        studio.doc.undo();
        assert!(studio.doc.project().track(dest).is_none());
    }

    #[test]
    fn early_audio_is_trimmed_to_punch_but_retained_at_device_rate() {
        let mut s = Studio::blank(".".into());
        let at = Instant::now();
        let first_sample = at - Duration::from_millis(50);
        let p = pass(s.track.unwrap(), at);
        let audio = Audio::planar(44100, vec![vec![0.; 44100]]).unwrap();
        s.place_take(p.audio(capture::Take {
            audio,
            first_sample,
            warning: None,
        }));
        let session = s.doc.session();
        let clip = &session.project.tracks[0].clips[0];
        assert_eq!((clip.start, clip.duration, clip.offset), (2., 0.5, 0.05));
        assert_eq!(session.media[&clip.source].frames(), 44100);
        assert_eq!(session.media[&clip.source].duration(), 1.);
        s.doc.undo();
        assert!(s.doc.session().media.is_empty());
    }
}
