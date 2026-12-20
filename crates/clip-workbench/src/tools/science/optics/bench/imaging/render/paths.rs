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
    pub(super) fn pilot_routes(&self, obj: V, pupil: V, nm: f64) -> Vec<Landing> {
        let mut routes = Routes::new();
        self.trace_node(obj, pupil, 0., nm, 0, &mut routes);
        routes.values().map(|nodes| nodes[0].point).collect()
    }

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
                |Arrival {
                     hit, route, slides, ..
                 }| {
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
                    let energy = self.meter.read(hit.light);
                    let point = self.landing(hit, coeff.map(|v| v * energy), cos);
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

    pub(super) fn slide_position(&self, pos: V) -> Landing {
        let (w, h) = (self.width as f64, self.height as f64);
        Landing {
            x: ((pos.x * h + w - 1.) * 0.5) as f32,
            y: ((pos.y * h + h - 1.) * 0.5) as f32,
            valid: 1.,
            ..Default::default()
        }
    }

    pub(super) fn slide_value(&self, pixels: &Channel<'_>, p: Landing, negative: bool) -> f32 {
        if !self.on_plate(p) {
            return 0.;
        }
        let (w, h) = (self.width, self.height);
        let Some(image) = pixels.slides[usize::from(negative)] else {
            return 0.;
        };
        let at = |x: usize, y: usize| image[y.min(h - 1) * w + x.min(w - 1)][pixels.band];
        let x = p.x.max(0.) as usize;
        let y = p.y.max(0.) as usize;
        let t = p.x.max(0.).fract();
        let row = |j| at(x, j) * (1. - t) + at(x + 1, j) * t;
        let u = p.y.max(0.).fract();
        row(y) * (1. - u) + row(y + 1) * u
    }

    fn through_slides(&self, nodes: &[Node], pixels: &Channel<'_>, depth: &[u8]) -> Vec<[f32; 4]> {
        let mut src = pixels.data.clone();
        for (k, &(_, negative)) in nodes[0].slides.iter().enumerate() {
            let uv = self.route_grid(nodes, |node| self.slide_position(node.slides[k].0));
            Self {
                spatial: 1,
                ..*self
            }
            .raster(&uv, depth, |i, p| {
                let factor = self.slide_value(pixels, p, negative);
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

    /// Visit the exact same per-pupil, per-path interpolation grids for
    /// display and detector backtracking. Receiver coordinates and slide
    /// modulation belong to a single route and never mix across branches.
    pub(super) fn projections(
        &self,
        sample: (f64, f64),
        pupil: V,
        pixels: &Channel<'_>,
        depth: &[u8],
        cancel: &AtomicBool,
        mut visit: impl FnMut(Option<u64>, &[Vec<Landing>], &[[f32; 4]]),
    ) -> Option<()> {
        let (nm, power) = sample;
        if !self.general {
            let mut grid: Vec<_> = (0..self.layers)
                .map(|l| self.grid_plane(nm, pupil, self.depth(l)))
                .collect();
            for v in grid.iter_mut().flatten() {
                v.weight = v.weight.map(|x| x * power as f32);
            }
            visit(None, &grid, &pixels.data);
            return Some(());
        }
        let routes = self.routes(nm, pupil, cancel)?;
        for (route, nodes) in routes {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let grid = self.route_grid(&nodes, |n| Landing {
                weight: n.point.weight.map(|v| v * power as f32),
                ..n.point
            });
            if self.camera.source.is_photo_source() && nodes[0].slides.is_empty() {
                visit(Some(route), &grid, &pixels.data);
            } else {
                let masked = self.through_slides(&nodes, pixels, depth);
                visit(Some(route), &grid, &masked);
            }
        }
        Some(())
    }
}
