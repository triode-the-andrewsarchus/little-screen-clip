use super::super::geometry::Opening;
use super::{Canvas, Surface, V};
use std::f32::consts::TAU;

// Radius, axial offset, base brightness. Lathed sections are deliberately
// independent of the acoustic model. Basket shape is illustrative.
type Section = [f32; 3];
const METAL: V = V::new(0.94, 0.97, 1.);
const RUBBER: V = V::new(0.99, 0.99, 1.);
const BRASS: V = V::new(1., 0.72, 0.34);

impl Canvas<'_> {
    pub(super) fn part(&mut self, o: Opening, gap: f32) {
        let axis = V::new(o.center[0] as f32, o.center[1] as f32, -gap);
        let radius = o.cut[0] as f32 * 0.5;
        let wall = self.body.wall as f32;
        if !o.driver() && self.body.folded() && self.body.bend_error(o).is_none() {
            self.bent(o, gap);
            return;
        }
        if o.slot {
            self.slot(axis, o);
            return;
        }
        let depth = self.finish.wood() * (1. / 255.);
        self.turn(axis, &[[radius, 0., 158.], [radius, wall, 112.]], depth, 72);
        if o.driver() {
            self.driver(
                axis - V::new(0., 0., gap * 1.2),
                o.outer[0] as f32 * 0.5,
                radius,
            );
        } else {
            self.duct(
                axis,
                radius,
                self.body.length.min(self.body.limit(o)).max(0.) as f32,
            );
        }
    }

    fn bent(&mut self, o: Opening, gap: f32) {
        let path = self.body.route(o);
        let steps = if o.slot { 4 } else { 48 };
        let point = |i: usize, j: usize, outer: bool| {
            let [w, h] = if outer {
                o.outer
            } else if o.slot {
                o.cut
            } else {
                [self.body.bore; 2]
            };
            let [x, y] = if o.slot {
                [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]][j % 4]
            } else {
                let (sin, cos) = (std::f64::consts::TAU * j as f64 / steps as f64).sin_cos();
                [cos, sin]
            };
            let q = path.point(i, y * h / 2.);
            let z = if o.slot && outer && i == 0 {
                self.body.wall
            } else {
                q.x
            };
            V::new(
                (o.center[0] + x * w / 2.) as f32,
                q.y as f32,
                z as f32 - gap,
            )
        };
        for j in 0..steps {
            let quad = |i, outer| [point(i, j, outer), point(i, j + 1, outer)];
            for i in 0..path.legs {
                for outer in [false, true] {
                    let [a, b] = quad(i, outer);
                    let [c, d] = quad(i + 1, outer);
                    let n = (b - a)
                        .cross(&(c - a))
                        .try_normalize(0.001)
                        .unwrap_or_default();
                    let shade = if outer {
                        0.23 + 0.29 * n.dot(&V::new(0.3, -0.8, 0.4)).abs()
                    } else {
                        0.09
                    };
                    let ink = if o.slot {
                        self.finish.wood()
                    } else {
                        V::repeat(130.)
                    };
                    self.quad(
                        [a, b, d, c].map(|v| self.vertex(v, ink * shade)),
                        Surface::Shaded,
                    );
                }
            }
            for i in [0, path.legs] {
                let [a, b] = quad(i, true);
                let [c, d] = quad(i, false);
                self.quad(
                    [a, b, d, c].map(|v| self.vertex(v, V::repeat(91.))),
                    Surface::Shaded,
                );
            }
        }
    }
    fn driver(&mut self, c: V, r: f32, cut: f32) {
        let depth = self.body.basket as f32;
        let inner = cut.min(0.92 * r);
        let cone = inner * 0.82;
        let bottom = (cone * 0.41).min(depth * 0.46);
        // Gasket, cast rim, trim lip and rolled suspension.
        self.turn(
            c,
            &[
                [inner, 0., 21.],
                [r, 0., 25.],
                [r, -0.035 * r, 40.],
                [r * 0.988, -0.054 * r, 116.],
                [r * 0.976, -0.063 * r, 68.],
                [inner, -0.063 * r, 52.],
                [inner * 0.964, -0.052 * r, 28.],
            ],
            METAL,
            96,
        );
        self.turn(
            c,
            &[[r * 0.971, -0.064 * r, 143.], [r * 0.96, -0.064 * r, 100.]],
            BRASS,
            96,
        );
        let roll = (inner * 0.972 - cone) * 0.5;
        let arcs: Vec<Section> = (0..=10)
            .map(|i| {
                let a = i as f32 * TAU / 20.;
                [
                    cone + roll * (1. + a.cos()),
                    -r * 0.039 - roll * a.sin(),
                    47. + 9. * a.sin(),
                ]
            })
            .collect();
        self.turn(c, &arcs, RUBBER, 96);
        // The dark cone has an inner shadow near its surround and voice coil.
        self.turn(
            c,
            &[
                [cone, -r * 0.039, 22.],
                [cone * 0.95, -r * 0.016, 32.],
                [cone * 0.80, bottom * 0.26, 67.],
                [cone * 0.51, bottom * 0.69, 53.],
                [cone * 0.37, bottom * 0.91, 23.],
                [cone * 0.30, bottom, 10.],
            ],
            METAL,
            96,
        );
        let cap: Vec<Section> = (0..=9)
            .map(|i| {
                let a = i as f32 * TAU / 36.;
                [
                    cone * 0.39 * a.cos(),
                    bottom * (0.90 - 0.48 * a.sin()),
                    30. + 17. * a.sin(),
                ]
            })
            .collect();
        self.turn(c, &cap, RUBBER, 72);
        self.fasteners(c, r, inner);
        self.basket(c, inner, depth, bottom);
    }

    fn fasteners(&mut self, c: V, r: f32, inner: f32) {
        let size = ((r - inner) * 0.24).min(5.8);
        for i in 0..8 {
            let a = (i as f32 + 0.5) * TAU / 8.;
            let center =
                c + V::new(a.cos(), a.sin(), 0.) * ((r + inner) * 0.5) - V::z() * (0.065 * r);
            self.turn(
                center,
                &[
                    [size, 0., 10.],
                    [size * 0.75, -size * 0.31, 155.],
                    [size * 0.35, -size * 0.31, 80.],
                    [size * 0.31, -size * 0.31, 14.],
                    [0., 0., 12.],
                ],
                METAL,
                12,
            );
        }
    }

    fn basket(&mut self, c: V, r: f32, depth: f32, bottom: f32) {
        let throat = depth * 0.60;
        // Rear of the diaphragm and the vent windows between the cast spokes.
        self.turn(
            c,
            &[
                [r * 0.92, 1., 23.],
                [r * 0.27, bottom + 3., 41.],
                [r * 0.25, throat, 43.],
            ],
            RUBBER,
            64,
        );
        self.turn(
            c,
            &[
                [r * 0.98, 0., 63.],
                [r * 0.98, throat * 0.12, 86.],
                [r * 0.89, throat * 0.12, 70.],
            ],
            METAL,
            64,
        );
        for i in 0..8 {
            let a = i as f32 * TAU / 8.;
            let spoke = |angle: f32, rad: f32, z: f32| {
                c + V::new(angle.cos() * r * rad, angle.sin() * r * rad, z)
            };
            let shade = 60. + 25. * a.sin();
            self.quad(
                [
                    self.vertex(spoke(a - 0.084, 0.97, 0.), METAL * shade),
                    self.vertex(spoke(a + 0.084, 0.97, 0.), METAL * shade),
                    self.vertex(spoke(a + 0.16, 0.49, throat), METAL * (shade + 22.)),
                    self.vertex(spoke(a - 0.16, 0.49, throat), METAL * (shade + 22.)),
                ],
                Surface::Shaded,
            );
        }
        self.turn(
            c,
            &[
                [0., throat, 60.],
                [r * 0.58, throat, 145.],
                [r * 0.58, depth * 0.65, 145.],
                [r * 0.59, depth * 0.65, 66.],
                [r * 0.59, depth * 0.91, 40.],
                [r * 0.54, depth * 0.91, 131.],
                [r * 0.54, depth * 0.97, 133.],
                [r * 0.50, depth, 67.],
                [r * 0.10, depth, 51.],
                [r * 0.09, depth * 0.97, 8.],
                [0., depth * 0.91, 9.],
            ],
            METAL,
            64,
        );
    }

    fn duct(&mut self, center: V, r: f32, len: f32) {
        let bore = self.body.bore as f32 * 0.5;
        self.turn(
            center,
            &[
                [r, 0., 58.],
                [r, len, 66.],
                [bore, len, 107.],
                [bore, len * 0.97, 40.],
                [bore, len * 0.65, 15.],
                [bore, len * 0.15, 10.],
                [bore, 0., 30.],
                [bore, -1., 36.],
                [(bore + r) * 0.5, -2., 87.],
                [r, -1., 45.],
                [r, 0., 30.],
            ],
            RUBBER,
            72,
        );
        // Ambient occlusion deep in the sleeve. The end remains open
        // when viewed from inside the cabinet.
        if len > 0. && self.frame.normal().z < 0. {
            self.turn(
                center,
                &[[bore, len * 0.90, 11.], [0., len * 0.90, 6.]],
                RUBBER,
                72,
            );
        }
    }
    fn slot(&mut self, axis: V, o: Opening) {
        let t = self.body.wall as f32;
        let d = (self.body.length.min(self.body.limit(o)) as f32 - t)
            .clamp(0., self.body.depth as f32 * 2.);
        let [w, h] = o.cut.map(|n| n as f32);
        let a = axis - V::new(w * 0.5, h * 0.5, 0.);
        let end = a + V::z() * (t + d);
        for x in [-t, w] {
            self.board(a + V::x() * x + V::z() * t, V::new(t, h, d), false, 0);
        }
        for y in [-t, h] {
            self.board(a + V::new(-t, y, t), V::new(w + 2. * t, t, d), false, 1);
        }
        let dx = V::x() * w;
        let dy = V::y() * h;
        let end_face = [end, end + dx, end + dx + dy, end + dy];
        let light = self.finish.wood();
        if self.frame.normal().z < 0. && d > 0. {
            self.quad(
                end_face.map(|p| self.vertex(p, light * 0.045)),
                Surface::Shaded,
            );
        }
        for (start, across) in [(a, dx), (a + dy, dx), (a, dy), (a + dx, dy)] {
            let deep = start + V::z() * (t + d);
            let lip = start - V::z() * 0.01;
            self.quad(
                [
                    self.vertex(lip, light * 0.37),
                    self.vertex(lip + across, light * 0.37),
                    self.vertex(deep + across, light * 0.04),
                    self.vertex(deep, light * 0.04),
                ],
                Surface::Shaded,
            );
        }
    }

    fn turn(&mut self, center: V, profile: &[Section], tint: V, segments: usize) {
        let light = V::new(-0.47, -0.72, -0.51);
        let view = self.frame.normal();
        let half = (light + view).try_normalize(0.001).unwrap_or(light);
        for band in profile.windows(2) {
            let [r, z, _] = band[0];
            let [r1, z1, _] = band[1];
            let dr = r1 - r;
            let dz = z1 - z;
            let len = dr.hypot(dz).max(0.001);
            let frame = self.frame;
            let raster_vertex = |p, color| super::raster::Vertex {
                pos: frame.project(p),
                attr: color,
            };
            let at = |i: usize| {
                let a = i as f32 * TAU / segments as f32;
                let radial = V::new(a.cos(), a.sin(), 0.);
                let mut normal = (radial * dz - V::z() * dr) / len;
                if view.dot(&normal) < 0. {
                    normal = -normal;
                }
                let diffuse = 0.52 + 0.70 * normal.dot(&light).max(0.) + 0.16 * normal.dot(&view);
                let spec = normal.dot(&half).max(0.).powi(24);
                let vertex = |s: Section| {
                    let color = tint * (s[2] * (diffuse + spec * 0.72));
                    let p = center + radial * s[0] + V::z() * s[1];
                    raster_vertex(p, color)
                };
                [vertex(band[0]), vertex(band[1])]
            };
            let mut prev = at(0);
            for i in 1..=segments {
                let next = at(i);
                self.quad([prev[0], prev[1], next[1], next[0]], Surface::Shaded);
                prev = next;
            }
        }
    }
}
