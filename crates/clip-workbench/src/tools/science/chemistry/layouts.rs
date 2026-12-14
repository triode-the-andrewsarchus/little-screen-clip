//! Coordinates in table units. Curved cells are strips between two sampled
//! contour lines, so their paint and pointer targets have identical edges.
mod hex;
mod loops;
mod spiral;
use super::{LazyLock, cell};
use egui::{Pos2, Rect, Vec2, pos2, vec2};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Layout {
    #[default]
    Grid,
    Spiral,
    Loops,
    Hex,
}
impl Layout {
    pub(super) const ALL: [(Self, &'static str, &'static str); 4] = [
        (
            Self::Grid,
            "Grid",
            "Groups and periods with two detached rows",
        ),
        (
            Self::Spiral,
            "Benfey spiral",
            "Follow periods around hydrogen and into the two extensions",
        ),
        (
            Self::Loops,
            "Hyde loops",
            "Silicon at the waist, with the f-block in the upper loop",
        ),
        (
            Self::Hex,
            "Moran hexagons",
            "Follow the atomic numbers out from hydrogen. Families form spokes.",
        ),
    ];
    pub(super) fn map(self) -> &'static Map {
        static GRID: LazyLock<Map> = LazyLock::new(|| Map::build(grid));
        static SPIRAL: LazyLock<Map> = LazyLock::new(|| Map::build(spiral::create));
        static LOOPS: LazyLock<Map> = LazyLock::new(|| Map::build(loops::create));
        static HEX: LazyLock<Map> = LazyLock::new(|| Map::build(hex::create));
        match self {
            Self::Grid => &GRID,
            Self::Spiral => &SPIRAL,
            Self::Loops => &LOOPS,
            Self::Hex => &HEX,
        }
    }
}

