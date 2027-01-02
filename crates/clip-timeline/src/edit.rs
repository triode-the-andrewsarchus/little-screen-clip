//! Editing primitives for one arrangement, independent of selection and mouse tools.
use crate::{Clip, Id, Kind, Project};

impl Clip {
    /// Set the visible interval, preserving the absolute source to timeline
    /// mapping. Negative timeline positions are allowed for pre-roll.
    pub fn trim(&mut self, start: f64, end: f64, source_length: f64) -> bool {
        let offset = self.source_time(if self.reverse { end } else { start });
        let last = offset + (end - start) / self.stretch;
        if !last.is_finite() || start >= end || offset < -1e-9 || last > source_length + 1e-9 {
            return false;
        }
        self.fade_skip[0] = (self.fade_skip[0] + start - self.start).max(0.);
        self.fade_skip[1] = (self.fade_skip[1] + self.end() - end).max(0.);
        self.offset = offset.max(0.);
        self.start = start;
        self.duration = end - start;
        true
    }
    pub fn fade(&mut self, left: bool, seconds: f64) {
        self.fade_skip[usize::from(!left)] = 0.;
        *if left {
            &mut self.fade_in
        } else {
            &mut self.fade_out
        } = seconds.clamp(0., self.duration);
    }
    pub fn slip(&mut self, source_delta: f64, source_length: f64) {
        let limit = (source_length - self.duration / self.stretch).max(0.);
        self.offset = (self.offset + source_delta).clamp(0., limit);
    }
    pub fn set_stretch(&mut self, stretch: f64) {
        let value = stretch.clamp(0.125, 8.);
        let factor = value / self.stretch;
        self.duration *= factor;
        self.fade_in *= factor;
        self.fade_out *= factor;
        self.fade_skip.iter_mut().for_each(|v| *v *= factor);
        self.stretch = value;
    }
    pub fn separate(&mut self) {
        self.group = None;
        self.link = None;
    }
}

impl Project {
    pub fn split(&mut self, id: Id, at: f64) -> Option<Id> {
        let (track, pos) = self.location(id)?;
        let clip = &self.tracks[track].clips[pos];
        let eps = 1. / self.rate as f64;
        if !(clip.start + eps..=clip.end() - eps).contains(&at) {
            return None;
        }
        let mut right = clip.clone();
        let new = self.allocate();
        let left = &mut self.tracks[track].clips[pos];
        left.trim(left.start, at, left.source_end());
        left.separate();
        right.trim(at, right.end(), right.source_end());
        right.separate();
        right.id = new;
        self.tracks[track].clips.insert(pos + 1, right);
        Some(new)
    }

    pub fn location(&self, id: Id) -> Option<(usize, usize)> {
        self.tracks
            .iter()
            .enumerate()
            .find_map(|(i, t)| t.clips.iter().position(|c| c.id == id).map(|j| (i, j)))
    }

    /// Move grouped clips together in time. Dropping onto another row moves
    /// the touched clip only between compatible tracks.
    pub fn relocate(&mut self, id: Id, target: Id, start: f64) -> bool {
        let Some((i, pos)) = self.location(id) else {
            return false;
        };
        let Some(j) = self
            .tracks
            .iter()
            .position(|t| t.id == target && t.kind == Kind::Audio)
        else {
            return false;
        };
        let mut clip = self.tracks[i].clips.remove(pos);
        let delta = start - clip.start;
        if let Some(group) = clip.group {
            for other in self
                .tracks
                .iter_mut()
                .flat_map(|t| &mut t.clips)
                .filter(|c| c.group == Some(group))
            {
                other.start += delta;
            }
        }
        clip.start = start;
        self.tracks[j].clips.push(clip);
        true
    }

