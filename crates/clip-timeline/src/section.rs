//! Transfer a span of one arrangement. Capture an immutable undo revision
//! so a cut still has its sample pages after the last original region goes.
mod notes;
use crate::{Clip, Curve, Id, Label, MAX_TIME, Point, Session, Track};
use crate::{
    effects::{Rack, modulation::Source},
    spectral::{Edit, MAX_EDITS},
};
use notes::BeatMap;
use std::{collections::BTreeMap, ops::Range, sync::Arc};

#[derive(Clone)]
pub struct Section {
    source: Arc<Session>,
    time: Range<f64>,
    only: Option<Id>,
}

/// A paste is staged as one complete revision. A missing track or a clash
/// between brackets cannot leave half of a section on the timeline.
pub struct Paste {
    pub session: Session,
    pub clips: Vec<Id>,
}

impl Section {
    pub fn range(source: Arc<Session>, time: Range<f64>) -> Option<Self> {
        (time.start >= -MAX_TIME && time.end <= MAX_TIME && time.start < time.end).then_some(Self {
            source,
            time,
            only: None,
        })
    }

    pub fn clip(source: Arc<Session>, id: Id) -> Option<Self> {
        let c = source.project.clip(id)?;
        let time = c.start..c.end();
        Some(Self {
            source,
            time,
            only: Some(id),
        })
    }

    pub fn duration(&self) -> f64 {
        self.time.end - self.time.start
    }

    pub fn is_region(&self) -> bool {
        self.only.is_some()
    }

    pub fn paste(
        &self,
        current: &Session,
        at: f64,
        linked: bool,
        track: Option<Id>,
    ) -> Result<Paste, String> {
        if !at.is_finite() || at < -MAX_TIME || at + self.duration() > MAX_TIME {
            return Err("The paste would exceed the project duration".into());
        }
        let mut dest = Paste {
            session: current.clone(),
            clips: vec![],
        };
        let map = BeatMap::new(
            &self.source.project.clock,
            &current.project.clock,
            &self.time,
            at,
        );
        let shift = at - self.time.start;
        self.copy_audio(&mut dest, shift, linked, track)?;
        for t in &self.source.project.tracks {
            if self.only.is_none() {
                map.copy_track(&mut dest.session.project, t)?;
                if let Some(row) = dest.session.project.track_mut(t.id) {
                    self.automation(row, t, shift)?;
                }
            }
        }
        if self.only.is_none() {
            self.transfer_sources(
                shift,
                &mut dest.session.project.master_effects,
                &self.source.project.master_effects,
            )?;
            let labels = self
                .source
                .project
                .labels
                .iter()
                .filter_map(|l| self.label(l, shift));
            dest.session.project.labels.extend(labels);
        }
        dest.session.validate()?;
        Ok(dest)
    }

    fn copy_audio(
        &self,
        dest: &mut Paste,
        shift: f64,
        linked: bool,
        track: Option<Id>,
    ) -> Result<(), String> {
        let mut originals = std::collections::HashMap::new();
        if linked {
            for (row, t) in dest.session.project.tracks.iter().enumerate() {
                originals.extend(t.clips.iter().enumerate().map(|(i, c)| (c.id, (row, i))));
            }
        }
        let mut sources = BTreeMap::new();
        for t in &self.source.project.tracks {
            for c in &t.clips {
                let Some(mut cut) = self.crop(c) else {
                    continue;
                };
                cut.start += shift;
                dest.restore_clip(&self.source, &mut cut, &mut sources)?;
                let row = if self.only.is_some() {
                    track.unwrap_or(t.id)
                } else {
                    t.id
                };
                let original = originals.get(&cut.id).copied();
                dest.insert_clip(cut, row, original)?;
            }
        }
        Ok(())
    }

    fn crop(&self, c: &Clip) -> Option<Clip> {
        if self.only.is_some_and(|id| c.id != id)
            || c.start >= self.time.end
            || c.end() <= self.time.start
        {
            return None;
        }
        let mut cut = c.clone();
        let a = if self.time.start > c.start {
            self.time.start
        } else {
            f64::NEG_INFINITY
        };
        let b = if self.time.end < c.end() {
            self.time.end
        } else {
            f64::INFINITY
        };
        cut.retain_cuts(a..b);
        cut.trim(
            c.start.max(self.time.start),
            c.end().min(self.time.end),
            c.source_end(),
        )
        .then_some(cut)
    }

