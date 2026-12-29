//! Walk only unambiguous strokes that leave a box normally. Junctions and
//! shared walls require an explicit cell edit. Redraw simple paths on empty
//! cells, retaining the original two ports and the direction of each arrow.
use super::*;
mod links;
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap, HashSet},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord)]
pub(super) enum Side {
    East,
    South,
    West,
    North,
}
use Side::*;
impl Side {
    fn step(self, (x, y): Cell) -> Option<Cell> {
        match self {
            East if x + 1 < COLS => Some((x + 1, y)),
            West if x > 0 => Some((x - 1, y)),
            North if y > 0 => Some((x, y - 1)),
            South if y + 1 < ROWS => Some((x, y + 1)),
            _ => None,
        }
    }
    fn horizontal(self) -> bool {
        matches!(self, West | East)
    }
    fn between((x, y): Cell, (u, v): Cell) -> Self {
        if x.abs_diff(u) >= y.abs_diff(v) {
            if u > x { East } else { West }
        } else if v > y {
            South
        } else {
            North
        }
    }
    pub(super) fn landing(self, at: Cell, on: Option<Area>, out: bool) -> Option<Cell> {
        let Some(bounds) = on else { return Some(at) };
        let start = (bounds.left + 1, bounds.top + 1);
        let end = (bounds.right - 1, bounds.bottom - 1);
        let wall = match self {
            East | West => (
                if (self == East) == out {
                    bounds.right
                } else {
                    bounds.left
                },
                at.1.clamp(start.1, end.1),
            ),
            South | North => (
                at.0.clamp(start.0, end.0),
                if (self == South) == out {
                    bounds.bottom
                } else {
                    bounds.top
                },
            ),
        };
        if out {
            self.step(wall)
        } else {
            self.opposite().step(wall)
        }
    }
    fn opposite(self) -> Self {
        match self {
            East => West,
            West => East,
            South => North,
            North => South,
        }
    }
    fn stroke(self, ch: char) -> bool {
        if self.horizontal() {
            "-=─<>◀▶►◄".contains(ch)
        } else {
            "|:│^v▲▼".contains(ch)
        }
    }
    fn turns(self) -> [Self; 2] {
        if self.horizontal() {
            [North, South]
        } else {
            [East, West]
        }
    }
    fn advances(self, at: Cell, straight: bool) -> impl Iterator<Item = (Self, Cell)> {
        let [left, right] = self.turns();
        [self, left, right]
            .into_iter()
            .take(if straight { 1 } else { 3 })
            .filter_map(move |dir| Some((dir, dir.step(at)?)))
    }
    fn rim(self, area: Area) -> impl Iterator<Item = Cell> {
        let along = if self.horizontal() {
            area.top + 1..area.bottom
        } else {
            area.left + 1..area.right
        };
        along.map(move |v| match self {
            East => (area.right, v),
            West => (area.left, v),
            South => (v, area.bottom),
            North => (v, area.top),
        })
    }
}

#[derive(Debug)]
pub(super) struct Run {
    side: Side,
    port: usize,
    pub(super) points: Vec<Cell>,
    arrival: Side,
    pub(super) tips: [bool; 2],
    pub(super) dashed: bool,
}
fn tip(c: char) -> bool {
    "<>◄►◀▶^v▲▼".contains(c)
}

