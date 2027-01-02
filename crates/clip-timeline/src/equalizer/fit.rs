//! Fit a spectral difference or a freehand stroke in log-frequency space.

use super::{Band, MAX_BANDS, Shape};

const SAMPLES: usize = 161;
const MAX_POINTS: usize = 4096;
const REFINE: [f64; 4] = [0.25, 0.125, 0.0625, 0.03125];
type Curve = [f64; SAMPLES];

/// Returns enabled stereo bands in frequency order. Gains are absolute dB
/// changes. The last sample at a given frequency replaces earlier samples.
pub fn fit(rate: u32, points: &[(f32, f32)], max_bands: usize) -> Vec<Band> {
    if !(1000..=768_000).contains(&rate) || max_bands == 0 {
        return Vec::new();
    }
    let nyquist = rate as f32 * 0.5;
    let points = prepare(points, nyquist);
    match points.as_slice() {
        [] => return Vec::new(),
        &[(hz, db)] => {
            return (db.abs() >= 0.1)
                .then(|| Band::new(Shape::Bell, hz, db))
                .into_iter()
                .collect();
        }
        _ => {}
    }
    let (grid, mut residual) = Grid::sample(rate, &points);
    let mut bands = Vec::new();
    for _ in 0..max_bands.min(MAX_BANDS) {
        let Some(mut candidate) = grid.select(&residual) else {
            break;
        };
        grid.refine(&residual, &mut candidate, &REFINE);
        // Do not spend more handles on tiny corrections to a broad stroke.
        // Each additional band must remove at least 0.04 dB² of mean error.
        if candidate.band.gain_db.abs() < 0.2
            || (!bands.is_empty() && candidate.score < 0.04 * SAMPLES as f64)
        {
            break;
        }
        subtract(&mut residual, &candidate.response);
        bands.push(candidate);
        // Revisit overlapping bands after subtracting the new one. Limit
        // the work for large sketches and do a final pass over all bands.
        grid.adjust(&mut residual, bands.iter_mut().rev().skip(1).take(3));
    }
    grid.adjust(&mut residual, bands.iter_mut());
    let mut result: Vec<_> = bands
        .into_iter()
        .map(|fit| fit.band)
        .filter(|band| band.gain_db.abs() >= 0.15)
        .collect();
    result.sort_unstable_by(|a, b| a.hz.total_cmp(&b.hz));
    result
}

fn prepare(points: &[(f32, f32)], nyquist: f32) -> Vec<(f32, f32)> {
    let step = points.len().div_ceil(MAX_POINTS).max(1);
    let mut values: Vec<_> = points
        .iter()
        .rev()
        .step_by(step)
        .filter(|&&(hz, db)| (1.0..nyquist).contains(&hz) && db.is_finite())
        .map(|&(hz, db)| (hz, db.clamp(-48., 48.)))
        .collect();
    values.sort_by(|a, b| a.0.total_cmp(&b.0));
    values.dedup_by(|a, b| a.0 == b.0);
    values
}

struct Grid {
    rate: u32,
    hz: Curve,
    step: f64,
}

struct Candidate {
    band: Band,
    response: Curve,
    // Reduction in squared dB error relative to the current residual.
    score: f64,
}

impl Grid {
    fn sample(rate: u32, points: &[(f32, f32)]) -> (Self, Curve) {
        let first = points[0].0 as f64;
        let last = points[points.len() - 1].0 as f64;
        let low = first.min(20.).max(first * 0.25);
        let high = last.max(20000_f64.min(rate as f64 * 0.499)).min(last * 4.);
        let start = low.log2();
        let step = (high.log2() - start) / (SAMPLES - 1) as f64;
        let mut anchors = Vec::with_capacity(points.len() + 2);
        // A stroke in the middle of the spectrum should leave both ends
        // alone. Strokes reaching a display edge can instead form shelves.
        if first > low * 1.5 {
            anchors.push((first.log2() - 0.5, 0.));
        }
        anchors.extend(
            points
                .iter()
                .map(|&(x, y)| (f64::from(x).log2(), f64::from(y))),
        );
        if last < high * 0.8 {
            anchors.push((last.log2() + 0.5, 0.));
        }
        let mut hz = [0.; SAMPLES];
        let mut index = 1;
        let target = std::array::from_fn(|i| {
            let x = start + step * i as f64;
            hz[i] = x.exp2();
            while index + 1 < anchors.len() && anchors[index].0 < x {
                index += 1;
            }
            let (x0, y0) = anchors[index - 1];
            let (x1, y1) = anchors[index];
            y0 + (y1 - y0) * ((x - x0) / (x1 - x0)).clamp(0., 1.)
        });
        (Self { rate, hz, step }, target)
    }

