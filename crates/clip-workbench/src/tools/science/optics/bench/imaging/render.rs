//! Interpolate the landing map of each pupil ray across the object field.
//! A point's ensemble of landings is its local PSF. Splat in linear light,
//! preserving relative throughput rather than normalizing away vignetting.
use super::super::{
    Part, V,
    capture::solve::{Map, Pixel},
    light::Stokes,
    plate::{Exposure, Progress, Quality},
};
use super::{
    Settings,
    train::{Train, pupil_sample},
};
use egui::ecolor::{gamma_u8_from_linear_f32, linear_f32_from_gamma_u8};
use image::{GrayImage, RgbaImage};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Default)]
struct Landing {
    x: f32,
    y: f32,
    weight: [f32; 3],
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
    fn deposit(&self, src: [f32; 3], out: &mut [f32], w: usize) {
        if self.valid <= 1e-5 {
            return;
        }
        let x = self.x;
        let y = self.y;
        let h = out.len() / w;
        if x <= -1. || y <= -1. || x >= w as f32 || y >= h as f32 {
            return;
        }
        let ix = x.floor() as isize;
        let iy = y.floor() as isize;
        let (fx, fy) = (x - ix as f32, y - iy as f32);
        let [i, q, u] = self.weight;
        let flux = i * src[0] + q * src[1] + u * src[2];
        for (row, wy) in [(iy, 1. - fy), (iy + 1, fy)] {
            if row as usize >= h {
                continue;
            }
            let offset = row as usize * w;
            if (ix as usize) < w {
                out[offset + ix as usize] += flux * (1. - fx) * wy;
            }
            if ((ix + 1) as usize) < w {
                out[offset + (ix + 1) as usize] += flux * fx * wy;
            }
        }
    }
}

