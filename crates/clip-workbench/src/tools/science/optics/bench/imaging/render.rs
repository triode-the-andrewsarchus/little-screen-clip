//! Interpolate the landing map of each pupil ray across the object field.
//! A point's ensemble of landings is its local PSF. Splat in linear light,
//! preserving relative throughput rather than normalizing away vignetting.
use super::super::{
    Kind, Part, V,
    detector::{Parameter, Request},
    light::Stokes,
    plate::{BatchExposure, BatchSpec, Exposure, Progress, Quality},
    sampling::Samples,
};
use super::{Settings, train::Train};
mod detector;
mod gpu;
mod paths;
mod refine;
pub(in super::super) use super::super::sampling::Input;
pub(in super::super) use detector::readout;
use image::Rgb32FImage;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Default)]
struct Landing {
    x: f32,
    y: f32,
    weight: [f32; 4],
    valid: f32,
}
impl Landing {
    fn lerp(self, other: Self, t: f32) -> Self {
        let mix = |a, b| a + (b - a) * t;
        Self {
            x: mix(self.x, other.x),
            y: mix(self.y, other.y),
            weight: std::array::from_fn(|i| mix(self.weight[i], other.weight[i])),
            valid: mix(self.valid, other.valid),
        }
    }
    fn energy(self, src: [f32; 4]) -> f32 {
        let [i, q, u, v] = self.weight;
        i * src[0] + q * src[1] + u * src[2] + v * src[3]
    }

    fn deposit(&self, src: [f32; 4], out: &mut [f32], w: usize) {
        if self.valid <= 1e-5 {
            return;
        }
        let x = self.x;
        let y = self.y;
        let h = out.len() / w;
        if !x.is_finite()
            || !y.is_finite()
            || x <= -1.
            || y <= -1.
            || x >= w as f32
            || y >= h as f32
        {
            return;
        }
        let ix = x.floor() as isize;
        let iy = y.floor() as isize;
        let (fx, fy) = (x - ix as f32, y - iy as f32);
        let flux = self.energy(src);
        for (row, wy) in [(iy, 1. - fy), (iy + 1, fy)] {
            if row < 0 || row as usize >= h {
                continue;
            }
            let offset = row as usize * w;
            if ix >= 0 && (ix as usize) < w {
                out[offset + ix as usize] += flux * (1. - fx) * wy;
            }
            if ix + 1 >= 0 && ((ix + 1) as usize) < w {
                out[offset + (ix + 1) as usize] += flux * fx * wy;
            }
        }
    }

    fn deposit_quad(&self, quad: [[f32; 2]; 4], src: [f32; 4], out: &mut [f32], w: usize) {
        if self.valid <= 1e-5 {
            return;
        }
        let Some(footprint) = QuadFootprint::new(quad) else {
            self.deposit(src, out, w);
            return;
        };
        let flux = self.energy(src);
        let h = out.len() / w;
        footprint.for_each_pixel(w, h, |ix, iy, share| {
            out[iy * w + ix] += flux * share;
        });
    }
}

#[derive(Clone, Copy)]
enum QuadKind {
    Rect {
        inv_area: f64,
    },
    Convex {
        vertices: [[f64; 2]; 4],
        inv_area: f64,
    },
    Split {
        tri_a: [[f64; 2]; 3],
        tri_b: [[f64; 2]; 3],
        inv_area: f64,
    },
}

#[derive(Clone, Copy)]
struct QuadFootprint {
    lo: [f64; 2],
    hi: [f64; 2],
    kind: QuadKind,
}

#[derive(Clone, Copy)]
struct StackPoly {
    vertices: [[f64; 2]; 8],
    len: usize,
}

impl StackPoly {
    fn clip(points: &[[f64; 2]], axis: usize, edge: f64, keep_high: bool) -> Self {
        let mut next = Self {
            vertices: [[0.; 2]; 8],
            len: 0,
        };
        let Some(&last) = points.last() else {
            return next;
        };
        let mut prev = last;
        let mut prev_in = (prev[axis] >= edge) == keep_high;
        for &pt in points {
            let inside = (pt[axis] >= edge) == keep_high;
            if inside != prev_in {
                let denom = pt[axis] - prev[axis];
                if denom.abs() > 1e-18 {
                    let t = ((edge - prev[axis]) / denom).clamp(0., 1.);
                    next.push([
                        prev[0] + (pt[0] - prev[0]) * t,
                        prev[1] + (pt[1] - prev[1]) * t,
                    ]);
                }
            }
            if inside {
                next.push(pt);
            }
            prev = pt;
            prev_in = inside;
        }
        next
    }

    fn push(&mut self, v: [f64; 2]) {
        if self.len < 8 {
            self.vertices[self.len] = v;
            self.len += 1;
        }
    }

    fn slice(&self) -> &[[f64; 2]] {
        &self.vertices[..self.len]
    }

    fn strip(points: &[[f64; 2]], axis: usize, k: usize) -> Self {
        let lower = Self::clip(points, axis, k as f64, true);
        Self::clip(lower.slice(), axis, k as f64 + 1., false)
    }
}

fn poly_area(points: &[[f64; 2]]) -> f64 {
    if points.len() < 3 {
        return 0.;
    }
    let b = points[0];
    let mut twice = 0.;
    for pair in points[1..].windows(2) {
        let u = [pair[0][0] - b[0], pair[0][1] - b[1]];
        let v = [pair[1][0] - b[0], pair[1][1] - b[1]];
        twice += u[0] * v[1] - u[1] * v[0];
    }
    twice.abs() * 0.5
}

fn overlap_1d(i: usize, lo: f64, hi: f64) -> f64 {
    (hi.min(i as f64 + 1.) - lo.max(i as f64)).max(0.)
}

fn is_convex_quad(q: &[[f64; 2]; 4]) -> bool {
    let mut sign = 0i8;
    for k in 0..4 {
        let a = q[k];
        let b = q[(k + 1) % 4];
        let c = q[(k + 2) % 4];
        let cross = (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]);
        if cross.abs() > 1e-12 {
            let s = if cross > 0. { 1 } else { -1 };
            if sign == 0 {
                sign = s;
            } else if sign != s {
                return false;
            }
        }
    }
    sign != 0
}

