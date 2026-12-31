//! Lay out a group as a graph of its direct children. Each nested group
//! has already been sized, so an outside edge can reserve its entire span.
use super::*;

#[derive(Clone, Copy)]
struct Link {
    to: usize,
    offset: i32,
    source: usize,
}

struct Grid {
    children: Vec<Vec<Link>>,
    cells: Vec<Box2>,
    lanes: Vec<usize>,
    bottoms: Vec<i32>,
    placed: Vec<usize>,
}

impl Flow<'_> {
    pub(super) fn arrange(&mut self) -> Option<()> {
        if self.activity {
            self.assign_lanes()?;
        }
        self.arrange_group(0)?;
        Some(())
    }

    fn assign_lanes(&mut self) -> Option<()> {
        for i in 1..self.blocks.len() {
            if self.blocks[i].lane.is_none() {
                let lane = self
                    .edges
                    .iter()
                    .filter(|e| e.b == i)
                    .filter(|e| self.blocks[e.a].lane.is_some())
                    .min_by_key(|e| e.a)
                    .and_then(|e| self.blocks[e.a].lane);
                self.blocks[i].lane = Some(lane.unwrap_or(0));
            }
        }
        // Empty lanes are elided by the reference engine.
        self.lanes
            .iter()
            .enumerate()
            .all(|(i, _)| self.blocks.iter().any(|b| b.lane == Some(i)))
            .then_some(())
    }

    fn arrange_group(&mut self, parent: usize) -> Option<()> {
        let n = self.blocks[parent].members.len();
        if n == 0 {
            return None;
        }
        for k in 0..n {
            let i = self.blocks[parent].members[k];
            if self.blocks[i].kind == Kind::Group {
                self.arrange_group(i)?;
            }
        }
        let declared = &self.blocks[parent].members;
        let mut grid = self.project(parent, declared);
        grid.ranks(declared);
        let members = grid.order(declared);
        for &i in &members {
            if grid.cells[i].x == 0 {
                grid.place(i, grid.bottoms[grid.lanes[i]])?;
            }
        }
        if grid.placed.len() != members.len() {
            return None;
        }
        let mut extent = grid.combine(&members);
        if self.blocks[parent].portrait {
            extent = transpose(extent);
            for &i in &members {
                grid.cells[i] = transpose(grid.cells[i]);
                self.rotate_children(i);
            }
        }
        for &i in &members {
            self.blocks[i].tile = grid.cells[i];
        }
        self.blocks[parent].tile = extent;
        Some(())
    }

    fn rotate_children(&mut self, group: usize) {
        self.blocks[group].portrait = !self.blocks[group].portrait;
        for j in 0..self.blocks[group].members.len() {
            let i = self.blocks[group].members[j];
            self.blocks[i].tile = transpose(self.blocks[i].tile);
            self.rotate_children(i);
        }
    }

    fn project(&self, parent: usize, members: &[usize]) -> Grid {
        let n = self.blocks.len();
        let mut grid = Grid {
            children: vec![vec![]; n],
            cells: self.blocks.iter().map(|b| b.tile).collect(),
            lanes: self.blocks.iter().map(|b| b.lane.unwrap_or(0)).collect(),
            bottoms: vec![0; self.lanes.len().max(1)],
            placed: Vec::new(),
        };
        for edge in self.edges.iter().filter(|e| !e.folded) {
            let (Some(a), Some(b)) = (self.child_of(parent, edge.a), self.child_of(parent, edge.b))
            else {
                continue;
            };
            if a == b {
                continue;
            }
            let offset = self.offset(a, edge.a);
            if let Some(link) = grid.children[a].iter_mut().find(|l| l.to == b) {
                link.offset = link.offset.min(offset);
                link.source = link.source.min(edge.a);
            } else {
                grid.children[a].push(Link {
                    to: b,
                    offset,
                    source: edge.a,
                });
            }
        }
        let mut order = vec![0; n];
        for (pos, &i) in members.iter().enumerate() {
            order[i] = pos;
        }
        for &i in members {
            grid.children[i].sort_by_key(|l| (l.offset, l.source, order[l.to]));
        }
        grid
    }

    fn offset(&self, group: usize, mut i: usize) -> i32 {
        let mut dy = 0;
        while i != group {
            dy += self.blocks[i].tile.y;
            i = self.blocks[i].parent;
        }
        dy
    }
}

fn transpose(b: Box2) -> Box2 {
    Box2 {
        x: b.y,
        y: b.x,
        w: b.h,
        h: b.w,
    }
}

impl Grid {
    /// An external branch can feed several nodes of the same loop. Those
    /// entries stay side by side. Find them without enumerating every path
    /// through the loop. Each of the 128 possible children gets one bit.
    fn split_cycles(&mut self, members: &[usize]) -> Vec<bool> {
        let bit = |i: usize| 1u128 << (i - 1);
        let mut reach = vec![0u128; self.cells.len()];
        for &i in members {
            for edge in &self.children[i] {
                reach[i] |= bit(edge.to);
            }
        }
        for &k in members {
            for &i in members {
                if reach[i] & bit(k) != 0 {
                    reach[i] |= reach[k];
                }
            }
        }
        let mut entries = 0;
        for &i in members {
            for edge in &self.children[i] {
                if reach[edge.to] & bit(i) == 0 {
                    entries |= bit(edge.to);
                }
            }
        }
        let mut cyclic = vec![false; self.cells.len()];
        for &i in members {
            cyclic[i] = reach[i] & bit(i) != 0;
            self.children[i].retain(|e| entries & bit(e.to) == 0 || reach[e.to] & bit(i) == 0);
        }
        cyclic
    }

