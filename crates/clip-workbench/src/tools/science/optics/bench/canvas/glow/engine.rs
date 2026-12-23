//! Progressive QMC ray-tracing engine for continuous HDR Glow beams.
use super::super::super::{Emission, Kind, Part, Project, qmc, spectrum, trace};
use clip_kernels::glow::GlowSegment;
use rayon::prelude::*;
use std::{
    collections::hash_map::DefaultHasher,
    f64::consts::TAU,
    hash::{Hash, Hasher},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    time::{Duration, Instant},
};

const MAX_SETTLE_SEGS: usize = 400_000;
const MAX_SETTLE_DURATION: Duration = Duration::from_millis(2000);
const BATCH_SIZES: &[usize] = &[1536, 2048, 4096, 8192, 16_384, 32_768];
const CDF_BINS: usize = 120;

#[derive(Clone)]
pub(in super::super::super) struct GlowSceneSpec {
    pub key: u64,
    pub scene: Arc<[Part]>,
    pub rgb: bool,
    pub nm: f64,
    pub photo_profile: Option<Arc<[[f32; 3]]>>,
}

impl GlowSceneSpec {
    pub(in super::super::super) fn from_project(
        project: &Project,
        photo_profile: Option<Vec<[f32; 3]>>,
    ) -> Self {
        let traced: Arc<[Part]> = Arc::from(project.traced_scene().into_owned());
        let profile: Option<Arc<[[f32; 3]]>> = photo_profile.map(Arc::from);
        let key = hash_scene(&traced, project.rgb, project.nm, profile.as_deref());
        Self {
            key,
            scene: traced,
            rgb: project.rgb,
            nm: project.nm,
            photo_profile: profile,
        }
    }
}

fn hash_f64<H: Hasher>(state: &mut H, v: f64) {
    v.to_bits().hash(state);
}

fn hash_scene(scene: &[Part], rgb: bool, nm: f64, photo_profile: Option<&[[f32; 3]]>) -> u64 {
    let mut h = DefaultHasher::new();
    rgb.hash(&mut h);
    hash_f64(&mut h, nm);
    for (i, p) in scene.iter().enumerate() {
        if p.muted {
            continue;
        }
        i.hash(&mut h);
        (p.kind as u8).hash(&mut h);
        (p.emission as u8).hash(&mut h);
        hash_f64(&mut h, p.pos.x);
        hash_f64(&mut h, p.pos.y);
        hash_f64(&mut h, p.angle);
        hash_f64(&mut h, p.half);
        hash_f64(&mut h, p.focal);
        hash_f64(&mut h, p.radius);
        hash_f64(&mut h, p.thick);
        p.negative.hash(&mut h);
        hash_f64(&mut h, p.apex);
        hash_f64(&mut h, p.half_angle);
        p.glass.hash(&mut h);
        hash_f64(&mut h, p.index_offset);
        hash_f64(&mut h, p.air_shift);
        hash_f64(&mut h, p.grating_lines);
        p.grating_orders.hash(&mut h);
        p.grating_reflective.hash(&mut h);
        hash_f64(&mut h, p.diffuser_spread);
        p.diffuser_rays.hash(&mut h);
        hash_f64(&mut h, p.diffuser_transmission);
        hash_f64(&mut h, p.mirror_conic);
        p.filter_grad.hash(&mut h);
        p.filter_tint_b.hash(&mut h);
        hash_f64(&mut h, p.filter_density_a);
        hash_f64(&mut h, p.filter_density_b);
        p.slit_count.hash(&mut h);
        hash_f64(&mut h, p.slit_duty);
        p.slit_invert.hash(&mut h);
        hash_f64(&mut h, p.grin_delta);
        p.grin_steps.hash(&mut h);
        p.fresnel_zones.hash(&mut h);
        p.light.tint.hash(&mut h);
        hash_f64(&mut h, p.light.power);
        hash_f64(&mut h, p.light.axis);
        hash_f64(&mut h, p.light.gradient);
        hash_f64(&mut h, p.light.degree);
        p.light.highlights.hash(&mut h);
        hash_f64(&mut h, p.light.cosine_power);
        hash_f64(&mut h, p.light.ellipticity);
        hash_f64(&mut h, p.light.delay);
        hash_f64(&mut h, p.light.split);
        hash_f64(&mut h, p.light.nd);
        hash_f64(&mut h, p.light.abbe);
        p.light.spectral.hash(&mut h);
        for v in p.light.spd.0 {
            hash_f64(&mut h, v);
        }
        serde_json::to_vec(&(
            &p.lens,
            &p.custom_glass,
            &p.grin_profile,
            &p.finish,
            &p.film,
            &p.spectra,
            &p.crystal,
            &p.limits,
            &p.light.curve,
        ))
        .unwrap_or_default()
        .hash(&mut h);
    }
    if let Some(profile) = photo_profile {
        profile.len().hash(&mut h);
        for &c in profile {
            for v in c {
                v.to_bits().hash(&mut h);
            }
        }
    }
    h.finish()
}

