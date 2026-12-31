//! Map the final grid to pixels. A wide node grows its column once,
//! keeping narrower siblings centered and all lane boundaries aligned.
use super::*;

struct Axis {
    start: Vec<i32>,
    gap: i32,
    default: i32,
}

impl Axis {
    fn new(n: i32, gap: i32, default: i32) -> Option<Self> {
        (1..=128).contains(&n).then(|| Self {
            start: vec![0; n as usize + 1],
            gap,
            default,
        })
    }

    fn include(&mut self, pos: i32, size: Option<i32>) -> Option<()> {
        let value = self.start.get_mut(pos as usize)?;
        *value = (*value).max(size.unwrap_or(self.default));
        Some(())
    }

    fn resolve(&mut self, offset: i32) -> Option<i32> {
        let mut x = offset + self.gap;
        let (end, cells) = self.start.split_last_mut()?;
        for entry in cells {
            let length = std::mem::replace(entry, x);
            x += if length == 0 { self.default } else { length };
            x += self.gap;
        }
        *end = x;
        Some(x)
    }

    fn span(&self, pos: i32, count: i32) -> Option<(i32, i32)> {
        let left = *self.start.get(pos as usize)?;
        let size = self.start.get((pos + count) as usize)? - self.gap - left;
        Some((left, size))
    }
}

impl Flow<'_> {
    pub(super) fn size(&mut self) -> Option<(i32, i32)> {
        self.absolute_positions(0);
        let s = &self.settings;
        let sheet = self.blocks[0].tile;
        let mut cols = Axis::new(sheet.w, s.gap_x, s.width)?;
        let mut rows = Axis::new(sheet.h, s.gap_y, s.height)?;
        for b in self.blocks.iter().filter(|b| b.kind != Kind::Group) {
            cols.include(b.tile.x, b.width)?;
            rows.include(b.tile.y, b.height)?;
        }
        let header = if self.activity { s.height + s.gap_y } else { 0 };
        let page = (cols.resolve(0)?, rows.resolve(header)?);
        for b in &mut self.blocks {
            let t = b.tile;
            let (x, w) = cols.span(t.x, t.w)?;
            let (y, h) = rows.span(t.y, t.h)?;
            b.cell = Box2 { x, y, w, h };
            b.area = if b.kind == Kind::Group {
                b.cell
            } else {
                b.cell.grow(
                    (b.width.unwrap_or(s.width) - w) / 2,
                    (b.height.unwrap_or(s.height) - h) / 2,
                )
            };
        }
        self.headers(&cols, header)?;
        Some(page)
    }

    fn absolute_positions(&mut self, i: usize) {
        let base = self.blocks[i].tile;
        for k in 0..self.blocks[i].members.len() {
            let j = self.blocks[i].members[k];
            self.blocks[j].tile.x += base.x;
            self.blocks[j].tile.y += base.y;
            self.absolute_positions(j);
        }
    }

    fn headers(&mut self, cols: &Axis, height: i32) -> Option<()> {
        let gap = self.settings.gap_y;
        let y = gap - 2;
        for (i, lane) in self.lanes.iter_mut().enumerate() {
            let cells = self
                .blocks
                .iter()
                .filter(|b| b.lane == Some(i))
                .map(|b| b.tile.x);
            let first = cells.clone().min()?;
            let count = cells.max()? - first + 1;
            let (left, width) = cols.span(first, count)?;
            lane.area = Box2 {
                x: left - cols.gap / 2,
                y,
                w: width + cols.gap,
                h: height + gap / 2 - y,
            };
        }
        Some(())
    }
}