// Extend just the coordinates into vignetted cells. Interpolating to the
// origin, or renormalizing positions, collapses the cell into a bright line.
fn extend_edges(grid: &mut [Landing], side: usize) {
    if grid.iter().all(|p| p.valid > 0.) {
        return;
    }
    for i in 0..grid.len() {
        if grid[i].valid > 0. {
            continue;
        }
        let x = i % side;
        for delta in [1, -1, side as isize, -(side as isize)] {
            if (delta == 1 && x + 2 >= side) || (delta == -1 && x < 2) {
                continue;
            }
            let Some(b) = grid.get(i.wrapping_add_signed(2 * delta)).copied() else {
                continue;
            };
            let a = grid[i.wrapping_add_signed(delta)];
            if a.valid > 0. && b.valid > 0. {
                grid[i].x = 2. * a.x - b.x;
                grid[i].y = 2. * a.y - b.y;
                break;
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Target<'a> {
    camera: &'a Train<'a>,
    pairs: &'a [([usize; 2], f64)],
    progress: &'a Progress,
    width: usize,
    height: usize,
    grid: usize,
    layers: usize,
    rays: usize,
    measured: bool,
    spectral: bool,
    path: Option<[usize; 2]>,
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
        let mut weight = [hit.flux, 0., 0.];
        if self.measured {
            src.light.degree = 1.;
            for (i, axis) in [0., 45.].into_iter().enumerate() {
                src.light.axis = axis;
                weight[i + 1] = trace(Stokes::emit(&src, row, nm))?.flux - hit.flux;
            }
        }
        if !self.measured && src.light.highlights {
            src.light.degree = 0.;
            let diffuse = trace(Stokes::emit(&src, row, nm))?.flux;
            weight = [diffuse, hit.flux - diffuse, 0.];
        }
        let pitch = 2. * t.source.half / self.height as f64;
        Some(Landing {
            // Looking from the back of the plate reverses its horizontal axis.
            x: ((self.width - 1) as f64 * 0.5 - hit.point.x / pitch) as f32,
            y: ((self.height - 1) as f64 * 0.5
                + hit.point.y * self.height as f64 / (2. * t.plate.half)) as f32,
            weight: weight.map(|a| {
                (a * ray.direction.x.powi(3) / (1. + hit.slope.norm_squared()).sqrt()) as f32
            }),
            valid: 1.,
        })
    }
    fn grid_plane(&self, nm: f64, pupil: V, depth: f64) -> Vec<Landing> {
        let scale = self.camera.source.half;
        let coord = |k| scale * (2. * k as f64 / self.grid as f64 - 1.);
        let mut points = Vec::with_capacity((self.grid + 1).pow(2));
        for y in 0..=self.grid {
            for x in 0..=self.grid {
                let obj = V::new(coord(x) * self.width as f64 / self.height as f64, coord(y));
                points.push(self.point(obj, pupil, depth, nm).unwrap_or_default());
            }
        }
        extend_edges(&mut points, self.grid + 1);
        points
    }
    fn composite(
        &self,
        source: &[Pixel],
        c: usize,
        single: Option<f64>,
        depth: &[u8],
        cancel: &AtomicBool,
    ) -> Option<(Vec<f32>, f32)> {
        let mut stray = self.camera.settings.stray;
        let pairs = self.pairs;
        stray.isolate(stray.only.filter(|path| pairs.iter().any(|v| v.0 == *path)));
        let (mut image, mut fraction) = if stray.active && stray.only.is_some() {
            (vec![0.; source.len()], 0.)
        } else {
            self.channel(source, c, single, depth, cancel)?
        };
        if stray.active {
            for &(pair, _) in pairs {
                if stray.only.is_some_and(|path| path != pair) {
                    continue;
                }
                let isolated = stray.only.is_some();
                let bounce = Self {
                    path: Some(pair),
                    rays: if isolated {
                        self.rays
                    } else {
                        self.rays.clamp(4, 12)
                    },
                    ..*self
                };
                let (reflection, coverage) = bounce.channel(source, c, single, depth, cancel)?;
                if isolated {
                    fraction = coverage;
                }
                for (v, g) in image.iter_mut().zip(reflection) {
                    *v += g * stray.boost as f32;
                }
            }
        }
        stray.diffuse(&mut image, self.width);
        Some((image, fraction))
    }
    fn channel(
        &self,
        source: &[Pixel],
        channel: usize,
        single: Option<f64>,
        depth: &[u8],
        cancel: &AtomicBool,
    ) -> Option<(Vec<f32>, f32)> {
        let camera = self.camera;
        let mut out = vec![0.; source.len()];
        let pixels: Vec<_> = source
            .iter()
            .map(|p| [p.i[channel], p.q[channel], p.u[channel]])
            .collect();
        let mut accepted = 0_f64;
        let z = |i: usize| {
            if self.layers == 1 {
                0.
            } else {
                (i as f64 / (self.layers - 1) as f64 - camera.settings.focus) * camera.settings.span
            }
        };
        let mut spec = camera.settings.spectrum;
        if self.spectral && single.is_none() && spec.bands == 3 {
            spec.bands = 31;
        }
        let samples = spec.samples(channel, single, self.rays);
        let n = samples.len();
        for (i, (nm, power)) in samples.into_iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let pupil = pupil_sample(i, n);
            let mut grid: Vec<_> = (0..self.layers)
                .map(|l| self.grid_plane(nm, pupil, z(l)))
                .collect();
            for v in grid.iter_mut().flatten() {
                v.weight = v.weight.map(|x| x * power as f32);
            }
            accepted += self.project(&grid, &pixels, depth, &mut out);
            self.progress.advance();
        }
        let (radius, distance) = camera.entrance();
        let gain =
            (camera.plate.light.power * (radius / distance * 140. / 29.).powi(2) / n as f64) as f32;
        for v in &mut out {
            *v *= gain;
        }
        Some((out, (accepted / (n * source.len()) as f64) as f32))
    }

    fn project(
        &self,
        grids: &[Vec<Landing>],
        src: &[[f32; 3]],
        depth: &[u8],
        out: &mut [f32],
    ) -> f64 {
        let mut accepted = 0.;
        let stride = self.grid + 1;
        let mut lines = vec![Landing::default(); stride * self.layers];
        for y in 0..self.height {
            let fy = (y as f32 + 0.5) * self.grid as f32 / self.height as f32;
            let row = fy as usize * stride;
            for (line, grid) in lines.chunks_mut(stride).zip(grids) {
                for k in 0..stride {
                    line[k] = grid[row + k].lerp(grid[row + k + stride], fy.fract());
                }
            }
            for x in 0..self.width {
                let idx = y * self.width + x;
                let fx = (x as f32 + 0.5) * self.grid as f32 / self.width as f32;
                let at = |layer: usize| {
                    let k = layer * stride + fx as usize;
                    lines[k].lerp(lines[k + 1], fx.fract())
                };
                let p = if self.layers == 1 {
                    at(0)
                } else {
                    let z = depth[idx] as f32 * (self.layers - 1) as f32 / 255.;
                    let near = (z as usize + 1).min(self.layers - 1);
                    at(z as usize).lerp(at(near), z.fract())
                };
                if p.x >= -0.5
                    && p.x < self.width as f32 - 0.5
                    && p.y >= -0.5
                    && p.y < self.height as f32 - 0.5
                {
                    accepted += f64::from(p.valid);
                }
                p.deposit(src[idx], out, self.width);
            }
        }
        accepted
    }
}

fn pixels(photo: &RgbaImage, map: Option<&Map>, source: &Part, w: u32, h: u32) -> Vec<Pixel> {
    if let Some(map) = map {
        let mut data = map.reduced(w, h);
        if source.negative {
            for p in &mut data {
                for k in 0..3 {
                    let new = linear_f32_from_gamma_u8(255 - gamma_u8_from_linear_f32(p.i[k]));
                    let scale = new / p.i[k].max(1e-8);
                    p.q[k] *= scale;
                    p.u[k] *= scale;
                    p.i[k] = new;
                }
            }
        }
        return data;
    }
    let small;
    let image = if photo.dimensions() == (w, h) {
        photo
    } else {
        small = image::imageops::thumbnail(photo, w, h);
        &small
    };
    image
        .pixels()
        .map(|pixel| {
            let [r, g, b, a] = pixel.0;
            let i = [r, g, b].map(|c| {
                linear_f32_from_gamma_u8(if source.negative { 255 - c } else { c }) * a as f32
                    / 255.
            });
            let [r, g, b] = i;
            let luminance = (0.2126 * r + 0.7152 * g + 0.0722 * b).sqrt();
            Pixel {
                i,
                q: i.map(|v| v * luminance),
                ..Default::default()
            }
        })
        .collect()
}

pub(in super::super) struct Input<'a> {
    pub photo: &'a RgbaImage,
    pub map: Option<&'a Map>,
    pub depth: Option<&'a GrayImage>,
}