impl QuadFootprint {
    fn new(quad: [[f32; 2]; 4]) -> Option<Self> {
        if quad.iter().any(|p| !p[0].is_finite() || !p[1].is_finite()) {
            return None;
        }
        let q = quad.map(|p| [f64::from(p[0]), f64::from(p[1])]);
        let mut lo = [f64::INFINITY; 2];
        let mut hi = [f64::NEG_INFINITY; 2];
        for p in q {
            lo[0] = lo[0].min(p[0]);
            lo[1] = lo[1].min(p[1]);
            hi[0] = hi[0].max(p[0]);
            hi[1] = hi[1].max(p[1]);
        }
        let kind = if is_convex_quad(&q) {
            let area = poly_area(&q);
            if area < 1e-4 {
                return None;
            }
            let bounding = (hi[0] - lo[0]) * (hi[1] - lo[1]);
            if (bounding - area).abs() <= 1e-5 * area {
                QuadKind::Rect {
                    inv_area: 1. / area,
                }
            } else {
                QuadKind::Convex {
                    vertices: q,
                    inv_area: 1. / area,
                }
            }
        } else {
            let tri_a = [q[0], q[1], q[2]];
            let tri_b = [q[0], q[2], q[3]];
            let total = poly_area(&tri_a) + poly_area(&tri_b);
            if total < 1e-4 {
                return None;
            }
            QuadKind::Split {
                tri_a,
                tri_b,
                inv_area: 1. / total,
            }
        };
        Some(Self { lo, hi, kind })
    }

    fn pixel_weight(&self, ix: usize, iy: usize) -> f32 {
        let fx = ix as f64;
        let fy = iy as f64;
        if self.hi[0] <= fx || self.lo[0] >= fx + 1. || self.hi[1] <= fy || self.lo[1] >= fy + 1. {
            return 0.;
        }
        let share = match self.kind {
            QuadKind::Rect { inv_area } => {
                overlap_1d(ix, self.lo[0], self.hi[0])
                    * overlap_1d(iy, self.lo[1], self.hi[1])
                    * inv_area
            }
            QuadKind::Convex { vertices, inv_area } => {
                let row = StackPoly::strip(&vertices, 1, iy);
                if row.len < 3 {
                    0.
                } else {
                    let cell = StackPoly::strip(row.slice(), 0, ix);
                    poly_area(cell.slice()) * inv_area
                }
            }
            QuadKind::Split {
                tri_a,
                tri_b,
                inv_area,
            } => {
                let mut sum = 0.;
                for tri in [&tri_a[..], &tri_b[..]] {
                    let row = StackPoly::strip(tri, 1, iy);
                    if row.len >= 3 {
                        let cell = StackPoly::strip(row.slice(), 0, ix);
                        sum += poly_area(cell.slice());
                    }
                }
                sum * inv_area
            }
        };
        share as f32
    }