    /// Duplicates always share immutable recording data. Linked copies also
    /// share source-level gain, envelope and pitch edits. Placement, muting and
    /// trims are local so changes never inadvertently move other sections.
    pub fn duplicate(&mut self, id: Id, start: f64, linked: bool) -> Option<Id> {
        let (row, pos) = self.location(id)?;
        let new = self.allocate();
        let link = if linked {
            Some(
                self.tracks[row].clips[pos]
                    .link
                    .unwrap_or_else(|| self.allocate()),
            )
        } else {
            None
        };
        let original = &mut self.tracks[row].clips[pos];
        if linked {
            original.link = link;
        }
        let mut copy = original.clone();
        copy.id = new;
        copy.start = start;
        copy.group = None;
        copy.link = link;
        self.tracks[row].clips.push(copy);
        Some(new)
    }
    pub fn propagate(&mut self, id: Id) {
        let Some(original) = self.clip(id).filter(|c| c.link.is_some()).cloned() else {
            return;
        };
        for c in self.tracks.iter_mut().flat_map(|t| &mut t.clips) {
            if c.link == original.link && c.id != id {
                c.gain = original.gain;
                c.cents = original.cents;
                c.envelope.clone_from(&original.envelope);
            }
        }
    }

    /// Duplicate a time range in place across all rows. Only the intersecting
    /// portions are copied. A region does not exist in a separate launcher.
    pub fn repeat_range(&mut self, start: f64, end: f64, at: f64, linked: bool) -> Vec<Id> {
        if end <= start {
            return vec![];
        }
        let targets: Vec<_> = self
            .tracks
            .iter()
            .flat_map(|t| &t.clips)
            .filter(|c| c.start < end && c.end() > start)
            .map(|c| (c.id, c.start))
            .collect();
        let mut copies = Vec::new();
        for (id, old_start) in targets {
            let Some(new) = self.duplicate(id, old_start, linked) else {
                continue;
            };
            let c = self.clip_mut(new).unwrap();
            c.trim(c.start.max(start), c.end().min(end), c.source_end());
            c.start += at - start;
            copies.push(new);
        }
        let labels: Vec<_> = self
            .labels
            .iter()
            .filter(|l| l.start >= start && l.start < end)
            .cloned()
            .collect();
        self.labels.extend(labels.into_iter().map(|mut l| {
            l.start += at - start;
            l.end = l.end.min(end) + at - start;
            l
        }));
        copies
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn project() -> Project {
        let mut p = Project::new("Edit", 48000);
        p.add_track(Kind::Audio, "A");
        p.add_track(Kind::Audio, "B");
        let clip = Clip::new(p.allocate(), p.allocate(), "A", 1., 4.);
        p.tracks[0].clips.push(clip);
        p
    }
    #[test]
    fn split_and_trim_preserve_sound_in_both_directions() {
        for reverse in [false, true] {
            let mut p = project();
            let c = &mut p.tracks[0].clips[0];
            c.reverse = reverse;
            c.fade(true, 3.);
            c.fade(false, 3.);
            c.set_stretch(1.5);
            let before = c.clone();
            assert_eq!(before.source_end(), 4.);
            let right = p.split(before.id, 3.).unwrap();
            for i in 0..60 {
                let at = 1. + i as f64 / 10.;
                let c = p.clip(if at < 3. { before.id } else { right }).unwrap();
                assert!((before.source_time(at) - c.source_time(at)).abs() < 1e-9);
                assert!((before.fades(at) - c.fades(at)).abs() < 1e-6);
            }
            assert!(!p.clip_mut(right).unwrap().trim(3., 8., 4.));
            assert!(p.validate().is_ok());
        }
    }
    #[test]
    fn linked_gain_and_independent_positions() {
        let mut p = project();
        let original = p.tracks[0].clips[0].id;
        let detached = p.duplicate(original, 8., false).unwrap();
        let copy = p.repeat_range(2., 3., 5., true)[0];
        p.clip_mut(copy).unwrap().gain = 0.25;
        p.propagate(copy);
        assert!(p.relocate(copy, p.tracks[1].id, 6.));
        let c = p.clip(copy).unwrap();
        assert_eq!((c.start, c.duration, c.offset), (6., 1., 1.));
        assert_eq!(p.clip(original).unwrap().gain, 0.25);
        assert_eq!(p.clip(detached).unwrap().gain, 1.);
        assert_eq!(p.location(copy).unwrap().0, 1);
    }
}
