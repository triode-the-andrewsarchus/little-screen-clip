//! Local, nested subdivisions. Boundary positions always come from each
//! span's endpoints and integer weights. No MIDI tick grid or rounded step
//! accumulation is involved, even for a tuplet spanning several other cells.
use crate::{Id, Note, Project};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const EPS: f64 = 1e-9;
const MAX_DEPTH: usize = 12;
const MAX_GROUPS: usize = 2048;
const MAX_CELLS: usize = 16_384;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Grid {
    groups: Vec<Division>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Division {
    pub start: f64,
    pub end: f64,
    /// None applies to the whole roll. A pitched row can override a span
    /// independently of the roll, useful for polymetric drums.
    pub key: Option<u8>,
    pub weights: Vec<u16>,
}

impl Division {
    pub fn equal(start: f64, end: f64, key: Option<u8>, count: u8) -> Self {
        Self {
            start,
            end,
            key,
            weights: vec![1; usize::from(count)],
        }
    }
    pub fn edges(&self) -> Vec<f64> {
        let mut out = Vec::with_capacity(self.weights.len() + 1);
        out.push(self.start);
        let sum = self.weights.iter().map(|&w| u32::from(w)).sum::<u32>();
        let mut at = 0;
        for &w in self
            .weights
            .iter()
            .take(self.weights.len().saturating_sub(1))
        {
            at += u32::from(w);
            out.push(self.start + (self.end - self.start) * (at as f64 / sum as f64));
        }
        out.push(self.end);
        out
    }
    fn valid(&self) -> bool {
        self.start.is_finite()
            && self.end.is_finite()
            && self.start.abs() <= 90_000_000.
            && self.end.abs() <= 90_000_000.
            && self.key.is_none_or(|k| k < 128)
            && (2..=64).contains(&self.weights.len())
            && !self.weights.contains(&0)
            && self.edges().windows(2).all(|w| w[1] - w[0] >= 1e-8)
    }
    fn contains(&self, other: &Self) -> bool {
        self.key == other.key && self.start <= other.start + EPS && self.end >= other.end - EPS
    }
    fn intersects(&self, other: &Self) -> bool {
        self.key == other.key && self.end > other.start + EPS && self.start < other.end - EPS
    }
}

impl Grid {
    pub fn groups(&self) -> &[Division] {
        &self.groups
    }
    pub fn depth(&self, d: &Division) -> usize {
        self.groups
            .iter()
            .filter(|g| g.contains(d) && !d.contains(g))
            .count()
    }
    pub fn valid(&self) -> bool {
        if self.groups.len() > MAX_GROUPS || !self.groups.iter().all(Division::valid) {
            return false;
        }
        if self.groups.iter().map(|d| d.weights.len()).sum::<usize>() > MAX_CELLS {
            return false;
        }
        // Entries are parent-first within each lane. Only descendants can
        // overlap, partial crossings make a bracket ambiguous.
        self.groups.iter().enumerate().all(|(i, g)| {
            self.depth(g) < MAX_DEPTH
                && self.groups[..i]
                    .iter()
                    .all(|prior| !prior.intersects(g) || (prior.contains(g) && !g.contains(prior)))
        })
    }

    /// Replace the local subdivision, leaving performed notes untouched.
    pub fn divide(&mut self, group: Division) -> Result<(), String> {
        if !group.valid() {
            return Err("Select a longer span and 2–64 positive parts".into());
        }
        let mut count = group.weights.len();
        let mut retained = 0;
        for old in self.groups.iter().filter(|d| !group.contains(d)) {
            if old.intersects(&group) && !old.contains(&group) {
                return Err("Select inside one bracket, or include the entire group".into());
            }
            count += old.weights.len();
            retained += 1;
        }
        if self.depth(&group) >= MAX_DEPTH || count > MAX_CELLS || retained >= MAX_GROUPS {
            return Err("This roll has reached the subdivision limit".into());
        }
        self.groups.retain(|g| !group.contains(g));
        self.groups.push(group);
        Ok(())
    }
    pub fn clear(&mut self, start: f64, end: f64, key: Option<u8>) {
        let selected = Division::equal(start, end, key, 2);
        self.groups.retain(|g| !selected.contains(g));
    }

    /// Visible snap stops including the cell containing each edge. The key
    /// scope wins over track-wide brackets, which win over the base ruler.
    pub fn stops(&self, lo: f64, hi: f64, step: f64, key: Option<u8>) -> Vec<f64> {
        if !(lo.is_finite() && hi.is_finite()) || hi < lo || !(1e-8..=1024.).contains(&step) {
            return vec![];
        }
        let first = (lo / step).floor();
        let last = (hi / step).ceil();
        let mut stops = BTreeMap::new();
        if last - first <= MAX_CELLS as f64 {
            for n in 0..=(last - first) as usize {
                let v = (first + n as f64) * step;
                stops.insert(token(v), v);
            }
        }
        let (a, b) = ((first * step).min(lo), (last * step).max(hi));
        self.add_scope(&mut stops, a, b, None);
        if key.is_some() {
            self.add_scope(&mut stops, a, b, key);
        }
        stops.into_values().collect()
    }

    fn add_scope(&self, stops: &mut BTreeMap<i64, f64>, a: f64, b: f64, key: Option<u8>) {
        for d in self
            .groups
            .iter()
            .filter(|g| g.key == key && g.start <= b && g.end >= a)
        {
            let before = token(d.start);
            let after = token(d.end);
            let removed = stops
                .range(before..=after)
                .map(|(&t, _)| t)
                .collect::<Vec<_>>();
            for t in removed {
                stops.remove(&t);
            }
            let edges = d.edges();
            let from = edges.partition_point(|t| *t < a).saturating_sub(1);
            let to = (edges.partition_point(|t| *t <= b) + 1).min(edges.len());
            for &edge in &edges[from..to] {
                stops.insert(token(edge), edge);
            }
        }
    }

    pub fn cell(&self, beat: f64, step: f64, key: Option<u8>) -> (f64, f64) {
        let stops = self.stops(beat - step, beat + step, step, key);
        let i = stops.partition_point(|&v| v <= beat + EPS);
        let left = stops.get(i.saturating_sub(1)).copied().unwrap_or(beat);
        (left, stops.get(i).copied().unwrap_or(left + step))
    }
    pub fn snap(&self, beat: f64, step: f64, key: Option<u8>) -> f64 {
        if step <= 0. {
            return beat;
        }
        let (a, b) = self.cell(beat, step, key);
        if beat - a < b - beat { a } else { b }
    }

    /// Reweight an existing span. Descendants and (optionally) the performed
    /// material move continuously, with both endpoints pinned in place.
    pub fn reweight(
        &mut self,
        index: usize,
        weights: Vec<u16>,
        notes: &mut [Note],
    ) -> Result<(), String> {
        let old = self.groups.get(index).ok_or("Unknown subdivision")?.clone();
        let changed = Division {
            weights,
            ..old.clone()
        };
        if changed.weights.len() != old.weights.len() || !changed.valid() {
            return Err("Invalid subdivision ratio".into());
        }
        let src = old.edges();
        let dst = changed.edges();
        let warp = |t: f64| {
            if t <= old.start || t >= old.end {
                return t;
            }
            let i = src.partition_point(|&v| v <= t) - 1;
            dst[i] + (dst[i + 1] - dst[i]) * (t - src[i]) / (src[i + 1] - src[i])
        };
        let mut next = self.clone();
        next.groups[index] = changed;
        for g in next
            .groups
            .iter_mut()
            .skip(index + 1)
            .filter(|g| old.contains(g))
        {
            g.start = warp(g.start);
            g.end = warp(g.end);
        }
        if !next.valid() {
            return Err("One subdivision would be too short".into());
        }
        *self = next;
        for n in notes
            .iter_mut()
            .filter(|n| old.key.is_none_or(|k| k == n.key))
        {
            let end = warp(n.end());
            n.beat = warp(n.beat);
            n.length = (end - n.beat).max(1e-9);
        }
        Ok(())
    }
}

// Only used for coalescing coincident display stops, never for playback.
fn token(t: f64) -> i64 {
    (t * 1e9).round() as i64
}

#[derive(Clone, Copy)]
pub struct Pulse {
    pub key: u8,
    pub gate: f64,
    pub velocity: f32,
}

impl Project {
    /// Add missing attacks for this key without erasing any existing gesture.
    pub fn fill_grid(&mut self, track: Id, stops: &[f64], pulse: Pulse) -> Vec<Id> {
        let mut added = vec![];
        if stops.len() > MAX_CELLS + 1 || !pulse.gate.is_finite() {
            return added;
        }
        let Some(row) = self.track(track) else {
            return added;
        };
        let mut occupied: std::collections::HashSet<_> = row
            .sequence
            .notes
            .iter()
            .filter(|n| n.key == pulse.key)
            .map(|n| token(n.beat))
            .collect();
        let mut notes = Vec::new();
        for pair in stops.windows(2) {
            if pair[1] <= pair[0] + EPS || !occupied.insert(token(pair[0])) {
                continue;
            }
            let id = self.allocate();
            let length = (pair[1] - pair[0]) * pulse.gate.clamp(0.01, 4.);
            notes.push(Note::new(id, pair[0], length, pulse.key, pulse.velocity));
            added.push(id);
        }
        self.track_mut(track).unwrap().sequence.notes.extend(notes);
        added
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn five_over_two_beats_then_three_inside_last_preserves_parent() {
        let mut grid = Grid::default();
        grid.divide(Division::equal(0., 4., None, 4)).unwrap();
        grid.divide(Division::equal(2., 4., None, 5)).unwrap();
        grid.divide(Division::equal(3.6, 4., None, 3)).unwrap();
        let stops = grid.stops(0., 4., 0.25, None);
        assert_eq!(stops.len(), 10);
        assert!((stops[8] - (4. - 2. / 15.)).abs() < 1e-12);
        assert_eq!(grid.cell(2.72, 0.25, None), (2.4, 2.8));
        let before = grid.clone();
        assert!(grid.divide(Division::equal(1., 3., None, 6)).is_err());
        assert_eq!(grid, before);
        grid.divide(Division::equal(0., 4., Some(42), 7)).unwrap();
        assert_eq!(grid.stops(0., 4., 0.25, Some(42)).len(), 8);
        assert_eq!(grid.stops(0., 4., 0.25, Some(38)), stops);
        assert!(grid.valid());
    }
    #[test]
    fn changing_weights_can_retime_a_gate_and_its_nested_subdivision() {
        let mut grid = Grid::default();
        grid.divide(Division::equal(0., 1., None, 2)).unwrap();
        grid.divide(Division::equal(0.5, 1., None, 3)).unwrap();
        let mut notes = [Note::new(2, 0.5, 0.5, 0, 0.6)];
        grid.reweight(0, vec![2, 1], &mut notes).unwrap();
        assert_eq!(notes[0].beat, 2. / 3.);
        assert_eq!(notes[0].end(), 1.);
        assert_eq!(grid.groups[1].start, 2. / 3.);
        assert!((grid.snap(0.79, 0.25, None) - 7. / 9.).abs() < EPS);
    }
    #[test]
    fn fill_is_explicit_and_idempotent() {
        let mut project = Project::new("", 44100);
        let row = project.add_track(crate::Kind::Instrument, "Test");
        let pulse = Pulse {
            key: 0,
            gate: 0.75,
            velocity: 0.8,
        };
        assert_eq!(project.fill_grid(row, &[0., 1.], pulse).len(), 1);
        assert!(project.fill_grid(row, &[0., 1.], pulse).is_empty());
        let n = &project.track(row).unwrap().sequence.notes[0];
        assert_eq!(n.length, 0.75);
        assert_eq!(n.velocity, 0.8);
    }
}