    fn for_each_pixel(&self, w: usize, h: usize, mut visit: impl FnMut(usize, usize, f32)) {
        if self.hi[0] <= 0. || self.hi[1] <= 0. || self.lo[0] >= w as f64 || self.lo[1] >= h as f64
        {
            return;
        }
        let x0 = (self.lo[0].floor() as isize).clamp(0, w as isize) as usize;
        let x1 = (self.hi[0].ceil() as isize).clamp(0, w as isize) as usize;
        let y0 = (self.lo[1].floor() as isize).clamp(0, h as isize) as usize;
        let y1 = (self.hi[1].ceil() as isize).clamp(0, h as isize) as usize;
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        match self.kind {
            QuadKind::Rect { inv_area } => {
                for iy in y0..y1 {
                    let wy = overlap_1d(iy, self.lo[1], self.hi[1]) * inv_area;
                    if wy <= 0. {
                        continue;
                    }
                    for ix in x0..x1 {
                        let share = (wy * overlap_1d(ix, self.lo[0], self.hi[0])) as f32;
                        if share > 0. {
                            visit(ix, iy, share);
                        }
                    }
                }
            }
            QuadKind::Convex { vertices, inv_area } => {
                for iy in y0..y1 {
                    let row = StackPoly::strip(&vertices, 1, iy);
                    if row.len < 3 {
                        continue;
                    }
                    let mut r_lo = f64::INFINITY;
                    let mut r_hi = f64::NEG_INFINITY;
                    for pt in row.slice() {
                        r_lo = r_lo.min(pt[0]);
                        r_hi = r_hi.max(pt[0]);
                    }
                    let a = x0.max((r_lo.floor() as isize).max(0) as usize);
                    let b = x1.min((r_hi.ceil() as isize).clamp(0, w as isize) as usize);
                    for ix in a..b {
                        let cell = StackPoly::strip(row.slice(), 0, ix);
                        let share = (poly_area(cell.slice()) * inv_area) as f32;
                        if share > 0. {
                            visit(ix, iy, share);
                        }
                    }
                }
            }
            QuadKind::Split {
                tri_a,
                tri_b,
                inv_area,
            } => {
                for iy in y0..y1 {
                    let mut row_a = StackPoly::strip(&tri_a, 1, iy);
                    let mut row_b = StackPoly::strip(&tri_b, 1, iy);
                    if row_a.len < 3 {
                        row_a.len = 0;
                    }
                    if row_b.len < 3 {
                        row_b.len = 0;
                    }
                    if row_a.len == 0 && row_b.len == 0 {
                        continue;
                    }
                    for ix in x0..x1 {
                        let mut area = 0.;
                        if row_a.len >= 3 {
                            area += poly_area(StackPoly::strip(row_a.slice(), 0, ix).slice());
                        }
                        if row_b.len >= 3 {
                            area += poly_area(StackPoly::strip(row_b.slice(), 0, ix).slice());
                        }
                        let share = (area * inv_area) as f32;
                        if share > 0. {
                            visit(ix, iy, share);
                        }
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
struct AffineFrame {
    dp_du: [f32; 2],
    dp_dv: [f32; 2],
}

impl AffineFrame {
    fn from_corners(corners: &[Landing; 4], span: usize) -> Option<Self> {
        let inv = 1. / span as f32;
        let v = corners.map(|c| c.valid > 0.);
        let (dp_du, dp_dv) = match v {
            [true, true, _, true] => (
                [
                    (corners[1].x - corners[0].x) * inv,
                    (corners[1].y - corners[0].y) * inv,
                ],
                [
                    (corners[3].x - corners[0].x) * inv,
                    (corners[3].y - corners[0].y) * inv,
                ],
            ),
            [false, true, true, true] => {
                let p0x = corners[1].x + corners[3].x - corners[2].x;
                let p0y = corners[1].y + corners[3].y - corners[2].y;
                (
                    [(corners[1].x - p0x) * inv, (corners[1].y - p0y) * inv],
                    [(corners[3].x - p0x) * inv, (corners[3].y - p0y) * inv],
                )
            }
            [true, false, true, true] => (
                [
                    (corners[2].x - corners[3].x) * inv,
                    (corners[2].y - corners[3].y) * inv,
                ],
                [
                    (corners[3].x - corners[0].x) * inv,
                    (corners[3].y - corners[0].y) * inv,
                ],
            ),
            [true, true, true, false] => (
                [
                    (corners[1].x - corners[0].x) * inv,
                    (corners[1].y - corners[0].y) * inv,
                ],
                [
                    (corners[2].x - corners[1].x) * inv,
                    (corners[2].y - corners[1].y) * inv,
                ],
            ),
            _ => return None,
        };
        Some(Self { dp_du, dp_dv })
    }

    fn extrapolate(self, corners: &mut [Landing; 4], qu0: usize, qv0: usize, span: usize) {
        let coords = [
            [qu0 as f32, qv0 as f32],
            [(qu0 + span) as f32, qv0 as f32],
            [(qu0 + span) as f32, (qv0 + span) as f32],
            [qu0 as f32, (qv0 + span) as f32],
        ];
        let Some(anchor) = corners.iter().position(|c| c.valid > 0.) else {
            return;
        };
        let aq = coords[anchor];
        let ap = [corners[anchor].x, corners[anchor].y];
        for (i, c) in corners.iter_mut().enumerate() {
            if c.valid > 0. {
                continue;
            }
            let du = coords[i][0] - aq[0];
            let dv = coords[i][1] - aq[1];
            c.x = ap[0] + self.dp_du[0] * du + self.dp_dv[0] * dv;
            c.y = ap[1] + self.dp_du[1] * du + self.dp_dv[1] * dv;
        }
    }
}

struct FieldCell {
    qu0: usize,
    qv0: usize,
    span: usize,
    corners: Vec<[Landing; 4]>,
    slides: Vec<[Landing; 4]>,
}

impl FieldCell {
    fn center_q(&self) -> [f32; 2] {
        [
            self.qu0 as f32 + 0.5 * self.span as f32,
            self.qv0 as f32 + 0.5 * self.span as f32,
        ]
    }
}

struct FieldMesh {
    denom: usize,
    cells: Vec<FieldCell>,
}

fn fill_invalid_with_mean(corners: &mut [Landing; 4]) {
    let mut sum = [0f32; 2];
    let mut count = 0usize;
    for c in corners.iter() {
        if c.valid > 0. {
            sum[0] += c.x;
            sum[1] += c.y;
            count += 1;
        }
    }
    if count == 0 || count == 4 {
        return;
    }
    let mean = [sum[0] / count as f32, sum[1] / count as f32];
    for c in corners.iter_mut() {
        if c.valid <= 0. {
            c.x = mean[0];
            c.y = mean[1];
        }
    }
}

fn finalize_layer_extrapolation<'a>(
    items: impl Iterator<Item = ([f32; 2], usize, usize, usize, &'a mut [Landing; 4])>,
) {
    let mut collected: Vec<([f32; 2], usize, usize, usize, &mut [Landing; 4])> = items.collect();
    let mut frames: Vec<([f32; 2], AffineFrame)> = Vec::new();
    for (center, _, _, span, corners) in &collected {
        if let Some(frame) = AffineFrame::from_corners(corners, *span) {
            frames.push((*center, frame));
        }
    }
    for (center, qu0, qv0, span, corners) in &mut collected {
        let valid_count = corners.iter().filter(|c| c.valid > 0.).count();
        if valid_count == 0 || valid_count == 4 {
            continue;
        }
        if let Some(local) = AffineFrame::from_corners(corners, *span) {
            local.extrapolate(corners, *qu0, *qv0, *span);
        } else if let Some((_, nearest)) = frames.iter().min_by(|a, b| {
            let da = (a.0[0] - center[0]).powi(2) + (a.0[1] - center[1]).powi(2);
            let db = (b.0[0] - center[0]).powi(2) + (b.0[1] - center[1]).powi(2);
            da.total_cmp(&db)
        }) {
            nearest.extrapolate(corners, *qu0, *qv0, *span);
        } else {
            fill_invalid_with_mean(corners);
        }
    }
}

fn owned_pixels(q0: usize, q1: usize, denom: usize, dim: usize) -> std::ops::Range<usize> {
    if dim == 0 || denom == 0 || q0 >= q1 {
        return 0..0;
    }
    let lo_num = q0 * 2 * dim;
    let mut start = if lo_num <= denom {
        0
    } else {
        (lo_num - denom).div_ceil(2 * denom)
    };
    while start > 0 && (2 * (start - 1) + 1) * denom >= lo_num {
        start -= 1;
    }
    while start < dim && (2 * start + 1) * denom < lo_num {
        start += 1;
    }
    let hi_num = q1 * 2 * dim;
    let mut end = (hi_num + denom).saturating_sub(1) / (2 * denom);
    end = end.min(dim);
    while end < dim && (2 * end + 1) * denom < hi_num {
        end += 1;
    }
    while end > start && (2 * (end - 1) + 1) * denom >= hi_num {
        end -= 1;
    }
    start..end
}

fn bilerp(corners: &[Landing; 4], u: f32, v: f32) -> Landing {
    corners[0]
        .lerp(corners[1], u)
        .lerp(corners[3].lerp(corners[2], u), v)
}

fn needs_subdivision(c: &[Landing; 4], mid: Landing, tol_px: f32) -> bool {
    let valid_count = c.iter().filter(|p| p.valid > 0.).count() + usize::from(mid.valid > 0.);
    if valid_count == 0 {
        return false;
    }
    if valid_count < 5 {
        return true;
    }
    let pred_x = 0.25 * (c[0].x + c[1].x + c[2].x + c[3].x);
    let pred_y = 0.25 * (c[0].y + c[1].y + c[2].y + c[3].y);
    if (pred_x - mid.x).hypot(pred_y - mid.y) > tol_px {
        return true;
    }
    let mut lo_w = f32::INFINITY;
    let mut hi_w = 0f32;
    for p in c.iter().chain(std::iter::once(&mid)) {
        let w = p.weight[0].abs();
        lo_w = lo_w.min(w);
        hi_w = hi_w.max(w);
    }
    hi_w > 1e-3 && (hi_w - lo_w) > 0.25 * hi_w
}

#[derive(Clone, Copy)]
struct Target<'a> {
    raster: Option<&'a gpu::Device>,
    meter: Parameter,
    camera: &'a Train<'a>,
    pairs: &'a [([usize; 2], f64)],
    progress: &'a Progress,
    width: usize,
    height: usize,
    grid_base: usize,
    max_depth: u8,
    tol_px: f32,
    layers: usize,
    offset: usize,
    rays: usize,
    measured: bool,
    general: bool,
    plate_width: f64,
    spectral: bool,
    path: Option<[usize; 2]>,
    refined_bands: usize,
}
impl Target<'_> {
    fn point(&self, object: V, pupil: V, depth: f64, nm: f64) -> Option<Landing> {
        let t = self.camera;
        let ray = t.launch(object, pupil, depth)?;
        let row = object.y / t.source.half;
        let trace = |light| t.follow(ray, nm, light, self.path, |_| {});
        let mut src = t.source.clone();
        if self.measured {
            src.light.degree = 0.;
            src.light.ellipticity = 0.;
            src.light.gradient = 0.;
        }
        let hit = trace(Stokes::emit(&src, row, nm))?;
        let base = self.meter.read(hit.light);
        let mut weight = [base, 0., 0., 0.];
        if self.measured {
            src.light.degree = 1.;
            for (i, (axis, ellipticity)) in super::super::light::BASIS.into_iter().enumerate() {
                src.light.axis = axis;
                src.light.ellipticity = ellipticity;
                weight[i + 1] = self.meter.read(trace(Stokes::emit(&src, row, nm))?.light) - base;
            }
        }
        if !self.measured && src.light.highlights {
            src.light.degree = 0.;
            let diffuse = self.meter.read(trace(Stokes::emit(&src, row, nm))?.light);
            weight = [diffuse, base - diffuse, 0., 0.];
        }
        Some(self.landing(hit, weight, ray.direction.dot(&t.source.axis().push(0.))))
    }
    fn landing(&self, hit: super::train::Hit, weight: [f64; 4], cos: f64) -> Landing {
        let pitch = self.plate_width / self.width as f64;
        let emission = self.camera.source.angular_radiance(cos);
        Landing {
            // Looking from the back of the plate reverses its horizontal axis.
            x: ((self.width - 1) as f64 * 0.5 - hit.point.x / pitch) as f32,
            y: ((self.height - 1) as f64 * 0.5
                + hit.point.y * self.height as f64 / (2. * self.camera.plate.half))
                as f32,
            weight: weight.map(|a| {
                (a * emission * cos.powi(3) / (1. + hit.slope.norm_squared()).sqrt()) as f32
            }),
            valid: 1.,
        }
    }
    fn depth(&self, i: usize) -> f64 {
        let settings = self.camera.settings;
        if self.layers == 1 {
            0.
        } else {
            (i as f64 / (self.layers - 1) as f64 - settings.focus) * settings.span
        }
    }
    fn sequential_mesh(&self, nm: f64, pupil: V, power: f64) -> FieldMesh {
        let denom = self.grid_base << self.max_depth;
        let step0 = 1usize << self.max_depth;
        let scale = self.camera.source.half;
        let aspect = self.width as f64 / self.height as f64;
        let coord = |q: usize| scale * (2. * q as f64 / denom as f64 - 1.);
        let mut cache: std::collections::HashMap<(usize, usize), Vec<Landing>> =
            std::collections::HashMap::new();
        let sample = |cache: &mut std::collections::HashMap<(usize, usize), Vec<Landing>>,
                      qu: usize,
                      qv: usize|
         -> Vec<Landing> {
            cache
                .entry((qu, qv))
                .or_insert_with(|| {
                    let obj = V::new(coord(qu) * aspect, coord(qv));
                    (0..self.layers)
                        .map(|l| {
                            self.point(obj, pupil, self.depth(l), nm)
                                .map(|mut pt| {
                                    pt.weight = pt.weight.map(|w| w * power as f32);
                                    pt
                                })
                                .unwrap_or_default()
                        })
                        .collect()
                })
                .clone()
        };
        let mut stack = Vec::with_capacity(self.grid_base * self.grid_base);
        for gy in (0..self.grid_base).rev() {
            for gx in (0..self.grid_base).rev() {
                stack.push((gx * step0, gy * step0, step0, 0u8));
            }
        }
        let mut cells = Vec::new();
        while let Some((qu0, qv0, span, depth)) = stack.pop() {
            let px_x = owned_pixels(qu0, qu0 + span, denom, self.width);
            let px_y = owned_pixels(qv0, qv0 + span, denom, self.height);
            if px_x.is_empty() || px_y.is_empty() {
                continue;
            }
            let c00 = sample(&mut cache, qu0, qv0);
            let c10 = sample(&mut cache, qu0 + span, qv0);
            let c11 = sample(&mut cache, qu0 + span, qv0 + span);
            let c01 = sample(&mut cache, qu0, qv0 + span);
            let px_w = (span * self.width) as f32 / denom as f32;
            let px_h = (span * self.height) as f32 / denom as f32;
            let can_split = depth < self.max_depth && (px_w > 1.25 || px_h > 1.25);
            let mut split = false;
            if can_split {
                let half = span / 2;
                let mid = sample(&mut cache, qu0 + half, qv0 + half);
                let mut any_valid = false;
                for l in 0..self.layers {
                    let corners = [c00[l], c10[l], c11[l], c01[l]];
                    any_valid |= corners.iter().any(|p| p.valid > 0.) || mid[l].valid > 0.;
                    if needs_subdivision(&corners, mid[l], self.tol_px) {
                        split = true;
                    }
                }
                if !any_valid {
                    continue;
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
                let corners: Vec<[Landing; 4]> = (0..self.layers)
                    .map(|l| [c00[l], c10[l], c11[l], c01[l]])
                    .collect();
                if corners
                    .iter()
                    .any(|layer| layer.iter().any(|p| p.valid > 0.))
                {
                    cells.push(FieldCell {
                        qu0,
                        qv0,
                        span,
                        corners,
                        slides: vec![],
                    });
                }
            }
        }
        for l in 0..self.layers {
            finalize_layer_extrapolation(cells.iter_mut().map(|c| {
                let center = c.center_q();
                (center, c.qu0, c.qv0, c.span, &mut c.corners[l])
            }));
        }
        FieldMesh { denom, cells }
    }
    fn qmc_seed(&self) -> u32 {
        match self.path {
            None => 0x517c_c1b7,
            Some([a, b]) => {
                ((a as u32).wrapping_mul(0x9e37_79b1)) ^ ((b as u32).wrapping_mul(0x85eb_ca6b))
            }
        }
    }

    fn effective_bands(&self, single: Option<f64>) -> usize {
        let mut bands = self.camera.settings.spectrum.bands;
        if self.spectral && single.is_none() && bands == 3 {
            bands = 31;
        }
        bands.max(self.refined_bands)
    }

    pub(super) fn sample_at(
        &self,
        channel: usize,
        single: Option<f64>,
        sample_idx: usize,
    ) -> (V, (f64, f64)) {
        let qmc = super::super::qmc::sample(sample_idx, self.qmc_seed());
        let bands = self.effective_bands(single);
        let spec = self
            .camera
            .settings
            .spectrum
            .sample_at(channel, single, qmc.lambda_u, bands);
        (qmc.pupil, spec)
    }

    fn exposures_for_batch(
        &self,
        batch: BatchSpec,
    ) -> (super::ghosts::Stray, Vec<(Self, f32)>, usize, usize) {
        let mut stray = self.camera.settings.stray;
        stray.isolate(
            stray
                .only
                .filter(|path| self.pairs.iter().any(|p| p.0 == *path)),
        );
        let photo = self.camera.source.is_photo_source();
        let (p_offset, p_count) = batch.range(self.rays, (self.rays / 2).max(2));
        let (direct_offset, direct_rays) = if !photo && self.rays == 1 {
            (0, 1)
        } else {
            (p_offset, p_count)
        };
        let mut paths = vec![];
        if !stray.active || stray.only.is_none() {
            paths.push((
                Self {
                    offset: direct_offset,
                    rays: direct_rays,
                    ..*self
                },
                1.,
            ));
        }
        if stray.active {
            let full_ghost = self.rays.clamp(4, 64);
            let (g_offset, g_rays) = if stray.only.is_some() {
                (direct_offset, direct_rays)
            } else {
                match batch {
                    BatchSpec::Full => (0, full_ghost),
                    BatchSpec::Coarse => (0, (full_ghost / 2).max(2).min(full_ghost)),
                    BatchSpec::Slice { offset, count } => {
                        if offset < self.rays && offset + count <= self.rays {
                            let coarse_g = (full_ghost / 2).max(2).min(full_ghost);
                            (coarse_g, (full_ghost - coarse_g).max(2))
                        } else {
                            (offset, count.clamp(4, 64))
                        }
                    }
                }
            };
            for &(pair, _) in self.pairs {
                if stray.only.is_some_and(|path| path != pair) {
                    continue;
                }
                paths.push((
                    Self {
                        path: Some(pair),
                        offset: g_offset,
                        rays: g_rays,
                        ..*self
                    },
                    stray.boost as f32,
                ));
            }
        }
        (stray, paths, p_offset, p_count)
    }

    fn composite_halves(
        &self,
        source: &Samples<'_>,
        c: usize,
        single: Option<f64>,
        depth: &[u8],
        batch: BatchSpec,
        cancel: &AtomicBool,
    ) -> Option<(Vec<f32>, Vec<f32>, f32)> {
        let (stray, exposures, _, _) = self.exposures_for_batch(batch);
        let pixels = self.components(source, c);
        let mut sum_even: Option<Vec<f32>> = None;
        let mut sum_odd: Option<Vec<f32>> = None;
        let mut fraction = 0.;
        for (target, weight) in exposures {
            let (mut even, mut odd, coverage) =
                target.channel_halves(&pixels, single, depth, cancel)?;
            if sum_even.is_none() {
                fraction = coverage;
            }
            if let (Some(te), Some(to)) = (&mut sum_even, &mut sum_odd) {
                for (a, b) in even.iter().zip(te) {
                    *b += a * weight;
                }
                for (a, b) in odd.iter().zip(to) {
                    *b += a * weight;
                }
            } else {
                if weight != 1. {
                    for v in &mut even {
                        *v *= weight;
                    }
                    for v in &mut odd {
                        *v *= weight;
                    }
                }
                sum_even = Some(even);
                sum_odd = Some(odd);
            }
        }
        let mut even = sum_even?;
        let mut odd = sum_odd?;
        if self.meter == Parameter::I {
            stray.diffuse(&mut even, self.width);
            stray.diffuse(&mut odd, self.width);
        } else {
            let factor = 1. - stray.scatter as f32;
            for value in &mut even {
                *value *= factor;
            }
            for value in &mut odd {
                *value *= factor;
            }
        }
        Some((even, odd, fraction))
    }

    fn gain(&self, n: usize) -> f32 {
        let camera = self.camera;
        let aperture = if self.general {
            camera.open_gain()
        } else {
            let (radius, distance) = camera.entrance();
            (radius / distance * 140. / 29.).powi(2)
        };
        (camera.plate.light.power * aperture / n as f64) as f32
    }

    fn components<'b>(&self, source: &'b Samples<'_>, band: usize) -> Channel<'b> {
        let part = self.camera.source;
        let angular = source
            .angular(part.negative)
            .filter(|_| part.is_photo_source());
        Channel {
            angular,
            data: if angular.is_some() {
                vec![]
            } else {
                (0..self.width * self.height)
                    .map(|i| source.channel(part, i, band))
                    .collect()
            },
            slides: [false, true].map(|neg| source.image(neg).map(|light| light.rgb.as_slice())),
            band,
        }
    }
    fn channel_halves(
        &self,
        pixels: &Channel<'_>,
        single: Option<f64>,
        depth: &[u8],
        cancel: &AtomicBool,
    ) -> Option<(Vec<f32>, Vec<f32>, f32)> {
        if let Some(device) = self.raster
            && pixels.angular.is_none()
        {
            match device.channel(self, pixels, single, cancel) {
                Ok(halves) => {
                    self.progress.record_gpu_raster();
                    return Some(halves);
                }
                Err(_) if cancel.load(Ordering::Relaxed) => return None,
                Err(error) => {
                    tracing::debug!(%error, "Full-field channel fell back to CPU rasterization")
                }
            }
        }
        let count = self.width * self.height;
        let mut out_even = vec![0.; count];
        let mut out_odd = vec![0.; count];
        let mut accepted = 0.;
        let mut received = if self.general {
            vec![0_f32; count]
        } else {
            vec![]
        };
        let n = self.rays.max(1);
        let mut count_even = 0usize;
        let mut count_odd = 0usize;
        for i in 0..n {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let sample_idx = self.offset + i;
            let even = (sample_idx & 1) == 0;
            if even {
                count_even += 1;
            } else {
                count_odd += 1;
            }
            let (pupil, (nm, power)) = self.sample_at(pixels.band, single, sample_idx);
            let pixels = pixels.incident(self, pupil, cancel)?;
            let out_buf = if n == 1 || even {
                &mut out_even
            } else {
                &mut out_odd
            };
            self.projections(
                (nm, power),
                pupil,
                &pixels,
                depth,
                cancel,
                |_, mesh, src| {
                    self.raster_mesh(mesh, depth, |idx, p, quad| {
                        if self.on_plate(p) {
                            if self.general {
                                received[idx] = received[idx].max(p.valid);
                            } else {
                                accepted += f64::from(p.valid);
                            }
                        }
                        p.deposit_quad(quad, src[idx], out_buf, self.width);
                    });
                },
            )?;
            if self.general {
                accepted += received.iter().copied().map(f64::from).sum::<f64>();
                received.fill(0.);
            }
            self.progress.advance();
        }
        self.normalize_replicas(&mut out_even, &mut out_odd, [count_even, count_odd]);
        Some((out_even, out_odd, (accepted / (n * count) as f64) as f32))
    }

    fn normalize_replicas(&self, even: &mut [f32], odd: &mut [f32], counts: [usize; 2]) {
        for (buf, n) in [(&mut *even, counts[0]), (&mut *odd, counts[1])] {
            let gain = self.gain(n.max(1));
            buf.iter_mut().for_each(|v| *v *= gain);
        }
        if counts.iter().sum::<usize>() == 1 {
            odd.copy_from_slice(even);
        }
    }

    fn on_plate(&self, p: Landing) -> bool {
        p.x >= -0.5
            && p.x < self.width as f32 - 0.5
            && p.y >= -0.5
            && p.y < self.height as f32 - 0.5
    }

    fn raster_mesh(
        &self,
        mesh: &FieldMesh,
        depth: &[u8],
        visit: impl FnMut(usize, Landing, [[f32; 2]; 4]),
    ) {
        self.raster_mesh_in(mesh, depth, None, visit)
    }

    fn raster_mesh_in(
        &self,
        mesh: &FieldMesh,
        depth: &[u8],
        window: Option<detector::Window>,
        mut visit: impl FnMut(usize, Landing, [[f32; 2]; 4]),
    ) {
        self.raster_corners_in(
            mesh.denom,
            mesh.cells
                .iter()
                .map(|c| (c.qu0, c.qv0, c.span, c.corners.as_slice())),
            depth,
            window,
            &mut visit,
        );
    }

    fn raster_corners_in<'b>(
        &self,
        denom: usize,
        cells: impl Iterator<Item = (usize, usize, usize, &'b [[Landing; 4]])>,
        depth: &[u8],
        window: Option<detector::Window>,
        visit: &mut impl FnMut(usize, Landing, [[f32; 2]; 4]),
    ) {
        for (qu0, qv0, span, layers) in cells {
            if let Some(roi) = window
                && !roi.overlaps_layers(layers)
            {
                continue;
            }
            let px_x = owned_pixels(qu0, qu0 + span, denom, self.width);
            let px_y = owned_pixels(qv0, qv0 + span, denom, self.height);
            if px_x.is_empty() || px_y.is_empty() {
                continue;
            }
            let inv_span = 1. / span as f32;
            let scale_x = denom as f32 / self.width as f32;
            let scale_y = denom as f32 / self.height as f32;
            let eval_corner = |u: f32, v: f32, z: Option<f32>| -> Landing {
                match z {
                    None => bilerp(&layers[0], u, v),
                    Some(z) => {
                        let lo = (z as usize).min(self.layers - 1);
                        let hi = (lo + 1).min(self.layers - 1);
                        bilerp(&layers[lo], u, v).lerp(bilerp(&layers[hi], u, v), z.fract())
                    }
                }
            };
            for y in px_y {
                let v0 = ((y as f32 * scale_y - qv0 as f32) * inv_span).clamp(0., 1.);
                let v_mid = (((y as f32 + 0.5) * scale_y - qv0 as f32) * inv_span).clamp(0., 1.);
                let v1 = (((y + 1) as f32 * scale_y - qv0 as f32) * inv_span).clamp(0., 1.);
                for x in px_x.clone() {
                    let idx = y * self.width + x;
                    let u0 = ((x as f32 * scale_x - qu0 as f32) * inv_span).clamp(0., 1.);
                    let u_mid =
                        (((x as f32 + 0.5) * scale_x - qu0 as f32) * inv_span).clamp(0., 1.);
                    let u1 = (((x + 1) as f32 * scale_x - qu0 as f32) * inv_span).clamp(0., 1.);
                    let z = (self.layers > 1)
                        .then(|| depth[idx] as f32 * (self.layers - 1) as f32 / 255.);
                    let center = eval_corner(u_mid, v_mid, z);
                    let c00 = eval_corner(u0, v0, z);
                    let c10 = eval_corner(u1, v0, z);
                    let c11 = eval_corner(u1, v1, z);
                    let c01 = eval_corner(u0, v1, z);
                    let quad = [
                        [c00.x + 0.5, c00.y + 0.5],
                        [c10.x + 0.5, c10.y + 0.5],
                        [c11.x + 0.5, c11.y + 0.5],
                        [c01.x + 0.5, c01.y + 0.5],
                    ];
                    visit(idx, center, quad);
                }
            }
        }
    }
}

/// Stokes samples for one RGB channel and the independent transmissions
/// on positive and negative slides traversed later in the apparatus.
#[derive(Clone)]
struct Channel<'a> {
    angular: Option<&'a clip_optics::lightfield::Stack>,
    data: Vec<[f32; 4]>,
    slides: [Option<&'a [[f32; 3]]>; 2],
    band: usize,
}

impl Channel<'_> {
    /// Both image formation and backtracking consume exactly the same
    /// bundle of incident Stokes vectors. Slides modulate them later.
    fn incident(
        &self,
        target: &Target<'_>,
        pupil: V,
        cancel: &AtomicBool,
    ) -> Option<std::borrow::Cow<'_, Self>> {
        let Some(field) = self.angular else {
            return Some(std::borrow::Cow::Borrowed(self));
        };
        let aim = target.camera.aim_at(pupil, target.general);
        let data = field
            .illuminate(aim, 2. * target.camera.source.half, self.band, cancel)
            .ok()?;
        Some(std::borrow::Cow::Owned(Self {
            data,
            angular: None,
            slides: self.slides,
            band: self.band,
        }))
    }
}

type HalfChannels = [(Vec<f32>, Vec<f32>, f32); 3];

struct Sampling {
    quality: Quality,
    single: Option<f64>,
    rays: usize,
    static_rays: usize,
    grid_base: usize,
    max_depth: u8,
    tol_px: f32,
    spectral: bool,
}

impl Sampling {
    fn new(scene: &[Part], settings: &Settings, quality: Quality, single: Option<f64>) -> Self {
        let spectral = super::super::spectrum::uses_spectral(scene);
        let bands = if spectral && settings.spectrum.bands == 3 {
            31
        } else {
            settings.spectrum.bands
        };
        let live = quality == Quality::Live;
        let required = if single.is_some() { 1 } else { bands };
        let rays = if live {
            8
        } else if matches!(quality, Quality::Draft(_)) {
            (settings.rays / 2).max(4)
        } else {
            settings.rays.max(required)
        };
        // A parallel slide projector sends the same ray through every pupil
        // sample. Trace it once per wavelength unless an element scatters it.
        let scatter = scene
            .iter()
            .any(|p| !p.muted && matches!(p.kind, Kind::Grating | Kind::Diffuser));
        let static_rays = if scatter {
            rays
        } else if required <= 3 {
            1
        } else {
            rays.min(required)
        };
        let draft = matches!(quality, Quality::Draft(_));
        let mut grid_base = if live {
            4
        } else if draft {
            6
        } else {
            8
        };
        if scene.iter().any(|p| !p.muted && p.kind == Kind::SlitMask) {
            grid_base = grid_base.max(16);
        }
        let fresnel_zones = scene
            .iter()
            .filter(|p| !p.muted && p.kind == Kind::Fresnel)
            .map(|p| usize::from(p.fresnel_zones))
            .max()
            .unwrap_or(0);
        if fresnel_zones > 0 {
            grid_base = grid_base.max(
                (fresnel_zones * 2).clamp(if live { 6 } else { 8 }, if live { 12 } else { 20 }),
            );
        }
        let max_depth = if grid_base >= 16 && live {
            1
        } else if grid_base >= 16 || live || draft {
            2
        } else {
            3
        };
        let tol_px = if live {
            0.75
        } else if draft {
            0.5
        } else {
            0.35
        };
        Self {
            quality,
            single,
            rays,
            static_rays,
            grid_base,
            max_depth,
            tol_px,
            spectral,
        }
    }
}

impl Target<'_> {
    fn samples(&self, batch: BatchSpec) -> usize {
        let (_, paths, _, _) = self.exposures_for_batch(batch);
        paths.into_iter().map(|(t, _)| t.rays).sum()
    }
    fn channels_halves(
        &self,
        source: &Samples<'_>,
        single: Option<f64>,
        depth: &[u8],
        batch: BatchSpec,
        cancel: &AtomicBool,
    ) -> Option<HalfChannels> {
        std::thread::scope(|scope| {
            let jobs = std::array::from_fn::<_, 3, _>(|c| {
                scope.spawn(move || self.composite_halves(source, c, single, depth, batch, cancel))
            });
            jobs.into_iter()
                .map(|job| job.join().ok().flatten())
                .collect::<Option<Vec<_>>>()
        })?
        .try_into()
        .ok()
    }
}

fn combine_halves(
    targets: &[Target<'_>],
    source: &Samples<'_>,
    depth: &[u8],
    single: Option<f64>,
    batch: BatchSpec,
    cancel: &AtomicBool,
) -> Option<HalfChannels> {
    let mut sum: Option<HalfChannels> = None;
    for target in targets {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let channels = target.channels_halves(source, single, depth, batch, cancel)?;
        if let Some(total) = &mut sum {
            for ((dst_e, dst_o, fraction), (add_e, add_o, f)) in total.iter_mut().zip(channels) {
                for (a, b) in dst_e.iter_mut().zip(add_e) {
                    *a += b;
                }
                for (a, b) in dst_o.iter_mut().zip(add_o) {
                    *a += b;
                }
                *fraction += f;
            }
        } else {
            sum = Some(channels);
        }
    }
    let mut channels = sum?;
    for (_, _, f) in &mut channels {
        *f /= targets.len() as f32;
    }
    Some(channels)
}

struct Projectors<'a> {
    cameras: Vec<Train<'a>>,
    general: bool,
    slides: bool,
    reference: &'a Part,
    plate: &'a Part,
}
impl<'a> Projectors<'a> {
    fn new(scene: &'a [Part], settings: &'a Settings) -> Option<Self> {
        let plate = scene.iter().find(|p| p.kind == Kind::Plate && !p.muted)?;
        let slides = scene.iter().any(|p| p.kind == Kind::Slide && !p.muted);
        let sequential = Train::build(scene, settings)
            .ok()
            .filter(|t| t.source.limits.image == super::super::branch::Mode::Direct);
        let general = sequential.is_none();
        let cameras = if let Some(t) = sequential {
            vec![t]
        } else {
            scene
                .iter()
                .filter(|p| p.is_photo_source() || (slides && p.kind == Kind::Source && !p.muted))
                .map(|p| Train::open(scene, p, plate, settings))
                .collect()
        };
        let reference = Part::active_photo(scene).unwrap_or(cameras.first()?.source);
        Some(Self {
            cameras,
            general,
            slides,
            reference,
            plate,
        })
    }
}

struct Plan<'a> {
    setup: Projectors<'a>,
    sampling: Sampling,
    pairs: Vec<([usize; 2], f64)>,
    plate_width: f64,
    w: u32,
    h: u32,
    depth: Vec<u8>,
}

impl<'a> Plan<'a> {
    fn new(
        scene: &'a [Part],
        settings: &'a Settings,
        input: Input<'_>,
        single: Option<f64>,
        quality: Quality,
    ) -> Option<Self> {
        let [pw, ph] = input.radiance().size();
        let setup = Projectors::new(scene, settings)?;
        let reference = setup.reference;
        let plate_width = 2. * reference.half * f64::from(pw) / f64::from(ph);
        let sampling = Sampling::new(scene, settings, quality, single);
        let (w, h) = quality.dimensions([pw, ph]);
        let depth = input
            .depth
            .map(|d| {
                image::imageops::resize(d, w, h, image::imageops::FilterType::Triangle).into_raw()
            })
            .unwrap_or_default();
        let pairs = if settings.stray.active && !setup.general {
            super::ghosts::rank(&setup.cameras[0])
        } else {
            vec![]
        };
        Some(Self {
            setup,
            sampling,
            pairs,
            plate_width,
            w,
            h,
            depth,
        })
    }