pub(super) struct Map {
    pub tiles: Vec<Tile>,
    pub routes: Vec<Vec<Pos2>>,
    pub guides: Vec<(Pos2, String)>,
    pub bounds: Rect,
}
impl Map {
    fn build(add: fn(&mut Map)) -> Self {
        let mut map = Self {
            tiles: Vec::with_capacity(118),
            guides: vec![],
            routes: vec![],
            bounds: Rect::NOTHING,
        };
        add(&mut map);
        map.tiles.sort_by_key(|tile| tile.z);
        for t in &map.tiles {
            map.bounds = map.bounds.union(t.rect);
        }
        for (p, _) in &map.guides {
            map.bounds.extend_with(*p);
        }
        map
    }
    fn guide(&mut self, p: Pos2, text: impl ToString) {
        self.guides.push((p, text.to_string()));
    }
    fn polygon(&mut self, z: usize, outline: Vec<Pos2>, center: Pos2) {
        let n = outline.len() as u32;
        let triangles = (1..n - 1).flat_map(|i| [0, i, i + 1]).collect();
        self.tiles.push(Tile::new(z, outline, center, triangles));
    }
    fn strip(&mut self, z: usize, steps: usize, f: impl Fn(f32) -> [Pos2; 2]) {
        let edges = (0..=steps)
            .map(|i| f(i as f32 / steps as f32))
            .collect::<Vec<_>>();
        let n = (2 * edges.len() - 1) as u32;
        let outline = edges
            .iter()
            .map(|e| e[0])
            .chain(edges.iter().rev().map(|e| e[1]))
            .collect();
        let triangles = (0..steps as u32)
            .flat_map(|i| [i, i + 1, n - i - 1, i, n - i - 1, n - i])
            .collect();
        let [a, b] = f(0.5);
        self.tiles
            .push(Tile::new(z, outline, a.lerp(b, 0.5), triangles));
    }
    fn sector(&mut self, z: usize, center: Pos2, r: f32, from: f32, to: f32) {
        self.strip(z, 14, |u| {
            let d = radial(egui::lerp(from..=to, u));
            [center + d * r, center + d * (r + 1.)]
        });
    }
    fn core(&mut self, center: Pos2, radius: f32) {
        for (z, angle) in [(1, 90.), (2, -90.)] {
            let outline = (0..=32)
                .map(|i| center + radial(angle + 180. * i as f32 / 32.) * radius)
                .collect();
            self.polygon(
                z,
                outline,
                center + vec2(if z == 1 { -0.42 } else { 0.42 } * radius, 0.),
            );
        }
    }
}
fn radial(deg: f32) -> Vec2 {
    Vec2::angled(deg.to_radians())
}
pub(super) struct Tile {
    pub z: usize,
    pub outline: Vec<Pos2>,
    pub center: Pos2,
    pub rect: Rect,
    pub triangles: Vec<u32>,
    /// Estimate a 4:3 text box by sampling corners, sides and center.
    pub room: f32,
}
impl Tile {
    fn new(z: usize, outline: Vec<Pos2>, center: Pos2, triangles: Vec<u32>) -> Self {
        let rect = Rect::from_points(&outline);
        let mut t = Self {
            z,
            outline,
            center,
            rect,
            triangles,
            room: 0.,
        };
        let mut hi = rect.width().min(rect.height() * 4. / 3.);
        for _ in 0..10 {
            let w = 0.5 * (hi + t.room);
            let fits = [-1., 0., 1.].iter().all(|x| {
                [-1., 0., 1.]
                    .iter()
                    .all(|y| t.contains(center + vec2(x * w * 0.5, y * w * 0.375)))
            });
            if fits {
                t.room = w;
            } else {
                hi = w;
            }
        }
        t
    }
    pub fn contains(&self, p: Pos2) -> bool {
        if !self.rect.contains(p) {
            return false;
        }
        let mut inside = false;
        let mut prev = self.outline[self.outline.len() - 1];
        for &next in &self.outline {
            if (prev.y > p.y) != (next.y > p.y)
                && p.x < (next.x - prev.x) * (p.y - prev.y) / (next.y - prev.y) + prev.x
            {
                inside = !inside;
            }
            prev = next;
        }
        inside
    }
}
fn grid(m: &mut Map) {
    let place = |g: usize, p: usize| pos2(g as f32, p as f32 + if p > 7 { 0.35 } else { 0. });
    for g in 1..=18 {
        m.guide(pos2(g as f32, 0.24), g);
    }
    for p in 1..=7 {
        m.guide(pos2(0.24, p as f32), p);
    }
    for (p, label) in [(6, "57–71"), (7, "89–103")] {
        m.guide(place(3, p), label);
    }
    for z in 1..=118 {
        let (g, p) = cell(z);
        let c = place(g, p);
        let rect = Rect::from_center_size(c, Vec2::splat(0.98));
        m.polygon(
            z,
            vec![
                rect.left_top(),
                rect.right_top(),
                rect.right_bottom(),
                rect.left_bottom(),
            ],
            c,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn each_element_has_a_unique_clickable_cell() {
        for (layout, _, _) in Layout::ALL {
            let map = layout.map();
            assert_eq!(map.tiles.len(), 118);
            for (i, t) in map.tiles.iter().enumerate() {
                assert_eq!(i + 1, t.z);
                assert!(t.room > 0.5, "{layout:?} {} {}", t.z, t.room);
                let at = map
                    .tiles
                    .iter()
                    .filter(|v| v.contains(t.center))
                    .map(|v| v.z)
                    .collect::<Vec<_>>();
                assert_eq!(at, [t.z], "{layout:?}");
            }
        }
    }
    #[test]
    fn triangles_do_not_intrude_into_other_cells() {
        for (layout, _, _) in Layout::ALL {
            let map = layout.map();
            for t in &map.tiles {
                for tri in t.triangles.as_chunks::<3>().0 {
                    let point = tri
                        .iter()
                        .map(|&i| t.outline[i as usize].to_vec2())
                        .fold(Vec2::ZERO, |a, b| a + b)
                        / 3.;
                    let p = point.to_pos2();
                    assert!(t.contains(p), "{layout:?} {} at {p:?}", t.z);
                    if let Some(over) = map.tiles.iter().find(|v| v.z != t.z && v.contains(p)) {
                        panic!("{layout:?} {} overlaps {} at {p:?}", t.z, over.z);
                    }
                }
            }
        }
    }

    #[test]
    fn hex_walk_bridges_every_gap_between_atomic_numbers() {
        let map = Layout::Hex.map();
        for pair in map.tiles.windows(2) {
            let a = pair[0].center;
            let b = pair[1].center;
            let connected = map
                .routes
                .iter()
                .any(|route| route.first() == Some(&a) && route.last() == Some(&b));
            assert!(
                a.distance(b) < 1.01 || connected,
                "Missing bridge after {}",
                pair[0].z
            );
        }
    }
}
