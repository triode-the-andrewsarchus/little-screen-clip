//! A visibility grid in document units. Its size depends on terminal count,
//! never on how far somebody dragged two components apart. Keep the search
//! bounded because the same layout is used during a live move.
use super::*;
use std::{cmp::Reverse, collections::BinaryHeap};

const H: usize = 0;
const V: usize = 1;
const SOLID: u8 = 4;
const TIP: u8 = 8;
const NEAR: u8 = 16;
const BEND: u32 = 220;
const CROSSING: u32 = 300;
const WORK_LIMIT: usize = 1_500_000;

struct Axes {
    x: Vec<f32>,
    y: Vec<f32>,
}
impl Axes {
    fn new(blocks: &[Block], paths: &[Path]) -> Self {
        let mut x = Vec::new();
        let mut y = Vec::new();
        for b in blocks {
            let r = b.rect;
            // A coordinate through every component means an edge cannot
            // jump all the way across one between consecutive grid nodes.
            x.push(r.center().x);
            y.push(r.center().y);
            for gap in [16., 28., 40., 52.] {
                x.extend([r.left() - gap, r.right() + gap]);
            }
            for gap in [14., 26.] {
                y.extend([r.top() - gap, r.bottom() + gap]);
            }
        }
        for p in paths {
            for tip in p.tips() {
                x.push(tip.x);
                y.extend([tip.y - ROW / 2., tip.y, tip.y + ROW / 2.]);
            }
        }
        for axis in [&mut x, &mut y] {
            axis.sort_by(f32::total_cmp);
            axis.dedup();
        }
        Self { x, y }
    }
    fn index(&self, p: Pos2) -> usize {
        let x = self.x.partition_point(|&v| v < p.x);
        let y = self.y.partition_point(|&v| v < p.y);
        y * self.x.len() + x
    }
    fn at(&self, i: usize) -> Pos2 {
        pos2(self.x[i % self.x.len()], self.y[i / self.x.len()])
    }
    fn around(&self, i: usize) -> [(Option<usize>, usize); 4] {
        let w = self.x.len();
        let x = i % w;
        [
            ((x > 0).then(|| i - 1), H),
            ((x + 1 < w).then_some(i + 1), H),
            (i.checked_sub(w), V),
            ((i + w < w * self.y.len()).then_some(i + w), V),
        ]
    }
}

pub(super) struct Grid {
    axes: Axes,
    // Each wire reserves its own axis. At a bend both axes are occupied.
    used: Vec<u8>,
    visits: Vec<Step>,
}

#[derive(Clone, Copy)]
struct Step {
    cost: u32,
    prev: usize,
}

fn distance(a: Pos2, b: Pos2) -> u32 {
    let delta = (a - b).abs();
    ((delta.x + delta.y) * 10.).round() as u32
}

impl Grid {
    pub(super) fn new(blocks: &[Block], paths: &[Path]) -> Option<Self> {
        if paths.is_empty() || paths.len() > 512 {
            return None;
        }
        let axes = Axes::new(blocks, paths);
        let size = axes.x.len() * axes.y.len();
        if size.saturating_mul(paths.len().max(16)) > WORK_LIMIT {
            return None;
        }
        let mut used = vec![0; size];
        for b in blocks {
            let rect = b.rect.expand(9.);
            let lo = axes.x.partition_point(|&x| x < rect.left());
            let hi = axes.x.partition_point(|&x| x <= rect.right());
            for (row, y) in used.chunks_exact_mut(axes.x.len()).zip(&axes.y) {
                if rect.y_range().contains(*y) {
                    row[lo..hi].fill(SOLID);
                }
            }
        }
        for tip in paths.iter().flat_map(Path::tips) {
            used[axes.index(tip)] |= TIP;
        }
        Some(Self {
            axes,
            used,
            visits: vec![
                Step {
                    cost: u32::MAX,
                    prev: 0
                };
                size * 2
            ],
        })
    }

    /// Find the lowest-cost run while reserving the leads of pending routes.
    /// Index each position by the axis of the arriving edge so a straight
    /// continuation and a turn never compete for the same search state.
    pub(super) fn route(&mut self, tips: [Pos2; 2]) -> Option<Vec<Pos2>> {
        let [a, z] = tips.map(|p| self.axes.index(p));
        for i in [a, z] {
            self.used[i] &= !TIP;
            if self.used[i] & (SOLID | 3) != 0 {
                return None;
            }
        }
        let mut pending = BinaryHeap::new();
        self.visits.fill(Step {
            cost: u32::MAX,
            prev: 0,
        });
        let first = a * 2 + H;
        self.visits[first] = Step {
            cost: 0,
            prev: first,
        };
        pending.push(Reverse((0, 0, first)));
        while let Some(Reverse((_, cost, state))) = pending.pop() {
            if self.visits[state].cost != cost {
                continue;
            }
            let i = state / 2;
            if i == z {
                return Some(self.claim(state));
            }
            let at = self.axes.at(i);
            for (target, axis) in self.axes.around(i) {
                let Some(j) = target else { continue };
                if (self.used[i] | self.used[j]) & (SOLID | TIP | (1 << axis)) != 0 {
                    continue;
                }
                let pt = self.axes.at(j);
                let turn = if state % 2 != axis { BEND } else { 0 };
                let penalty = self.penalty(j, axis, at, tips, turn != 0);
                let last = if j == z && axis != H { BEND } else { 0 };
                let next = cost.saturating_add(distance(at, pt) + turn + penalty + last);
                let id = j * 2 + axis;
                if next < self.visits[id].cost {
                    self.visits[id] = Step {
                        cost: next,
                        prev: state,
                    };
                    pending.push(Reverse((
                        next.saturating_add(distance(pt, tips[1])),
                        next,
                        id,
                    )));
                }
            }
        }
        None
    }

    fn penalty(&self, j: usize, axis: usize, at: Pos2, tips: [Pos2; 2], turn: bool) -> u32 {
        let busy = self.used[j];
        let crossing = if busy & 3 != 0 { CROSSING } else { 0 };
        // Prefer the middle of a channel to a bend against the terminal.
        let center = if turn && axis == V {
            (at.x - (tips[0].x + tips[1].x) * 0.5).abs().min(80.) as u32
        } else {
            0
        };
        let close = if busy & (NEAR << axis) != 0 { 600 } else { 0 };
        crossing + close + center
    }
    fn mark(&mut self, i: usize, axis: usize) {
        self.used[i] |= 1 << axis;
        let w = self.axes.x.len();
        let (ticks, index, step) = if axis == H {
            (&self.axes.y, i / w, w)
        } else {
            (&self.axes.x, i % w, 1)
        };
        let t = ticks[index];
        let first = ticks.partition_point(|&v| v < t - 9.);
        let end = ticks.partition_point(|&v| v <= t + 9.);
        for n in first..end {
            self.used[i - index * step + n * step] |= NEAR << axis;
        }
    }

    /// Walk backwards, occupying the segments but retaining only bends in
    /// the display path. Both terminal leads run horizontally.
    fn claim(&mut self, mut state: usize) -> Vec<Pos2> {
        let mut bends = Vec::new();
        let mut axis = H;
        loop {
            let i = state / 2;
            let incoming = state % 2;
            self.mark(i, axis);
            if incoming != axis {
                self.mark(i, incoming);
                bends.push(self.axes.at(i));
            }
            let previous = self.visits[state].prev;
            if previous == state {
                break;
            }
            state = previous;
            axis = incoming;
        }
        bends.reverse();
        bends
    }
}
