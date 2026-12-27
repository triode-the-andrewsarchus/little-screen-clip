//! Tools use the alphabet selected by the installed renderer. Connecting
//! boxes clips each end at its wall, leaving the contents untouched.
use super::*;

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Route {
    #[default]
    Auto,
    Straight,
    Across,
    Down,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Symbols {
    Ascii,
    Unicode,
    Ditaa,
}
pub(super) const TINTS: [&str; 6] = ["cBLU", "cGRE", "cYEL", "cPNK", "cRED", "cBLK"];
pub(super) const COLORS: [&str; 6] = [
    "#5555bb", "#99dd99", "#ffff33", "#ffaaaa", "#ee3322", "#000000",
];
pub(super) const SHAPES: [(&str, &str); 8] = [
    ("Box", ""),
    ("Document", "{d}"),
    ("Storage", "{s}"),
    ("Input / output", "{io}"),
    ("Ellipse", "{o}"),
    ("Manual", "{mo}"),
    ("Decision", "{c}"),
    ("Trapezoid", "{tr}"),
];

impl Symbols {
    pub(super) fn border(self, cells: &mut Stamp, a: Area, rounded: bool) {
        let corners = match (self, rounded) {
            (Self::Unicode, false) => ['┌', '┐', '└', '┘'],
            (Self::Unicode, true) => ['╭', '╮', '╰', '╯'],
            (Self::Ditaa, true) => ['/', '\\', '\\', '/'],
            (_, true) => ['.', '.', '\'', '\''],
            _ => ['+'; 4],
        };
        for x in a.left + 1..a.right {
            for y in [a.top, a.bottom] {
                cells.insert((x, y), self.rule(true, false));
            }
        }
        for y in a.top + 1..a.bottom {
            for x in [a.left, a.right] {
                cells.insert((x, y), self.rule(false, false));
            }
        }
        let points = [a.start(), (a.right, a.top), (a.left, a.bottom), a.end()];
        cells.extend(points.into_iter().zip(corners));
    }
    pub(super) fn rule(self, horizontal: bool, dashed: bool) -> char {
        match (self, horizontal, dashed) {
            (Self::Unicode, true, _) => '─',
            (Self::Unicode, false, _) => '│',
            (Self::Ditaa, true, true) => '=',
            (Self::Ditaa, false, true) => ':',
            (_, true, _) => '-',
            _ => '|',
        }
    }
    pub(super) fn bend(self, west: bool, north: bool) -> char {
        if self != Self::Unicode {
            return '+';
        }
        match (west, north) {
            (true, true) => '┘',
            (true, false) => '┐',
            (false, true) => '└',
            (false, false) => '┌',
        }
    }
    pub(super) fn tip(self, (x, y): Cell, (u, v): Cell) -> char {
        let arrows = if self == Self::Unicode {
            ['◄', '►', '▲', '▼']
        } else {
            ['<', '>', '^', 'v']
        };
        arrows[if x > u {
            0
        } else if x < u {
            1
        } else if y > v {
            2
        } else {
            3
        }]
    }
    fn segment(self, cells: &mut Stamp, a: Cell, b: Cell, dashed: bool) {
        cells.extend(
            Area::new(a, b)
                .cells()
                .map(|pt| (pt, self.rule(a.1 == b.1, dashed))),
        );
    }
}

pub(super) fn write(stamp: &mut Stamp, (x, y): Cell, s: &str) {
    stamp.extend(s.chars().enumerate().map(|(i, c)| ((x + i, y), c)));
}

impl Grid {
    fn endpoints(&self, start: Cell, end: Cell, mode: Route) -> Option<(Cell, Cell, bool)> {
        use connect::Side;
        let (x, y) = start;
        let (u, v) = end;
        let straight = x == u || y == v || mode == Route::Straight;
        let across = if straight {
            x.abs_diff(u) >= y.abs_diff(v)
        } else {
            mode == Route::Across
        };
        let h = if u > x { Side::East } else { Side::West };
        let vdir = if v > y { Side::South } else { Side::North };
        let first = if across { h } else { vdir };
        let last = if straight {
            first
        } else if across {
            vdir
        } else {
            h
        };
        let from = self.box_at(start);
        let to = self.box_at(end);
        if from.is_some() && from == to {
            return None;
        }
        let a = first.landing(start, from, true)?;
        let mut b = last.landing(end, to, false)?;
        if straight {
            if across {
                b.1 = a.1;
            } else {
                b.0 = a.0;
            }
        }
        (a != b).then_some((a, b, across))
    }

    fn wire(&self, start: Cell, end: Cell, tools: &Tools) -> Option<Plan> {
        if tools.route == Route::Auto {
            return self.auto_wire(start, end, tools);
        }
        let (a, b, across) = self.endpoints(start, end, tools.route)?;
        let mut stamp = Stamp::new();
        let last = if a.0 == b.0 || a.1 == b.1 {
            self.symbols.segment(&mut stamp, a, b, tools.dashed);
            a
        } else {
            let turn = if across { (b.0, a.1) } else { (a.0, b.1) };
            self.symbols.segment(&mut stamp, a, turn, tools.dashed);
            self.symbols.segment(&mut stamp, turn, b, tools.dashed);
            stamp.insert(
                turn,
                self.symbols
                    .bend(turn.0 > a.0.min(b.0), turn.1 > a.1.min(b.1)),
            );
            turn
        };
        if tools.tool == Tool::Arrow {
            stamp.insert(b, self.symbols.tip(last, b));
        }
        Some(Plan::preview(stamp, None).check(self, None))
    }
}

impl Tools {
    fn tags(&self, grid: &Grid) -> String {
        if grid.format != Format::Ditaa {
            return String::new();
        }
        [self.tint.map_or("", |i| TINTS[i]), SHAPES[self.shape].1]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }
    fn frame(&self, grid: &Grid, area: Area) -> Plan {
        if area.width() < 3 || area.height() < 3 {
            return Plan::blocked("Drag a box at least 3 × 3");
        }
        let mut cells = Stamp::new();
        grid.symbols.border(&mut cells, area, self.rounded);
        let tags = self.tags(grid);
        let lines = [self.text.trim(), &tags];
        let n = lines.iter().filter(|s| !s.is_empty()).count();
        let required = lines.iter().map(|s| s.chars().count()).max().unwrap();
        if area.width() < required + 2 || area.height() < n + 2 {
            return Plan::blocked("Drag a larger box to fit the text and style");
        }
        let top = area.top + 1 + (area.height() - 2 - n) / 2;
        for (y, line) in (top..).zip(lines.into_iter().filter(|s| !s.is_empty())) {
            write(
                &mut cells,
                (area.left + (area.width() - line.chars().count()) / 2, y),
                line,
            );
        }
        Plan::preview(cells, Some(area)).check(grid, None)
    }
    pub(super) fn label(&self, grid: &Grid, (x, y): Cell) -> Plan {
        let len = self.text.chars().count();
        if x + len > COLS || self.text.chars().any(char::is_control) {
            return Plan::blocked("Keep the label on this row, without tabs");
        }
        let mut stamp = self.rename.map_or_else(Stamp::new, Area::erase);
        write(&mut stamp, (x, y), &self.text);
        Plan::preview(stamp, None).check(grid, self.rename)
    }
    pub(super) fn draw(&self, grid: &Grid, a: Cell, b: Cell) -> Plan {
        let area = Area::new(a, b);
        match self.tool {
            Tool::Box => self.frame(grid, area),
            Tool::Erase => Plan::preview(area.erase(), None),
            Tool::Text => self.label(grid, a),
            Tool::Arrow | Tool::Line => grid.wire(a, b, self).unwrap_or_else(|| {
                Plan::blocked("No clear route · try another port or a manual path")
            }),
            Tool::Select => Plan::default(),
        }
    }
}
