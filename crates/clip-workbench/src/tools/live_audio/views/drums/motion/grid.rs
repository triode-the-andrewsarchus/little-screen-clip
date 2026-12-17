//! Clip the resting wire grid in plate coordinates. Reuse the intersections
//! and the edge interpolation weights while the plate is moving.
use super::*;
use metalwork::{Bore, Cut, Cutter, Pt, Sheet};

type Node = (Pos2, Color32);

#[derive(Default)]
pub(super) struct Grid {
    pattern: Option<(usize, u64)>,
    pub relief: Vec<f32>,
    wires: Vec<Wire>,
    bores: Vec<Vec<Sample>>,
}

struct Wire {
    a: usize,
    b: usize,
    start: f32,
    end: f32,
}

pub(super) struct Sample {
    inner: usize,
    next: usize,
    angular: f32,
    radial: f32,
}

impl Sample {
    fn from_point(pt: Pt) -> Self {
        Self::at(pt.norm(), pt.y.atan2(pt.x))
    }

    pub(super) fn at(r: f32, angle: f32) -> Self {
        let u = angle.rem_euclid(TAU) * SPOKES as f32 / TAU;
        let v = r.clamp(0., 1.) * RINGS as f32;
        let ring = (v as usize).min(RINGS - 1);
        Self {
            inner: ring * SPOKES + u as usize % SPOKES,
            next: ring * SPOKES + (u as usize + 1) % SPOKES,
            angular: u.fract(),
            radial: v - ring as f32,
        }
    }

    pub(super) fn point(&self, nodes: &[Node]) -> Pos2 {
        let along = |d: usize| {
            nodes[self.inner + d]
                .0
                .lerp(nodes[self.next + d].0, self.angular)
        };
        along(0).lerp(along(SPOKES), self.radial)
    }
}

impl Grid {
    pub(super) fn set(&mut self, pattern: usize, serial: u64, surface: Option<&Sheet>) {
        if self.pattern == Some((pattern, serial)) {
            return;
        }
        self.pattern = Some((pattern, serial));
        self.wires.clear();
        self.bores.clear();
        self.relief.clear();
        let round = |center: Vec2, size| {
            Cut {
                center: center.into(),
                tool: Cutter::round(size),
            }
            .bore()
        };
        let holes = if let Some(sheet) = surface {
            self.relief.extend((0..(RINGS + 1) * SPOKES).map(|j| {
                let xy = uv(j);
                sheet.relief_mm(Pt::new(xy.x, xy.y)) / sheet.radius_mm
            }));
            for cut in &sheet.cuts {
                self.outline(&cut.bore);
            }
            if sheet.outline.sides > 0 {
                self.bores.push(
                    sheet
                        .outline
                        .contour(SPOKES)
                        .map(Sample::from_point)
                        .collect(),
                );
            }
            vec![round(Vec2::ZERO, sheet.hub)]
        } else {
            stage::cutout_centers(pattern)
                .map(|(c, r)| round(c, r))
                .collect()
        };
        for bore in &holes {
            self.outline(bore);
        }
        let mut gaps = Vec::new();
        for i in 0..RINGS * SPOKES {
            let outer = i + SPOKES;
            let next = (outer / SPOKES) * SPOKES + (outer + 1) % SPOKES;
            // Sample along each wire at the full spatial resolution, but
            // leave room between adjacent wires to read the moving surface.
            if i.is_multiple_of(2) {
                self.clip(i, outer, &holes, surface, &mut gaps);
            }
            if (outer / SPOKES).is_multiple_of(2) {
                self.clip(outer, next, &holes, surface, &mut gaps);
            }
        }
    }
    fn outline(&mut self, bore: &Bore) {
        let n = (bore.extent() * 230.).ceil() as usize;
        self.bores
            .push(bore.vertices(n).map(Sample::from_point).collect());
    }

    fn clip(
        &mut self,
        a: usize,
        b: usize,
        holes: &[Bore],
        surface: Option<&Sheet>,
        gaps: &mut Vec<(f32, f32)>,
    ) {
        gaps.clear();
        let start = uv(a);
        let line = uv(b) - start;
        let (p, d) = (Pt::new(start.x, start.y), Pt::new(line.x, line.y));
        gaps.extend(holes.iter().filter_map(|h| h.interval(p, d)));
        if let Some(sheet) = surface {
            sheet.clip(p, d, gaps);
        }
        gaps.sort_unstable_by(|x, y| x.0.total_cmp(&y.0));
        let mut start: f32 = 0.;
        for &(end, after) in gaps.iter() {
            if end > start {
                self.wires.push(Wire { a, b, start, end });
            }
            start = start.max(after);
        }
        if start < 1. {
            self.wires.push(Wire {
                a,
                b,
                start,
                end: 1.,
            });
        }
    }

