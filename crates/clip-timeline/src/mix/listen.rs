//! The input path can run with the timeline stopped. Keep only the armed
//! source and its downstream buses. Their inserts and sends use the same
//! processing order as a bounce, without replaying the score or automation.
use super::{Graph, Id, Kind, Monitor, Renderer, Session};
use crate::{Curve, Point, midi::InputMode};
use std::collections::HashSet;

fn hold(curve: &mut Curve, at: f64) {
    if !curve.points.is_empty() {
        let value = curve.at(at, 0.);
        curve.points.clear();
        curve.points.push(Point::new(0., value));
    }
}

impl Session {
    /// Build on a worker from an immutable project snapshot. Sample media
    /// remain shared. Taking an isolated path avoids retriggering held notes
    /// at transport starts, stops, loops or punches.
    pub fn input_path(&self, id: Id, at: f64) -> Result<Self, String> {
        let project = &self.project;
        if !at.is_finite()
            || !project
                .track(id)
                .is_some_and(|t| t.kind == Kind::Instrument)
        {
            return Err("Select an instrument to monitor".into());
        }
        let (order, active) = Graph::input_path(project)?;
        let mut path = HashSet::from([id]);
        let mut muted = HashSet::new();
        for i in order {
            let track = &project.tracks[i];
            if path.contains(&track.id) {
                path.extend(track.destinations());
                if !active[i] {
                    muted.insert(track.id);
                }
            }
        }
        let mut s = self.clone();
        s.project.tracks.retain(|t| path.contains(&t.id));
        s.project.renders.clear();
        s.project.master_effects.key = s
            .project
            .master_effects
            .key
            .filter(|key| path.contains(key));
        for t in &mut s.project.tracks {
            t.mute = muted.contains(&t.id);
            t.solo = false;
            t.clips.clear();
            t.effects.key = t.effects.key.filter(|key| path.contains(key));
            t.spectral = Default::default();
            for source in &mut t.effects.sources {
                if let crate::effects::modulation::Source::Envelope(curve) = source {
                    hold(curve, at);
                }
            }
            t.sequence.notes.clear();
            t.sequence.events.clear();
            hold(&mut t.volume, at);
            for curve in t
                .rack
                .iter_mut()
                .flat_map(|slot| slot.automation.values_mut())
            {
                hold(curve, at);
            }
        }
        Ok(s)
    }
}

impl Renderer {
    /// Enable a live input on a dedicated monitor graph. Refuse a combined
    /// score and input on one MIDI channel set (note-offs could collide).
    pub fn arm(&mut self, id: Id, mode: InputMode, range: u8) -> Result<(), String> {
        let i = self.source_index(id)?;
        let t = &self.session.project.tracks[i];
        if t.kind != Kind::Instrument
            || !t.sequence.notes.is_empty()
            || !t.sequence.events.is_empty()
        {
            return Err("Monitoring requires an isolated instrument path".into());
        }
        let row = &mut self.rows[i];
        let reference = !t.rack.iter().any(crate::Slot::instrument)
            && !row.rack.as_ref().is_some_and(|p| p.instrument());
        row.live = Some(Box::new(Monitor::new(
            &t.sequence,
            self.w.rate as u32,
            mode,
            range,
            reference,
        )?));
        Ok(())
    }

    /// Only the same patch may inherit voices. In particular, never index
    /// samples from a replaced instrument with the old layer numbers.
    pub fn same_input(&self, session: &Session, id: Id) -> bool {
        let Some((old, new)) = self
            .session
            .project
            .track(id)
            .zip(session.project.track(id))
        else {
            return false;
        };
        old.sequence.tuning == new.sequence.tuning
            && old.sequence.layers == new.sequence.layers
            && old.sequence.layers.iter().all(|layer| {
                self.session
                    .media
                    .get(&layer.source)
                    .zip(session.media.get(&layer.source))
                    .is_some_and(|(a, b)| std::sync::Arc::ptr_eq(a, b))
            })
            && old.rack.iter().any(crate::Slot::instrument)
                == new.rack.iter().any(crate::Slot::instrument)
    }

    /// Move active voices and pedal state into a rebuilt mix. Rebuilding a
    /// fader or editing the score must not synthesize a second note-on.
    pub fn inherit_input(&mut self, previous: &mut Self, id: Id) -> Result<(), String> {
        let current = self.source_index(id)?;
        let old = previous.source_index(id)?;
        if self.w.rate == previous.w.rate
            && self.graph.active[current]
            && previous.graph.active[old]
            && self.same_input(&previous.session, id)
            && previous.rows[old].live.is_some()
        {
            self.rows[current].live = previous.rows[old].live.take();
        }
        Ok(())
    }

    pub fn push_input(&mut self, id: Id, message: &[u8]) -> Result<(), String> {
        let i = self.source_index(id)?;
        if !self.graph.active[i] {
            return Ok(());
        }
        let row = &mut self.rows[i];
        row.live
            .as_mut()
            .ok_or("Track is not armed")?
            .push(message)?;
        if let Some(processor) = &mut row.rack {
            processor.input(message)?;
        }
        Ok(())
    }

    fn source_index(&self, id: Id) -> Result<usize, String> {
        self.session
            .project
            .tracks
            .iter()
            .position(|t| t.id == id)
            .ok_or_else(|| "Unknown input track".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Note, Send};
    #[test]
    fn live_route_respects_bus_and_solo_without_playing_existing_notes() {
        let mut s = Session::new("Monitor", 48_000);
        let other = s.project.add_track(Kind::Instrument, "Silent");
        let key = s.project.add_track(Kind::Instrument, "Input");
        let bus = s.project.add_track(Kind::Bus, "Out");
        let id = s.project.allocate();
        let t = s.project.track_mut(key).unwrap();
        t.sequence.notes.push(Note::new(id, 0., 1., 60, 1.));
        t.volume.set(Point::new(0., 0.));
        t.volume.set(Point::new(1., 1.));
        t.output = Some(bus);
        t.sends.push(Send {
            bus,
            gain: 0.5,
            pre_fader: false,
        });
        s.project.track_mut(bus).unwrap().pan = 1.;
        let render = |s: &Session, at| {
            let isolated = s.input_path(key, at).unwrap();
            assert_eq!(isolated.project.tracks.len(), 2);
            let mut r = Renderer::new(isolated, 48_000, 0.).unwrap();
            r.arm(key, InputMode::Midi, 48).unwrap();
            let mut out = [[0.; 2]; 128];
            r.read(&mut out, &false.into()).unwrap();
            assert_eq!(out, [[0.; 2]; 128]);
            r.push_input(key, &[0x90, 62, 112]).unwrap();
            r.read(&mut out, &false.into()).unwrap();
            assert!(out.iter().all(|sample| sample[0] == 0.));
            out.iter().any(|sample| sample[1] != 0.)
        };
        assert!(!render(&s, 0.));
        assert!(render(&s, 1.));
        s.project.track_mut(other).unwrap().solo = true;
        assert!(!render(&s, 1.));
        assert_eq!(s.project.track(key).unwrap().sequence.notes.len(), 1);
    }
}
