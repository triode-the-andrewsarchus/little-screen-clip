//! Recursively lay out sibling regions with the same ranks as ordinary
//! cards. Each region owns a clickable heading. Its children and the wires
//! between them remain separate hit targets.
use super::*;

#[derive(Default)]
struct Region {
    size: Vec2,
    heads: Vec<(usize, Rect)>,
    frames: Vec<(usize, Rect)>,
}

impl Region {
    fn translate_into(self, parent: &mut Self, delta: Vec2) {
        let shift = |(i, r): (usize, Rect)| (i, r.translate(delta));
        parent.heads.extend(self.heads.into_iter().map(shift));
        parent.frames.extend(self.frames.into_iter().map(shift));
    }

    fn enclose(self, i: usize, title: Vec2) -> Self {
        let width = self.size.x.max(title.x).max(172.) + 48.;
        let size = vec2(width, self.size.y + 88.);
        let mut area = Self {
            size,
            ..Default::default()
        };
        area.frames.push((i, Rect::from_min_size(Pos2::ZERO, size)));
        area.heads
            .push((i, Rect::from_min_size(Pos2::ZERO, vec2(width, 37.))));
        let x = (width - self.size.x) * 0.5;
        self.translate_into(&mut area, vec2(x, 62.));
        area
    }
}

struct Hierarchy<'a> {
    cards: &'a [Card],
    wires: &'a [Wire],
    parents: &'a [Option<usize>],
    top_down: bool,
}

impl Hierarchy<'_> {
    fn region(&self, owner: Option<usize>, vertical: &mut [bool]) -> Region {
        let mut children = Vec::new();
        let mut local = vec![None; self.cards.len()];
        for (i, &parent) in self.parents.iter().enumerate() {
            if parent != owner {
                continue;
            }
            let size = self.cards[i].size();
            let child = if self.parents.contains(&Some(i)) {
                self.region(Some(i), vertical).enclose(i, size)
            } else {
                Region {
                    size,
                    heads: vec![(i, Rect::from_min_size(Pos2::ZERO, size))],
                    ..Default::default()
                }
            };
            for &(j, _) in &child.heads {
                local[j] = Some(children.len());
            }
            children.push(child);
        }
        let (ids, wires): (Vec<_>, Vec<_>) = self
            .wires
            .iter()
            .enumerate()
            .filter_map(|(i, w)| {
                let a = local[w.from.node]?;
                let b = local[w.to.node]?;
                (a != b).then(|| (i, Wire::new(a, b, &w.label)))
            })
            .unzip();
        let sizes: Vec<_> = children.iter().map(|r| r.size).collect();
        let (boxes, bounds) = pack(&sizes, &wires, owner.is_some(), self.top_down, || {
            for i in ids {
                vertical[i] = true;
            }
        });
        let mut region = Region {
            size: bounds.size(),
            ..Default::default()
        };
        for (child, rect) in children.into_iter().zip(boxes) {
            child.translate_into(&mut region, rect.min - bounds.min);
        }
        region
    }
}

// Fold long chains down inside a group to use the available height.
// Only edges between siblings follow the local axis.
fn pack(
    sizes: &[Vec2],
    wires: &[Wire],
    nested: bool,
    top_down: bool,
    mark: impl FnOnce(),
) -> (Vec<Rect>, Rect) {
    let measure = |vertical| {
        let boxes = arrange::pack(sizes, wires, vertical);
        let bounds = boxes.iter().copied().fold(Rect::NOTHING, Rect::union);
        (boxes, bounds)
    };
    if top_down && !nested {
        mark();
        return measure(true);
    }
    let horizontal = measure(false);
    if nested
        && !top_down
        && !wires.is_empty()
        && wires.len() + 1 >= sizes.len()
        && horizontal.1.width() > 1.8 * horizontal.1.height()
    {
        let down = measure(true);
        if down.1.height() < horizontal.1.width() && down.1.width() < horizontal.1.width() {
            mark();
            return down;
        }
    }
    horizontal
}

fn routes(cards: &[Card], wires: &[Wire], boxes: &[Rect], vertical: &[bool]) -> Vec<Vec<Pos2>> {
    let mut paths = vec![Vec::new(); wires.len()];
    for down in [false, true] {
        let (ids, edges): (Vec<_>, Vec<_>) = wires
            .iter()
            .enumerate()
            .filter(|(i, _)| vertical[*i] == down)
            .map(|(i, w)| (i, w.clone()))
            .unzip();
        for (i, path) in ids
            .into_iter()
            .zip(arrange::paths(cards, boxes, &edges, down))
        {
            paths[i] = path;
        }
    }
    paths
}

impl Board {
    pub fn nested(
        cards: Vec<Card>,
        wires: Vec<Wire>,
        parents: &[Option<usize>],
        top_down: bool,
    ) -> Result<Self, String> {
        if cards.len() != parents.len() || cards.len() > 64 {
            return Err("The canvas supports up to 64 elements.".into());
        }
        if parents.iter().all(Option::is_none) {
            return Ok(Self::new(cards, wires, top_down));
        }
        let mut vertical = vec![false; wires.len()];
        let region = Hierarchy {
            cards: &cards,
            wires: &wires,
            parents,
            top_down,
        }
        .region(None, &mut vertical);
        if region.heads.len() != cards.len() {
            return Err("Check containment for a cycle or missing parent.".into());
        }
        let mut boxes = vec![Rect::NOTHING; cards.len()];
        for (i, rect) in region.heads {
            boxes[i] = rect;
        }
        let paths = routes(&cards, &wires, &boxes, &vertical);
        let mut result = Self::placed(cards, wires, boxes, paths);
        result.groups = region.frames;
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nested_regions_keep_outer_links_in_order_and_have_clickable_headers() {
        let cards = ["Team", "App", "API", "Worker", "Database", "User"].map(Card::new);
        let wires = vec![
            Wire::new(5, 2, "Calls"),
            Wire::new(2, 3, "sends"),
            Wire::new(3, 4, "writes"),
        ];
        let owners = [None, Some(0), Some(1), Some(1), None, None];
        let board = Board::nested(cards.into(), wires, &owners, false).unwrap();
        assert!(board.boxes[5].right() < board.boxes[0].left());
        assert!(board.boxes[0].right() < board.boxes[4].left());
        for (i, r) in board.boxes.iter().enumerate() {
            assert_eq!(board.pick(r.center(), 1.), Some(Pick::from(i)));
            assert!(board.boxes[..i].iter().all(|other| !other.intersects(*r)));
        }
        let outer = board.groups[0].1;
        assert!(outer.contains_rect(board.groups[1].1));
        assert!(!outer.intersects(board.boxes[4]));
    }
}
