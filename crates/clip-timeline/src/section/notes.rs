use crate::{Clock, Curve, Event, Note, Point, Project, Sequence, Track};
use std::ops::Range;

/// Pasting into a different tempo can introduce extra corners in an MPE
/// gesture. Split the mapping at every source and destination tempo change.
pub(super) struct BeatMap {
    source: Range<f64>,
    knots: Vec<(f64, f64)>,
}
impl BeatMap {
    pub fn new(from: &Clock, to: &Clock, span: &Range<f64>, at: f64) -> Self {
        let left = markers(from);
        let right = markers(to);
        let mut times = vec![0., span.end - span.start];
        for (list, origin) in [(&left, span.start), (&right, at)] {
            times.extend(
                list.iter()
                    .map(|e| e.0 - origin)
                    .filter(|t| *t > 0. && *t < span.end - span.start),
            );
        }
        times.sort_unstable_by(f64::total_cmp);
        times.dedup();
        let knots: Vec<_> = times
            .into_iter()
            .map(|t| (beat(&left, span.start + t), beat(&right, at + t)))
            .collect();
        Self {
            source: knots[0].0..knots.last().unwrap().0,
            knots,
        }
    }

    fn map(&self, source: f64) -> f64 {
        let i = self
            .knots
            .partition_point(|(t, _)| *t < source)
            .clamp(1, self.knots.len() - 1);
        let (a, x) = self.knots[i - 1];
        let (b, y) = self.knots[i];
        x + (source - a) / (b - a) * (y - x)
    }

    fn curve(&self, c: &mut Curve, source: Range<f64>, dest: Range<f64>) {
        if c.points.is_empty() {
            return;
        }
        let a = self.knots.partition_point(|(t, _)| *t <= source.start);
        let length = source.end - source.start;
        let mut extra = vec![];
        for &(t, _) in self.knots[a..].iter().take_while(|k| k.0 < source.end) {
            let phase = (t - source.start) / length;
            let i = c.points.partition_point(|p| p.time < phase);
            if c.points.get(i).is_some_and(|p| p.time == phase) {
                continue;
            }
            extra.push(Point::new(phase, c.at(phase, 0.)));
        }
        if !extra.is_empty() {
            c.points.extend(extra);
            c.points.sort_by(|a, b| a.time.total_cmp(&b.time));
        }
        for p in &mut c.points {
            let target = self.map(source.start + p.time * length);
            p.time = ((target - dest.start) / (dest.end - dest.start)).clamp(0., 1.);
        }
    }

    fn note(&self, source: &Note) -> Option<Note> {
        let mut n = source.fragment(self.source.start, self.source.end)?;
        let span = n.beat..n.end();
        let target = self.map(span.start)..self.map(span.end);
        for c in [&mut n.pitch, &mut n.timbre, &mut n.pressure] {
            self.curve(c, span.clone(), target.clone());
        }
        n.sustained.retain(|p| span.end + p.after < self.source.end);
        for point in &mut n.sustained {
            point.after = (self.map(span.end + point.after) - target.end).max(0.);
        }
        n.beat = target.start;
        n.length = target.end - target.start;
        Some(n)
    }

    fn messages(&self, src: &Sequence, dest: &Sequence, channels: u16) -> Vec<Event> {
        let mut events = Vec::new();
        let mut active = channels;
        for e in &src.events {
            if !self.source.contains(&e.beat) {
                continue;
            }
            if let Some(ch) = expression_channel(e) {
                active |= 1 << ch;
            }
            events.push(Event {
                beat: self.map(e.beat),
                data: e.data.clone(),
            });
        }
        if active == 0 {
            return events;
        }
        let start = self.knots[0].1;
        let end = self.knots.last().unwrap().1;
        let mut result = Vec::new();
        // Chase held controllers only for the participating channels.
        // Never repeat an earlier SysEx or an arbitrary system command.
        let src_start = state(src, self.source.start, active);
        let dest_start = state(dest, start, active);
        result.extend(diff(&dest_start, &src_start, start));
        result.extend(events);
        let src_end = state(src, self.source.end, active);
        let dest_end = state(dest, end, active);
        for e in diff(&src_end, &dest_end, end) {
            if !dest
                .events
                .iter()
                .any(|other| other.beat == end && control(other) == control(&e))
            {
                result.push(e);
            }
        }
        result
    }

