//! Each composite lays out a local grid. Match Merman's row breaks:
//! a span at the end of a row consumes the columns remaining in that row.
//! Explicit gaps, including runs across rows, remain individually targetable.
use super::*;

mod routes;

const GX: f32 = 52.;
const GY: f32 = 50.;
const PAD: f32 = 20.;
const HEADER: f32 = 40.;
const HEIGHT: f32 = 76.;
const STEP: f32 = 204.;
const FOOT: f32 = 30.;

#[derive(Clone)]
pub(super) struct Tile {
    pub rect: Rect,
    pub col: usize,
    pub row: usize,
    pub columns: usize,
    pub pitch: f32,
    content_width: f32,
}
impl Default for Tile {
    fn default() -> Self {
        Self {
            rect: Rect::NOTHING,
            col: 0,
            row: 0,
            columns: 0,
            pitch: STEP,
            content_width: 0.,
        }
    }
}

impl Tile {
    pub fn caption_limit(&self) -> usize {
        (((self.rect.width() - 112.) / 8.).round() as usize).clamp(5, 24)
    }
    pub fn resize(&self) -> Pos2 {
        self.rect.right_bottom() - vec2(8., 8.)
    }
    pub fn socket(&self) -> Pos2 {
        self.rect.right_center() + vec2(10., 0.)
    }
}

#[derive(Clone, Copy)]
pub(super) struct Slot {
    pub rect: Rect,
    pub place: edit::Place,
    pub button: Pos2,
    pub crossing: Option<usize>,
}

impl Slot {
    pub fn accepts_click(&self, pt: Pos2) -> bool {
        matches!(self.place, edit::Place::Tail(..)) || self.button.distance(pt) < 17.
    }
    // Leave a direct route through a deliberate space. Only offer a split
    // when a single straight link unambiguously crosses the cell.
    fn reserve_lane(&mut self, routes: &[Route]) {
        let through = |r: &Route| {
            r.points
                .windows(2)
                .any(|w| Rect::from_two_pos(w[0], w[1]).intersects(self.rect.shrink(10.)))
        };
        let mut wires = routes.iter().enumerate().filter(|(_, r)| through(r));
        if let Some((i, r)) = wires.next() {
            self.button = self.rect.right_bottom() - vec2(18., 17.);
            if r.points.len() == 2 && wires.next().is_none() {
                self.crossing = Some(i);
            }
        }
    }
}

pub(super) struct Route {
    pub points: Vec<Pos2>,
    pub label: Option<Rect>,
}

pub(super) struct Map {
    pub tiles: Vec<Tile>,
    pub slots: Vec<Slot>,
    pub routes: Vec<Route>,
    pub bounds: Rect,
}

struct Cell {
    child: usize,
    offset: usize,
    col: usize,
    row: usize,
}
struct Plan {
    pitch: f32,
    columns: usize,
    rows: Vec<f32>,
    cells: Vec<Cell>,
    next: usize,
}

impl Plan {
    fn measure(grid: &Grid, tiles: &[Tile], owner: usize) -> Self {
        let item = &grid.items[owner];
        let total = item
            .children
            .iter()
            .map(|&i| grid.items[i].span)
            .sum::<usize>();
        let columns = item.cols.unwrap_or(total.max(1));
        let mut rows = vec![HEIGHT];
        let mut col = 0;
        let mut pitch = STEP;
        let mut cells = vec![];
        for &i in &item.children {
            let child = &grid.items[i];
            if child.group() {
                pitch = pitch.max((tiles[i].rect.width() + GX) / child.span as f32);
            }
            for offset in 0..if child.gap() { child.span } else { 1 } {
                if col == columns {
                    rows.push(HEIGHT);
                    col = 0
                }
                let row = rows.len() - 1;
                if child.group() {
                    rows[row] = rows[row].max(tiles[i].rect.height())
                }
                cells.push(Cell {
                    child: i,
                    offset,
                    col,
                    row,
                });
                let width = if child.gap() { 1 } else { child.span };
                col = (col + width).min(columns);
            }
        }
        Self {
            pitch,
            columns,
            rows,
            cells,
            next: col,
        }
    }