struct WavelengthSampler {
    cdf: [f64; CDF_BINS + 1],
}

impl WavelengthSampler {
    fn for_source(source: &Part) -> Self {
        let mut cdf = [0.0_f64; CDF_BINS + 1];
        let mut total = 0.0_f64;
        for i in 0..CDF_BINS {
            let nm = 400.0 + ((i as f64 + 0.5) / CDF_BINS as f64) * 300.0;
            let tr = source.transmission(nm).max(0.0);
            let rgb = spectrum::glow_spectral_rgb(nm);
            let energy = f64::from(rgb[0] + rgb[1] + rgb[2]);
            let w = (tr * energy).max(1e-6);
            total += w;
            cdf[i + 1] = total;
        }
        let inv = 1.0 / total.max(1e-12);
        for v in &mut cdf {
            *v *= inv;
        }
        cdf[CDF_BINS] = 1.0;
        Self { cdf }
    }

    fn sample(&self, u: f64) -> (f64, [f32; 3], f64) {
        let u = u.clamp(0.0, 0.999_999_999);
        let idx = self
            .cdf
            .partition_point(|&c| c <= u)
            .saturating_sub(1)
            .min(CDF_BINS - 1);
        let lo = self.cdf[idx];
        let hi = self.cdf[idx + 1];
        let frac = ((u - lo) / (hi - lo).max(1e-12)).clamp(0.0, 1.0);
        let nm = 400.0 + ((idx as f64 + frac) / CDF_BINS as f64) * 300.0;
        let pdf = ((hi - lo) * CDF_BINS as f64).max(1e-12);
        let rgb = spectrum::glow_spectral_rgb(nm);
        (nm, rgb, pdf.recip())
    }
}

struct PreparedSource {
    index: usize,
    part: Part,
    seed: u32,
    spectral: bool,
    sampler: WavelengthSampler,
}

pub(in super::super::super) struct GlowPlan {
    spec: GlowSceneSpec,
    sources: Vec<PreparedSource>,
    pub target_samples: usize,
    pub interactive_samples: usize,
}

impl GlowPlan {
    pub fn build(spec: GlowSceneSpec) -> Self {
        let has_dispersive = spec.scene.iter().any(|p| !p.muted && p.dispersive());
        let has_diffuser = spec
            .scene
            .iter()
            .any(|p| !p.muted && p.kind == Kind::Diffuser);
        let has_heavy = spec.scene.iter().any(|p| {
            !p.muted
                && (p.kind == Kind::Grin
                    || matches!(
                        p.custom_glass,
                        Some(super::super::super::custom_glass::CustomGlass::Inequality { .. })
                    ))
        });

        let mut any_single = false;
        let mut any_continuous = false;
        let mut any_spectral = false;
        let mut sources = Vec::new();
        for (idx, p) in spec.scene.iter().enumerate() {
            if p.muted || p.kind != Kind::Source {
                continue;
            }
            let spectral = spec.rgb && has_dispersive;
            any_spectral |= spectral;
            if p.emission == Emission::SingleRay {
                any_single = true;
            } else {
                any_continuous = true;
            }
            sources.push(PreparedSource {
                index: idx,
                part: p.clone(),
                seed: 0x9e37_79b9u32.wrapping_mul(idx as u32 + 1) ^ 0x4b1d_6c31,
                spectral,
                sampler: WavelengthSampler::for_source(p),
            });
        }

        let target_samples = if sources.is_empty() {
            0
        } else if any_single && !any_continuous && !has_diffuser {
            if any_spectral { 512 } else { 1 }
        } else {
            65_536
        };
        let interactive_cap = if has_heavy { 128 } else { 512 };
        Self {
            spec,
            sources,
            target_samples,
            interactive_samples: target_samples.min(interactive_cap),
        }
    }

