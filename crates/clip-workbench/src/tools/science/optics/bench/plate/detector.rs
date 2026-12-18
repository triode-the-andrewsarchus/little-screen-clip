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
            history.record(s.parent, Leg::from(s));
        },
        |_, _| {},
    );
    history.chain(last)
}

impl Film {
    fn channel(&self, source: &Part, x: usize, y: usize, c: usize) -> [f32; 4] {
        let rgb = self.row(y, source.negative)[x];
        let i = rgb[c];
        if let Some(m) = &self.measured {
            let p = &m[y * self.width + x];
            if source.negative && p.i[c] < 1e-7 {
                return [i, 0., 0., 0.];
            }
            let gain = if source.negative { i / p.i[c] } else { 1. };
            return [p.i[c], p.q[c], p.u[c], p.v[c]].map(|v| v * gain);
        }
        let [r, g, b] = rgb;
        [i, i * (0.2126 * r + 0.7152 * g + 0.0722 * b).sqrt(), 0., 0.]
    }
}

struct Column<'a> {
    film: &'a Film,
    footprint: &'a Footprint,
    height: usize,
    channel: usize,
    x: usize,
}

impl Column<'_> {
    fn slide(&self, &(h, negative): &(f64, bool)) -> f64 {
        self.film.row(bin(h, self.height), negative)[self.x][self.channel] as f64
    }
    fn weight(&self, source: &Part, path: &Path, at: f64) -> f64 {
        let dest = bin(at, self.height);
        let lamp = path.slides.is_empty() && source.emission == Emission::Collimated;
        let y = ((at + 1.) * 0.5 * self.height as f64 - 0.5).clamp(0., (self.height - 1) as f64);
        let mut factor = 0.;
        for &([_, row], weight) in &self.footprint.taps {
            let share = match source.emission {
                Emission::SingleRay => {
                    let a = dest.saturating_sub(1);
                    let b = (dest + 1).min(self.height - 1);
                    0.5 * f64::from(row == dest)
                        + 0.25 * (f64::from(row == a) + f64::from(row == b))
                }
                _ if lamp => (1. - (row as f64 - y).abs()).max(0.),
                _ => f64::from(row == dest),
            };
            factor += weight * share;
        }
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
        for y in 0..self.film.rows(src) {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let row = if src.emission == Emission::SingleRay {
                0.
            } else {
                (y as f64 + 0.5) * 2. / self.height as f64 - 1.
            };
            let photo = src.is_photo_source();
            let pixel = photo.then(|| self.film.channel(src, self.x, y, self.channel));
            setup.launches(row, self.height, |mut path, nm, weight, _| {
                let gain = f64::from(weight[self.channel] * setup.gain);
                if gain == 0. {
                    return;
                }
                if let Some(pixel) = pixel {
                    probe::illuminate(&mut path.light, src, pixel, self.film.measured.is_some());
                }
                if path.light.i <= 0. {
                    return;
                }
                propagate(
                    setup.scene,
                    path.clone(),
                    nm,
                    |_, _, _| {},
                    |end, arm| {
                        let End::Plate(at) = end else {
                            return;
                        };
                        let power = gain * arm.light.i * self.weight(src, arm, at);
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
            });
            setup.progress.advance();
        }
        Some(())
    }
}

pub(in super::super) fn readout(r: Request<'_>) -> Option<Report> {
    let (plan, film) = Plan::prepare(r.scene, r.single, r.input.photo, r.input.map, r.quality)?;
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
    let sources = r
        .scene
        .iter()
        .enumerate()
        .filter(|(_, p)| p.kind == Kind::Source && !p.muted);
    r.progress.begin(
        "Tracing rows",
        sources.clone().map(|(_, s)| film.rows(s)).sum(),
    );
    for (id, src) in sources {
        column.trace(plan.setup(src, r.progress), id, &mut report, r.cancel)?;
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
            scene: r.scene,
            progress: r.progress,
            source,
            spectral,
            samples,
            gain,
            single: r.single,
        };
        column.trace(setup, id, report, r.cancel)?;
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::super::super::{imaging, presets};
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
                &photo,
                None,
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
            let report = readout(Request {
                scene: &scene,
                input: imaging::Input {
                    photo: &photo,
                    map: None,
                    depth: None,
                },
                single: Some(550.),
                quality: Quality::Live,
                cancel: &cancel,
                progress: &progress,
                query,
            })
            .unwrap();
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
