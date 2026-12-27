//! Plan edits in document units before creating any source changes.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Plan {
    Set(usize, Place),
    Boundary(usize, Place, usize, Place),
    Swap(usize, usize),
    Cells(usize, usize, usize),
    Insert(Place),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Edge {
    Start,
    End,
}

impl Book {
    pub fn valid(&self, place: Place, skip: &[usize]) -> Change<()> {
        if place.size == 0
            || place.first >= MAX_CELLS
            || place.size > MAX_CELLS
            || place.end() > self.limit(place.track)
        {
            return Err("Keep the complete range inside the layout.");
        }
        if self
            .items
            .iter()
            .enumerate()
            .any(|(i, item)| !skip.contains(&i) && item.place.overlaps(place))
        {
            return Err("Occupied. Drop in a free range or swap with a compatible field.");
        }
        Ok(())
    }

    /// Run sizes follow draw order. A draw-box cannot wrap a row, whereas
    /// a byte vector can. Reflow must also keep every later box drawable.
    pub fn stream_valid(&self, columns: usize, plan: Option<Plan>) -> Change<()> {
        let mut first = 0;
        let mut pending = if let Some(Plan::Insert(p)) = plan {
            Some(p)
        } else {
            None
        };
        for (i, item) in self.items.iter().enumerate() {
            if let Some(p) = pending.take_if(|p| item.place.first == p.first) {
                first = advance(first, p.size, columns)?;
            }
            let (part, n) = self.planned_field(i, plan);
            first = part.reflow(first, n, columns)?;
        }
        if let Some(p) = pending {
            advance(first, p.size, columns)?;
        }
        Ok(())
    }

    fn planned_field(&self, i: usize, plan: Option<Plan>) -> (&Item, usize) {
        let part = match plan {
            Some(Plan::Swap(a, b)) if i == a => &self.items[b],
            Some(Plan::Swap(a, b)) if i == b => &self.items[a],
            _ => &self.items[i],
        };
        let size = match plan {
            Some(Plan::Set(a, p) | Plan::Boundary(a, p, _, _)) if i == a => p.size,
            Some(Plan::Boundary(_, _, b, p)) if i == b => p.size,
            _ => part.place.size,
        };
        (part, size)
    }

    pub fn insert_at(&self, p: Place) -> Change<Plan> {
        if self.items.len() >= 512 {
            return Err("Use up to 512 items.");
        }
        if self.stream() {
            if p.first != self.extent(0) && !self.items.iter().any(|i| i.place.first == p.first) {
                return Err("Insert between calls or at the end of the stream.");
            }
            self.stream_valid(self.columns(), Some(Plan::Insert(p)))?;
        } else {
            self.valid(p, &[])?
        }
        Ok(Plan::Insert(p))
    }

    pub fn place(&self, i: usize, p: Place) -> Change<Plan> {
        if self.stream() {
            if p.first != self.items[i].place.first {
                return Err("Drop onto a box to swap calls.");
            }
            self.stream_valid(self.columns(), Some(Plan::Set(i, p)))?;
        } else {
            self.valid(p, &[i])?
        }
        Ok(Plan::Set(i, p))
    }

    pub fn swap_items(&self, a: usize, b: usize) -> Change<Plan> {
        let x = self.items[a].place;
        let y = self.items[b].place;
        if a == b {
            return Err("Choose another item.");
        }
        let plan = Plan::Swap(a, b);
        if self.stream() {
            if self.items[a].gap() || self.items[b].gap() {
                return Err("Use the gap controls to edit a discontinuity.");
            }
            self.stream_valid(self.columns(), Some(plan))?;
        } else {
            let u = Place { size: x.size, ..y };
            let v = Place { size: y.size, ..x };
            if u.overlaps(v) {
                return Err("The swapped ranges would overlap.");
            }
            self.valid(u, &[a, b])?;
            self.valid(v, &[a, b])?;
        }
        Ok(plan)
    }

    pub fn resize(&self, i: usize, edge: Edge, at: usize) -> Change<Plan> {
        let x = self.items[i].place;
        if !self.items[i].resizable() {
            return Err("Select a single field to resize.");
        }
        let next = match edge {
            Edge::Start if at < x.end() => Place {
                first: at,
                size: x.end() - at,
                ..x
            },
            Edge::End if at >= x.first => Place {
                size: at - x.first + 1,
                ..x
            },
            _ => return Err("Keep at least one cell."),
        };
        let neighbor = match edge {
            Edge::Start => x.first.checked_sub(1),
            Edge::End => Some(x.end()),
        }
        .and_then(|p| self.find(x.track, p));
        if !self.rack()
            && let Some(j) = neighbor
            && self.items[j].resizable()
        {
            return self.boundary(i, next, j, edge);
        }
        self.place(i, next)
    }

    fn boundary(&self, i: usize, next: Place, j: usize, edge: Edge) -> Change<Plan> {
        let adjacent = self.items[j].place;
        let rest = match edge {
            Edge::Start if adjacent.first < next.first => Place {
                size: next.first - adjacent.first,
                ..adjacent
            },
            Edge::End if next.end() < adjacent.end() => Place {
                first: next.end(),
                size: adjacent.end() - next.end(),
                ..adjacent
            },
            _ => return Err("Both fields need at least one cell."),
        };
        let plan = Plan::Boundary(i, next, j, rest);
        if self.stream() {
            self.stream_valid(self.columns(), Some(plan))?
        }
        Ok(plan)
    }
}

impl Item {
    fn reflow(&self, first: usize, size: usize, columns: usize) -> Change<usize> {
        let field = self.field().ok_or("Missing byte field.")?;
        if self.resizable() {
            return advance(first, size, columns);
        }
        let end = if field.gap {
            first + field.gap_size(first, columns, !self.label.is_empty())
        } else {
            first + size
        };
        if end > MAX_CELLS {
            return Err("This layout exceeds 4096 cells.");
        }
        Ok(end)
    }
}

fn advance(first: usize, size: usize, columns: usize) -> Change<usize> {
    if size == 0 || size > columns || first % columns + size > columns {
        return Err("A box would wrap. Resize a shared edge or choose a wider row.");
    }
    if first + size > MAX_CELLS {
        return Err("This layout exceeds 4096 cells.");
    }
    Ok(first + size)
}
