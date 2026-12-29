use super::*;

// Normalize every connection to left-to-right before reserving tracks.
// Shared terminals fan out and incoming legs avoid occupied outgoing rows.
#[derive(Clone, Copy)]
pub(super) struct Path {
    left: Pos2,
    right: Pos2,
    same: bool,
    reverse: bool,
}
impl Path {
    pub(super) fn new(a: Pos2, z: Pos2) -> Self {
        let reverse = a.x > z.x;
        let (mut left, mut right) = if reverse { (z, a) } else { (a, z) };
        let same = right.x - left.x < WIDTH + 32.;
        left.x += WIDTH / 2.;
        right.x += if same { WIDTH / 2. } else { -WIDTH / 2. };
        Self {
            left,
            right,
            same,
            reverse,
        }
    }
    /// Two approach points keep a straight lead between a terminal and the
    /// nearest bend. Same-side links leave and enter on the right.
    pub(super) fn tips(&self) -> [Pos2; 2] {
        [
            self.left + vec2(16., 0.),
            self.right + vec2(if self.same { 16. } else { -16. }, 0.),
        ]
    }
    fn long(&self) -> bool {
        !self.same && self.right.x - self.left.x > WIDTH + 80.
    }
    fn gap(&self) -> (i32, i32) {
        (self.left.x.round() as i32, self.right.x.round() as i32)
    }
}
#[derive(Default)]
struct Slots {
    count: usize,
    next: usize,
}
impl Slots {
    fn take(&mut self, step: f32, extent: f32) -> f32 {
        let n = self.count.saturating_sub(1) as f32;
        let offset = (self.next as f32 - n / 2.) * step.min(extent / n.max(1.));
        self.next += 1;
        offset
    }
}
fn point(p: Pos2) -> (i32, i32) {
    (p.x.round() as i32, p.y.round() as i32)
}
#[derive(Default)]
pub(super) struct Channels {
    paths: Vec<Path>,
    gaps: HashMap<(i32, i32), Slots>,
    terminals: HashMap<(i32, i32), Slots>,
    vertical: HashMap<i32, Slots>,
    bypass: usize,
}
impl Channels {
    pub(super) fn reserve(&mut self, path: Path) {
        self.paths.push(path);
        for terminal in [path.left, path.right] {
            self.terminals.entry(point(terminal)).or_default().count += 1;
        }
        let (a, z) = path.gap();
        if path.long() {
            for x in [a, z] {
                self.vertical.entry(x).or_default().count += 1;
            }
        } else {
            self.gaps.entry((a, z)).or_default().count += 1;
        }
    }
    pub(super) fn route(mut self, blocks: &[Block], traces: &mut [Trace], bounds: Rect) {
        let mut paths = std::mem::take(&mut self.paths);
        // Neighbor order matters when several legs share a splice. Spread
        // them across a single row even if the links used opposite directions.
        let mut ends: Vec<_> = paths
            .iter()
            .enumerate()
            .flat_map(|(i, p)| [(p.right.y, i, false), (p.left.y, i, true)])
            .collect();
        ends.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, i, right) in ends {
            let p = &mut paths[i];
            let pt = if right { &mut p.right } else { &mut p.left };
            pt.y += self.terminals.get_mut(&point(*pt)).unwrap().take(11., 18.);
        }
        let mut grid = tracks::Grid::new(blocks, &paths);
        let mut order = (0..paths.len()).collect::<Vec<_>>();
        order.sort_by_key(|&i| {
            let p = paths[i];
            let dy = (p.left.y - p.right.y).abs();
            (p.long(), p.same, (dy * 4.) as u32)
        });
        for i in order {
            let p = paths[i];
            let mut route = if let Some(via) = grid.as_mut().and_then(|g| g.route(p.tips())) {
                let mut points = vec![p.left];
                points.extend(via);
                points.push(p.right);
                points
            } else {
                self.lanes(p, bounds.top())
            };
            if p.reverse {
                route.reverse();
            }
            route.dedup();
            traces[i].points = route;
        }
    }

    // Bounded linear layout for dense diagrams that exceed the search budget.
    fn lanes(&mut self, path: Path, top: f32) -> Vec<Pos2> {
        let (a, z) = path.gap();
        let (l, r) = (path.left, path.right);
        if path.long() {
            let x = l.x + 20. + self.vertical.get_mut(&a).unwrap().take(10., 20.);
            let w = r.x - 20. - self.vertical.get_mut(&z).unwrap().take(10., 20.);
            let y = top - 18. - self.bypass as f32 * 11.;
            self.bypass += 1;
            vec![l, pos2(x, l.y), pos2(x, y), pos2(w, y), pos2(w, r.y), r]
        } else {
            let gap = self.gaps.get_mut(&(a, z)).unwrap();
            let space = (r.x - l.x - 68.).max(4.);
            let x = if path.same {
                r.x + 19. + gap.next as f32 * 10.
            } else {
                (l.x + r.x) * 0.5 + gap.take(18., space)
            };
            if path.same {
                gap.next += 1;
            }
            if !path.same && (l.y - r.y).abs() > 1. && self.terminals.contains_key(&(a, point(r).1))
            {
                let y = r.y + 9.;
                vec![
                    l,
                    pos2(x, l.y),
                    pos2(x, y),
                    pos2(r.x - 8., y),
                    pos2(r.x - 8., r.y),
                    r,
                ]
            } else {
                vec![l, pos2(x, l.y), pos2(x, r.y), r]
            }
        }
    }
}
