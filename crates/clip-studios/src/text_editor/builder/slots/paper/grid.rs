//! World geometry shared by painting, picking and snap previews. Split long
//! packets at row boundaries, retaining the source field's one identity.
use super::*;

pub(super) struct Board {
    pub grids: Vec<Grid>,
    pub bounds: Rect,
}

pub(super) struct Grid {
    pub rect: Rect,
    pub track: usize,
    pub step: Vec2,
    pub limit: usize,
    pub columns: usize,
    pub rack: bool,
    pub reverse: bool,
}

impl Board {
    pub fn new(book: &Book) -> Self {
        let grids = (0..book.tracks.len())
            .map(|k| Grid::new(book, k))
            .collect::<Vec<_>>();
        let inner = grids.iter().fold(Rect::NOTHING, |r, g| r.union(g.rect));
        let bounds = Rect::from_min_max(inner.min - vec2(62., 74.), inner.max + vec2(36., 40.));
        Self { grids, bounds }
    }
    pub fn cell(&self, pt: Pos2) -> Option<(usize, usize)> {
        self.grids
            .iter()
            .find_map(|g| g.at(pt).map(|n| (g.track, n)))
    }
    pub fn heading(&self, pt: Pos2) -> Option<usize> {
        self.grids.iter().position(|g| g.title().contains(pt))
    }
    pub fn handle(&self, item: &Item, pt: Pos2, scale: f32) -> Option<Edge> {
        if !item.resizable() {
            return None;
        }
        let place = item.place;
        let grid = &self.grids[place.track];
        [Edge::Start, Edge::End]
            .into_iter()
            .map(|edge| (edge, grid.handle(place, edge).distance(pt) * scale))
            .filter(|(_, d)| *d <= 9.)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(edge, _)| edge)
    }
}

impl Grid {
    fn new(book: &Book, k: usize) -> Self {
        let t = &book.tracks[k];
        let rack = book.rack();
        let columns = book.columns();
        let (limit, step) = if rack {
            // Preserve a common unit pitch across neighboring racks. Tall
            // cabinets need a wider face for readable names at fit zoom.
            let tallest = book.tracks.iter().map(|t| t.count).max().unwrap() as f32;
            let step = (408. / tallest).clamp(16., 34.);
            let width = (tallest * 12.).clamp(326., 850.);
            (t.count, vec2(width, step))
        } else {
            let extent = book.extent(0);
            let rows = (extent / columns + 1).max(2);
            let width = (768. / columns as f32)
                .clamp(19., 102.)
                .max(330. / columns as f32);
            ((rows * columns).min(MAX_CELLS), vec2(width, 78.))
        };
        let origin = pos2(k as f32 * (step.x + 90.), 0.);
        let height = limit.div_ceil(columns) as f32 * step.y;
        let rect = Rect::from_min_size(origin, vec2(columns as f32 * step.x, height));
        Self {
            rect,
            track: k,
            step,
            limit,
            columns,
            rack,
            reverse: t.reverse,
        }
    }
    pub fn title(&self) -> Rect {
        let y = if self.rack { 52. } else { 68. };
        Rect::from_min_size(self.rect.min - vec2(0., y), vec2(self.rect.width(), 32.))
    }
    pub fn at(&self, pt: Pos2) -> Option<usize> {
        if !self.rect.contains(pt) {
            return None;
        }
        let local = pt - self.rect.min;
        let col = (local.x / self.step.x).floor() as usize;
        let row = (local.y / self.step.y).floor() as usize;
        if col >= self.columns || row >= self.limit.div_ceil(self.columns) {
            return None;
        }
        let i = if self.rack {
            if self.reverse {
                row
            } else {
                self.limit - 1 - row
            }
        } else {
            let x = if self.reverse {
                self.columns - 1 - col
            } else {
                col
            };
            row * self.columns + x
        };
        (i < self.limit).then_some(i)
    }
    pub fn parts(&self, place: Place) -> impl Iterator<Item = (Place, Rect)> + '_ {
        let mut first = place.first;
        std::iter::from_fn(move || {
            if first >= place.end() {
                return None;
            }
            let remaining = place.end() - first;
            let size = if self.rack {
                remaining
            } else {
                remaining.min(self.columns - first % self.columns)
            };
            let part = Place {
                first,
                size,
                ..place
            };
            first += size;
            Some((part, self.part(part)))
        })
    }
    pub fn cell(&self, first: usize) -> Rect {
        self.part(Place {
            track: self.track,
            first,
            size: 1,
        })
    }
    fn part(&self, p: Place) -> Rect {
        let (x, y, w, h) = if self.rack {
            let y = if self.reverse {
                p.first
            } else {
                self.limit - p.end()
            };
            (0, y, 1, p.size)
        } else {
            let col = p.first % self.columns;
            let x = if self.reverse {
                self.columns - col - p.size
            } else {
                col
            };
            (x, p.first / self.columns, p.size, 1)
        };
        let min = self.rect.min + vec2(x as f32 * self.step.x, y as f32 * self.step.y);
        Rect::from_min_size(min, vec2(w as f32 * self.step.x, h as f32 * self.step.y))
    }
    pub fn handle(&self, p: Place, edge: Edge) -> Pos2 {
        let start = edge == Edge::Start;
        let r = self.cell(if start { p.first } else { p.end() - 1 });
        match (self.rack, start != self.reverse) {
            (true, true) => r.center_bottom(),
            (true, false) => r.center_top(),
            (false, true) => r.left_center(),
            (false, false) => r.right_center(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_cell_picks_its_address_in_both_directions() {
        for (format, src) in [
            (
                Format::Rackdiag,
                "rackdiag { rack { 12U; 1: A; } rack { 9U; ascending = true; 5: B; }}",
            ),
            (Format::Packetdiag, "packetdiag { 0-7: A; 8-24: B; }"),
            (
                Format::Packetdiag,
                "packetdiag { scale_direction = rtl; 0-7: A; 8-24: B; }",
            ),
            (
                Format::Bytefield,
                "(draw-box \"First\")\n(draw-gap \"Data\")\n(draw-box \"Tail\")",
            ),
        ] {
            let book = Book::read(format, src).unwrap();
            let board = Board::new(&book);
            for grid in &board.grids {
                for at in 0..grid.limit {
                    let r = grid.cell(at);
                    assert_eq!(board.cell(r.center()), Some((grid.track, at)));
                }
                if grid.rack {
                    assert_eq!(grid.cell(0).top() < grid.cell(1).top(), grid.reverse);
                } else {
                    assert_eq!(grid.cell(0).left() > grid.cell(1).left(), grid.reverse);
                }
            }
            for item in &book.items {
                let grid = &board.grids[item.place.track];
                for (part, rect) in grid.parts(item.place) {
                    for at in part.first..part.end() {
                        assert!(rect.contains(grid.cell(at).center()))
                    }
                }
            }
        }
    }

    #[test]
    fn close_handles_on_a_one_unit_device_prefer_the_nearest_edge() {
        let src = "rackdiag { rack { 42U; 3: Switch; } }";
        let book = Book::read(Format::Rackdiag, src).unwrap();
        let board = Board::new(&book);
        let item = &book.items[0];
        let cell = board.grids[0].cell(item.place.first);
        let top = cell.center_top() + vec2(0., 2.);
        let bottom = cell.center_bottom() - vec2(0., 2.);
        assert_eq!(board.handle(item, top, 0.5), Some(Edge::End));
        assert_eq!(board.handle(item, bottom, 0.5), Some(Edge::Start));
    }
}
