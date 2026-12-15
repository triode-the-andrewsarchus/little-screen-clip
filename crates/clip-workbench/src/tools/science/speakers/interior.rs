//! Interior panels span the inner width of the cabinet. Their endpoints
//! use fractions of the usable depth at each height, so edits survive
//! resizing, including the implicit depth solve in target-volume mode.
mod drawing;
mod editor;
pub(super) use editor::Editor;
mod routing;
mod search;

use super::{
    Geometry, Project,
    design::{Brace, Shape},
    geometry::Opening,
};
use nalgebra::Vector2;
use serde::{Deserialize, Serialize};

pub type V = Vector2<f64>; // depth from front, height from top, in millimetres
const MAX: usize = 8;
#[derive(Default, Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Divider {
    ends: [[f64; 2]; 2],
    gap: f64,
}
#[derive(Default, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Material {
    #[default]
    Bare,
    Polyester,
    Foam,
    Mineral,
}
impl Material {
    pub fn resistivity(self) -> Option<f64> {
        match self {
            Self::Bare => None,
            Self::Polyester => Some(6000.),
            Self::Foam => Some(12000.),
            Self::Mineral => Some(25000.),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lining {
    pub material: Material,
    pub thickness: f64,
    pub coverage: f64,
    pub walls: [bool; 6], // left, right, top, bottom, front, rear
}
impl Default for Lining {
    fn default() -> Self {
        Self {
            material: Material::Bare,
            thickness: 25.,
            coverage: 0.8,
            walls: [true, true, true, true, false, true],
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Interior {
    panels: [Divider; MAX],
    count: usize,
    pub bends: usize,
    pub turn: f64,
    pub rise: f64,
    pub lining: Lining,
}
impl Default for Interior {
    fn default() -> Self {
        Self {
            panels: [Divider::default(); MAX],
            count: 0,
            bends: 0,
            turn: 200.,
            rise: 140.,
            lining: Lining::default(),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    pub a: V,
    pub b: V,
}
impl Segment {
    pub fn length(self) -> f64 {
        (self.b - self.a).norm()
    }
    pub fn normal(self) -> V {
        let d = self.b - self.a;
        V::new(-d.y, d.x) / d.norm().max(1e-9)
    }
    pub fn distance(self, p: V) -> f64 {
        let d = self.b - self.a;
        let t = ((p - self.a).dot(&d) / d.norm_squared().max(1e-10)).clamp(0., 1.);
        (p - self.a - d * t).norm()
    }
    pub fn crosses(self, a: V, b: V) -> bool {
        let d = self.b - self.a;
        let ray = b - a;
        let denom = d.perp(&ray);
        if denom.abs() < 1e-10 {
            return false;
        }
        let along = (a - self.a).perp(&ray) / denom;
        let hit = (a - self.a).perp(&d) / denom;
        (0.0..=1.).contains(&along) && hit > 0. && hit <= 1.
    }
    // Separating axes for two full-width boards in side section. A butt
    // joint can touch another board without its long faces overlapping.
    fn overlaps(self, other: Self, thickness: f64) -> bool {
        let delta = (self.a + self.b - other.a - other.b) * 0.5;
        let extent = |line: Self, axis: V| {
            ((line.b - line.a).dot(&axis).abs() + thickness * line.normal().dot(&axis).abs()) * 0.5
        };
        [self, other].into_iter().all(|line| {
            let n = line.normal();
            [n, V::new(n.y, -n.x)].into_iter().all(|axis| {
                delta.dot(&axis).abs() + 1e-6 < extent(self, axis) + extent(other, axis)
            })
        })
    }
    fn separation(self, other: Self) -> f64 {
        if self.crosses(other.a, other.b) {
            return 0.;
        }
        self.distance(other.a)
            .min(self.distance(other.b))
            .min(other.distance(self.a))
            .min(other.distance(self.b))
    }
}
#[derive(Clone, Copy)]
struct Section {
    shape: Shape,
    height: f64,
    wall: f64,
    depth: f64,
}
impl Section {
    fn end(self, y: f64) -> f64 {
        self.depth - self.shape.inset(self.height, y, self.wall)
    }
    fn point(self, [z, y]: [f64; 2]) -> V {
        let y = self.wall + y * (self.height - 2. * self.wall);
        V::new(self.wall + z * (self.end(y) - self.wall), y)
    }
    fn fraction(self, p: V) -> [f64; 2] {
        let y = p.y.clamp(self.wall, self.height - self.wall);
        [
            ((p.x - self.wall) / (self.end(y) - self.wall).max(0.001)).clamp(0., 1.),
            (y - self.wall) / (self.height - 2. * self.wall),
        ]
    }
}
impl Divider {
    fn full(self, section: Section) -> Segment {
        let [a, b] = self.ends.map(|p| section.point(p));
        Segment { a, b }
    }
    fn parts(self, section: Section) -> impl Iterator<Item = Segment> {
        let line = self.full(section);
        let v = (line.b - line.a) * ((1. - self.gap) * 0.5);
        let half = self.gap > 0.;
        [
            if half {
                Segment {
                    a: line.a,
                    b: line.a + v,
                }
            } else {
                line
            },
            Segment {
                a: line.b - v,
                b: line.b,
            },
        ]
        .into_iter()
        .take(1 + usize::from(half))
    }
}
impl Interior {
    pub fn validate(&self) -> Result<(), String> {
        let l = self.lining;
        let invalid = |p: &Divider| {
            p.ends.iter().flatten().any(|v| !(0.0..=1.).contains(v))
                || !(0.0..=0.9).contains(&p.gap)
        };
        if self.count > MAX
            || self.bends > 2
            || self.panels.iter().any(invalid)
            || !(1.0..=10000.).contains(&self.turn)
            || !(1.0..=10000.).contains(&self.rise)
            || !(1.0..=150.).contains(&l.thickness)
            || !(0.0..=1.).contains(&l.coverage)
        {
            return Err("Check panel positions, vent bends and lining values.".into());
        }
        Ok(())
    }
    fn pieces(&self, section: Section) -> impl Iterator<Item = Segment> + '_ {
        self.panels[..self.count]
            .iter()
            .flat_map(move |p| p.parts(section))
    }
    fn push(&mut self, a: [f64; 2], b: [f64; 2], gap: f64) {
        if self.count < MAX {
            self.panels[self.count] = Divider { ends: [a, b], gap };
            self.count += 1;
        }
    }
}

fn width_at(shape: Shape, w: f64, h: f64, t: f64, y: f64) -> f64 {
    if shape != Shape::Hexagon {
        return w - 2. * t;
    }
    let dy = (y - h / 2.).abs();
    let cos = super::cabinet::COS30;
    if h > w {
        (w - 2. * t).min(4. * (w / 2. - t - cos * dy)).max(0.)
    } else {
        (h - 2. * t - dy).max(0.) / cos
    }
}
impl Project {
    fn section(&self, depth: f64) -> Section {
        Section {
            shape: self.shape,
            height: self.height,
            wall: self.wall,
            depth,
        }
    }
    fn internal_volume(&self, depth: f64) -> f64 {
        self.interior
            .pieces(self.section(depth))
            .map(|line| {
                let widths = (0..16)
                    .map(|i| {
                        let y = line.a.y + (line.b.y - line.a.y) * (i as f64 + 0.5) / 16.;
                        width_at(self.shape, self.width, self.height, self.wall, y)
                    })
                    .sum::<f64>()
                    / 16.;
                widths * self.wall * line.length() * 1e-6
            })
            .sum()
    }
    pub fn resolve_air(
        &self,
        area: f64,
        lost: f64,
        solids: f64,
    ) -> Result<(f64, f64), &'static str> {
        if self.fixed {
            return Ok(((self.depth - lost) * area, self.internal_volume(self.depth)));
        }
        let target = self.net + solids;
        if self.interior.count == 0 {
            return Ok((target, 0.));
        }
        let mut gross = target;
        for _ in 0..64 {
            let panels = self.internal_volume(lost + gross / area);
            if (target + panels - gross).abs() < 1e-8 {
                return Ok((target + panels, panels));
            }
            gross = target + panels;
        }
        Err("Panels occupy too much space. Reduce panel thickness or clear the interior.")
    }
}

impl Geometry {
    fn section(&self) -> Section {
        Section {
            shape: self.shape,
            height: self.height,
            wall: self.wall,
            depth: self.depth,
        }
    }
    pub fn panel_span(&self, y: f64) -> f64 {
        width_at(self.shape, self.width, self.height, self.wall, y)
    }
    pub fn boards(&self) -> impl Iterator<Item = Segment> + '_ {
        self.interior.pieces(self.section())
    }
    pub fn blank_width(&self, s: Segment) -> f64 {
        self.panel_span((self.height / 2.).clamp(s.a.y.min(s.b.y), s.a.y.max(s.b.y)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Layout {
    Open,
    Deflector,
    Partition,
    Dual,
    Maze,
    Line,
}
impl Layout {
    const ALL: [(Self, &'static str); 6] = [
        (Self::Open, "Open"),
        (Self::Deflector, "Deflector"),
        (Self::Partition, "Partition"),
        (Self::Dual, "Dual chamber"),
        (Self::Maze, "Labyrinth"),
        (Self::Line, "Transmission line"),
    ];
    fn install(self, p: &mut Project, folds: usize, opening: f64) {
        let mut inside = Interior {
            lining: p.interior.lining,
            ..Default::default()
        };
        match self {
            Self::Open => {}
            Self::Deflector => inside.push([0.57, 0.], [0.94, 0.42], 0.),
            Self::Partition => inside.push([0.52, 0.], [0.52, 0.64], 0.),
            Self::Dual => inside.push([0.78, 0.], [0.78, 1.], opening),
            Self::Maze | Self::Line => {
                if self == Self::Line {
                    // A short, broad outlet terminates the last passage.
                    // Preserve the outside dimensions, not Helmholtz tuning.
                    let depth = p.size().map_or(p.depth, |s| s.depth).clamp(5., 10000.);
                    p.fixed = true;
                    p.depth = depth;
                    p.vented = true;
                    p.vent.slot = true;
                    p.vent.count = 1;
                    p.vent.width = ((p.width - 4. * p.wall) * 0.80).clamp(5., 3000.);
                    p.vent.height = ((p.height - 2. * p.wall) * 0.11).clamp(2., 1500.);
                    p.length = p.wall + 6.;
                    p.offsets[super::MAX_DRIVERS] = [0.; 2];
                }
                let h = (p.height - 2. * p.wall).max(1.);
                let band = if p.vented {
                    p.vent.outside(p.wall)[1] + 20.
                } else {
                    h * 0.25
                };
                let shelf = (1. - (band + 0.4 * p.wall) / h).clamp(0.25, 0.85);
                inside.push([0., shelf], [1. - opening * 0.55, shelf], 0.);
                let start = (p.driver.depth
                    / (p.size().map_or(p.depth, |s| s.depth) - 2. * p.wall).max(1.)
                    + 0.05)
                    .clamp(0.3, 0.63);
                let n = folds.clamp(1, 3) * 2;
                let joint = shelf - p.wall * 0.5 / h;
                for i in 0..n {
                    let z = start + (0.88 - start) * i as f64 / n as f64;
                    let (a, b) = if i % 2 == 0 {
                        (0., joint - opening)
                    } else {
                        (opening, joint)
                    };
                    inside.push([z, a], [z, b.max(a + 0.01)], 0.);
                }
            }
        }
        if self != Self::Open {
            p.brace = Brace::None;
        }
        p.interior = inside;
    }
}

#[cfg(test)]
mod tests {
    use super::super::Model;
    use super::*;
    #[test]
    fn presets_validate_and_resolve_different_air_paths() {
        let mut first_modes = vec![];
        for (option, label) in Layout::ALL {
            let mut p = Project::default();
            option.install(&mut p, 1, 0.22);
            let size = p.size().unwrap();
            let g = Geometry::new(&p, size);
            assert!(g.faults(&p).is_empty(), "{label}: {:?}", g.faults(&p));
            assert_eq!(
                p,
                Project::read(&serde_json::to_string_pretty(&p).unwrap()).unwrap()
            );
            let c = Model::new(&p, size)
                .unwrap()
                .spatial(&p, &g, 0., 15., &false.into())
                .unwrap_or_else(|e| panic!("{label} {e}"));
            assert!(c.points.iter().all(|s| s.db.is_finite()));
            first_modes.push(c.modes[0]);
            if option != Layout::Open {
                assert!(size.panels > 0.);
                assert!(g.stock_csv().contains("Interior blank"));
                assert!(g.svg().contains("Interior side layout"));
            }
            if !p.fixed {
                assert!((size.net - p.net).abs() < 1e-6);
            }
        }
        assert!(first_modes[5] < first_modes[0] * 0.7);
    }
}

#[cfg(test)]
mod checks {
    use super::super::{Curve, Model};
    use super::*;
    fn solve(p: &Project) -> Result<Curve, String> {
        let size = p.size()?;
        Model::new(p, size)?.spatial(p, &Geometry::new(p, size), 0., 15., &false.into())
    }
    #[test]
    fn closed_partition_warns_and_center_gap_reconnects_chambers() {
        let mut p = Project::default();
        Layout::Dual.install(&mut p, 1, 0.);
        assert!(matches!(solve(&p),Err(msg) if msg.contains("Isolated")));
        p.interior.panels[0].gap = 0.22;
        assert!(solve(&p).is_ok());
        p.interior.count = MAX + 1;
        assert!(Project::read(&serde_json::to_string(&p).unwrap()).is_err());
    }
    #[test]
    fn every_fold_count_keeps_a_connected_path_in_the_default_cabinet() {
        for layout in [Layout::Maze, Layout::Line] {
            for folds in [2, 3] {
                let mut p = Project::default();
                layout.install(&mut p, folds, 0.22);
                let curve = solve(&p).unwrap_or_else(|e| panic!("{folds} fold pairs: {e}"));
                assert!(curve.points.iter().all(|s| s.db.is_finite()));
            }
        }
    }
    #[test]
    fn board_edges_can_touch_but_parallel_stock_cannot_intersect() {
        let s = Segment {
            a: V::new(0., 0.),
            b: V::new(100., 0.),
        };
        let vertical = Segment {
            a: V::new(50., 9.),
            b: V::new(50., 100.),
        };
        assert!(!s.overlaps(vertical, 18.));
        let offset = V::new(0., 14.);
        assert!(s.overlaps(
            Segment {
                a: s.a + offset,
                b: s.b + offset
            },
            18.
        ));
    }
    #[test]
    fn treatment_changes_response_only_on_covered_walls() {
        let mut p = Project::default();
        Layout::Maze.install(&mut p, 1, 0.22);
        let bare = solve(&p).unwrap();
        p.interior.lining.material = Material::Foam;
        p.interior.lining.thickness = 50.;
        let treated = solve(&p).unwrap();
        p.interior.lining.walls = [false; 6];
        let off = solve(&p).unwrap();
        assert!(
            bare.points
                .iter()
                .zip(&treated.points)
                .any(|(a, b)| (a.db - b.db).abs() > 0.01)
        );
        assert!(
            bare.points
                .iter()
                .zip(&off.points)
                .all(|(a, b)| (a.db - b.db).abs() < 1e-8)
        );
    }
}