    pub fn trace_batch(
        &self,
        start: usize,
        count: usize,
        cancel: Option<&AtomicBool>,
    ) -> Option<Vec<GlowSegment>> {
        if count == 0 || self.sources.is_empty() {
            return Some(Vec::new());
        }
        let end = start + count;
        let chunk = (count / rayon::current_num_threads().max(1)).clamp(32, 512);
        let indices: Vec<usize> = (start..end).collect();
        let results: Option<Vec<Vec<GlowSegment>>> = indices
            .par_chunks(chunk)
            .map(|samples| {
                let mut pending = Vec::with_capacity(16);
                let mut out = Vec::with_capacity(samples.len() * 3);
                for (step, &sample_idx) in samples.iter().enumerate() {
                    if step & 63 == 0 && cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                        return None;
                    }
                    self.trace_sample(sample_idx, &mut pending, &mut out);
                }
                Some(out)
            })
            .collect();
        let chunks = results?;
        let total_len = chunks.iter().map(Vec::len).sum();
        let mut merged = Vec::with_capacity(total_len);
        for mut c in chunks {
            merged.append(&mut c);
        }
        Some(merged)
    }

    fn trace_sample(
        &self,
        sample_idx: usize,
        pending: &mut Vec<trace::Path>,
        out: &mut Vec<GlowSegment>,
    ) {
        let scene = &self.spec.scene;
        for src in &self.sources {
            let p = &src.part;
            let q = qmc::sample(sample_idx, src.seed);
            let (nm, color_rgb, spec_weight) = if !self.spec.rgb {
                (self.spec.nm, spectrum::glow_spectral_rgb(self.spec.nm), 1.0)
            } else if !src.spectral {
                (546.1, [1.0; 3], 1.0)
            } else {
                src.sampler.sample(q.lambda_u)
            };

            let (ray, row, flux, width_px, extra_rgb) = match p.emission {
                Emission::SingleRay => (p.launch(0.), 0., 1.15, -2.2_f32, [1.0; 3]),
                Emission::Collimated => {
                    let t = 2.0 * q.u0 - 1.0;
                    (
                        p.launch(t),
                        t,
                        (2.0 * p.half).max(1.0) * 0.45,
                        1.35_f32,
                        [1.0; 3],
                    )
                }
                Emission::Point => {
                    let (theta, span) = if p.half_angle >= 179.5 {
                        (q.u0 * TAU, TAU)
                    } else {
                        let span = 2.0 * p.half_angle.to_radians();
                        ((q.u0 - 0.5) * span, span)
                    };
                    let ray = trace::Ray {
                        p: p.pos,
                        d: p.axis() * theta.cos() + p.tangent() * theta.sin(),
                    };
                    (ray, theta, span * 40.0 * 0.45, 1.35_f32, [1.0; 3])
                }
                Emission::Photo => {
                    let row = 2.0 * q.subrow_u - 1.0;
                    let span = 2.0 * p.half_angle.to_radians();
                    let theta = (q.u0 - 0.5) * span;
                    let ray = trace::Ray {
                        p: p.world(0., row * p.half),
                        d: p.axis() * theta.cos() + p.tangent() * theta.sin(),
                    };
                    let photo_rgb = self
                        .spec
                        .photo_profile
                        .as_deref()
                        .filter(|prof| !prof.is_empty())
                        .map(|prof| {
                            let idx = (((row + 1.0) * 0.5 * (prof.len() as f64 - 1.0)).round()
                                as usize)
                                .min(prof.len() - 1);
                            prof[idx]
                        })
                        .unwrap_or([1.0; 3]);
                    (
                        ray,
                        row,
                        (2.0 * p.half).max(1.0) * (span / 0.76).max(0.25) * 0.35,
                        1.35_f32,
                        photo_rgb,
                    )
                }
            };

            let _ = src.index;
            // Launch supplies source power, angular radiance and the spectrum.
            // Here the weights account for the sampled domain and wavelength PDF.
            let mut path = trace::Path::launch(p, ray, row, nm);
            path.sample = q.scatter_u;
            let base_rgb = [
                color_rgb[0] * extra_rgb[0] * (spec_weight * flux) as f32,
                color_rgb[1] * extra_rgb[1] * (spec_weight * flux) as f32,
                color_rgb[2] * extra_rgb[2] * (spec_weight * flux) as f32,
            ];
            trace::walk_with_scratch(
                scene,
                path,
                nm,
                pending,
                |s| {
                    if s.light.i <= 1e-5 {
                        return;
                    }
                    let ax = s.a.x as f32;
                    let ay = s.a.y as f32;
                    let bx = s.b.x as f32;
                    let by = s.b.y as f32;
                    if !ax.is_finite()
                        || !ay.is_finite()
                        || !bx.is_finite()
                        || !by.is_finite()
                        || ((bx - ax) * (bx - ax) + (by - ay) * (by - ay)) <= 1e-8
                    {
                        return;
                    }
                    let scale = s.light.i as f32;
                    out.push(GlowSegment {
                        a: [ax, ay],
                        b: [bx, by],
                        rgb: [
                            base_rgb[0] * scale,
                            base_rgb[1] * scale,
                            base_rgb[2] * scale,
                        ],
                        width_px,
                    });
                },
                |_, _| {},
            );
        }
    }
}

