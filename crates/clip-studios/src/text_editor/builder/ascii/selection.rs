//! Inclusive cell extents. A whole operation is resolved against the same
//! grid, including overlapping moves. Unknown cells are never shifted.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Area {
    pub left: usize,
    pub top: usize,
    pub right: usize,
    pub bottom: usize,
}
impl Area {
    pub(super) fn new((a, b): Cell, (c, d): Cell) -> Self {
        Self {
            left: a.min(c),
            top: b.min(d),
            right: a.max(c),
            bottom: b.max(d),
        }
    }
    pub(super) fn start(self) -> Cell {
        (self.left, self.top)
    }
    pub(super) fn end(self) -> Cell {
        (self.right, self.bottom)
    }
    pub(super) fn width(self) -> usize {
        self.right - self.left + 1
    }
    pub(super) fn height(self) -> usize {
        self.bottom - self.top + 1
    }
    pub(super) fn contains(self, (x, y): Cell) -> bool {
        (self.left..=self.right).contains(&x) && (self.top..=self.bottom).contains(&y)
    }
    pub(super) fn cells(self) -> impl Iterator<Item = Cell> {
        (self.top..=self.bottom).flat_map(move |y| (self.left..=self.right).map(move |x| (x, y)))
    }
    pub(super) fn shifted(self, (x, y): Cell, (u, v): Cell) -> Self {
        let left = (self.left + u).saturating_sub(x).min(COLS - self.width());
        let top = (self.top + v).saturating_sub(y).min(ROWS - self.height());
        Self {
            left,
            top,
            right: left + self.width() - 1,
            bottom: top + self.height() - 1,
        }
    }
    fn resized_cell(self, next: Self, (u, v): Cell) -> Option<Cell> {
        let (x, y) = next.end();
        let rim = u == self.left || u == self.right || v == self.top || v == self.bottom;
        if !rim {
            return (u < x && v < y).then_some((u, v));
        }
        let dest = (
            if u == self.right { x } else { u },
            if v == self.bottom { y } else { v },
        );
        next.contains(dest).then_some(dest)
    }
    pub(super) fn erase(self) -> Stamp {
        self.cells().map(|pt| (pt, ' ')).collect()
    }
}

#[derive(Default)]
pub(super) struct Plan {
    pub stamp: Stamp,
    pub target: Option<Area>,
    pub link: Option<Cell>,
    pub conflicts: Vec<Cell>,
    pub error: Option<&'static str>,
}
impl Plan {
    pub(super) fn blocked(reason: &'static str) -> Self {
        Self {
            error: Some(reason),
            ..Default::default()
        }
    }
    pub(super) fn preview(stamp: Stamp, target: Option<Area>) -> Self {
        Self {
            stamp,
            target,
            ..Default::default()
        }
    }
    pub(super) fn check(mut self, grid: &Grid, cleared: Option<Area>) -> Self {
        for (&pt, &ch) in &self.stamp {
            let old = grid.at(pt);
            if old != ' ' && old != ch && !cleared.is_some_and(|r| r.contains(pt)) {
                self.conflicts.push(pt);
            }
        }
        self
    }
    pub(super) fn warning(&self, overwrite: bool) -> Option<&'static str> {
        self.error.or_else(|| {
            (!overwrite && !self.conflicts.is_empty())
                .then_some("Occupied cells · enable Overwrite to replace them")
        })
    }
}