    fn response(&self, band: Band) -> Curve {
        let design = band.design(self.rate);
        self.hz.map(|hz| {
            let (re, im) = design.response(hz);
            10. * (re * re + im * im).log10()
        })
    }

    fn select(&self, residual: &Curve) -> Option<Candidate> {
        let mut peaks: Vec<_> = (0..SAMPLES)
            .filter(|&i| {
                let y = residual[i].abs();
                y >= 0.45
                    && (i == 0 || y > residual[i - 1].abs())
                    && (i + 1 == SAMPLES || y >= residual[i + 1].abs())
            })
            .collect();
        peaks.sort_unstable_by(|&a, &b| residual[b].abs().total_cmp(&residual[a].abs()));
        if peaks.is_empty() {
            return None;
        }
        let mut best = Candidate {
            band: Band::new(Shape::Bell, 1000., 0.),
            response: [0.; SAMPLES],
            score: 0.,
        };
        for (edge, shape) in [(0, Shape::LowShelf), (SAMPLES - 1, Shape::HighShelf)] {
            let gain = residual[edge];
            if gain.abs() >= 0.45 {
                let offset = (0..SAMPLES)
                    .find(|&i| residual[edge.abs_diff(i)] / gain < 0.5)
                    .unwrap_or(SAMPLES - 1);
                let hz = self.hz[edge.abs_diff(offset)];
                self.consider(
                    residual,
                    Band::new(shape, hz as f32, gain as f32),
                    &mut best,
                );
            }
        }
        for peak in peaks.into_iter().take(5) {
            let mut band = Band::new(Shape::Bell, self.hz[peak] as f32, residual[peak] as f32);
            for q in [0.35, 0.65, 1., 2., 4., 8., 16.] {
                band.q = q;
                self.consider(residual, band, &mut best);
            }
        }
        (best.score > 0.).then_some(best)
    }

    fn consider(&self, wanted: &Curve, mut band: Band, best: &mut Candidate) {
        band.gain_db = band.gain_db.clamp(-48., 48.);
        let mut response = self.response(band);
        // Project onto the candidate to estimate gain, then score the actual
        // filter. Its response in dB is slightly nonlinear with gain.
        let dot = product(wanted, &response);
        let energy = product(&response, &response);
        if energy < 1e-9 || dot * dot / energy <= best.score {
            return;
        }
        let gain = (f64::from(band.gain_db) * dot / energy).clamp(-48., 48.) as f32;
        if (gain - band.gain_db).abs() > 0.001 {
            band.gain_db = gain;
            response = self.response(band);
        }
        let score = 2. * product(wanted, &response) - product(&response, &response);
        if score > best.score {
            *best = Candidate {
                band,
                response,
                score,
            };
        }
    }

    fn refine(&self, wanted: &Curve, best: &mut Candidate, steps: &[f64]) {
        for &delta in steps {
            let band = best.band;
            for direction in [-1., 1.] {
                let mut probe = band;
                let shift = direction * delta / f64::from(band.q).max(1.);
                probe.hz = (f64::from(band.hz) * shift.exp2())
                    .clamp(self.hz[0], self.hz[SAMPLES - 1]) as f32;
                self.consider(wanted, probe, best);
                if band.shape == Shape::Bell {
                    probe = band;
                    probe.q = (f64::from(band.q) * (direction * 2. * delta).exp2())
                        .clamp(0.15, (1. / self.step).min(30.))
                        as f32;
                    self.consider(wanted, probe, best);
                }
            }
        }
    }

