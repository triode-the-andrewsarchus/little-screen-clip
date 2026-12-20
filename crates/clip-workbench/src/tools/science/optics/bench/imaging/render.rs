//! Interpolate the landing map of each pupil ray across the object field.
//! A point's ensemble of landings is its local PSF. Splat in linear light,
//! preserving relative throughput rather than normalizing away vignetting.
use super::super::{
    Kind, Part, V,
    detector::{Parameter, Request},
    light::Stokes,
    plate::{Exposure, Progress, Quality},
    sampling::Samples,
};
use super::{
    Settings,
    train::{Train, pupil_sample},
};
mod detector;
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
        if x <= -1. || y <= -1. || x >= w as f32 || y >= h as f32 {
            return;
        }
        let ix = x.floor() as isize;
        let iy = y.floor() as isize;
        let (fx, fy) = (x - ix as f32, y - iy as f32);
        let flux = self.energy(src);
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
    meter: Parameter,
    camera: &'a Train<'a>,
    pairs: &'a [([usize; 2], f64)],
    progress: &'a Progress,
    width: usize,
    height: usize,
    grid: usize,
    layers: usize,
    rays: usize,
    measured: bool,
    general: bool,
    plate_width: f64,
    spectral: bool,
    path: Option<[usize; 2]>,
    spatial: usize,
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
    fn exposures(&self) -> (super::ghosts::Stray, Vec<(Self, f32)>) {
        let mut stray = self.camera.settings.stray;
        stray.isolate(
            stray
                .only
                .filter(|path| self.pairs.iter().any(|p| p.0 == *path)),
        );
        let mut paths = vec![];
        if !stray.active || stray.only.is_none() {
            paths.push((*self, 1.));
        }
        if stray.active {
            for &(pair, _) in self.pairs {
                if stray.only.is_some_and(|path| path != pair) {
                    continue;
                }
                let rays = if stray.only.is_some() {
                    self.rays
                } else {
                    self.rays.clamp(4, 12)
                };
                paths.push((
                    Self {
                        path: Some(pair),
                        rays,
                        ..*self
                    },
                    stray.boost as f32,
                ));
            }
        }
        (stray, paths)
    }

    fn composite(
        &self,
        source: &Samples<'_>,
        c: usize,
        single: Option<f64>,
        depth: &[u8],
        cancel: &AtomicBool,
    ) -> Option<(Vec<f32>, f32)> {
        let (stray, exposures) = self.exposures();
        let pixels = self.components(source, c);
        let mut sum: Option<Vec<f32>> = None;
        let mut fraction = 0.;
        for (target, weight) in exposures {
            let (mut image, coverage) = target.channel(&pixels, single, depth, cancel)?;
            if sum.is_none() {
                fraction = coverage;
            }
            if let Some(ref mut total) = sum {
                for (v, w) in image.iter().zip(total) {
                    *w += v * weight;
                }
            } else {
                if weight != 1. {
                    for v in &mut image {
                        *v *= weight;
                    }
                }
                sum = Some(image);
            }
        }
        let mut image = sum?;
        if self.meter == Parameter::I {
            stray.diffuse(&mut image, self.width);
        } else {
            // The lumped barrel and diffuse veil are unpolarized.
            for value in &mut image {
                *value *= 1. - stray.scatter as f32;
            }
        }
        Some((image, fraction))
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

    fn bands(&self, channel: usize, single: Option<f64>) -> Vec<(f64, f64)> {
        let mut spec = self.camera.settings.spectrum;
        if self.spectral && single.is_none() && spec.bands == 3 {
            spec.bands = 31;
        }
        spec.bands = spec.bands.max(self.refined_bands);
        spec.samples(channel, single, self.rays)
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
    fn channel(
        &self,
        pixels: &Channel<'_>,
        single: Option<f64>,
        depth: &[u8],
        cancel: &AtomicBool,
    ) -> Option<(Vec<f32>, f32)> {
        let count = self.width * self.height;
        let mut out = vec![0.; count];
        let mut accepted = 0.;
        let samples = self.bands(pixels.band, single);
        let mut received = if self.general {
            vec![0_f32; count]
        } else {
            vec![]
        };
        let n = samples.len();
        for (i, (nm, power)) in samples.into_iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let pupil = pupil_sample(i, n);
            let pixels = pixels.incident(self, pupil, cancel)?;
            self.projections(
                (nm, power),
                pupil,
                &pixels,
                depth,
                cancel,
                |_, grid, src| {
                    self.raster(grid, depth, |idx, p| {
                        if self.on_plate(p) {
                            if self.general {
                                received[idx] = received[idx].max(p.valid);
                            } else {
                                accepted += f64::from(p.valid);
                            }
                        }
                        p.deposit(src[idx], &mut out, self.width);
                    });
                },
            )?;
            if self.general {
                accepted += received.iter().copied().map(f64::from).sum::<f64>();
                received.fill(0.);
            }
            self.progress.advance();
        }
        let gain = self.gain(n);
        for v in &mut out {
            *v *= gain;
        }
        Some((out, (accepted / (n * count) as f64) as f32))
    }

    fn on_plate(&self, p: Landing) -> bool {
        p.x >= -0.5
            && p.x < self.width as f32 - 0.5
            && p.y >= -0.5
            && p.y < self.height as f32 - 0.5
    }

    fn raster(&self, grids: &[Vec<Landing>], depth: &[u8], visit: impl FnMut(usize, Landing)) {
        self.raster_in(grids, depth, None, visit)
    }
    fn raster_in(
        &self,
        grids: &[Vec<Landing>],
        depth: &[u8],
        window: Option<detector::Window>,
        mut visit: impl FnMut(usize, Landing),
    ) {
        let stride = self.grid + 1;
        let mut lines = vec![Landing::default(); stride * self.layers];
        let n = self.subdivisions(grids);
        let fraction = 1. / (n * n) as f32;
        for sy in 0..self.height * n {
            let y = sy / n;
            let fy = (sy as f32 + 0.5) * self.grid as f32 / (self.height * n) as f32;
            let row = fy as usize * stride;
            for (line, grid) in lines.chunks_mut(stride).zip(grids) {
                for k in 0..stride {
                    line[k] = grid[row + k].lerp(grid[row + k + stride], fy.fract());
                }
            }
            let columns = window.map_or(0..self.width, |roi| {
                roi.columns(&lines, self.grid, self.width)
            });
            for sx in columns.start * n..columns.end * n {
                let idx = y * self.width + sx / n;
                let fx = (sx as f32 + 0.5) * self.grid as f32 / (self.width * n) as f32;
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
                let mut point = p;
                point.weight = p.weight.map(|w| w * fraction);
                if !self.general {
                    point.valid *= fraction;
                }
                visit(idx, point);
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

type Channels = [(Vec<f32>, f32); 3];

struct Sampling {
    quality: Quality,
    single: Option<f64>,
    rays: usize,
    static_rays: usize,
    grid: usize,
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
        let grid = if live { 4 } else { 10 };
        let mask = scene.iter().any(|p| !p.muted && p.kind == Kind::SlitMask);
        Self {
            quality,
            single,
            rays,
            static_rays,
            grid: if mask { grid * 4 } else { grid },
            spectral,
        }
    }
}

impl Target<'_> {
    fn samples(&self) -> usize {
        let isolated = self
            .pairs
            .iter()
            .any(|v| Some(v.0) == self.camera.settings.stray.only);
        if isolated {
            self.rays
        } else {
            self.rays + self.pairs.len() * self.rays.clamp(4, 12)
        }
    }
    fn channels(
        &self,
        source: &Samples<'_>,
        single: Option<f64>,
        depth: &[u8],
        cancel: &AtomicBool,
    ) -> Option<Channels> {
        std::thread::scope(|scope| {
            let jobs = std::array::from_fn::<_, 3, _>(|c| {
                scope.spawn(move || self.composite(source, c, single, depth, cancel))
            });
            jobs.into_iter()
                .map(|job| job.join().ok().flatten())
                .collect::<Option<Vec<_>>>()
        })?
        .try_into()
        .ok()
    }
}

fn combine(
    targets: &[Target<'_>],
    source: &Samples<'_>,
    depth: &[u8],
    single: Option<f64>,
    cancel: &AtomicBool,
) -> Option<Channels> {
    let mut sum: Option<Channels> = None;
    for target in targets {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let channels = target.channels(source, single, depth, cancel)?;
        if let Some(total) = &mut sum {
            for ((dst, fraction), (add, f)) in total.iter_mut().zip(channels) {
                for (a, b) in dst.iter_mut().zip(add) {
                    *a += b;
                }
                *fraction += f;
            }
        } else {
            sum = Some(channels);
        }
    }
    let mut channels = sum?;
    for (_, f) in &mut channels {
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

    fn targets<'b>(
        &'b self,
        progress: &'b Progress,
        measured: bool,
        meter: Parameter,
    ) -> Vec<Target<'b>> {
        self.setup
            .cameras
            .iter()
            .map(|camera| {
                let photo = camera.source.is_photo_source();
                let target = Target {
                    spatial: 1,
                    refined_bands: 0,
                    meter,
                    progress,
                    pairs: &self.pairs,
                    camera,
                    general: self.setup.general,
                    plate_width: self.plate_width,
                    width: self.w as usize,
                    height: self.h as usize,
                    grid: self.sampling.grid,
                    layers: if !self.depth.is_empty() && photo {
                        3
                    } else {
                        1
                    },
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
    let (plate_width, reference, plate) = (plan.plate_width, setup.reference, setup.plate);
    let targets = plan.targets(progress, map.is_some(), query);
    progress.begin(
        "Pupil samples",
        3 * targets.iter().map(Target::samples).sum::<usize>(),
    );
    let source = input.prepare(scene, [w, h], cancel)?;
    let mut channels = combine(&targets, &source, &plan.depth, single, cancel)?;
    drop(source);
    if !setup.slides {
        super::super::plate::bleed_aux_sources(request, (w as usize, h as usize), &mut channels)?;
    }
    if settings.camera.active {
        let mm = [plate_width, 2. * plate.half];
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
    let fraction = channels.iter().map(|c| c.1).sum::<f32>() / 3.;
    let mut linear = Rgb32FImage::new(w, h);
    for (y, row) in linear.rows_mut().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        for (x, target) in row.enumerate() {
            target.0 = [0, 1, 2].map(|c| channels[c].0[y * w as usize + x]);
        }
    }
    drop(channels);
    Exposure::develop(
        linear,
        (plate.half / reference.half) as f32,
        fraction,
        true,
        cancel,
    )
}