impl Grid {
    pub(super) fn auto_wire(&self, start: Cell, end: Cell, tools: &Tools) -> Option<Plan> {
        let (from, to) = (self.box_at(start), self.box_at(end));
        if from.is_some() && from == to {
            return None;
        }
        let side = Side::between(start, end);
        let free = |pt| self.at(pt) == ' ';
        let mut budget = 4096;
        let [d, e] = side.turns();
        let choices = [
            (side, side),
            (d, d.opposite()),
            (e, e.opposite()),
            (side, d),
            (side, e),
        ];
        let points = choices.into_iter().find_map(|(depart, arrive)| {
            let a = depart.landing(start, from, true)?;
            let b = arrive.landing(end, to, false)?;
            route(a, b, depart, arrive, free, &mut budget)
        })?;
        let mut stamp = Stamp::new();
        self.symbols.draw(
            &mut stamp,
            &points,
            [false, tools.tool == Tool::Arrow],
            tools.dashed,
        );
        let n = points.len();
        let mut plan = Plan::preview(stamp, None);
        self.join_wall(&mut plan, from, points[0], points[1]);
        if tools.tool == Tool::Line {
            self.join_wall(&mut plan, to, points[n - 1], points[n - 2]);
        }
        Some(plan)
    }
    // At a T junction a box wall alone leaves a visible gap in Svgbob.
    // Only replace a plain border glyph of the actual starting box.
    fn join_wall(&self, plan: &mut Plan, area: Option<Area>, outer: Cell, inner: Cell) {
        let Some(area) = area else {
            return;
        };
        let side = Side::between(outer, inner);
        let Some(wall) = side.opposite().step(outer).filter(|pt| area.contains(*pt)) else {
            return;
        };
        let ch = match (
            self.symbols,
            plan.stamp
                .get(&wall)
                .copied()
                .unwrap_or_else(|| self.at(wall)),
            side,
        ) {
            (Symbols::Unicode, '─', North) => '┴',
            (Symbols::Unicode, '─', South) => '┬',
            (Symbols::Unicode, '│', East) => '├',
            (Symbols::Unicode, '│', West) => '┤',
            (Symbols::Ascii, '-' | '|', _) => '+',
            _ => return,
        };
        plan.stamp.insert(wall, ch);
    }
    fn continuation(&self, pt: Cell, dir: Side) -> bool {
        let ch = self.at(pt);
        if dir.stroke(ch) {
            return true;
        }
        "+┌┐└┘".contains(ch)
            && self.box_at(pt).is_none()
            && dir
                .turns()
                .into_iter()
                .any(|d| d.step(pt).is_some_and(|p| d.stroke(self.at(p))))
    }
    fn turn(&self, at: Cell, side: Side) -> Option<Side> {
        let mut turns = side
            .turns()
            .into_iter()
            .filter(|&d| d.step(at).is_some_and(|next| self.continuation(next, d)));
        let d = turns.next()?;
        if turns.next().is_some() || side.step(at).is_some_and(|next| side.stroke(self.at(next))) {
            return None;
        }
        Some(d)
    }

    fn trace(&self, start: Cell, side: Side, port: usize) -> Option<Run> {
        let mut run = Run {
            side,
            port,
            points: vec![],
            arrival: side,
            tips: [tip(self.at(start)), false],
            dashed: false,
        };
        let mut at = start;
        while run.points.len() < COLS + ROWS {
            let ch = self.at(at);
            if !run.arrival.stroke(ch) {
                if self.box_at(at).is_some() || "o*●○".contains(ch) {
                    return Some(run);
                }
                if !"+┌┐└┘".contains(ch) {
                    return None;
                }
                run.arrival = self.turn(at, run.arrival)?;
            }
            run.dashed |= "=:".contains(ch);
            run.tips[1] = !run.points.is_empty() && tip(ch);
            run.points.push(at);
            at = run.arrival.step(at)?;
        }
        None
    }
    fn departures(&self, area: Area) -> impl Iterator<Item = (Side, usize, Cell)> {
        [East, South, West, North]
            .into_iter()
            .flat_map(move |side| {
                side.rim(area).enumerate().filter_map(move |(port, pt)| {
                    let start = side.step(pt)?;
                    side.stroke(self.at(start)).then_some((side, port, start))
                })
            })
    }
    fn runs(&self, area: Area) -> Option<Vec<Run>> {
        let mut wires = vec![];
        for (side, port, start) in self.departures(area) {
            if wires.len() >= 16 {
                return None;
            }
            wires.push(self.trace(start, side, port)?);
        }
        Some(wires)
    }
    fn shared_wall(&self, area: Area) -> bool {
        self.boxes.iter().any(|&other| {
            other != area
                && area.left <= other.right
                && area.right >= other.left
                && area.top <= other.bottom
                && area.bottom >= other.top
        })
    }
    pub(super) fn linked(&self, area: Area, mut plan: Plan) -> Plan {
        if plan.stamp.is_empty() || !self.boxes.contains(&area) {
            return plan;
        }
        if self.shared_wall(area) {
            return Plan::blocked("Shared border · choose Cells only to edit it directly");
        }
        let Some(runs) = self.runs(area) else {
            return Plan::blocked("Complex junction · choose Cells only to edit it directly");
        };
        if runs.is_empty() {
            return plan;
        }
        let cleared: HashSet<_> = runs.iter().flat_map(|r| r.points.iter().copied()).collect();
        plan.conflicts.retain(|pt| !cleared.contains(pt));
        for pt in cleared {
            plan.stamp.entry(pt).or_insert(' ');
        }
        let Some(next) = plan.target else {
            for run in runs {
                if let Some(&end) = run.points.last() {
                    self.detach(&mut plan, end, run.arrival.opposite());
                }
            }
            return plan;
        };
        let mut budget = 4096;
        for run in runs {
            let free = |pt| {
                !next.contains(pt)
                    && plan.stamp.get(&pt).copied().unwrap_or_else(|| self.at(pt)) == ' '
            };
            let Some(path) = run.route(next, free, &mut budget) else {
                return Plan::blocked("No clear route · leave more room or choose Cells only");
            };
            self.symbols
                .draw(&mut plan.stamp, &path, run.tips, run.dashed);
        }
        plan
    }
}