    pub fn copy_track(&self, p: &mut Project, t: &Track) -> Result<(), String> {
        let mut notes = vec![];
        let mut channels = 0u16;
        let mut points = 0;
        for n in &t.sequence.notes {
            let Some(mut n) = self.note(n) else {
                continue;
            };
            points += n.sustained.len()
                + n.pitch.points.len()
                + n.timbre.points.len()
                + n.pressure.points.len();
            if points > 2_000_000 {
                return Err("The pasted expression lanes would be too dense".into());
            }
            channels |= 1u16 << n.channel;
            n.id = p.allocate();
            notes.push(n);
        }
        let Some(target) = p.track_mut(t.id) else {
            if notes.is_empty()
                && !t
                    .sequence
                    .events
                    .iter()
                    .any(|e| self.source.contains(&e.beat))
                && t.volume.points.is_empty()
                && t.rack.iter().all(|s| s.automation.is_empty())
            {
                return Ok(());
            }
            return Err(format!(
                "Restore track {} before pasting this section",
                t.name
            ));
        };
        let dest = &mut target.sequence;
        if t.sequence.mpe && channels != 0 {
            channels |= 1;
        }
        let events = self.messages(&t.sequence, dest, channels);
        dest.notes.extend(notes);
        dest.events.extend(events);
        dest.events.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        for group in t.sequence.grid.groups() {
            if group.start >= self.source.start - 1e-9 && group.end <= self.source.end + 1e-9 {
                let mut copy = group.clone();
                copy.start = self.map(group.start);
                copy.end = self.map(group.end);
                dest.grid.divide(copy)?;
            }
        }
        Ok(())
    }
}

type Marker = (f64, f64, f64);
fn markers(clock: &Clock) -> Vec<Marker> {
    let mut edges = vec![(0., 0., clock.bpm / 60.)];
    for change in &clock.changes {
        let (at, b, rate) = *edges.last().unwrap();
        edges.push((at + (change.beat - b) / rate, change.beat, change.bpm / 60.));
    }
    edges
}
fn beat(index: &[Marker], sec: f64) -> f64 {
    let i = index.partition_point(|(s, _, _)| *s <= sec);
    let (at, b, rate) = index[i.saturating_sub(1)];
    b + (sec - at) * rate
}

type State = std::collections::BTreeMap<(u8, u8), Vec<u8>>;
fn expression_channel(e: &Event) -> Option<u8> {
    match e.data.as_slice() {
        [status @ (0xd0..=0xef), ..] | [status @ (0xb0..=0xbf), 64 | 74, _] => Some(status & 15),
        _ => None,
    }
}
fn control(e: &Event) -> (u8, u8) {
    let status = e.data[0];
    (status, if status & 0xf0 == 0xb0 { e.data[1] } else { 0 })
}
fn state(s: &Sequence, at: f64, channels: u16) -> State {
    let mut result = State::new();
    for ch in 0..16 {
        if channels & (1 << ch) == 0 {
            continue;
        }
        for data in [
            vec![0xe0 | ch, 0, 64],
            vec![0xd0 | ch, 0],
            vec![0xb0 | ch, 74, 64],
            vec![0xb0 | ch, 64, 0],
        ] {
            let key = if data[0] & 0xf0 == 0xb0 { data[1] } else { 0 };
            result.insert((data[0], key), data);
        }
    }
    let mut seen = std::collections::BTreeMap::new();
    for e in &s.events {
        if e.beat >= at || expression_channel(e).is_none_or(|c| channels & (1 << c) == 0) {
            continue;
        }
        let key = control(e);
        if seen.get(&key).is_none_or(|t| *t <= e.beat) {
            seen.insert(key, e.beat);
            result.insert(key, e.data.clone());
        }
    }
    result
}
fn diff<'a>(from: &'a State, to: &'a State, beat: f64) -> impl Iterator<Item = Event> + 'a {
    to.iter()
        .filter(|(k, v)| from.get(k) != Some(*v))
        .map(move |(_, data)| Event {
            beat,
            data: data.clone(),
        })
}

pub(super) fn remove(p: &mut Project, row: usize, span: Range<f64>) {
    let mut rest = vec![];
    for n in std::mem::take(&mut p.tracks[row].sequence.notes) {
        if n.end() <= span.start || n.beat >= span.end {
            rest.push(n);
            continue;
        }
        if let Some(left) = n.fragment(n.beat, span.start) {
            rest.push(left);
        }
        if let Some(mut right) = n.fragment(span.end, n.end()) {
            if n.beat < span.start {
                right.id = p.allocate();
            }
            rest.push(right);
        }
    }
    let s = &mut p.tracks[row].sequence;
    s.notes = rest;
    let before = state(s, span.start, u16::MAX);
    let after = state(s, span.end, u16::MAX);
    s.events.retain(|e| !span.contains(&e.beat));
    let mut restored: Vec<_> = diff(&before, &after, span.end).collect();
    if !restored.is_empty() {
        restored.append(&mut s.events);
        restored.sort_by(|a, b| a.beat.total_cmp(&b.beat));
        s.events = restored;
    }
    let groups: Vec<_> = s
        .grid
        .groups()
        .iter()
        .filter(|d| d.start >= span.start && d.end <= span.end)
        .map(|d| d.key)
        .collect();
    for key in groups {
        s.grid.clear(span.start, span.end, key);
    }
}
