//! Replay the exact angular and row strata of a section exposure. Only the
//! selected source column is needed because the section is invariant in Z.
use super::super::{
    detector::{self as probe, Footprint, Leg, Report, Request},
    trace,
};
use super::*;

fn chain(scene: &[Part], initial: Path, nm: f64, last: Option<usize>) -> Vec<Leg> {
    let mut history = probe::History::default();
    trace::walk(
        scene,
        initial,
        nm,
        |s| {
            history.record(s.parent, Leg::from_segment(s, scene, nm));
        },
        |_, _| {},
    );
    history.chain(last)
}

struct Column<'a> {
    film: &'a Film<'a>,
    footprint: &'a Footprint,
    height: usize,
    channel: usize,
    x: usize,
}

impl Column<'_> {
    fn slide(&self, &(h, negative): &(f64, bool)) -> f64 {
        self.film
            .row(bin(h, self.height), negative)
            .map_or(0., |row| f64::from(row[self.x][self.channel]))
    }
    fn weight(&self, setup: &Setup<'_>, path: &Path, at: f64, w_px: f64) -> f64 {
        let mut factor = 0.;
        taps_box(at, w_px, self.height, |dest, t| {
            for &([_, row], weight) in &self.footprint.taps {
                let share = if setup.source.emission == Emission::SingleRay {
                    ray_footprint(dest, self.height)
                        .into_iter()
                        .filter(|(y, _)| *y == row)
                        .map(|(_, w)| f64::from(w))
                        .sum()
                } else {
                    f64::from(row == dest)
                };
                factor += weight * share * f64::from(t);
            }
        });
        factor * path.slides.iter().map(|s| self.slide(s)).product::<f64>()
    }

    fn trace(
        &self,
        setup: Setup<'_>,
        source_id: usize,
        report: &mut Report,
        cancel: &AtomicBool,
    ) -> Option<()> {
        let src = setup.source;
        let rows = self.film.rows(src);
        let ds = setup.stratum_width();
        let mut slopes = SlopeTracker::default();
        slopes.seed(&setup, rows, self.height);
        for y in 0..rows {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let row = if src.emission == Emission::SingleRay {
                0.
            } else {
                (y as f64 + 0.5) * 2. / self.height as f64 - 1.
            };
            let photo = src.is_photo_source();
            let pixel = photo.then(|| {
                self.film
                    .samples
                    .channel(src, y * self.film.width + self.x, self.channel)
            });
            let mut launch_idx = 0usize;
            setup.launches(row, self.height, |mut path, nm, weight, _| {
                let gain = f64::from(weight[self.channel] * setup.gain);
                let start = slopes.begin_launch();
                if gain == 0. {
                    slopes.end_launch(start);
                    launch_idx += 1;
                    return;
                }
                if let Some(pixel) = pixel {
                    probe::illuminate(
                        &mut path.light,
                        src,
                        pixel,
                        self.film.samples.map(src.negative).is_some(),
                    );
                }
                let mut branch = 0usize;
                let active = path.light.i > 0.;
                propagate(
                    setup.scene,
                    path.clone(),
                    nm,
                    |_, _, _| {},
                    |end, arm| {
                        let End::Plate(at) = end else {
                            return;
                        };
                        let w_px = slopes.width(launch_idx, branch, at, self.height, ds);
                        branch += 1;
                        if !active {
                            return;
                        }
                        let power = gain * arm.light.i * self.weight(&setup, arm, at, w_px);
                        report.offer(power, || probe::Path {
                            source: source_id,
                            uv: photo.then(|| {
                                probe::pixel_uv(
                                    y * self.film.width + self.x,
                                    self.film.width,
                                    self.height,
                                )
                            }),
                            nm,
                            pupil: None,
                            legs: {
                                let mut legs = chain(setup.scene, path.clone(), nm, arm.parent);
                                probe::apply_slides(
                                    &mut legs,
                                    setup.scene,
                                    arm.slides.iter().map(|a| self.slide(a)),
                                );
                                legs
                            },
                            residual_px: Some(0.),
                            ghost: false,
                        });
                    },
                );
                slopes.end_launch(start);
                launch_idx += 1;
            });
            slopes.finish_row();
            setup.progress.advance();
        }
        Some(())
    }
}