impl Symbols {
    fn draw(self, stamp: &mut Stamp, points: &[Cell], tips: [bool; 2], dashed: bool) {
        for &[a, b, c] in points.array_windows::<3>() {
            let ch = if a.0 == c.0 || a.1 == c.1 {
                self.rule(a.1 == c.1, dashed)
            } else {
                self.bend(a.0.min(c.0) < b.0, a.1.min(c.1) < b.1)
            };
            stamp.insert(b, ch);
        }
        let n = points.len();
        for (a, b, arrow) in [(1, 0, tips[0]), (n - 2, n - 1, tips[1])] {
            let ch = if arrow {
                self.tip(points[a], points[b])
            } else {
                self.rule(points[a].1 == points[b].1, dashed)
            };
            stamp.insert(points[b], ch);
        }
    }
}

impl Run {
    // The first and last step must meet the original ports head-on. The
    // bounded search prefers longer straight runs over repeated little bends.
    fn route(
        &self,
        area: Area,
        free: impl Fn(Cell) -> bool,
        budget: &mut usize,
    ) -> Option<Vec<Cell>> {
        let wall = self.side.rim(area).nth(self.port)?;
        let a = self.side.step(wall)?;
        let b = *self.points.last()?;
        route(a, b, self.side, self.arrival, free, budget)
    }
}

fn route(
    a: Cell,
    b: Cell,
    departure: Side,
    arrival: Side,
    free: impl Fn(Cell) -> bool,
    budget: &mut usize,
) -> Option<Vec<Cell>> {
    if a == b || !free(a) || !free(b) {
        return None;
    }
    // Leave a complete cell of straight stroke on either side of an
    // elbow whenever the occupied cells allow it. This also keeps the
    // arrowhead attached in renderers that don't join a tip to a corner.
    if let (Some(u), Some(v)) = (departure.step(a), arrival.opposite().step(b))
        && u != v
        && u != b
        && free(u)
        && free(v)
        && let Some(mut path) = search(
            u,
            v,
            departure,
            arrival,
            |p| p != a && p != b && free(p),
            budget,
        )
    {
        path.insert(0, a);
        path.push(b);
        return Some(path);
    }
    search(a, b, departure, arrival, free, budget)
}
fn search(
    a: Cell,
    b: Cell,
    departure: Side,
    arrival: Side,
    free: impl Fn(Cell) -> bool,
    budget: &mut usize,
) -> Option<Vec<Cell>> {
    let gap = |at: Cell| at.0.abs_diff(b.0) + at.1.abs_diff(b.1);
    let mut search = BinaryHeap::new();
    let mut seen = HashMap::new();
    search.push(Reverse((gap(a), gap(a), 0, a, departure, a)));
    while let Some(Reverse((_, _, cost, at, heading, prev))) = search.pop() {
        if seen.contains_key(&at) {
            continue;
        }
        *budget = budget.checked_sub(1)?;
        seen.insert(at, prev);
        if at == b {
            let path = std::iter::successors(Some(b), |pt| (*pt != a).then(|| seen[pt]));
            let mut path = path.collect::<Vec<_>>();
            path.reverse();
            return Some(path);
        }
        for (d, pt) in heading.advances(at, at == a) {
            if seen.contains_key(&pt) || !free(pt) || pt == b && d != arrival {
                continue;
            }
            let turn = usize::from(d != heading) * 5;
            let cost = cost + 1 + turn;
            search.push(Reverse((cost + gap(pt), gap(pt), cost, pt, d, at)));
        }
    }
    None
}