    pub(super) fn paint(&self, p: &Painter, nodes: &[Node]) {
        for &Wire { a, b, start, end } in &self.wires {
            let (from, color) = nodes[a];
            let to = nodes[b].0;
            let stroke = if a + SPOKES == b {
                (1., color.gamma_multiply(0.7))
            } else if a >= SPOKES * RINGS {
                (2., color)
            } else {
                (1., color)
            };
            p.line_segment([from.lerp(to, start), from.lerp(to, end)], stroke);
        }
        for bore in &self.bores {
            let pts = bore.iter().map(|sample| sample.point(nodes)).collect();
            p.add(egui::Shape::closed_line(pts, (1.5, nodes[bore[0].inner].1)));
        }
    }
}

pub(super) fn uv(i: usize) -> Vec2 {
    Vec2::angled(TAU * (i % SPOKES) as f32 / SPOKES as f32) * ((i / SPOKES) as f32 / RINGS as f32)
}

#[cfg(test)]
fn gap_on_line(line: Vec2, center: Vec2, radius: f32) -> Option<(f32, f32)> {
    let norm = line.length_sq();
    let nearest = line.dot(center) / norm;
    let chord_sq = radius * radius - (center - line * nearest).length_sq();
    if chord_sq <= 0. {
        return None;
    }
    let half = (chord_sq / norm).sqrt();
    let start = (nearest - half).max(0.);
    let end = (nearest + half).min(1.);
    (start < end).then_some((start, end))
}

pub(super) fn pick(x: f32, y: f32, screen_y: impl Fn(Vec2) -> f32) -> Option<Vec2> {
    // Intersect a vertical screen column with the displayed surface.
    // Search front to back so the near lip wins when the bow occludes
    // part of the bell.
    if x.abs() > 1. {
        return None;
    }
    let limit = (1. - x.powi(2)).sqrt();
    let error = |v: f32| screen_y(vec2(x, v)) - y;
    let mut front = limit;
    let mut from = error(front);
    for k in 1..=64 {
        let back = limit * (1. - k as f32 / 32.);
        let to = error(back);
        if from * to <= 0. {
            let offset = if from == to { 0. } else { from / (from - to) };
            return Some(vec2(x, front + (back - front) * offset));
        }
        front = back;
        from = to;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_drawn_bores_are_open_and_receive_contact_only_on_their_edges() {
        let mut grid = Grid::default();
        for pattern in [1, 2, 3, 4, 0] {
            grid.set(pattern, 0, None);
            let holes: Vec<_> = stage::cutout_centers(pattern).collect();
            assert_eq!(grid.bores.len(), holes.len());
            for &(center, size) in &holes {
                for delta in [Vec2::ZERO, vec2(0.1, -0.3), vec2(-0.7, 0.3)] {
                    let target = center + size * delta;
                    let (r, a) = nearest_metal(pattern, target.length(), target.angle());
                    let pt = Vec2::angled(a) * r;
                    assert!(((pt - center).length() - size).abs() < 1e-5);
                    assert!(((target - pt).length() - size * (1. - delta.length())).abs() < 1e-5);
                }
                for wire in &grid.wires {
                    let line = uv(wire.b) - uv(wire.a);
                    let start = uv(wire.a) + line * wire.start;
                    assert!(
                        gap_on_line(line * (wire.end - wire.start), center - start, size - 1e-6)
                            .is_none()
                    );
                }
            }
        }
        assert_eq!(grid.wires.len(), RINGS * SPOKES);
        let rim = grid.wires.iter().filter(|w| w.a >= RINGS * SPOKES);
        assert_eq!(rim.count(), SPOKES);
    }

    #[test]
    fn custom_wires_clear_the_hub_punches_and_an_octagonal_edge() {
        let mut grid = Grid::default();
        for (i, template) in [metalwork::Template::Vintage, metalwork::Template::Petals]
            .into_iter()
            .enumerate()
        {
            let mut face = template.face();
            face.outline.sides = 8;
            let sheet = face.resolve(212.);
            grid.set(0, i as u64, Some(&sheet));
            assert_eq!(grid.bores.len(), sheet.cuts.len() + 2);
            assert!(grid.wires.len() > RINGS * SPOKES / 2);
            for w in &grid.wires {
                let p = uv(w.a) + (uv(w.b) - uv(w.a)) * ((w.start + w.end) * 0.5);
                assert!(sheet.metal(Pt::new(p.x, p.y)), "wire through air at {p:?}");
            }
        }
    }

    #[test]
    fn the_cutout_rim_follows_deformation_across_the_angle_seam() {
        let mut nodes = vec![(Pos2::ZERO, Color32::WHITE); (RINGS + 1) * SPOKES];
        nodes[RINGS * SPOKES].0 = egui::pos2(0., 4.);
        let pt = Sample::at(1. - 0.5 / RINGS as f32, -0.5 * TAU / SPOKES as f32);
        assert!((pt.point(&nodes).y - 1.).abs() < 1e-4);
        assert_eq!(Sample::at(1., TAU).point(&nodes).y, 4.);
    }
}