    fn cell(&self, col: usize, top: f32, w: usize, h: f32) -> Rect {
        Rect::from_min_size(
            pos2(PAD + col as f32 * self.pitch, top),
            vec2(w as f32 * self.pitch - GX, h),
        )
    }
    fn trailing_slots(
        &self,
        grid: &Grid,
        owner: usize,
        slots: &mut Vec<Slot>,
        y: f32,
        last_top: f32,
    ) -> f32 {
        let cols = self.columns;
        let full = self.next == cols;
        let last = self.rows.len() - 1;
        let top = if full {
            y - GY + PAD
        } else {
            last_top + (self.rows[last] - HEIGHT) * 0.5
        };
        let height = if full { FOOT } else { HEIGHT };
        let count = if full && grid.items[owner].cols.is_none() {
            1
        } else {
            cols - self.next % cols
        };
        for skip in 0..count {
            let rect = if full && count == 1 {
                self.cell(0, top, cols, height)
            } else {
                self.cell(self.next % cols + skip, top, 1, height)
            };
            slots.push(Slot {
                rect,
                button: rect.center(),
                crossing: None,
                place: edit::Place::Tail(owner, skip),
            });
        }

        if full { top + height } else { y - GY }
    }
    fn distribute(
        &self,
        grid: &Grid,
        owner: usize,
        tiles: &mut [Tile],
        slots: &mut Vec<Slot>,
    ) -> Rect {
        let cols = self.columns;
        let pitch = self.pitch;
        let mut right = cols;
        let mut origin = vec![];
        let mut y = HEADER;
        for &height in &self.rows {
            origin.push(y);
            y += height + GY
        }
        for &Cell {
            child: i,
            offset,
            col,
            row,
        } in &self.cells
        {
            let item = &grid.items[i];
            let tile = &mut tiles[i];
            let width = if item.gap() { 1 } else { item.span };
            let height = if item.group() {
                tile.rect.height()
            } else {
                HEIGHT
            };
            let rect = self.cell(
                col,
                origin[row] + (self.rows[row] - height) * 0.5,
                width,
                height,
            );
            if offset == 0 {
                tile.rect = if matches!(item.data.block_type.as_str(), "circle" | "doublecircle")
                    && item.span == 1
                {
                    Rect::from_center_size(rect.center(), Vec2::splat(height))
                } else {
                    rect
                };
                tile.col = col;
                tile.row = row;
            }
            if item.gap() {
                slots.push(Slot {
                    rect,
                    button: rect.center(),
                    crossing: None,
                    place: edit::Place::Gap(i, offset),
                });
            }
            right = right.max(col + width);
        }
        let bottom = self.trailing_slots(grid, owner, slots, y, *origin.last().unwrap_or(&HEADER));
        tiles[owner].columns = cols;
        tiles[owner].pitch = pitch;
        let width = right as f32 * pitch - GX + 2. * PAD;

        Rect::from_min_size(Pos2::ZERO, vec2(width, bottom + PAD))
    }
}

impl Map {
    pub fn build(grid: &Grid) -> Result<Self, String> {
        let mut tiles = vec![Tile::default(); grid.items.len()];
        let mut slots = vec![];
        let mut runs = vec![0..0; tiles.len()];
        // Children are recorded after their parent. Size from the leaves
        // inwards, then translate the local coordinates out to world space.
        for (i, item) in grid
            .items
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, item)| item.group())
        {
            let begin = slots.len();
            let plan = Plan::measure(grid, &tiles, i);
            let rect = plan.distribute(grid, i, &mut tiles, &mut slots);
            if rect.width() > 120_000. || slots.len() > 1024 || item.children.len() > MAX_CELLS {
                return Err(
                    "This grid is too wide for block editing. Reduce nested spans in Source."
                        .into(),
                );
            }
            tiles[i].rect = rect;
            tiles[i].content_width = rect.width();
            runs[i] = begin..slots.len();
        }
        for (i, item) in grid
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.group())
        {
            let origin = tiles[i].rect.min;
            let delta = origin.to_vec2()
                + vec2(
                    (tiles[i].rect.width() - tiles[i].content_width).max(0.) * 0.5,
                    0.,
                );
            for &j in &item.children {
                tiles[j].rect = tiles[j].rect.translate(delta)
            }
            for slot in &mut slots[runs[i].clone()] {
                slot.rect = slot.rect.translate(delta)
            }
        }
        let routes = routes::make(grid, &tiles, &slots);
        for slot in &mut slots {
            slot.button = slot.rect.center();
            if matches!(slot.place, edit::Place::Gap(..)) {
                slot.reserve_lane(&routes)
            }
        }
        let mut bounds = tiles[0].rect;
        for r in &routes {
            bounds = bounds.union(Rect::from_points(&r.points));
            if let Some(label) = r.label {
                bounds = bounds.union(label)
            }
        }
        Ok(Self {
            tiles,
            slots,
            routes,
            bounds: bounds.expand(8.),
        })
    }

    pub fn focus(&self, pick: Pick) -> Rect {
        match pick {
            Pick::Port(port) => self.tiles[port.node].rect,
            Pick::Link(i) => self.routes[i]
                .label
                .unwrap_or_else(|| Rect::from_points(&self.routes[i].points)),
        }
    }
    pub fn plus(&self, at: Pos2) -> Option<Slot> {
        self.slots.iter().find(|s| s.rect.contains(at)).copied()
    }
    pub fn body(&self, grid: &Grid, at: Pos2) -> Option<usize> {
        (1..self.tiles.len())
            .rev()
            .find(|&i| !grid.items[i].gap() && self.tiles[i].rect.contains(at))
    }
    pub fn hit(&self, grid: &Grid, at: Pos2) -> Option<Pick> {
        if let Some(i) = self
            .routes
            .iter()
            .position(|r| r.label.is_some_and(|r| r.contains(at)))
        {
            return Some(Pick::Link(i));
        }
        if let Some(i) = self.body(grid, at)
            && !grid.items[i].group()
        {
            return Some(i.into());
        }
        if let Some(i) = self.routes.iter().position(|r| {
            r.points
                .windows(2)
                .any(|w| Rect::from_two_pos(w[0], w[1]).expand(6.).contains(at))
        }) {
            return Some(Pick::Link(i));
        }
        if let Some(Slot {
            place: edit::Place::Gap(i, _),
            ..
        }) = self.plus(at)
        {
            return Some(i.into());
        }
        self.body(grid, at).map(Into::into)
    }
}