    fn raster_device(
        &self,
        requested: bool,
        source: &Samples<'_>,
    ) -> Option<std::sync::Arc<gpu::Device>> {
        if !requested
            || self.setup.general
            || !self.depth.is_empty()
            || source.angular(false).is_some()
            || source.angular(true).is_some()
        {
            return None;
        }
        gpu::Device::shared()
            .inspect_err(|error| tracing::debug!(%error, "Full-field GPU rasterizer unavailable"))
            .ok()
    }

    fn targets<'b>(
        &'b self,
        progress: &'b Progress,
        measured: bool,
        meter: Parameter,
        raster: Option<&'b gpu::Device>,
    ) -> Vec<Target<'b>> {
        self.setup
            .cameras
            .iter()
            .map(|camera| {
                let photo = camera.source.is_photo_source();
                let target = Target {
                    raster,
                    refined_bands: 0,
                    meter,
                    progress,
                    pairs: &self.pairs,
                    camera,
                    general: self.setup.general,
                    plate_width: self.plate_width,
                    width: self.w as usize,
                    height: self.h as usize,
                    grid_base: self.sampling.grid_base,
                    max_depth: self.sampling.max_depth,
                    tol_px: self.sampling.tol_px,
                    layers: if !self.depth.is_empty() && photo {
                        3
                    } else {
                        1
                    },
                    offset: 0,
                    rays: if photo {
                        self.sampling.rays
                    } else {
                        self.sampling.static_rays
                    },
                    measured: measured && photo,
                    spectral: self.sampling.spectral,
                    path: None,
                };
                match self.sampling.quality.sampling() {
                    Some(budget) => target.refine(budget, self.sampling.single),
                    None => target,
                }
            })
            .collect()
    }
}

