//! Build one landing map per optical path. Only populated grid nodes are
//! stored until projection, so a sparse reflected arm costs very little.
use super::super::train::Arrival;
use super::*;
use std::collections::BTreeMap;

struct Node {
    index: usize,
    point: Landing,
    slides: Vec<(V, bool)>,
}

type Routes = BTreeMap<u64, Vec<Node>>;

impl Target<'_> {
    fn trace_node(&self, obj: V, pupil: V, z: f64, nm: f64, index: usize, paths: &mut Routes) {
        let camera = self.camera;
        let Some(ray) = camera.emit(obj, pupil, z) else {
            return;
        };
        let mut source = camera.source.clone();
        let row = obj.y / source.half;
        let cos = ray.direction.dot(&source.axis().push(0.));
        let highlights = source.is_photo_source() && source.light.highlights && !self.measured;
        if self.measured {
            source.light.gradient = 0.;
            source.light.ellipticity = 0.;
            source.light.degree = 0.;
        }
        let mut basis = |src: &Part, k: usize| {
            camera.arrivals(
                ray,
                nm,
                Stokes::emit(src, row, nm),
                |Arrival { hit, route, slides }| {
                    let mut coeff = [0.; 4];
                    // I,Q,U,V input is a linear combination of unpolarized,
                    // horizontal, diagonal and circular basis exposures.
                    if k == 0 && self.measured {
                        coeff = [1., -1., -1., -1.];
                    } else if k == 0 && highlights {
                        coeff = [1., -1., 0., 0.];
                    } else {
                        coeff[k] = 1.;
                    }
                    let point = self.landing(hit, coeff.map(|v| v * hit.flux), cos);
                    let nodes = paths.entry(route).or_default();
                    if let Some(last) = nodes.last_mut().filter(|n| n.index == index) {
                        for (weight, w) in last.point.weight.iter_mut().zip(point.weight) {
                            *weight += w;
                        }
                    } else {
                        nodes.push(Node {
                            index,
                            point,
                            slides,
                        });
                    }
                },
            );
        };
        if highlights {
            let degree = source.light.degree;
            source.light.degree = 0.;
            basis(&source, 0);
            source.light.degree = degree;
            basis(&source, 1);
        } else {
            basis(&source, 0);
            if self.measured {
                source.light.degree = 1.;
                for (k, (axis, ellipticity)) in
                    super::super::super::light::BASIS.into_iter().enumerate()
                {
                    source.light.axis = axis;
                    source.light.ellipticity = ellipticity;
                    basis(&source, k + 1);
                }
            }
        }
    }

    fn route_grid(&self, nodes: &[Node], f: impl Fn(&Node) -> Landing) -> Vec<Vec<Landing>> {
        let side = self.grid + 1;
        let count = side * side;
        let mut grid = vec![vec![Landing::default(); count]; self.layers];
        for n in nodes {
            grid[n.index / count][n.index % count] = f(n);
        }
        for g in &mut grid {
            extend_edges(g, side);
        }
        grid
    }

    fn through_slides(&self, nodes: &[Node], pixels: &[[f32; 4]], depth: &[u8]) -> Vec<[f32; 4]> {
        let mut src = if self.camera.source.is_photo_source() {
            pixels.to_vec()
        } else {
            vec![[1., 0., 0., 0.]; pixels.len()]
        };
        let w = self.width;
        let h = self.height;
        for (k, &(_, negative)) in nodes[0].slides.iter().enumerate() {
            let uv = self.route_grid(nodes, |node| {
                let pos = node.slides[k].0;
                Landing {
                    x: ((pos.x * h as f64 + w as f64 - 1.) * 0.5) as f32,
                    y: ((pos.y * h as f64 + h as f64 - 1.) * 0.5) as f32,
                    valid: 1.,
                    ..Default::default()
                }
            });
            self.raster(&uv, depth, |i, p| {
                if !self.on_plate(p) {
                    src[i] = [0.; 4];
                    return;
                }
                let at = |x: usize, y: usize| {
                    let value = pixels[y.min(h - 1) * w + x.min(w - 1)][0];
                    if negative {
                        linear_f32_from_gamma_u8(255 - gamma_u8_from_linear_f32(value))
                    } else {
                        value
                    }
                };
                let x = p.x.max(0.) as usize;
                let y = p.y.max(0.) as usize;
                let t = p.x.max(0.).fract();
                let row = |j| at(x, j) * (1. - t) + at(x + 1, j) * t;
                let u = p.y.max(0.).fract();
                let factor = row(y) * (1. - u) + row(y + 1) * u;
                src[i] = src[i].map(|v| v * factor);
            });
        }
        src
    }

    fn routes(&self, nm: f64, pupil: V, cancel: &AtomicBool) -> Option<Routes> {
        let mut paths = Routes::new();
        let coord = |k| self.camera.source.half * (2. * k as f64 / self.grid as f64 - 1.);
        let mut index = 0;
        for l in 0..self.layers {
            for y in 0..=self.grid {
                if cancel.load(Ordering::Relaxed) {
                    return None;
                }
                for x in 0..=self.grid {
                    let obj = V::new(coord(x) * self.width as f64 / self.height as f64, coord(y));
                    self.trace_node(obj, pupil, self.depth(l), nm, index, &mut paths);
                    index += 1;
                }
            }
        }
        Some(paths)
    }

    pub(super) fn paths(
        &self,
        sample: (f64, f64),
        pupil: V,
        pixels: &[[f32; 4]],
        depth: &[u8],
        out: &mut [f32],
        cancel: &AtomicBool,
    ) -> Option<f64> {
        let (nm, power) = sample;
        let routes = self.routes(nm, pupil, cancel)?;
        let mut received = vec![0_f32; pixels.len()];
        for nodes in routes.values() {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let grid = self.route_grid(nodes, |n| Landing {
                weight: n.point.weight.map(|v| v * power as f32),
                ..n.point
            });
            let masked;
            let src = if self.camera.source.is_photo_source() && nodes[0].slides.is_empty() {
                pixels
            } else {
                masked = self.through_slides(nodes, pixels, depth);
                &masked
            };
            self.raster(&grid, depth, |i, p| {
                if self.on_plate(p) {
                    received[i] = received[i].max(p.valid);
                }
                p.deposit(src[i], out, self.width);
            });
        }
        Some(received.into_iter().map(f64::from).sum())
    }
}