pub(in super::super::super) struct GlowBatch {
    pub segments: Arc<Vec<GlowSegment>>,
    pub sample_count: usize,
}

struct BatchMessage {
    key: u64,
    batch: GlowBatch,
    finished: bool,
}

pub(in super::super::super) struct CpuCache {
    pub key: u64,
    pub batches: usize,
    pub width: usize,
    pub height: usize,
    pub center: [f32; 2],
    pub scale: f32,
    pub exposure: f32,
    pub hdr: Vec<[f32; 3]>,
    pub texture: Option<egui::TextureHandle>,
}

#[derive(Default)]
pub(in super::super::super) struct State {
    pub key: u64,
    pub epoch: u64,
    pub batches: Vec<GlowBatch>,
    pub total_samples: usize,
    pub target_samples: usize,
    pub total_segments: usize,
    pub settling: bool,
    settled: bool,
    pending_key: Option<u64>,
    cancel: Option<Arc<AtomicBool>>,
    rx: Option<Receiver<BatchMessage>>,
    pub cpu_cache: Option<CpuCache>,
}

impl Drop for State {
    fn drop(&mut self) {
        self.stop_worker();
    }
}

impl State {
    pub fn suspend(&mut self) {
        self.stop_worker();
        if !self.batches.is_empty() || self.key != 0 {
            self.batches.clear();
            self.total_samples = 0;
            self.target_samples = 0;
            self.total_segments = 0;
            self.key = 0;
            self.pending_key = None;
            self.settled = false;
            self.cpu_cache = None;
        }
    }

    fn stop_worker(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.rx = None;
        self.settling = false;
    }

    pub fn is_refining(&self) -> bool {
        self.settling && self.total_samples < self.target_samples
    }