pub(in super::super) fn expose_batch(
    request: Request<'_, Parameter>,
    settings: &Settings,
    batch: BatchSpec,
    gpu_raster: bool,
) -> Option<BatchExposure> {
    let Request {
        scene,
        input,
        single,
        quality,
        cancel,
        progress,
        query,
    } = request;
    let plan = Plan::new(scene, settings, input, single, quality)?;
    let Input { map, .. } = input;
    let setup = &plan.setup;
    let (w, h) = (plan.w, plan.h);
    let (reference, plate) = (setup.reference, setup.plate);
    let source = input.prepare(scene, [w, h], cancel)?;
    let device = plan.raster_device(gpu_raster, &source);
    let targets = plan.targets(progress, map.is_some(), query, device.as_deref());
    progress.begin(
        "Pupil samples",
        3 * targets.iter().map(|t| t.samples(batch)).sum::<usize>(),
    );
    let mut halves = combine_halves(&targets, &source, &plan.depth, single, batch, cancel)?;
    drop(source);
    if !setup.slides {
        let mut aux: [(Vec<f32>, f32); 3] =
            std::array::from_fn(|_| (vec![0.; (w * h) as usize], 0.));
        super::super::plate::bleed_aux_sources(request, (w as usize, h as usize), &mut aux)?;
        for (c, (add, _)) in aux.into_iter().enumerate() {
            for ((e, o), v) in halves[c].0.iter_mut().zip(&mut halves[c].1).zip(add) {
                *e += v;
                *o += v;
            }
        }
    }
    let fraction = halves.iter().map(|c| c.2).sum::<f32>() / 3.;
    let mut mean_even = Rgb32FImage::new(w, h);
    let mut mean_odd = Rgb32FImage::new(w, h);
    for y in 0..h as usize {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        for x in 0..w as usize {
            let idx = y * w as usize + x;
            mean_even[(x as u32, y as u32)].0 = [0, 1, 2].map(|c| halves[c].0[idx]);
            mean_odd[(x as u32, y as u32)].0 = [0, 1, 2].map(|c| halves[c].1[idx]);
        }
    }
    drop(halves);
    let base_target = targets
        .iter()
        .find(|t| t.camera.source.is_photo_source())
        .or_else(|| targets.first())
        .map_or(1, |t| t.rays);
    let (offset, nominal) = batch.range(base_target, (base_target / 2).max(2));
    let count_even = (offset..offset + nominal)
        .filter(|idx| idx & 1 == 0)
        .count();
    let count_odd = nominal - count_even;
    Some(BatchExposure {
        mean_even,
        mean_odd,
        count_even,
        count_odd,
        nominal,
        next_offset: offset + nominal,
        base_target,
        height_ratio: (plate.half / reference.half) as f32,
        fraction,
    })
}

