//! The first audio block that reaches the output supplies the origin. Ignore
//! MIDI messages before that point and trim pre-roll without rewriting PCM.
use super::{InputEvent, Instant, Kind, Playback, Studio, capture};
use clip_timeline::{Clock, Id, MAX_TIME, Sequence, Session, midi::Capture};

enum Source {
    Notes(Box<Capture>),
    Mic(capture::Recording),
}

pub(super) struct Pass {
    pub row: Id,
    pub span: (f64, f64),
    clock: Clock,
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
            let t = self.span.0 + elapsed.as_secs_f64();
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
    fn place_notes(self, session: &mut Session, end: f64) -> Result<usize, String> {
        let Source::Notes(capture) = self.source else {
            unreachable!()
        };
        let p = &mut session.project;
        let row = if p
            .track(self.row)
            .is_some_and(|t| t.kind == Kind::Instrument)
        {
            self.row
        } else {
            p.add_track(Kind::Instrument, "MIDI take")
        };
        let last = self.clock.beat(end.min(self.span.1));
        capture.place(p, row, last).map(|ids| ids.len())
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
        let result = self
            .doc
            .finish()
            .and_then(|()| pass.place_notes(self.doc.edit(), stop))
            .and_then(|n| self.doc.finish().map(|()| n));
        match result {
            Ok(n) => self.status = format!("Recorded {}", quantity(n, "note")),
            Err(e) => {
                self.doc.cancel();
                self.warning = Some(e);
            }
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
            if let Err(e) = result.and_then(|take| self.keep_audio(pass, take)) {
                self.warning = Some(e);
            }
        } else if ready {
            self.play();
        }
    }
    fn keep_audio(&mut self, pass: Pass, take: capture::Take) -> Result<(), String> {
        self.doc.finish()?;
        let mut session = self.doc.session().clone();
        let length = take.audio.duration();
        let origin = pass.began.unwrap_or(take.first_sample);
        let late = take
            .first_sample
            .saturating_duration_since(origin)
            .as_secs_f64();
        let early = origin
            .saturating_duration_since(take.first_sample)
            .as_secs_f64();
        let duration = (length - early).min(pass.span.1 - pass.span.0 - late);
        let label = format!("Take {}", self.doc.id());
        let id = session.append(take.audio, &label, pass.span.0, Some(pass.row));
        let clip = session.project.clip_mut(id).unwrap();
        if duration > 0. {
            clip.start += late;
            clip.offset = early;
            clip.duration = duration;
            self.warning = take.warning;
        } else {
            self.warning =
                Some("The take did not overlap playback. Kept all input at the cue.".into());
        }
        self.status = format!("{label}   ·   {:.2} s", clip.duration);
        self.doc.replace(session);
        self.doc.finish()?;
        self.clip = Some(id);
        Ok(())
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
            source: Source::Notes(Box::new(Capture::new(InputMode::Lower, 48))),
            began: Some(at),
            ending: false,
            status: String::new(),
            peaks: vec![],
        }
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
    fn early_audio_is_trimmed_to_punch_but_retained_at_device_rate() {
        let mut s = Studio::blank(".".into());
        let at = Instant::now();
        let first_sample = at - Duration::from_millis(50);
        let p = pass(s.track.unwrap(), at);
        let audio = Audio::planar(44100, vec![vec![0.; 44100]]).unwrap();
        s.keep_audio(
            p,
            capture::Take {
                audio,
                first_sample,
                warning: None,
            },
        )
        .unwrap();
        let session = s.doc.session();
        let clip = &session.project.tracks[0].clips[0];
        assert_eq!((clip.start, clip.duration, clip.offset), (2., 0.5, 0.05));
        assert_eq!(session.media[&clip.source].frames(), 44100);
        assert_eq!(session.media[&clip.source].duration(), 1.);
        s.doc.undo();
        assert!(s.doc.session().media.is_empty());
    }
}