pub(in super::super) fn readout(r: Request<'_>, samples: usize) -> Option<Report> {
    let (plan, film) = Plan::prepare(r.scene, r.single, r.input, r.quality, r.cancel)?;
    let height = film.out.len() / film.width;
    let x = r.query.x as usize;
    if x >= film.width || r.query.y as usize >= height {
        return None;
    }
    let column = Column {
        film: &film,
        footprint: &Footprint::pixel(r.query),
        height,
        x,
        channel: r.query.channel,
    };
    let mut report = Report::default();
    let setups = plan.setups(r.progress);
    let batch = if samples > 0 {
        BatchSpec::Slice {
            offset: 0,
            count: samples,
        }
    } else {
        BatchSpec::Full
    };
    let interval = SectionBatch::new(&setups, batch);
    r.progress.begin(
        "Tracing rows",
        setups.iter().map(|(_, s)| film.rows(s.source)).sum(),
    );
    for (id, setup) in setups {
        column.trace(interval.apply(setup, r.quality), id, &mut report, r.cancel)?;
    }
    Some(report)
}

pub(in super::super) fn lamps(
    r: Request<'_>,
    height: usize,
    footprint: &Footprint,
    report: &mut Report,
) -> Option<()> {
    let plate = r.scene.iter().find(|p| p.kind == Kind::Plate)?;
    let film = Film::new_white(height);
    let column = Column {
        film: &film,
        footprint,
        height,
        x: 0,
        channel: r.query.channel,
    };
    let spectral = super::super::spectrum::uses_spectral(r.scene);
    for (id, source) in r
        .scene
        .iter()
        .enumerate()
        .filter(|(_, p)| p.kind == Kind::Source && !p.muted && !p.is_photo_source())
    {
        let (samples, gain) = aux_or_photo_params(source, plate, r.scene, 1, 1, false, r.quality);
        let setup = Setup {
            divisions: 1,
            strata: 8,
            scene: r.scene,
            progress: r.progress,
            source,
            offset: 0,
            qmc_base: None,
            spectral,
            samples,
            gain,
            single: r.single,
        };
        column.trace(setup.refine(r.quality, height), id, report, r.cancel)?;
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::super::super::presets;
    use super::*;
    #[test]
    fn section_readout_accounts_for_pixel_energy_and_tracks_source_through_masks() {
        let photo = RgbaImage::from_fn(17, 31, |x, y| {
            image::Rgba([x as u8 + 60, y as u8 + 30, 80, 255])
        });
        let cancel = false.into();
        let progress = Progress::default();
        for (g, p) in [(0, 0), (3, 0), (3, 2), (2, 16), (2, 17)] {
            let scene = presets::make(g, p).scene;
            let frame = expose(
                &scene,
                Some(550.),
                (&photo).into(),
                Quality::Live,
                &cancel,
                &progress,
            )
            .unwrap();
            let target = (0..photo.height())
                .max_by_key(|&y| frame.pixels[(6, y)][1])
                .unwrap();
            let query = probe::Query {
                x: 6,
                y: target,
                channel: 1,
            };
            let report = readout(
                Request {
                    scene: &scene,
                    input: (&photo).into(),
                    single: Some(550.),
                    quality: Quality::Live,
                    cancel: &cancel,
                    progress: &progress,
                    query,
                },
                0,
            )
            .unwrap();
            let linear = frame.linear[(6, target)][1];
            assert!(
                (linear - report.signal as f32).abs() < 2e-5 * linear.max(1.),
                "{g} {p} linear {linear} vs {:?}",
                report.signal
            );
            let actual = gamma_u8_from_linear_f32(report.signal as f32);
            let expected = frame.pixels[(6, target)][1];
            assert!(
                expected > 0 && actual.abs_diff(expected) <= 1,
                "{g} {p} {actual} {expected}"
            );
            let path = &report.paths[0].1;
            assert!(path.legs.len() > 1);
            assert_eq!(
                scene[path.legs.last().unwrap().part.unwrap()].kind,
                Kind::Plate
            );
            assert!(
                path.legs
                    .windows(2)
                    .all(|s| (s[0].end - s[1].start).norm() < 1e-8)
            );
        }
    }
}
