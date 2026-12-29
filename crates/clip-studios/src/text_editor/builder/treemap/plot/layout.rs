//! Keep a divider attached to the same consecutive branches throughout a
//! drag. The original amounts choose the partition, live amounts its split.
use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) struct Tile {
    pub id: usize,
    pub rect: Rect,
    pub expanded: bool,
}

#[derive(Clone, Debug)]
pub(in super::super) struct Divider {
    left: Range<usize>,
    right: Range<usize>,
    pub(super) line: Rect,
    pub(super) vertical: bool,
    length: f32,
    pub(in super::super) total: u64,
    pub(super) initial: u64,
}

impl Divider {
    pub(in super::super) fn sides(&self, amount: u64) -> [(Range<usize>, u64, u64); 2] {
        [
            (self.left.clone(), self.initial, amount),
            (
                self.right.clone(),
                self.total - self.initial,
                self.total - amount,
            ),
        ]
    }

    pub(super) fn same_boundary(&self, other: &Self) -> bool {
        self.left == other.left && self.right == other.right
    }

    pub(super) fn target(&self, delta: Vec2, fine: bool) -> u64 {
        let shift = if self.vertical { delta.x } else { delta.y };
        if shift.abs() < 0.5 {
            return self.initial;
        }
        let step = weights::step(self.total, fine);
        let change = (f64::from(shift / self.length) * self.total as f64 / step as f64).round();
        let snap = (change * step as f64) as i64;
        let inset =
            ((16. / self.length) as f64 * self.total as f64 / step as f64).ceil() as u64 * step;
        let min = inset.min(self.initial);
        let max = (self.total - inset).max(self.initial);
        self.initial.saturating_add_signed(snap).clamp(min, max)
    }

    pub(super) fn preview(&self, doc: &Document, amount: u64) -> Vec<u64> {
        let mut out = doc.weights.clone();
        for (range, _, target) in self.sides(amount) {
            doc.distribute(&mut out, range, target);
        }
        // The two replacement amounts sum exactly to the old total.
        doc.total(&mut out).expect("a divider conserves its total");
        out
    }
}

#[derive(Default)]
pub(super) struct Layout {
    pub tiles: Vec<Tile>,
    pub cuts: Vec<Divider>,
}

impl Layout {
    pub(super) fn pack(tree: &Treemap, r: Rect) -> Self {
        let mut layout = Self::default();
        layout.group(tree, tree.cursor.root, r.shrink(1.));
        layout
    }

    fn group(&mut self, tree: &Treemap, id: usize, rect: Rect) {
        let entries = tree.doc.nodes[id]
            .children
            .iter()
            .copied()
            .filter(|&i| tree.doc.weights[i] > 0)
            .collect::<Vec<_>>();
        self.fill(tree, &entries, rect, tree.weights()[id]);
    }

    fn tile(&mut self, tree: &Treemap, id: usize, rect: Rect) {
        let rect = rect.shrink(3.);
        if !rect.is_positive() {
            return;
        }
        let node = &tree.doc.nodes[id];
        let expanded = node.group()
            && rect.width() >= 84.
            && rect.height() >= 86.
            && node.depth - tree.doc.nodes[tree.cursor.root].depth <= 3;
        self.tiles.push(Tile { id, rect, expanded });
        if expanded {
            let mut inner = rect.shrink(3.);
            inner.min.y += 24.;
            self.group(tree, id, inner);
        }
    }

    fn fill(&mut self, tree: &Treemap, ids: &[usize], r: Rect, total: u64) {
        if total == 0 || r.width() <= 6. || r.height() <= 6. || ids.is_empty() {
            return;
        }
        if ids.len() == 1 {
            return self.tile(tree, ids[0], r);
        }
        let (at, initial, old_total) = partition(ids, &tree.doc.weights);
        let (a, b) = ids.split_at(at);
        let amount = a.iter().map(|&i| tree.weights()[i]).sum::<u64>();
        let fraction = (amount as f64 / total as f64) as f32;
        let vertical = r.width() >= r.height();
        let (first, second, line, length) = if vertical {
            let (first, second) = r.split_left_right_at_fraction(fraction);
            let line = Rect::from_center_size(first.right_center(), vec2(8., r.height()));
            (first, second, line, r.width())
        } else {
            let (first, second) = r.split_top_bottom_at_fraction(fraction);
            let line = Rect::from_center_size(first.center_bottom(), vec2(r.width(), 8.));
            (first, second, line, r.height())
        };
        if r.width().min(r.height()) > 37. && r.contains_rect(line) {
            let end = tree.doc.nodes[*ids.last().unwrap()].end;
            self.cuts.push(Divider {
                left: a[0]..b[0],
                right: b[0]..end,
                line,
                vertical,
                length,
                initial,
                total: old_total,
            });
        }
        self.fill(tree, a, first, amount);
        self.fill(tree, b, second, total - amount);
    }

    pub(super) fn list(tree: &Treemap, r: Rect) -> Self {
        let root = tree.cursor.root;
        let tiles = tree
            .doc
            .descendants(root)
            .skip(1)
            .enumerate()
            .map(|(k, id)| {
                let top = r.top() + k as f32 * ROW;
                let rect = Rect::from_min_size(pos2(r.left(), top), vec2(r.width(), ROW - 3.));
                Tile {
                    id,
                    rect,
                    expanded: false,
                }
            })
            .collect();
        Self {
            tiles,
            cuts: Vec::new(),
        }
    }

    pub(super) fn at(&self, pos: Pos2) -> Option<usize> {
        self.tiles
            .iter()
            .rev()
            .find(|t| t.rect.contains(pos))
            .map(|t| t.id)
    }

    pub(super) fn hit(&self, pos: Pos2) -> Option<Hit> {
        self.cuts
            .iter()
            .position(|c| c.line.contains(pos))
            .map(Hit::Cut)
            .or_else(|| self.at(pos).map(Hit::Item))
    }
}

// Select the break closest to half the weight in authored order.
fn partition(ids: &[usize], weights: &[u64]) -> (usize, u64, u64) {
    let sum = ids.iter().map(|&i| weights[i]).sum::<u64>();
    let mut prefix = 0;
    let mut best = (1, weights[ids[0]], sum);
    for (i, &id) in ids[..ids.len() - 1].iter().enumerate() {
        prefix += weights[id];
        if (2 * prefix).abs_diff(sum) < (2 * best.1).abs_diff(sum) {
            best = (i + 1, prefix, sum);
        }
        if 2 * prefix >= sum {
            break;
        }
    }
    best
}
