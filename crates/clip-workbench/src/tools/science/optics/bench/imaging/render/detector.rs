//! Evaluate the interpolated contribution to a single photosite, then
//! launch an exact ray at the contributing object pixel for path inspection.
use super::super::super::detector::{self as probe, Footprint, Path, Report, Request};
use super::*;
use std::ops::Range;

/// Bilinear interpolation and depth interpolation are convex. Skip cells
/// whose projected bounds cannot reach even the fringe of this photosite.
#[derive(Clone, Copy)]
pub(super) struct Window {
    lo: [f32; 2],
    hi: [f32; 2],
}

impl Window {
    fn new(f: &Footprint) -> Self {
        let mut lo = [f32::INFINITY; 2];
        let mut hi = [f32::NEG_INFINITY; 2];
        for (xy, _) in &f.taps {
            for k in 0..2 {
                lo[k] = lo[k].min(xy[k] as f32 - 1.01);
                hi[k] = hi[k].max(xy[k] as f32 + 1.01);
            }
        }
        Self { lo, hi }
    }

    pub(super) fn columns(
        self,
        top_lines: &[Landing],
        bot_lines: &[Landing],
        grid: usize,
        width: usize,
    ) -> Range<usize> {
        let mut range = width..0;
        for i in 0..grid {
            let mut lo = [f32::INFINITY; 2];
            let mut hi = [f32::NEG_INFINITY; 2];
            for lines in [top_lines, bot_lines] {
                for layer in lines.chunks_exact(grid + 1) {
                    for v in &layer[i..=i + 1] {
                        lo = [lo[0].min(v.x), lo[1].min(v.y)];
                        hi = [hi[0].max(v.x), hi[1].max(v.y)];
                    }
                }
            }
            if (0..2).all(|k| lo[k] <= self.hi[k] && hi[k] >= self.lo[k]) {
                range.start = range.start.min((width * i / grid).saturating_sub(1));
                range.end = (width * (i + 1) / grid + 1).min(width);
            }
        }
        range
    }
}

#[derive(Clone, Copy)]
struct Contribution {
    source_id: usize,
    route: Option<u64>,
    nm: f64,
    pupil: V,
    index: usize,
    landing: Landing,
}

impl Target<'_> {
    fn replay(&self, c: Contribution, depth: &[u8], pixels: &Channel<'_>, scene: &[Part]) -> Path {
        let camera = self.camera;
        let src = camera.source;
        let uv = probe::pixel_uv(c.index, self.width, self.height);
        let obj = (uv * 2. - V::repeat(1.))
            .component_mul(&V::new(self.width as f64 / self.height as f64, 1.))
            * src.half;
        let z = if self.layers > 1 {
            let s = camera.settings;
            (f64::from(depth[c.index]) / 255. - s.focus) * s.span
        } else {
            0.
        };
        let mut light = Stokes::emit(src, obj.y / src.half, c.nm);
        if src.is_photo_source() {
            probe::illuminate(&mut light, src, pixels.data[c.index], self.measured);
        }
        let mut legs = Vec::new();
        let hit = if let Some(route) = c.route {
            camera
                .emit(obj, c.pupil, z)
                .and_then(|ray| camera.replay(ray, c.nm, light, route))
                .map(|a| {
                    legs = a.legs;
                    probe::apply_slides(
                        &mut legs,
                        scene,
                        a.slides.into_iter().map(|(pos, neg)| {
                            f64::from(self.slide_value(pixels, self.slide_position(pos), neg))
                        }),
                    );
                    a.hit
                })
        } else {
            camera.launch(obj, c.pupil, z).and_then(|ray| {
                camera.travel::<true>(ray, c.nm, light, self.path, |leg| legs.push(leg))
            })
        };
        let residual_px = hit.map(|hit| {
            let exact = self.landing(hit, [0.; 4], 1.);
            f64::from((exact.x - c.landing.x).hypot(exact.y - c.landing.y))
        });
        if hit.is_none() {
            legs.clear();
        }
        Path {
            source: c.source_id,
            uv: src.is_photo_source().then_some(uv),
            nm: c.nm,
            pupil: Some(c.pupil),
            legs,
            residual_px,
            ghost: self.path.is_some(),
        }
    }
}

struct Read<'a> {
    query: Request<'a>,
    footprint: Footprint,
    window: Window,
    depth: &'a [u8],
    report: Report,
}