impl Grid {
    pub(super) fn enclosures(&self) -> Vec<Area> {
        let mut found = vec![];
        for (y, row) in self.rows.iter().enumerate() {
            for (x, &ch) in row.iter().enumerate() {
                if "+./╭┌├┬┼".contains(ch)
                    && let Some(area) = self.enclosure((x, y))
                {
                    found.push(area);
                }
            }
        }
        found.sort_by_key(|a| a.width() * a.height());
        found
    }
    fn enclosure(&self, (left, top): Cell) -> Option<Area> {
        let right = (left + 1..self.width)
            .take_while(|&x| "-=+.\\─╮┐┬┴┼┤".contains(self.at((x, top))))
            .find(|&x| {
                x >= left + 2 && "+.\\╮┐┬┼┤".contains(self.at((x, top))) && self.wall((x, top + 1))
            })?;
        for bottom in top + 1..self.rows.len() {
            let area = Area {
                left,
                right,
                top,
                bottom,
            };
            if bottom > top + 1 && self.floor(area) {
                return Some(area);
            }
            if !self.wall((left, bottom)) || !self.wall((right, bottom)) {
                return None;
            }
        }
        None
    }
    fn wall(&self, pt: Cell) -> bool {
        "|+:│├┤┼".contains(self.at(pt))
    }
    fn floor(&self, area: Area) -> bool {
        "+'\\╰└├┴┼".contains(self.at((area.left, area.bottom)))
            && "+'/╯┘┤┴┼".contains(self.at(area.end()))
            && (area.left + 1..area.right).all(|x| "-=+─┴┬┼".contains(self.at((x, area.bottom))))
    }
    pub(super) fn box_at(&self, pt: Cell) -> Option<Area> {
        self.boxes.iter().copied().find(|a| a.contains(pt))
    }
    pub(super) fn transfer(&self, area: Area, next: Area, copy: bool) -> Plan {
        if area == next {
            return Plan::preview(Stamp::new(), Some(area));
        }
        let mut stamp = if copy { Stamp::new() } else { area.erase() };
        for (a, b) in area.cells().zip(next.cells()) {
            stamp.insert(b, self.at(a));
        }
        Plan::preview(stamp, Some(next)).check(self, (!copy).then_some(area))
    }

    /// Change only the bottom and right edges. Keep border glyphs and
    /// anchored junctions, and refuse any resize that cuts through text.
    pub(super) fn resize(&self, area: Area, (x, y): Cell) -> Plan {
        if x < area.left + 2 || y < area.top + 2 {
            return Plan::blocked("A box needs at least three rows and columns");
        }
        let next = Area {
            right: x,
            bottom: y,
            ..area
        };
        if next == area {
            return Plan::preview(Stamp::new(), Some(area));
        }
        let mut stamp = area.erase();
        self.symbols.border(&mut stamp, next, false);
        for pt in area.cells() {
            let ch = self.at(pt);
            if ch == ' ' {
                continue;
            }
            let Some(dest) = area.resized_cell(next, pt) else {
                let (u, v) = pt;
                if ((v == area.top || v == area.bottom) && "-=─".contains(ch))
                    || ((u == area.left || u == area.right) && "|:│".contains(ch))
                {
                    continue;
                }
                return Plan::blocked("Keep the label and junctions inside the box");
            };
            stamp.insert(dest, ch);
        }
        Plan::preview(stamp, Some(next)).check(self, Some(area))
    }

    pub(super) fn label_at(&self, (x, y): Cell) -> Option<Area> {
        let plain = |x| !"+|─│├┤┌┐└┘╭╮╰╯<>►◄".contains(self.at((x, y)));
        if !plain(x) {
            return None;
        }
        let left = (0..x).rev().take_while(|&c| plain(c)).last().unwrap_or(x);
        let right = (x + 1..self.width)
            .take_while(|&c| plain(c))
            .last()
            .unwrap_or(x);
        let start = (left..=right).find(|&c| self.at((c, y)) != ' ')?;
        let end = (start..=right).rfind(|&c| self.at((c, y)) != ' ')?;
        let area = Area::new((start, y), (end, y));
        if area.cells().all(|pt| "-=_:.'\\/ ".contains(self.at(pt))) {
            return None;
        }
        Some(area)
    }
    pub(super) fn read(&self, area: Area) -> String {
        area.cells().map(|pt| self.at(pt)).collect()
    }
}