    pub fn sync(&mut self, ctx: &egui::Context, spec: GlowSceneSpec, interacting: bool) {
        // 1. Drain completed background batches for current key.
        let mut finished = false;
        if let Some(rx) = &self.rx {
            while let Ok(msg) = rx.try_recv() {
                if msg.key == self.key {
                    self.total_samples += msg.batch.sample_count;
                    self.total_segments += msg.batch.segments.len();
                    if !msg.batch.segments.is_empty() {
                        self.batches.push(msg.batch);
                    }
                    if msg.finished {
                        finished = true;
                    }
                }
            }
        }
        if finished {
            self.stop_worker();
            self.settled = true;
        }

        // 2. Scene changed: reset and trace fast Batch 0 synchronously so frame 0 stays crisp.
        if self.key != spec.key {
            self.stop_worker();
            self.epoch = self.epoch.wrapping_add(1);
            self.key = spec.key;
            self.batches.clear();
            self.total_samples = 0;
            self.total_segments = 0;
            self.settled = false;
            self.pending_key = Some(spec.key);
            self.cpu_cache = None;

            let plan = GlowPlan::build(spec);
            self.target_samples = plan.target_samples;
            if plan.interactive_samples > 0 {
                let segs = plan
                    .trace_batch(0, plan.interactive_samples, None)
                    .unwrap_or_default();
                self.total_samples = plan.interactive_samples;
                self.total_segments = segs.len();
                self.batches.push(GlowBatch {
                    segments: Arc::new(segs),
                    sample_count: plan.interactive_samples,
                });
            }
            if self.total_samples >= self.target_samples || self.total_segments >= MAX_SETTLE_SEGS {
                self.settled = true;
            } else if !interacting {
                self.spawn_worker(ctx, Arc::new(plan));
            }
            return;
        }

        // 3. Same scene: start progressive background settling once components stop moving.
        if !interacting
            && !self.settled
            && !self.settling
            && self.total_samples < self.target_samples
        {
            let plan = Arc::new(GlowPlan::build(spec));
            self.target_samples = plan.target_samples;
            self.spawn_worker(ctx, plan);
        }
    }