impl Read<'_> {
    fn collect(
        &mut self,
        target: &Target<'_>,
        id: usize,
        boost: f32,
        src: &Channel<'_>,
    ) -> Option<()> {
        let r = self.query;
        let samples = target.bands(r.query.channel, r.single);
        let n = samples.len();
        let gain = f64::from(target.gain(n) * boost);
        for (i, sample) in samples.into_iter().enumerate() {
            if r.cancel.load(Ordering::Relaxed) {
                return None;
            }
            let pupil = pupil_sample(i, n);
            let src = src.incident(target, pupil, r.cancel)?;
            target.projections(
                sample,
                pupil,
                &src,
                self.depth,
                r.cancel,
                |route, grid, pixels| {
                    target.raster_in(grid, self.depth, Some(self.window), |index, p, quad| {
                        if p.valid <= 1e-5 {
                            return;
                        }
                        let weight = match QuadFootprint::new(quad) {
                            Some(q) => self
                                .footprint
                                .taps
                                .iter()
                                .map(|&([ix, iy], w)| f64::from(q.pixel_weight(ix, iy)) * w)
                                .sum::<f64>(),
                            None => self.footprint.bilinear(p.x, p.y),
                        };
                        if weight == 0. {
                            return;
                        }
                        let power = f64::from(p.energy(pixels[index])) * gain * weight;
                        self.report.offer(power, || {
                            target.replay(
                                Contribution {
                                    source_id: id,
                                    route,
                                    nm: sample.0,
                                    pupil,
                                    index,
                                    landing: p,
                                },
                                self.depth,
                                &src,
                                r.scene,
                            )
                        });
                    });
                },
            )?;
            r.progress.advance();
        }
        Some(())
    }
}

pub(in super::super::super) fn readout(r: Request<'_>, settings: &Settings) -> Option<Report> {
    let plan = Plan::new(r.scene, settings, r.input, r.single, r.quality)?;
    let (w, h) = (plan.w as usize, plan.h as usize);
    let mut report = Report::default();
    let footprint = if settings.camera.active {
        report.notes.push("Incident color at this photosite, including crop and optical low-pass sampling. Before the color mosaic, noise and electronics.");
        settings.camera.footprint(
            r.query,
            [plan.plate_width, 2. * plan.setup.plate.half],
            w,
            h,
        )?
    } else {
        Footprint::pixel(r.query)
    };
    if settings.stray.scatter > 0. || settings.stray.barrel > 0. {
        report
            .notes
            .push("Before diffuse stray light and barrel scatter.");
    }
    let targets = plan.targets(r.progress, r.input.map.is_some(), Parameter::I);
    r.progress.begin(
        "Inspecting pupil",
        targets.iter().map(Target::samples).sum(),
    );
    let mut read = Read {
        query: r,
        window: Window::new(&footprint),
        depth: &plan.depth,
        footprint,
        report,
    };
    let samples = r.input.prepare(r.scene, [plan.w, plan.h], r.cancel)?;
    for target in targets {
        let source = target.camera.source;
        let id = r.scene.iter().position(|p| std::ptr::eq(p, source))?;
        let src = target.components(&samples, r.query.channel);
        for (exposure, boost) in target.exposures().1 {
            read.collect(&exposure, id, boost, &src)?;
        }
    }
    if !plan.setup.slides {
        super::super::super::plate::lamps(r, h, &read.footprint, &mut read.report)?;
    }
    Some(read.report)
}

#[cfg(test)]
use egui::ecolor::gamma_u8_from_linear_f32;
#[cfg(test)]
use image::RgbaImage;
#[cfg(test)]
mod angular;

#[cfg(test)]
mod tests {
    use super::super::super::super::{Kind, Part, presets};
    use super::*;
    use image::{GrayImage, Rgba};
    use probe::Query;

