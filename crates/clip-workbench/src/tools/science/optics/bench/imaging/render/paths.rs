//! Build one adaptive landing mesh per optical path. Only populated cells
//! are emitted, so sparse reflected or Fresnel branches stay sharp and fast.
use super::super::train::Arrival;
use super::*;
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Clone)]
struct RouteHit {
    point: Landing,
    slides: Vec<(V, bool)>,
}

type LayerRoutes = BTreeMap<u64, RouteHit>;

// Every sampled vertex has the same depth layers. Keep the four corners in
// mesh order, including missing hits along the edge of a route.
fn route_corners(
    vertices: [&[LayerRoutes]; 4],
    route: u64,
) -> impl Iterator<Item = [Option<&RouteHit>; 4]> + Clone {
    (0..vertices[0].len()).map(move |layer| vertices.map(|v| v[layer].get(&route)))
}

impl Target<'_> {
    pub(super) fn pilot_routes(&self, obj: V, pupil: V, nm: f64) -> Vec<Landing> {
        let mut routes = LayerRoutes::new();
        self.trace_vertex(obj, pupil, 0., nm, &mut routes);
        routes.values().map(|h| h.point).collect()
    }

    fn trace_vertex(&self, obj: V, pupil: V, z: f64, nm: f64, paths: &mut LayerRoutes) {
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
                    if let Some(existing) = paths.get_mut(&route) {
                        for (weight, w) in existing.point.weight.iter_mut().zip(point.weight) {
                            *weight += w;
                        }
                    } else {
                        paths.insert(route, RouteHit { point, slides });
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

    fn through_slides_mesh(
        &self,
        mesh: &FieldMesh,
        slides_meta: &[bool],
        pixels: &Channel<'_>,
        depth: &[f32],
    ) -> Vec<[f32; 4]> {
        let mut src = pixels.data.clone();
        for (k, &negative) in slides_meta.iter().enumerate() {
            let stride = self.layers;
            self.raster_corners_in(
                mesh.denom,
                mesh.cells.iter().map(|c| {
                    let slice = &c.slides[k * stride..(k + 1) * stride];
                    (c.qu0, c.qv0, c.span, slice)
                }),
                depth,
                None,
                &mut |i, p, _| {
                    let factor = self.slide_value(pixels, p, negative);
                    src[i] = src[i].map(|v| v * factor);
                },
            );
        }
        src
    }

    fn route_meshes(
        &self,
        nm: f64,
        pupil: V,
        power: f64,
        cancel: &AtomicBool,
    ) -> Option<BTreeMap<u64, (FieldMesh, Vec<bool>)>> {
        let denom = self.grid_base << self.max_depth;
        let step0 = 1usize << self.max_depth;
        let scale = self.camera.source.half;
        let aspect = self.width as f64 / self.height as f64;
        let coord = |q: usize| scale * (2. * q as f64 / denom as f64 - 1.);

        let mut cache: HashMap<(usize, usize), Vec<LayerRoutes>> = HashMap::new();
        let sample_vertex =
            |cache: &mut HashMap<(usize, usize), Vec<LayerRoutes>>, qu: usize, qv: usize| {
                if cache.contains_key(&(qu, qv)) {
                    return;
                }
                let obj = V::new(coord(qu) * aspect, coord(qv));
                let layers = (0..self.layers)
                    .map(|l| {
                        let mut map = LayerRoutes::new();
                        self.trace_vertex(obj, pupil, self.depth(l), nm, &mut map);
                        map
                    })
                    .collect();
                cache.insert((qu, qv), layers);
            };

        let mut stack = Vec::with_capacity(self.grid_base * self.grid_base);
        for gy in (0..self.grid_base).rev() {
            for gx in (0..self.grid_base).rev() {
                stack.push((gx * step0, gy * step0, step0, 0u8));
            }
        }
        let mut leaves = Vec::new();
        let mut route_ids = BTreeSet::new();
        while let Some((qu0, qv0, span, depth)) = stack.pop() {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let px_x = owned_pixels(qu0, qu0 + span, denom, self.width);
            let px_y = owned_pixels(qv0, qv0 + span, denom, self.height);
            if px_x.is_empty() || px_y.is_empty() {
                continue;
            }
            let corners_q = [
                (qu0, qv0),
                (qu0 + span, qv0),
                (qu0 + span, qv0 + span),
                (qu0, qv0 + span),
            ];
            for &(qu, qv) in &corners_q {
                sample_vertex(&mut cache, qu, qv);
            }
            let px_w = (span * self.width) as f32 / denom as f32;
            let px_h = (span * self.height) as f32 / denom as f32;
            let can_split = depth < self.max_depth && (px_w > 1.25 || px_h > 1.25);
            let mut split = false;
            if can_split {
                let half = span / 2;
                let mid_q = (qu0 + half, qv0 + half);
                sample_vertex(&mut cache, mid_q.0, mid_q.1);

                let mut cell_routes = BTreeSet::new();
                for q in corners_q.into_iter().chain(std::iter::once(mid_q)) {
                    for layer in &cache[&q] {
                        cell_routes.extend(layer.keys().copied());
                    }
                }
                if cell_routes.is_empty() {
                    continue;
                }
                let vertices = corners_q.map(|q| cache[&q].as_slice());
                let midpoint = &cache[&mid_q];
                'check: for route in cell_routes {
                    for (hits, layer) in route_corners(vertices, route).zip(midpoint) {
                        let corners = hits.map(|hit| hit.map_or(Landing::default(), |h| h.point));
                        let mid = layer.get(&route).map_or(Landing::default(), |h| h.point);
                        if needs_subdivision(&corners, mid, self.tol_px) {
                            split = true;
                            break 'check;
                        }
                    }
                }
            }
            if split {
                let half = span / 2;
                let d = depth + 1;
                stack.push((qu0, qv0 + half, half, d));
                stack.push((qu0 + half, qv0 + half, half, d));
                stack.push((qu0 + half, qv0, half, d));
                stack.push((qu0, qv0, half, d));
            } else {
                let mut cell_routes = BTreeSet::new();
                for q in corners_q {
                    for layer in &cache[&q] {
                        cell_routes.extend(layer.keys().copied());
                    }
                }
                if !cell_routes.is_empty() {
                    route_ids.extend(cell_routes);
                    leaves.push((qu0, qv0, span));
                }
            }
        }

        let mut out = BTreeMap::new();
        for route in route_ids {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let mut cells = Vec::new();
            let mut slides_meta: Option<Vec<bool>> = None;
            for &(qu0, qv0, span) in &leaves {
                let corners_q = [
                    (qu0, qv0),
                    (qu0 + span, qv0),
                    (qu0 + span, qv0 + span),
                    (qu0, qv0 + span),
                ];
                let mut has_route = false;
                let mut cell_corners = Vec::with_capacity(self.layers);
                let layers = route_corners(corners_q.map(|q| cache[&q].as_slice()), route);
                for hits in layers.clone() {
                    let row = hits.map(|hit| {
                        hit.map_or(Landing::default(), |h| {
                            has_route = true;
                            let mut pt = h.point;
                            pt.weight = pt.weight.map(|w| w * power as f32);
                            if slides_meta.is_none() {
                                slides_meta = Some(h.slides.iter().map(|s| s.1).collect());
                            }
                            pt
                        })
                    });
                    cell_corners.push(row);
                }
                if !has_route {
                    continue;
                }
                let n_slides = slides_meta.as_ref().map_or(0, Vec::len);
                let mut cell_slides = Vec::with_capacity(n_slides * self.layers);
                for s_idx in 0..n_slides {
                    for hits in layers.clone() {
                        let row = hits.map(|hit| {
                            hit.and_then(|h| h.slides.get(s_idx))
                                .map_or(Landing::default(), |s| self.slide_position(s.0))
                        });
                        cell_slides.push(row);
                    }
                }
                cells.push(FieldCell {
                    qu0,
                    qv0,
                    span,
                    corners: cell_corners,
                    slides: cell_slides,
                });
            }
            let n_slides = slides_meta.as_ref().map_or(0, Vec::len);
            for l in 0..self.layers {
                finalize_layer_extrapolation(cells.iter_mut().map(|c| {
                    let center = c.center_q();
                    (center, c.qu0, c.qv0, c.span, &mut c.corners[l])
                }));
            }
            for s_idx in 0..n_slides {
                for l in 0..self.layers {
                    let slot = s_idx * self.layers + l;
                    finalize_layer_extrapolation(cells.iter_mut().map(|c| {
                        let center = c.center_q();
                        (center, c.qu0, c.qv0, c.span, &mut c.slides[slot])
                    }));
                }
            }
            out.insert(
                route,
                (FieldMesh { denom, cells }, slides_meta.unwrap_or_default()),
            );
        }
        Some(out)
    }

    pub(super) fn projection_meshes(
        &self,
        (nm, power): (f64, f64),
        pupil: V,
        cancel: &AtomicBool,
        mut visit: impl FnMut(Option<u64>, &FieldMesh, &[bool], bool) -> Result<(), String>,
    ) -> Result<(), String> {
        if !self.general {
            let mesh = self.sequential_mesh(nm, pupil, power);
            return visit(None, &mesh, &[], false);
        }
        let routes = self
            .route_meshes(nm, pupil, power, cancel)
            .ok_or("Cancelled ray tracing")?;
        let union = routes.len() > 1;
        for (route, (mesh, slides)) in routes {
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled ray tracing".into());
            }
            visit(Some(route), &mesh, &slides, union)?;
        }
        Ok(())
    }

    /// Image formation and detector replay use the same per-pupil, per-path mesh.
    pub(super) fn projections(
        &self,
        sample: (f64, f64),
        pupil: V,
        pixels: &Channel<'_>,
        depth: &[f32],
        cancel: &AtomicBool,
        mut visit: impl FnMut(Option<u64>, &FieldMesh, &[[f32; 4]]),
    ) -> Option<()> {
        self.projection_meshes(sample, pupil, cancel, |route, mesh, slides, _| {
            if slides.is_empty() {
                visit(route, mesh, &pixels.data);
            } else {
                let masked = self.through_slides_mesh(mesh, slides, pixels, depth);
                visit(route, mesh, &masked);
            }
            Ok(())
        })
        .ok()
    }
}