    /// Rank by the longest forward path. DFS back edges remain drawable
    /// but cannot push their targets into an endless sequence of columns.
    fn ranks(&mut self, members: &[usize]) {
        let cyclic = self.split_cycles(members);
        let mut state = vec![0u8; self.cells.len()];
        let mut sorted = Vec::new();
        for &i in members {
            if state[i] == 0 {
                self.visit(i, &mut state, &mut sorted);
            }
        }
        for i in sorted.into_iter().rev() {
            let rank = self.cells[i].x + self.cells[i].w;
            for link in &self.children[i] {
                self.cells[link.to].x = self.cells[link.to].x.max(rank);
            }
        }
        for &i in members {
            // A loop keeps the original traversal order, including its
            // shortcuts. Acyclic branches put nearer children first.
            if !cyclic[i] {
                self.children[i].sort_by_key(|l| (l.offset, l.source, self.cells[l.to].x));
            }
        }
    }

    fn visit(&mut self, i: usize, state: &mut [u8], sorted: &mut Vec<usize>) {
        state[i] = 1;
        let mut edges = std::mem::take(&mut self.children[i]);
        edges.retain(|e| {
            if state[e.to] == 0 {
                self.visit(e.to, state, sorted);
            }
            state[e.to] == 2
        });
        self.children[i] = edges;
        state[i] = 2;
        sorted.push(i);
    }

    // Parents at the same rank should be adjacent when their paths join.
    fn order(&self, declared: &[usize]) -> Vec<usize> {
        let mut members = declared.to_vec();
        for &target in declared {
            let mut previous = None;
            for j in 0..members.len() {
                let i = members[j];
                if !self.children[i].iter().any(|e| e.to == target) {
                    continue;
                }
                let index = match previous {
                    Some((rank, k)) if rank == self.cells[i].x => {
                        members[k + 1..=j].rotate_right(1);
                        k + 1
                    }
                    _ => j,
                };
                previous = Some((self.cells[i].x, index));
            }
        }
        members
    }

    fn place(&mut self, i: usize, mut y: i32) -> Option<()> {
        let lane = self.lanes[i];
        let mut cell = self.cells[i];
        cell.y = y;
        for &j in &self.placed {
            if self.lanes[j] == lane && cell.overlaps(self.cells[j]) {
                cell.y = cell.y.max(self.cells[j].y + self.cells[j].h);
            }
        }
        // Earlier subtrees can leave holes. Never overlap a placed group.
        if self
            .placed
            .iter()
            .any(|&j| self.lanes[j] == lane && cell.overlaps(self.cells[j]))
        {
            return None;
        }
        self.cells[i] = cell;
        self.placed.push(i);
        self.bottoms[lane] = self.bottoms[lane].max(cell.y + cell.h);
        y = cell.y;
        let mut previous = None;
        let branching = self.children[i]
            .iter()
            .filter(|e| !self.children[e.to].is_empty())
            .count()
            > 1;
        for k in 0..self.children[i].len() {
            let Link { to, offset, .. } = self.children[i][k];
            if self.placed.contains(&to) {
                continue;
            }
            if self.lanes[to] != lane {
                self.place(to, 0)?;
                continue;
            }
            y = y.max(cell.y + offset);
            if branching
                && let Some(prev) = previous
                && !self.rejoin(prev, to)
            {
                y = self.next_row(to, y);
            }
            self.place(to, y)?;
            previous = Some(to);
            y = self.cells[to].y + 1;
        }
        Some(())
    }

    fn next_row(&self, to: usize, y: i32) -> i32 {
        self.placed
            .iter()
            .filter(|&&j| {
                self.lanes[to] == self.lanes[j]
                    && self.cells[j].x + self.cells[j].w - 1 > self.cells[to].x
            })
            .map(|&j| self.cells[j].y + self.cells[j].h)
            .max()
            .unwrap_or(0)
            .max(y)
    }

    fn rejoin(&self, mut a: usize, mut b: usize) -> bool {
        while a != b {
            let ([left], [right]) = (self.children[a].as_slice(), self.children[b].as_slice())
            else {
                return false;
            };
            a = left.to;
            b = right.to;
        }
        true
    }

    fn combine(&mut self, members: &[usize]) -> Box2 {
        let mut total = 0;
        for bottom in &mut self.bottoms {
            let start = total;
            total += *bottom;
            *bottom = start;
        }
        let mut width = 0;
        for &i in members {
            let cell = &mut self.cells[i];
            cell.y += self.bottoms[self.lanes[i]];
            width = width.max(cell.x + cell.w);
        }
        Box2 {
            x: 0,
            y: 0,
            w: width,
            h: total,
        }
    }
}