    fn label(&self, l: &Label, shift: f64) -> Option<Label> {
        if !self.time.contains(&l.start) && !(l.start < self.time.start && l.end > self.time.start)
        {
            return None;
        }
        let mut cut = l.clone();
        cut.start = l.start.max(self.time.start) + shift;
        cut.end = l.end.min(self.time.end) + shift;
        Some(cut)
    }

    fn transfer_lane(
        &self,
        shift: f64,
        target: &mut Curve,
        src: &Curve,
        default: f32,
    ) -> Result<(), String> {
        if src.points.is_empty() {
            return Ok(());
        }
        if !target.points.is_empty() && src.shape != target.shape {
            return Err("Restore the lane’s original interpolation before pasting".to_string());
        }
        target.shape = src.shape;
        let segment = src.segment(self.time.start, self.time.end);
        let points = segment
            .points
            .into_iter()
            .map(|p| Point::new(p.time + shift, p.value));
        target.splice(
            self.time.start + shift,
            self.time.end + shift,
            points,
            default,
        );
        Ok(())
    }

    fn transfer_sources(
        &self,
        shift: f64,
        target: &mut Rack,
        original: &Rack,
    ) -> Result<(), String> {
        for (i, source) in original.sources.iter().enumerate() {
            if let Source::Envelope(lane) = source
                && !lane.points.is_empty()
            {
                let Some(Source::Envelope(dest)) = target.sources.get_mut(i) else {
                    return Err("Restore the original envelope modulator before pasting".into());
                };
                self.transfer_lane(shift, dest, lane, 0.)?;
            }
        }
        Ok(())
    }

    fn automation(&self, row: &mut Track, original: &Track, shift: f64) -> Result<(), String> {
        self.transfer_sources(shift, &mut row.effects, &original.effects)?;
        let edits = original.spectral.edits.iter().filter_map(|e| {
            let start = e.start.max(self.time.start);
            let end = e.end.min(self.time.end);
            (start < end).then(|| {
                let mut result = e.fragment(start, end);
                result.start += shift;
                result.end += shift;
                result
            })
        });
        if !original.spectral.edits.is_empty() {
            let span = (self.time.start + shift)..(self.time.end + shift);
            exclude(&mut row.spectral.edits, &span)?;
            row.spectral.edits.extend(edits);
        }
        self.transfer_lane(shift, &mut row.volume, &original.volume, 1.)?;
        for src in &original.rack {
            if src.automation.is_empty() {
                continue;
            }
            let device = row
                .rack
                .iter_mut()
                .find(|s| s.id == src.id && s.fingerprint == src.fingerprint)
                .ok_or("The automated device is no longer on this track")?;
            for (&id, lane) in &src.automation {
                let param = device.device.parameter(id).ok_or("Parameter missing")?;
                let default = device.value(param) as f32;
                self.transfer_lane(
                    shift,
                    device.automation.entry(id).or_default(),
                    lane,
                    default,
                )?;
            }
        }
        Ok(())
    }

    fn cut_labels(&self, labels: &mut Vec<Label>) {
        let (a, b) = (self.time.start, self.time.end);
        let mut right = vec![];
        labels.retain_mut(|l| {
            if self.time.contains(&l.start) {
                if l.end <= b {
                    return false;
                }
                l.start = b;
            } else if l.start < a && l.end > a {
                if l.end > b {
                    right.push(Label {
                        start: b,
                        ..l.clone()
                    });
                }
                l.end = a;
            }
            true
        });
        labels.extend(right);
    }

    /// Delete without rippling later material. Only call on the original
    /// revision. The clipboard remains an independent snapshot of the cut.
    pub fn cut(&self) -> Result<Session, String> {
        let mut result = (*self.source).clone();
        let p = &mut result.project;
        if let Some(id) = self.only {
            for row in &mut p.tracks {
                row.clips.retain(|c| c.id != id);
            }
            return Ok(result);
        }
        let (a, b) = (self.time.start, self.time.end);
        let beats = p.clock.beat(a)..p.clock.beat(b);
        for i in 0..p.tracks.len() {
            let mut rest = vec![];
            for c in std::mem::take(&mut p.tracks[i].clips) {
                if c.end() <= a || c.start >= b {
                    rest.push(c);
                    continue;
                }
                if c.start < a {
                    let mut left = c.clone();
                    left.retain_cuts(..a);
                    left.trim(c.start, a, c.source_end());
                    rest.push(left);
                }
                if c.end() > b {
                    let mut right = c;
                    if right.start < a {
                        right.id = p.allocate();
                    }
                    right.retain_cuts(b..);
                    right.trim(b, right.end(), right.source_end());
                    rest.push(right);
                }
            }
            p.tracks[i].clips = rest;
            notes::remove(p, i, beats.clone());
            let row = &mut p.tracks[i];
            exclude(&mut row.spectral.edits, &self.time)?;
            reset_lanes(row, &self.time);
        }
        self.cut_labels(&mut p.labels);
        clear_sources(&mut p.master_effects, &self.time);
        result.validate()?;
        Ok(result)
    }
}