pub(in super::super) fn plate_extent(scene: &[Part], w: u32, h: u32) -> Option<[f64; 2]> {
    let plate = scene.iter().find(|p| p.kind == Kind::Plate && !p.muted)?;
    let reference = Part::active_photo(scene)
        .or_else(|| scene.iter().find(|p| p.kind == Kind::Source && !p.muted))?;
    Some([
        2. * reference.half * f64::from(w) / f64::from(h),
        2. * plate.half,
    ])
}

pub(in super::super) fn develop_linear(
    scene: &[Part],
    settings: &Settings,
    linear: Rgb32FImage,
    height_ratio: f32,
    fraction: f32,
    cancel: &AtomicBool,
    progress: &Progress,
) -> Option<Exposure> {
    if settings.camera.active {
        let (w, h) = linear.dimensions();
        let mm = plate_extent(scene, w, h)?;
        let count = (w * h) as usize;
        let channels: [(Vec<f32>, f32); 3] = std::array::from_fn(|c| {
            let mut ch = Vec::with_capacity(count);
            for px in linear.pixels() {
                ch.push(px.0[c]);
            }
            (ch, fraction)
        });
        return settings.camera.capture(
            super::sensor::Plate {
                progress,
                channels: &channels,
                w: w as usize,
                h: h as usize,
                mm,
            },
            (w.max(h) as usize).clamp(2, 4096),
            cancel,
        );
    }
    Exposure::develop(linear, height_ratio, fraction, true, cancel)
}

pub(in super::super) fn expose(
    scene: &[Part],
    settings: &Settings,
    input: Input,
    single: Option<f64>,
    quality: Quality,
    cancel: &AtomicBool,
    progress: &Progress,
) -> Option<Exposure> {
    record(
        Request {
            scene,
            input,
            single,
            quality,
            cancel,
            progress,
            query: Parameter::I,
        },
        settings,
    )
}

pub(in super::super) fn record(
    request: Request<'_, Parameter>,
    settings: &Settings,
) -> Option<Exposure> {
    let cancel = request.cancel;
    let progress = request.progress;
    let scene = request.scene;
    let batch = expose_batch(request, settings, BatchSpec::Full, false)?;
    let linear = batch.combined_linear();
    develop_linear(
        scene,
        settings,
        linear,
        batch.height_ratio,
        batch.fraction,
        cancel,
        progress,
    )
}
