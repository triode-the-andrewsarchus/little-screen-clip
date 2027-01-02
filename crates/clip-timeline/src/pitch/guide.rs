//! Read-only indexes for a roll. Build once per sequence revision, never per
//! pixel. References are note identities. Their sounding pitch is evaluated
//! at display time, so two notes bending together stay at the same interval.
use super::Bends;
use crate::{Id, Sequence};
use std::collections::BTreeSet;

pub struct Guide {
    pub bends: Bends,
    placed: Vec<(Id, usize)>,
    starts: Vec<(f64, usize)>,
    changes: Vec<(f64, usize)>,
}
impl Guide {
    pub fn new(sequence: &Sequence) -> Self {
        let notes = &sequence.notes;
        let mut placed: Vec<_> = notes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
        placed.sort_unstable();
        let mut starts: Vec<_> = notes.iter().enumerate().map(|(i, n)| (n.beat, i)).collect();
        starts.sort_unstable_by(|(a, i), (b, j)| {
            a.total_cmp(b).then(notes[*i].id.cmp(&notes[*j].id))
        });
        let releases = crate::performance::sustain::ends(sequence);
        Self {
            bends: Bends::with_releases(sequence, &releases),
            placed,
            changes: reference_changes(&releases, &starts),
            starts,
        }
    }
    /// Last note entered before this insertion, irrespective of playback order.
    pub fn previous_entry(&self, id: Option<Id>) -> Option<usize> {
        let limit = id.unwrap_or(Id::MAX);
        let i = self.placed.partition_point(|&(n, _)| n < limit);
        Some(self.placed[i.checked_sub(1)?].1)
    }
    /// Use one reference for a chord rather than comparing each member to
    /// whichever sibling happened to be imported first.
    pub fn before(&self, beat: f64) -> Option<usize> {
        let i = self.starts.partition_point(|&(at, _)| at < beat - 1e-9);
        Some(self.starts[i.checked_sub(1)?].1)
    }
    /// The most recently attacked sounding note wins, then an older held
    /// note resumes. During a rest use the final pitch of the last release.
    pub fn sounding(&self, beat: f64) -> Option<usize> {
        let i = self.changes.partition_point(|&(at, _)| at <= beat);
        Some(self.changes[i.checked_sub(1)?].1)
    }
    pub fn transitions(&self, lo: f64, hi: f64) -> impl Iterator<Item = f64> + '_ {
        let i = self.changes.partition_point(|&(at, _)| at <= lo);
        self.changes[i..]
            .iter()
            .map(|p| p.0)
            .take_while(move |&at| at < hi)
    }
}

fn reference_changes(ends: &[f64], starts: &[(f64, usize)]) -> Vec<(f64, usize)> {
    let mut events = Vec::with_capacity(ends.len() * 2);
    for (rank, &(time, index)) in starts.iter().enumerate() {
        events.push((time, true, rank));
        events.push((ends[index], false, rank));
    }
    events.sort_unstable_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mut held = BTreeSet::new();
    let mut changes: Vec<(f64, usize)> = vec![];
    for (at, on, rank) in events {
        if on {
            held.insert(rank);
        } else {
            held.remove(&rank);
        }
        let Some(&winner) = held.last() else { continue };
        let id = starts[winner].1;
        if let Some(last) = changes.last_mut() {
            if last.1 == id {
                continue;
            }
            if last.0 == at {
                last.1 = id;
                continue;
            }
        }
        changes.push((at, id));
    }
    changes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Note, Point, pitch::Interval};
    #[test]
    fn insertion_is_independent_of_position_and_chords_share_a_predecessor() {
        let seq = Sequence {
            notes: vec![
                Note::new(2, 4., 1., 63, 1.),
                Note::new(5, 2., 1., 61, 1.),
                Note::new(9, 4., 1., 51, 1.),
            ],
            ..Sequence::default()
        };
        let g = Guide::new(&seq);
        assert_eq!(g.previous_entry(Some(5)), Some(0));
        assert_eq!(g.previous_entry(None), Some(2));
        assert_eq!(g.before(4.), Some(1));
        assert_eq!(g.before(2.), None);
    }
    #[test]
    fn held_reference_returns_and_both_trajectories_affect_interval() {
        let mut seq = Sequence::default();
        let mut a = Note::new(1, 0., 4., 64, 1.);
        a.pitch.set(Point::new(0., 0.));
        a.pitch.set(Point::new(1., 200.));
        seq.notes.push(a.clone());
        seq.notes.push(Note::new(2, 1., 1., 69, 1.));
        let g = Guide::new(&seq);
        assert_eq!(g.transitions(0., 5.).collect::<Vec<_>>(), [1., 2.]);
        assert_eq!(g.sounding(-0.1), None);
        assert_eq!(g.sounding(1.9), Some(1));
        assert_eq!(g.sounding(2.), Some(0));
        assert_eq!(g.sounding(6.), Some(0));
        let mut moving = a;
        moving.key += 7;
        let at = |t| {
            Interval::new(
                g.bends.pitch(&seq, &seq.notes[g.sounding(t).unwrap()], t),
                g.bends.pitch(&seq, &moving, t),
            )
        };
        assert_eq!(at(0.75).label(), "↑ P5");
        assert_eq!(at(3.25).label(), "↑ P5");
        assert_eq!(at(1.5).label(), "↑ m3 -25.0¢");
    }
}