fn exclude(edits: &mut Vec<Edit>, time: &Range<f64>) -> Result<(), String> {
    if edits.is_empty() {
        return Ok(());
    }
    let mut kept = Vec::with_capacity(edits.len());
    for e in edits.iter() {
        if e.end <= time.start || e.start >= time.end {
            kept.push(e.clone());
            continue;
        }
        if e.start < time.start {
            kept.push(e.fragment(e.start, time.start));
        }
        if e.end > time.end {
            kept.push(e.fragment(time.end, e.end));
        }
    }
    if kept.len() > MAX_EDITS {
        return Err("Splitting the spectral edits would exceed the track limit".into());
    }
    *edits = kept;
    Ok(())
}

fn clear_sources(rack: &mut Rack, time: &Range<f64>) {
    for source in &mut rack.sources {
        if let Source::Envelope(curve) = source {
            clear(time, curve, 0.);
        }
    }
}

fn clear(time: &Range<f64>, curve: &mut Curve, value: f32) {
    if !curve.points.is_empty() {
        curve.ramp(
            Point::new(time.start, value),
            Point::new(time.end, value),
            value,
        );
    }
}

fn reset_lanes(track: &mut Track, time: &Range<f64>) {
    clear_sources(&mut track.effects, time);
    clear(time, &mut track.volume, 1.);
    for slot in &mut track.rack {
        for (&id, curve) in &mut slot.automation {
            if let Some(p) = slot.device.parameter(id) {
                clear(
                    time,
                    curve,
                    slot.values.get(&id).copied().unwrap_or(p.default) as f32,
                );
            }
        }
    }
}

impl Paste {
    fn restore_clip(
        &mut self,
        from: &Session,
        clip: &mut Clip,
        ids: &mut BTreeMap<Id, Id>,
    ) -> Result<(), String> {
        clip.source = self.restore_take(from, clip.source, ids)?;
        if !clip.cuts.is_empty() {
            for cut in Arc::make_mut(&mut clip.cuts) {
                self.restore_clip(from, &mut cut.region, ids)?;
            }
        }
        Ok(())
    }
    fn restore_take(
        &mut self,
        from: &Session,
        id: Id,
        ids: &mut BTreeMap<Id, Id>,
    ) -> Result<Id, String> {
        let mut restore = |this: &mut Self, key: Id| -> Result<Id, String> {
            let source = from.media.get(&key).ok_or("Source audio unavailable")?;
            Ok(*ids
                .entry(key)
                .or_insert_with(|| this.restore_audio(key, source)))
        };
        let new = restore(self, id)?;
        if let Some(mut info) = from.project.render_for(id).cloned() {
            info.original = restore(self, info.original)?;
            self.session.project.renders.insert(new, info);
        }
        Ok(new)
    }
    fn restore_audio(&mut self, id: Id, source: &Arc<crate::Audio>) -> Id {
        if self
            .session
            .media
            .get(&id)
            .is_some_and(|audio| Arc::ptr_eq(audio, source))
        {
            return id;
        }
        let new = self.session.project.allocate();
        self.session.media.insert(new, source.clone());
        new
    }

    fn insert_clip(
        &mut self,
        mut cut: Clip,
        row: Id,
        original: Option<(usize, usize)>,
    ) -> Result<(), String> {
        let p = &mut self.session.project;
        cut.separate();
        if let Some((track, idx)) = original
            && p.tracks[track].clips[idx].source == cut.source
        {
            let link = p.tracks[track].clips[idx]
                .link
                .unwrap_or_else(|| p.allocate());
            let original = &mut p.tracks[track].clips[idx];
            original.link = Some(link);
            cut.link = Some(link);
            cut.envelope.clone_from(&original.envelope);
            cut.gain = original.gain;
            cut.cents = original.cents;
        }
        cut.id = p.allocate();
        self.clips.push(cut.id);
        let dest = p
            .track_mut(row)
            .filter(|t| t.kind == crate::Kind::Audio)
            .ok_or("Choose an audio track for this region")?;
        dest.clips.push(cut);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
