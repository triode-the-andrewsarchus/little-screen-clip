use super::{Canvas, Surface, V};

impl Canvas<'_> {
    fn polygon(&mut self, points: &[V], baffle: bool) {
        let Some(mut n) = points[1..].windows(2).find_map(|edge| {
            (edge[0] - points[0])
                .cross(&(edge[1] - points[0]))
                .try_normalize(0.001)
        }) else {
            return;
        };
        let eye = self.frame.normal();
        if n.dot(&eye) < 0. {
            n = -n;
        }
        let shade = 0.59 + 0.49 * n.dot(&V::new(-0.45, -0.75, -0.48)).max(0.) + 0.13 * n.dot(&eye);
        let vertex = |p: V| {
            let u = if n.x.abs() > 0.7 { p.z } else { p.x };
            let v = if n.y.abs() > 0.7 { p.z } else { p.y };
            self.vertex(p, V::new(u, v, shade))
        };
        let vertices = points.iter().copied().map(vertex).collect::<Vec<_>>();
        for pair in vertices[1..].windows(2) {
            self.triangle(vertices[0], pair[0], pair[1], Surface::Wood { baffle });
        }
    }
    fn prism(&mut self, base: &[V], delta: V, baffle: bool) {
        self.polygon(base, baffle);
        self.polygon(&base.iter().map(|p| p + delta).collect::<Vec<_>>(), baffle);
        for (&a, &b) in base.iter().zip(base.iter().cycle().skip(1)) {
            self.polygon(&[a, b, b + delta, a + delta], false);
        }
    }
    pub(super) fn dividers(&mut self) {
        let g = self.body;
        for s in g.boards() {
            let n = s.normal() * g.wall / 2.;
            // Subdivide to follow the changes of width on hexagonal sides.
            let steps = if g.shape == super::Shape::Hexagon {
                20
            } else {
                1
            };
            let edge = |i| {
                let p = s.a + (s.b - s.a) * (i as f64 / steps as f64);
                let width = g.panel_span(p.y);
                [-1., 1.].map(|sign| {
                    V::new(
                        ((g.width + sign * width) / 2.) as f32,
                        (p.y - n.y) as f32,
                        (p.x - n.x) as f32,
                    )
                })
            };
            for i in 0..steps {
                let [a, b] = edge(i);
                let [c, d] = edge(i + 1);
                self.prism(
                    &[a, b, d, c],
                    V::new(0., 2. * n.y as f32, 2. * n.x as f32),
                    false,
                );
            }
        }
    }
    pub(super) fn plank(&mut self, points: &[[f64; 2]], z: f32, t: f32, baffle: bool) {
        let points = points
            .iter()
            .map(|&[x, y]| V::new(x as f32, y as f32, z))
            .collect::<Vec<_>>();
        self.prism(&points, V::z() * t, baffle);
    }
    pub(super) fn hexagon(&mut self, gap: f32, cut: bool) {
        let g = self.body;
        let (d, t) = (g.depth as f32, g.wall as f32);
        let outer = g.profile(0.);
        let inner = g.profile(g.wall);
        self.plank(&outer, -gap, t, true);

        self.plank(&outer, d - t + gap, t, false);
        self.side = true;
        for i in 0..6 {
            let j = (i + 1) % 6;
            let mut base = [outer[i], outer[j], inner[j], inner[i]]
                .map(|[x, y]| V::new(x as f32, y as f32, t));
            let n = ((base[1] - base[0]).cross(&V::z())).normalize();
            if cut && n.dot(&self.frame.normal()) > 0. {
                continue;
            }
            for p in &mut base {
                *p += gap * n;
            }
            let side = g.opposed && n.x.abs() > 0.99;
            let dz = V::z() * (d - 2. * t);
            if side {
                for (a, b) in [(0, 1), (2, 3)] {
                    self.polygon(&[base[a], base[b], base[b] + dz, base[a] + dz], true);
                }
                self.polygon(&base, false);
                self.polygon(&base.map(|v| v + dz), false);
            } else {
                self.prism(&base, dz, false);
            }
        }
    }
    pub(super) fn wedge(&mut self, gap: f32, sides: &[f32], ends: &[(f32, f32)]) {
        let g = self.body;
        let [w, h, d, t] = [g.width, g.height, g.depth, g.wall].map(|v| v as f32);
        let (k, s) = g.shape.slope(g.height);
        let bend = (k + g.wall * (s.hypot(1.) - 1.) / s).min(g.height) as f32;
        let k = k as f32;
        let back = |y: f32| d - g.shape.inset(g.height, y as f64, g.wall) as f32;
        let mut rim = vec![(0., t), (0., back(0.)), (bend, back(bend))];
        if bend < h {
            rim.push((h, d - t));
        }
        rim.push((h, t));
        self.side = true;
        for &x in sides {
            let side = rim
                .iter()
                .map(|&(y, z)| V::new(x, y, z))
                .collect::<Vec<_>>();
            self.prism(&side, V::x() * t, g.opposed);
        }
        for &(y, dy) in ends {
            let end = [(y, t), (y, back(y)), (y + t, back(y + t)), (y + t, t)]
                .map(|(y, z)| V::new(t, y + dy, z));
            self.prism(&end, V::x() * (w - 2. * t), false);
        }
        let bevel = [
            (0., back(0.)),
            (0., d - k * s as f32),
            (k, d),
            (bend, back(bend)),
        ]
        .map(|(y, z)| V::new(0., y, z + gap));
        self.prism(&bevel, V::x() * w, false);
        if k < h {
            let lower =
                [(k, d), (h, d), (h, d - t), (bend, d - t)].map(|(y, z)| V::new(0., y, z + gap));
            self.prism(&lower, V::x() * w, false);
        }
    }
}