    fn spawn_worker(&mut self, ctx: &egui::Context, plan: Arc<GlowPlan>) {
        self.stop_worker();
        let start_sample = self.total_samples;
        let start_segs = self.total_segments;
        if start_sample >= plan.target_samples || start_segs >= MAX_SETTLE_SEGS {
            self.settled = true;
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        self.cancel = Some(Arc::clone(&cancel));
        self.rx = Some(rx);
        self.settling = true;

        let ctx = ctx.clone();
        let key = plan.spec.key;
        std::thread::spawn(move || {
            let started = Instant::now();
            let mut cur = start_sample;
            let mut segs_so_far = start_segs;
            let mut step_idx = 0usize;
            while cur < plan.target_samples && segs_so_far < MAX_SETTLE_SEGS {
                if cancel.load(Ordering::Relaxed) || started.elapsed() >= MAX_SETTLE_DURATION {
                    let _ = tx.send(BatchMessage {
                        key,
                        batch: GlowBatch {
                            segments: Arc::new(Vec::new()),
                            sample_count: 0,
                        },
                        finished: true,
                    });
                    ctx.request_repaint();
                    return;
                }
                let want = *BATCH_SIZES.get(step_idx).unwrap_or(&32_768);
                let count = want.min(plan.target_samples - cur);
                let Some(segments) = plan.trace_batch(cur, count, Some(&cancel)) else {
                    return;
                };
                cur += count;
                segs_so_far += segments.len();
                step_idx += 1;
                let done = cur >= plan.target_samples
                    || segs_so_far >= MAX_SETTLE_SEGS
                    || started.elapsed() >= MAX_SETTLE_DURATION;
                if tx
                    .send(BatchMessage {
                        key,
                        batch: GlowBatch {
                            segments: Arc::new(segments),
                            sample_count: count,
                        },
                        finished: done,
                    })
                    .is_err()
                {
                    return;
                }
                ctx.request_repaint();
                if done {
                    return;
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glow_counts_power_spectrum_and_photo_directivity_once() {
        let mut p = Project::default();
        p.scene.truncate(1);
        p.scene[0].light.spectral = true;
        let trace = |p: &Project| {
            GlowPlan::build(GlowSceneSpec::from_project(p, None))
                .trace_batch(0, 1, None)
                .unwrap()[0]
        };
        let baseline = trace(&p);
        p.scene[0].light.power = 0.5;
        p.scene[0].light.spd.0.fill(0.5);
        p.scene[0].light.cosine_power = 3.;
        let dim = trace(&p);
        let direction = dim.b[0] - dim.a[0];
        let length = direction.hypot(dim.b[1] - dim.a[1]);
        let expected = 0.25 * (direction / length).powi(3);
        for (original, actual) in baseline.rgb.into_iter().zip(dim.rgb) {
            assert!((actual - original * expected).abs() < 1e-5);
        }
    }

    #[test]
    fn glow_uses_spectral_transport_through_colored_filters() {
        let mut p = Project::default();
        let mut source = Part::new(Kind::Source, 0.);
        source.emission = Emission::SingleRay;
        let mut filter = Part::new(Kind::Filter, 60.);
        filter.light.tint = [255, 150, 40];
        p.scene = vec![source, filter];
        let plan = GlowPlan::build(GlowSceneSpec::from_project(&p, None));
        let mut rgb = [0.; 3];
        for segment in plan.trace_batch(0, 512, None).unwrap() {
            if segment.a[0] > 59. {
                for (sum, value) in rgb.iter_mut().zip(segment.rgb) {
                    *sum += value;
                }
            }
        }
        assert!(rgb[0] > rgb[1] && rgb[1] > 2. * rgb[2], "{rgb:?}");
    }

    #[test]
    fn coating_edits_invalidate_glow() {
        let mut p = Project::default();
        p.scene[1] = Part::new(Kind::Slab, 160.);
        let before = GlowSceneSpec::from_project(&p, None).key;
        let mut film = serde_json::to_value(p.scene[1].film).unwrap();
        film["count"] = serde_json::json!(1);
        p.scene[1].film = serde_json::from_value(film).unwrap();
        assert_ne!(before, GlowSceneSpec::from_project(&p, None).key);
    }

    #[test]
    fn point_and_collimated_glow_fill_interior_continuously_without_ray_gaps() {
        // Collimated beam: interior cross-section must be smooth, without comb stripes.
        let mut col = Project::default();
        col.rgb = false;
        col.scene = vec![Part::new(Kind::Source, 0.)];
        col.scene[0].emission = Emission::Collimated;
        col.scene[0].half = 25.;

        let plan = GlowPlan::build(GlowSceneSpec::from_project(&col, None));
        let segs = plan.trace_batch(0, 1024, None).unwrap();
        let w = 160usize;
        let h = 160usize;
        let mut accum = vec![[0.0_f32; 3]; w * h];
        clip_kernels::glow::splat_segments_simd(&mut accum, w, h, &segs, [80.0, 0.0], 1.5);
        let norm = 1.0 / 1024.0_f32;
        let col_x = 120usize;
        let ys: Vec<f32> = (62..98).map(|y| accum[y * w + col_x][1] * norm).collect();
        let min_v = ys.iter().copied().fold(f32::MAX, f32::min);
        let max_v = ys.iter().copied().fold(0.0_f32, f32::max);
        assert!(max_v > 0.1, "collimated interior should be illuminated");
        assert!(
            min_v / max_v > 0.65,
            "expected continuous interior fill, got min={min_v} max={max_v}"
        );

        // Point source: wide continuous fan should illuminate interior arc without zero gaps.
        let mut pt = Project::default();
        pt.rgb = false;
        pt.scene = vec![Part::new(Kind::Source, 0.)];
        pt.scene[0].emission = Emission::Point;
        pt.scene[0].half_angle = 40.;
        let pt_plan = GlowPlan::build(GlowSceneSpec::from_project(&pt, None));
        let pt_segs = pt_plan.trace_batch(0, 1024, None).unwrap();
        let mut pt_accum = vec![[0.0_f32; 3]; w * h];
        clip_kernels::glow::splat_segments_simd(&mut pt_accum, w, h, &pt_segs, [80.0, 0.0], 1.5);
        let covered = (55..105)
            .filter(|&y| pt_accum[y * w + col_x][1] * norm > 0.01)
            .count();
        assert!(
            covered >= 45,
            "expected continuous point-source wedge across arc, covered={covered}/50"
        );
    }

    #[test]
    fn photo_source_emits_continuously_across_full_height() {
        let mut proj = Project::default();
        proj.scene[0].emission = Emission::Photo;
        proj.scene[0].half = 30.;
        proj.scene[0].half_angle = 25.;
        let profile = vec![[0.2, 0.5, 0.9], [0.9, 0.4, 0.1]];
        let plan = GlowPlan::build(GlowSceneSpec::from_project(&proj, Some(profile)));
        let segs = plan.trace_batch(0, 256, None).unwrap();
        let mut min_y = f32::MAX;
        let mut max_y = f32::MIN;
        for s in &segs {
            if (s.a[0] - proj.scene[0].pos.x as f32).abs() < 1e-2 {
                min_y = min_y.min(s.a[1]);
                max_y = max_y.max(s.a[1]);
            }
        }
        assert!(min_y < -25.0 && max_y > 25.0, "y span [{min_y}, {max_y}]");
    }

    #[test]
    fn single_ray_converges_immediately_and_prism_disperses_without_41_ray_cap() {
        let mut mono = Project::default();
        mono.rgb = false;
        mono.scene = vec![Part::new(Kind::Source, 0.)];
        mono.scene[0].emission = Emission::SingleRay;
        let mono_plan = GlowPlan::build(GlowSceneSpec::from_project(&mono, None));
        assert_eq!(mono_plan.target_samples, 1);

        // Exceed old 41-ray cap (`count = 20`, plus extra source) with a dispersive prism:
        // Glow mode must still disperse continuously across wavelengths!
        let mut prism = Project::default();
        prism.rgb = true;
        prism.count = 20;
        let mut s = Part::new(Kind::Source, 0.);
        s.emission = Emission::SingleRay;
        let p = Part::new(Kind::Prism, 60.);
        let mut extra = Part::new(Kind::Source, -20.);
        extra.emission = Emission::Collimated;
        extra.muted = true;
        prism.scene = vec![s, p, extra];

        let plan = GlowPlan::build(GlowSceneSpec::from_project(&prism, None));
        assert!(plan.target_samples >= 256);
        let segs = plan.trace_batch(0, 128, None).unwrap();
        let red_y: Vec<f32> = segs
            .iter()
            .filter(|s| s.b[0] > 180.0 && s.rgb[0] > s.rgb[2] * 2.0)
            .map(|s| s.b[1])
            .collect();
        let blue_y: Vec<f32> = segs
            .iter()
            .filter(|s| s.b[0] > 180.0 && s.rgb[2] > s.rgb[0] * 2.0)
            .map(|s| s.b[1])
            .collect();
        assert!(!red_y.is_empty() && !blue_y.is_empty());
        let mean_red = red_y.iter().sum::<f32>() / red_y.len() as f32;
        let mean_blue = blue_y.iter().sum::<f32>() / blue_y.len() as f32;
        assert!(
            (mean_blue - mean_red).abs() > 1.0,
            "expected dispersed red/blue separation: red={mean_red}, blue={mean_blue}"
        );
    }

    #[test]
    fn glow_brightness_stays_invariant_as_samples_accumulate() {
        let mut col = Project::default();
        col.rgb = false;
        col.scene = vec![Part::new(Kind::Source, 20.)];
        col.scene[0].emission = Emission::Collimated;
        col.scene[0].half = 21.;

        let photo = Project::default();

        for (label, project) in [("collimated", &col), ("default_photo", &photo)] {
            let plan = GlowPlan::build(GlowSceneSpec::from_project(project, None));
            let w = 240usize;
            let h = 140usize;
            let center = [140.0_f32, 0.0_f32];
            let scale_px = 0.75_f32;
            let mean_at = |samples: usize| -> (f32, u8) {
                let segs = plan.trace_batch(0, samples, None).unwrap();
                let mut accum = vec![[0.0_f32; 3]; w * h];
                clip_kernels::glow::splat_segments_simd(&mut accum, w, h, &segs, center, scale_px);
                let mut rgba = vec![0u8; w * h * 4];
                clip_kernels::glow::tonemap_with_bloom_simd(
                    &accum,
                    w,
                    h,
                    1.0 / samples as f32,
                    0.20,
                    &mut rgba,
                );
                // Interior between source (x=20) and lens (x=160) -> pixel x ~ 75..125, center y ~ 65..75.
                let mut sum = 0.0_f32;
                let mut count = 0usize;
                for y in 65..75 {
                    for x in 75..125 {
                        let px = &rgba[(y * w + x) * 4..(y * w + x) * 4 + 4];
                        let lum =
                            0.2126 * px[0] as f32 + 0.7152 * px[1] as f32 + 0.0722 * px[2] as f32;
                        sum += lum;
                        count += 1;
                    }
                }
                // Far left behind source (x = 0..10): must remain dark background.
                let bg_peak = (10..h - 10)
                    .flat_map(|y| {
                        let rgba = &rgba;
                        (0..10).map(move |x| {
                            let px = &rgba[(y * w + x) * 4..(y * w + x) * 4 + 4];
                            px[0].max(px[1]).max(px[2])
                        })
                    })
                    .max()
                    .unwrap_or(0);
                (sum / count as f32, bg_peak)
            };

            let (b512, bg512) = mean_at(512);
            let (b4096, bg4096) = mean_at(4096);
            assert!(
                (50.0..=230.0).contains(&b512) && (50.0..=230.0).contains(&b4096),
                "{label} interior out of range: b512={b512} b4096={b4096}"
            );
            assert!(
                (b4096 - b512).abs() / b4096.max(1.0) <= 0.20,
                "{label} drifted with sample count: b512={b512} b4096={b4096}"
            );
            assert!(
                bg512 <= 12 && bg4096 <= 12,
                "{label} background overflowed: bg512={bg512} bg4096={bg4096}"
            );
        }
    }

    #[test]
    fn wavelength_sampler_avoids_blue_fireflies_and_integrates_to_neutral_white() {
        let white_src = Part::new(Kind::Source, 0.);
        let sampler = WavelengthSampler::for_source(&white_src);
        let mut sum = [0.0_f64; 3];
        let mut max_channel_spike = 0.0_f64;
        for i in 0..1024 {
            let u = qmc::sample(i, 1).lambda_u;
            let (_nm, rgb, weight) = sampler.sample(u);
            for (c, &v) in rgb.iter().enumerate() {
                let contrib = f64::from(v) * weight;
                max_channel_spike = max_channel_spike.max(contrib);
                sum[c] += contrib;
            }
        }
        assert!(
            max_channel_spike <= 4.0,
            "excessive single-sample wavelength weight spike: {max_channel_spike}"
        );
        let mean = sum.map(|s| s / 1024.0);
        for (c, &m) in mean.iter().enumerate() {
            assert!(
                (m - 1.0).abs() < 0.04,
                "channel {c} deviated from neutral white: mean={mean:?}"
            );
        }

        // Dispersive Collimated white beam before a Thick lens must have neutral RGB balance.
        let mut proj = Project::default();
        proj.rgb = true;
        proj.scene = vec![Part::new(Kind::Source, 20.), Part::new(Kind::Thick, 160.)];
        proj.scene[0].emission = Emission::Collimated;
        proj.scene[0].half = 25.;
        let plan = GlowPlan::build(GlowSceneSpec::from_project(&proj, None));
        let samples = 2048usize;
        let segs = plan.trace_batch(0, samples, None).unwrap();
        let w = 200usize;
        let h = 140usize;
        let mut accum = vec![[0.0_f32; 3]; w * h];
        clip_kernels::glow::splat_segments_simd(&mut accum, w, h, &segs, [90.0, 0.0], 1.0);
        let mut mean_rgb = [0.0_f64; 3];
        let mut n = 0usize;
        for y in 52..88 {
            for x in 65..115 {
                for c in 0..3 {
                    mean_rgb[c] += f64::from(accum[y * w + x][c]);
                }
                n += 1;
            }
        }
        let avg = mean_rgb.map(|s| s / (n * samples) as f64);
        let min_c = avg.iter().copied().fold(f64::MAX, f64::min);
        let max_c = avg.iter().copied().fold(0.0_f64, f64::max);
        let mid_c = (avg[0] + avg[1] + avg[2]) / 3.0;
        assert!(
            mid_c > 0.1 && (max_c - min_c) / mid_c < 0.12,
            "chromatic banding in pre-lens beam: avg={avg:?}"
        );
    }
}