    fn adjust<'a>(&self, residual: &mut Curve, bands: impl Iterator<Item = &'a mut Candidate>) {
        for item in bands {
            for (r, y) in residual.iter_mut().zip(item.response) {
                *r += y;
            }
            item.score =
                2. * product(residual, &item.response) - product(&item.response, &item.response);
            self.consider(residual, item.band, item);
            self.refine(residual, item, &REFINE[1..]);
            subtract(residual, &item.response);
        }
    }
}

fn product(a: &Curve, b: &Curve) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn subtract(a: &mut Curve, b: &Curve) {
    for (x, y) in a.iter_mut().zip(b) {
        *x -= y;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48000;

    fn db(bands: &[Band], hz: f64) -> f64 {
        bands
            .iter()
            .map(|b| {
                let (re, im) = b.design(RATE).response(hz);
                20. * re.hypot(im).log10()
            })
            .sum()
    }

    #[test]
    fn recovers_a_broad_spectral_difference_with_a_small_bank() {
        let target = [
            Band::new(Shape::LowShelf, 160., 5.),
            Band {
                q: 1.4,
                ..Band::new(Shape::Bell, 340., -5.)
            },
            Band {
                q: 2.2,
                ..Band::new(Shape::Bell, 1050., 4.)
            },
            Band {
                q: 3.,
                ..Band::new(Shape::Bell, 3400., -6.)
            },
            Band::new(Shape::HighShelf, 9500., 4.),
        ];
        let points: Vec<_> = (0..=320)
            .map(|i| {
                let hz = 20. * 1000_f64.powf(i as f64 / 320.);
                (hz as f32, db(&target, hz) as f32)
            })
            .collect();
        let result = fit(RATE, &points, 12);
        assert!(result.len() <= target.len());
        assert_eq!(result.first().unwrap().shape, Shape::LowShelf);
        assert_eq!(result.last().unwrap().shape, Shape::HighShelf);
        // Evaluate between the input frequencies, independently of the grid.
        let energy: f64 = (0..320)
            .map(|i| {
                let hz = 20. * 1000_f64.powf((i as f64 + 0.5) / 320.);
                (db(&result, hz) - db(&target, hz)).powi(2)
            })
            .sum();
        assert!((energy / 320.).sqrt() < 0.2);
    }

    #[test]
    fn sparse_unordered_gesture_stays_local_and_last_duplicate_wins() {
        let points = [(2200., 0.), (1000., -3.), (400., 0.), (1000., 6.)];
        let result = fit(RATE, &points, 8);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].shape, Shape::Bell);
        assert!((db(&result, 1000.) - 6.).abs() < 0.3);
        assert!(db(&result, 60.).abs() < 0.1);
        assert!(db(&result, 15000.).abs() < 0.1);
    }

    #[test]
    fn handles_invalid_data_flat_curves_and_one_point() {
        let bad = [
            (0., 3.),
            (24000., -4.),
            (f32::NAN, 6.),
            (300., f32::INFINITY),
        ];
        assert!(fit(RATE, &bad, 10).is_empty());
        assert!(fit(0, &[(500., 5.)], 10).is_empty());
        assert!(fit(RATE, &[(500., 5.)], 0).is_empty());
        assert!(fit(RATE, &[(20., 0.), (20000., 0.)], 8).is_empty());
        let one = fit(RATE, &[(900., -2.), (900., -500.)], 1);
        assert_eq!(one, [Band::new(Shape::Bell, 900., -48.)]);
    }

    #[test]
    fn dense_noisy_spectra_bound_sorting_and_output_cost() {
        let points: Vec<_> = (0..100_000)
            .map(|i| (20. + i as f32 * 0.19, (i % 23) as f32 - 11.))
            .collect();
        assert!(prepare(&points, 24000.).len() <= MAX_POINTS);
        let result = fit(RATE, &points, 3);
        assert_eq!(result.len(), 3);
        assert!(result.iter().all(Band::valid));
        assert!(result.is_sorted_by(|a, b| a.hz <= b.hz));
    }
}
