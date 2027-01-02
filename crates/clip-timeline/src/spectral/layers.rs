//! Time edges stay sample accurate even when multiple selections share
//! a transform. Between consecutive edges, sort the fades by strength.
//! Example: with A at 0.8 and B at 0.3 the result is 20% dry, 50% A
//! and 30% A+B. The joint pass always respects the project edit order.
//! Fully open masks share a single inverse FFT.
use super::{
    Complex32, Mask,
    stft::{Spectra, Synthesis},
};
use std::ops::Range;

pub(super) struct Layers {
    scratch: Spectra,
    active: Vec<usize>,
    selected: Vec<bool>,
}

impl Layers {
    pub fn new(n: usize, count: usize) -> Self {
        Self {
            scratch: std::array::from_fn(|_| vec![Complex32::default(); n / 2 + 1]),
            active: Vec::with_capacity(count),
            selected: vec![false; count],
        }
    }
    pub fn render(
        &mut self,
        masks: &[Mask],
        center: i64,
        bins: &mut Spectra,
        out: &mut Synthesis<'_>,
        denoise: bool,
    ) -> Result<(), String> {
        let n = out.window();
        if masks.is_empty() {
            return out.add(bins, 0..n, |_| 1.);
        }
        let start = (center - n as i64 / 2) as f64 + 0.5;
        let mut first = 0;
        while first < n {
            let interval = self.interval(masks, start, first, n);
            first = interval.end;
            self.blend(masks, start, interval, bins, out, denoise)?;
        }
        Ok(())
    }

    fn interval(&mut self, masks: &[Mask], start: f64, first: usize, n: usize) -> Range<usize> {
        let mut end = n;
        let left = start + first as f64;
        self.active.clear();
        for (i, m) in masks.iter().enumerate() {
            if m.start <= left && left < m.end {
                self.active.push(i);
            }
            for t in [m.start, m.start + m.fade, m.end - m.fade, m.end] {
                let edge = (t - start).ceil() as usize;
                if edge > first {
                    end = end.min(edge);
                }
            }
        }
        let right = start + (end - 1) as f64;
        self.active.sort_unstable_by(|&i, &j| {
            let (a, b) = (&masks[i], &masks[j]);
            b.amount(left)
                .total_cmp(&a.amount(left))
                .then_with(|| b.amount(right).total_cmp(&a.amount(right)))
        });
        // Fade arguments are linear in this interval. A pair changes order
        // at most once. Limit the blend to the first such crossing.
        for pair in self.active.windows(2) {
            let (a, b) = (&masks[pair[0]], &masks[pair[1]]);
            if a.amount(right) < b.amount(right) {
                let mut lo = first;
                let mut hi = end - 1;
                while hi > lo + 1 {
                    let middle = lo + (hi - lo) / 2;
                    let t = start + middle as f64;
                    if a.amount(t) < b.amount(t) {
                        hi = middle;
                    } else {
                        lo = middle;
                    }
                }
                end = end.min(hi);
            }
        }
        first..end
    }

    fn blend(
        &mut self,
        masks: &[Mask],
        start: f64,
        span: Range<usize>,
        bins: &Spectra,
        out: &mut Synthesis<'_>,
        denoise: bool,
    ) -> Result<(), String> {
        self.selected.fill(false);
        let left = start + span.start as f64;
        let right = start + (span.end - 1) as f64;
        let mut previous: Option<&Mask> = None;
        for index in 0..=self.active.len() {
            let next = self.active.get(index).map(|&i| &masks[i]);
            let weight =
                |t| previous.map_or(1., |m| m.amount(t)) - next.map_or(0., |m| m.amount(t));
            if (denoise || previous.is_some()) && (weight(left) > 0. || weight(right) > 0.) {
                for (dest, src) in self.scratch.iter_mut().zip(bins) {
                    dest.copy_from_slice(src);
                }
                let [l, r] = &mut self.scratch;
                for (m, &enabled) in masks.iter().zip(&self.selected) {
                    if enabled {
                        m.apply(l, r, start + out.window() as f64 * 0.5 - 0.5);
                    }
                }
                out.add(&mut self.scratch, span.clone(), |i| {
                    weight(start + i as f64)
                })?;
            }
            if let Some(&i) = self.active.get(index) {
                self.selected[i] = true;
            }
            previous = next;
        }
        Ok(())
    }
}
