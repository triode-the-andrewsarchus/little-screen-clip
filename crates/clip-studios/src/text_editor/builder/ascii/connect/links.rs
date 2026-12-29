//! A link belongs to the current character grid only when both boxes
//! trace precisely the same path. Ambiguous strokes remain editable cells.
use super::*;

impl Grid {
    pub(in super::super) fn connections(&self) -> Vec<Run> {
        let mut found = Vec::new();
        for &area in &self.boxes {
            if self.shared_wall(area) {
                continue;
            }
            for (side, port, start) in self.departures(area) {
                if let Some(run) = self.trace(start, side, port)
                    && self.reversible(&run, area)
                {
                    found.push(run);
                }
            }
        }
        found
    }

    fn reversible(&self, run: &Run, from: Area) -> bool {
        if run.points.len() < 2 {
            return false;
        }
        let [a, b] = run.ends();
        if a >= b
            || !run.arrival.stroke(self.at(b))
            || run.points[1..run.points.len() - 1]
                .iter()
                .any(|&c| tip(self.at(c)))
        {
            return false;
        }
        let Some(wall) = run.arrival.step(b) else {
            return false;
        };
        let Some(to) = self.box_at(wall) else {
            return false;
        };
        let back = run.arrival.opposite();
        if to == from || self.shared_wall(to) || !back.rim(to).any(|p| p == wall) {
            return false;
        }
        self.trace(b, back, 0).is_some_and(|other| {
            other.arrival == run.side.opposite() && other.points.iter().rev().eq(&run.points)
        })
    }

    pub(in super::super) fn link_at(&self, at: Cell) -> Option<&Run> {
        self.links.iter().find(|r| r.points.contains(&at))
    }

    // Remove the stem of a T only where no continuation enters the
    // box. A shared border, a crossover or a label is never redrawn.
    pub(super) fn detach(&self, plan: &mut Plan, end: Cell, side: Side) {
        let Some(wall) = side.opposite().step(end) else {
            return;
        };
        let glyph = self.at(wall);
        if !"+├┤┬┴".contains(glyph)
            || !self
                .box_at(wall)
                .is_some_and(|area| side.rim(area).any(|pt| pt == wall) && !self.shared_wall(area))
            || side
                .opposite()
                .step(wall)
                .is_some_and(|pt| side.stroke(self.at(pt)))
        {
            return;
        }
        let rule = self.symbols.rule(!side.horizontal(), false);
        plan.stamp.insert(wall, rule);
    }

    pub(in super::super) fn unlink(&self, link: &Run) -> Plan {
        let mut plan = Plan::preview(link.points.iter().map(|&pt| (pt, ' ')).collect(), None);
        let [a, b] = link.ends();
        self.detach(&mut plan, a, link.side);
        self.detach(&mut plan, b, link.arrival.opposite());
        plan
    }

    fn reconnect(&self, plan: &mut Plan, points: &[Cell], tips: [bool; 2], dashed: bool) {
        self.symbols.draw(&mut plan.stamp, points, tips, dashed);
        let n = points.len();
        for (i, j, arrow) in [(0, 1, tips[0]), (n - 1, n - 2, tips[1])] {
            if !arrow {
                let wall = Side::between(points[j], points[i]).step(points[i]);
                self.join_wall(
                    plan,
                    wall.and_then(|p| self.box_at(p)),
                    points[i],
                    points[j],
                );
            }
        }
        plan.link = Some(points[0]);
    }

    pub(in super::super) fn restyle(&self, link: &Run, tips: [bool; 2], dashed: bool) -> Plan {
        let mut plan = self.unlink(link);
        self.reconnect(&mut plan, &link.points, tips, dashed);
        if link.dashed == dashed {
            // A Ditaa dash can be encoded by a single ':' or '='.
            // Changing tips must not normalize the artist's other cells.
            for &pt in &link.points[1..link.points.len() - 1] {
                plan.stamp.remove(&pt);
            }
        }
        plan
    }

    pub(in super::super) fn rewire(&self, link: &Run, handle: Cell, at: Cell) -> Plan {
        let [a, b] = link.ends();
        let (fixed, leaving, tips) = if handle == a {
            (b, link.arrival.opposite(), [link.tips[1], link.tips[0]])
        } else {
            (a, link.side, link.tips)
        };
        let Some(target) = self.box_at(at) else {
            return Plan::blocked("Drop the end on a box");
        };
        let fixed_box = leaving.opposite().step(fixed).and_then(|p| self.box_at(p));
        if Some(target) == fixed_box || self.shared_wall(target) {
            return Plan::blocked("Choose another box with an independent border");
        }
        let mut plan = self.unlink(link);
        let free = |p| plan.stamp.get(&p).copied().unwrap_or_else(|| self.at(p)) == ' ';
        let ahead = Side::between(fixed, at);
        let [left, right] = ahead.turns();
        let mut budget = 4096;
        let path = [ahead, left, right, ahead.opposite()]
            .into_iter()
            .find_map(|arrival| {
                let end = arrival.landing(at, Some(target), false)?;
                route(fixed, end, leaving, arrival, free, &mut budget)
            });
        let Some(path) = path else {
            return Plan::blocked("No clear route to this box");
        };
        self.reconnect(&mut plan, &path, tips, link.dashed);
        plan
    }
}

impl Run {
    pub(in super::super) fn ends(&self) -> [Cell; 2] {
        [self.points[0], self.points[self.points.len() - 1]]
    }
}
