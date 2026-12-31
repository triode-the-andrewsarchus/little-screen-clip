//! Place hosts before sizing the columns. A column's bit mask reserves
//! rows through the last visible attachment, including intermediate trunks.
use super::*;

fn rows(first: usize, last: usize) -> u64 {
    // The reader admits at most 32 networks.
    (1u64 << (last + 1)) - (1u64 << first)
}

impl Host<'_> {
    fn width(&self) -> i32 {
        (16 * self.addresses.len() as i32).max(104)
    }
}

impl Diagram<'_> {
    fn start(&self, first: usize) -> usize {
        let net = &self.nets[first];
        let neighbors = net.members.iter().map(|&i| &self.hosts[i]);
        let placed = neighbors.filter_map(|h| Some((h.column?, h.addresses.first()?.0)));
        match placed.filter(|&(x, _)| x > 0).min() {
            None => 0,
            Some((x, y)) if y == first => x + 1,
            Some((x, _)) if net.hidden => x,
            Some((x, _)) => (x + 1).saturating_sub(net.members.len()),
        }
    }

    fn place(
        &mut self,
        i: usize,
        occupied: &mut [u64],
        start: Option<usize>,
    ) -> Option<(usize, usize)> {
        let ports = &self.hosts[i].addresses;
        let first = ports.first()?.0;
        let last = ports
            .iter()
            .rev()
            .find(|&&(n, _)| !self.nets[n].hidden)
            .map_or(first, |p| p.0);
        let used = rows(first, last);
        let start = start.unwrap_or_else(|| self.start(first));
        let x = (start..occupied.len()).find(|&x| occupied[x] & used == 0)?;
        occupied[x] |= used;
        self.hosts[i].column = Some(x);
        Some((x, first))
    }

    fn columns(&mut self) -> Option<Vec<i32>> {
        let mut occupied = vec![0u64; self.hosts.len()];
        for i in 0..self.hosts.len() {
            if self.hosts[i].column.is_some() {
                continue;
            }
            let (x, y) = self.place(i, &mut occupied, None)?;
            let Some(g) = self.hosts[i].group else {
                continue;
            };
            // Finish a group as one unit, so unrelated hosts can't
            // be inserted into holes in its bounding rectangle.
            let (mut right, mut top, mut bottom) = (x, y, y);
            for j in i + 1..self.hosts.len() {
                if self.hosts[j].group == Some(g) {
                    let (a, b) = self.place(j, &mut occupied, Some(x))?;
                    right = right.max(a);
                    top = top.min(b);
                    bottom = bottom.max(b);
                }
            }
            for col in &mut occupied[x..=right] {
                *col |= rows(top, bottom);
            }
        }
        let n = occupied.iter().rposition(|&v| v != 0)? + 1;
        let mut widths = vec![PITCH; n];
        for h in &self.hosts {
            let width = &mut widths[h.column?];
            *width = (*width).max(h.width() + 48);
        }
        let mut boundaries = Vec::with_capacity(n + 1);
        boundaries.push(128);
        for w in widths {
            boundaries.push(boundaries.last()? + w);
        }
        Some(boundaries)
    }

    pub(super) fn layout(&mut self) -> Option<(i32, i32, Vec<Box2>)> {
        let boundaries = self.columns()?;
        let mut areas = Vec::with_capacity(self.hosts.len());
        let mut bottom = self.nets.len().checked_sub(1)?;
        for h in &self.hosts {
            let row = h.addresses.first()?.0;
            bottom = bottom.max(row + 1);
            let col = h.column?;
            let (l, r) = (boundaries[col], boundaries[col + 1]);
            for &(i, _) in &h.addresses {
                let n = &mut self.nets[i];
                n.left = n.left.min(l);
                n.right = n.right.max(r);
                if i > row && h.addresses.len() > 2 {
                    n.hidden = false;
                }
            }
            let y = FIRST_TRUNK + 52 + ROW * row as i32;
            if let Some(g) = h.group {
                self.groups[g].include(l, r, y);
            }
            areas.push(Box2 {
                x: (l + r - h.width()) / 2,
                y,
                w: h.width(),
                h: 40,
            });
        }
        Some((
            boundaries.last()? + 24,
            FIRST_TRUNK + 52 + ROW * bottom as i32,
            areas,
        ))
    }
}

impl Group<'_> {
    fn include(&mut self, l: i32, r: i32, y: i32) {
        let (l, t, r, b) = (l + 18, y - 26, r - 18, y + 66);
        let a = self.area.get_or_insert(Box2 {
            x: l,
            y: t,
            w: r - l,
            h: b - t,
        });
        let x = l.min(a.x);
        let y = t.min(a.y);
        *a = Box2 {
            x,
            y,
            w: r.max(a.x + a.w) - x,
            h: b.max(a.y + a.h) - y,
        };
    }
}