    #[test]
    fn replay_matches_complete_render_at_edges_center_depth_slides_ghosts_and_branches() {
        let cancel = false.into();
        let progress = Progress::default();
        let photo = RgbaImage::from_fn(23, 29, |x, y| {
            Rgba([(5 * x) as u8, (30 + x + y) as u8, 96, 255])
        });
        let depths =
            GrayImage::from_fn(23, 29, |x, y| image::Luma([((x * 3 + y * 5) % 256) as u8]));
        for (group, num) in [(0, 0), (0, 7), (0, 8), (0, 9), (2, 16), (3, 2), (1, 9)] {
            let mut p = presets::make(group, num);
            let depth = (group == 0 && num == 0).then_some(&depths);
            if group == 1 {
                p.imaging.stray.active = true;
                p.imaging.stray.boost = 10.;
            }
            let input = Input {
                cache: None,
                photo: &photo,
                map: None,
                depth,
            };
            let single = Some(550.);
            let frame = expose(
                &p.scene,
                &p.imaging,
                input,
                single,
                Quality::Live,
                &cancel,
                &progress,
            )
            .unwrap();
            for (x, y) in [(0, 1), (11, 14), (20, 27)] {
                let request = Request {
                    scene: &p.scene,
                    input,
                    single,
                    quality: Quality::Live,
                    cancel: &cancel,
                    progress: &progress,
                    query: Query { x, y, channel: 1 },
                };
                let report = readout(request, &p.imaging).unwrap();
                let linear = frame.linear[(x, y)][1];
                assert!(
                    (linear - report.signal as f32).abs() < 2e-5 * linear.max(1.),
                    "{group}/{num} ({x},{y}) linear {linear} vs {:?}",
                    report.signal
                );
                let actual = gamma_u8_from_linear_f32(report.signal as f32);
                let expected = frame.pixels[(x, y)][1];
                assert!(
                    actual.abs_diff(expected) <= 1,
                    "{group}/{num} ({x},{y}): {actual} vs {expected}"
                );
                if expected > 0 {
                    assert!(!report.paths.is_empty());
                    let scene = &p.scene;
                    for (_, p) in &report.paths {
                        if p.residual_px.is_some() {
                            let last = p.legs.last().expect("replayed ray must reach the plate");
                            assert_eq!(scene[last.part.unwrap()].kind, Kind::Plate);
                            if p.legs.len() == 1 {
                                // The point light in Light leak & laser has direct
                                // sight of the plate from beyond the lens.
                                assert!(
                                    !scene[p.source].is_photo_source(),
                                    "{group}/{num} direct photo"
                                );
                            }
                            assert!(
                                p.legs
                                    .windows(2)
                                    .all(|legs| (legs[0].end - legs[1].start).norm() < 1e-6)
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn magnified_plate_integrates_subpixels_and_replays_their_weights() {
        let mut p = presets::make(0, 0);
        p.imaging.rays = 8;
        let plate = p.scene.iter_mut().find(|p| p.kind == Kind::Plate).unwrap();
        plate.half *= 0.5;
        let input = RgbaImage::from_pixel(25, 25, Rgba([200; 4]));
        let quality = Quality::Render(25, super::super::super::super::plate::Budget::HIGH);
        let progress = Progress::default();
        let cancel = false.into();
        let request = Request {
            scene: &p.scene,
            input: (&input).into(),
            single: Some(550.),
            quality,
            cancel: &cancel,
            progress: &progress,
            query: Query {
                x: 12,
                y: 12,
                channel: 1,
            },
        };
        let frame = expose(
            &p.scene,
            &p.imaging,
            request.input,
            request.single,
            quality,
            &cancel,
            &progress,
        )
        .unwrap();
        let center = frame.linear[(12, 12)][1];
        let adjacent = frame.linear[(13, 12)][1];
        assert!(
            center > 0. && (center - adjacent).abs() < 0.03 * center,
            "{center}, {adjacent}"
        );
        let report = readout(request, &p.imaging).unwrap();
        assert!((report.signal as f32 - center).abs() < 1e-5);
    }

    #[test]
    fn clear_inverting_camera_identifies_the_source_center_and_path_length() {
        let mut p = presets::make(0, 0);
        p.scene.insert(1, Part::new(Kind::Polarizer, 110.));
        let photo = RgbaImage::from_pixel(17, 31, Rgba([140; 4]));
        let report = readout(
            Request {
                scene: &p.scene,
                input: (&photo).into(),
                single: Some(550.),
                quality: Quality::Live,
                cancel: &false.into(),
                progress: &Progress::default(),
                query: Query {
                    x: 8,
                    y: 15,
                    channel: 0,
                },
            },
            &p.imaging,
        )
        .unwrap();
        let (_, a) = report.paths.first().unwrap();
        assert!((a.uv.unwrap() - V::repeat(0.5)).norm() < 1e-8);
        assert_eq!(a.legs.len(), 3);
        assert!((a.legs[1].light.polarized_fraction() - 1.).abs() < 1e-9);
        assert!(a.residual_px.unwrap() < 0.001);
        assert!(a.legs.iter().map(|s| s.opl_mm).sum::<f64>() >= 280.);
    }
}