pub(in super::super) fn expose(
    scene: &[Part],
    settings: &Settings,
    Input { photo, map, depth }: Input,
    single: Option<f64>,
    quality: Quality,
    cancel: &AtomicBool,
    progress: &Progress,
) -> Option<Exposure> {
    let camera = Train::build(scene, settings).ok()?;
    let spectral = super::super::spectrum::uses_spectral(scene);
    let (w, h) = quality.dimensions(photo);
    let (grid, rays) = match quality {
        Quality::Live => (4, 8),
        Quality::Full | Quality::Limit(_) => {
            let bands = if spectral && settings.spectrum.bands == 3 {
                31
            } else {
                settings.spectrum.bands
            };
            (
                10,
                if single.is_none() {
                    settings.rays.max(bands)
                } else {
                    settings.rays
                },
            )
        }
    };
    let src = pixels(photo, map, camera.source, w, h);
    let depth = depth
        .map(|d| image::imageops::resize(d, w, h, image::imageops::FilterType::Triangle).into_raw())
        .unwrap_or_default();
    let pairs = if settings.stray.active {
        super::ghosts::rank(&camera)
    } else {
        Vec::new()
    };
    let isolated = pairs.iter().any(|v| Some(v.0) == settings.stray.only);
    let extra = if isolated {
        0
    } else {
        pairs.len() * rays.clamp(4, 12)
    };
    progress.begin("Pupil samples", 3 * (rays + extra));
    let target = Target {
        progress,
        pairs: &pairs,
        camera: &camera,
        width: w as usize,
        height: h as usize,
        grid,
        layers: if depth.is_empty() { 1 } else { 3 },
        rays,
        measured: map.is_some(),
        spectral,
        path: None,
    };
    let mut channels: [(Vec<f32>, f32); 3] = std::thread::scope(|scope| {
        let jobs = std::array::from_fn::<_, 3, _>(|c| {
            let target = &target;
            let src = &src;
            let depth = &depth;
            scope.spawn(move || target.composite(src, c, single, depth, cancel))
        });
        jobs.into_iter()
            .map(|job| job.join().ok().flatten())
            .collect::<Option<Vec<_>>>()
    })?
    .try_into()
    .ok()?;
    super::super::plate::bleed_aux_sources(
        scene,
        single,
        (w as usize, h as usize),
        &mut channels,
        quality,
        cancel,
        progress,
    )?;
    if settings.camera.active {
        let mm = [
            2. * camera.source.half * w as f64 / h as f64,
            2. * camera.plate.half,
        ];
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
    let pixels = RgbaImage::from_fn(w, h, |x, y| {
        let i = (y * w + x) as usize;
        let [r, g, b] = [0, 1, 2].map(|c| gamma_u8_from_linear_f32(channels[c].0[i]));
        image::Rgba([r, g, b, 255])
    });
    Some(Exposure {
        pixels,
        height_ratio: (camera.plate.half / camera.source.half) as f32,
        fraction: channels.iter().map(|c| c.1).sum::<f32>() / 3.,
    })
}
