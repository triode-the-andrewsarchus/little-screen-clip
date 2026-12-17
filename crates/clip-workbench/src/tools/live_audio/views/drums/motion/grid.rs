//! Clip the resting wire grid in plate coordinates. Reuse the intersections
//! and the edge interpolation weights while the plate is moving.
use super::*;

type Node = (Pos2, Color32);

#[derive(Default)]
pub(super) struct Grid {
    pattern: Option<usize>,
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
    pub(super) fn set(&mut self, pattern: usize) {
        if self.pattern == Some(pattern) {
            return;
        }
        self.pattern = Some(pattern);
        self.wires.clear();
        self.bores.clear();
        let holes: Vec<_> = stage::cutout_centers(pattern).collect();
        for &(center, size) in &holes {
            let steps = (size * 230.).ceil().max(10.) as usize;
            self.bores.push(
                (0..steps)
                    .map(|j| {
                        let pt = center + Vec2::angled(TAU * j as f32 / steps as f32) * size;
                        Sample::at(pt.length(), pt.angle())
                    })
                    .collect(),
            );
        }
        let mut gaps = Vec::new();
        for i in 0..RINGS * SPOKES {
            let outer = i + SPOKES;
            let next = (outer / SPOKES) * SPOKES + (outer + 1) % SPOKES;
            // Sample along each wire at the full spatial resolution, but
            // leave room between adjacent wires to read the moving surface.
            if i.is_multiple_of(2) {
                self.clip(i, outer, &holes, &mut gaps);
            }
            if (outer / SPOKES).is_multiple_of(2) {
                self.clip(outer, next, &holes, &mut gaps);
            }
        }
    }
    fn clip(&mut self, a: usize, b: usize, holes: &[(Vec2, f32)], gaps: &mut Vec<(f32, f32)>) {
        gaps.clear();
        let origin = uv(a);
        let line = uv(b) - origin;
        for &(center, radius) in holes {
            if let Some(gap) = gap_on_line(line, center - origin, radius) {
                gaps.push(gap);
            }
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
            grid.set(pattern);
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
    fn the_cutout_rim_follows_deformation_across_the_angle_seam() {
        let mut nodes = vec![(Pos2::ZERO, Color32::WHITE); (RINGS + 1) * SPOKES];
        nodes[RINGS * SPOKES].0 = egui::pos2(0., 4.);
        let pt = Sample::at(1. - 0.5 / RINGS as f32, -0.5 * TAU / SPOKES as f32);
        assert!((pt.point(&nodes).y - 1.).abs() < 1e-4);
        assert_eq!(Sample::at(1., TAU).point(&nodes).y, 4.);
    }
}
