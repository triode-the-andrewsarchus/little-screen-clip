//! One STFT frame for a rectangle or a moving set of frequency bands.
use super::{Action, Band, Complex32, Edit, smooth};
use crate::equalizer::Channel;
use std::ops::Range;

#[derive(Clone, Copy)]
enum Coefficients {
    Gain(f32),
    Isolate,
    Repair,
}

pub(super) struct Mask {
    pub start: f64,
    pub end: f64,
    pub fade: f64,
    rate: f64,
    bin_hz: f64,
    edit: Edit,
    mode: Coefficients,
}

impl Mask {
    pub fn new(edit: &Edit, rate: u32, window: usize) -> Result<Option<Self>, String> {
        let rate = f64::from(rate);
        let start = edit.start * rate;
        let end = edit.end * rate;
        let max_time = (i64::MAX / 2) as f64;
        if !edit.valid() || start >= end || start < -max_time || end > max_time {
            return Err("Invalid spectral edit time, band, brush, fade or gain".into());
        }
        if !edit.enabled || edit.action == Action::Gain(0.) {
            return Ok(None);
        }
        let mode = match edit.action {
            Action::Gain(db) => Coefficients::Gain(10_f32.powf(db / 20.)),
            Action::Delete => Coefficients::Gain(0.),
            Action::Isolate => Coefficients::Isolate,
            Action::Repair => Coefficients::Repair,
        };
        let fade = (f64::from(edit.fade_ms) * rate / 1000.).min((end - start) * 0.5);
        Ok(Some(Self {
            start,
            end,
            fade,
            rate,
            bin_hz: rate / window as f64,
            edit: edit.clone(),
            mode,
        }))
    }

    pub fn amount(&self, position: f64) -> f32 {
        if position < self.start || position >= self.end {
            return 0.;
        }
        if self.fade == 0. {
            return 1.;
        }
        let edge = (position - self.start).min(self.end - position);
        smooth((edge / self.fade) as f32)
    }

    pub fn overlaps(&self, center: i64, half: f64) -> bool {
        let center = center as f64;
        center + half > self.start && center - half < self.end
    }

    pub fn apply(&self, left: &mut [Complex32], right: &mut [Complex32], center: f64) {
        let frame = Frame {
            band: self.edit.band_at(center / self.rate),
            partials: self.edit.brush.partials,
            feather: f64::from(self.edit.feather_hz),
            bin_hz: self.bin_hz,
        };
        let process = |bins: &mut [Complex32]| frame.apply(self.mode, bins);
        match self.edit.brush.channel {
            Channel::Stereo => {
                process(left);
                process(right);
            }
            Channel::Left => process(left),
            Channel::Right => process(right),
            channel => {
                // Work in-place in the selected basis, then restore L/R
                // before another edit can select a different component.
                for (a, b) in left.iter_mut().zip(&mut *right) {
                    (*a, *b) = ((*a + *b) * 0.5, (*a - *b) * 0.5);
                }
                process(if channel == Channel::Mid { left } else { right });
                for (a, b) in left.iter_mut().zip(right) {
                    (*a, *b) = (*a + *b, *a - *b);
                }
            }
        }
    }
}

struct Frame {
    band: Band,
    partials: u8,
    feather: f64,
    bin_hz: f64,
}

impl Frame {
    fn selection(&self, index: u8, bins: usize) -> Range<usize> {
        let b = self.band.partial(index);
        let start = ((f64::from(b.low) - self.feather) / self.bin_hz).ceil() as usize;
        let last = ((f64::from(b.high) + self.feather) / self.bin_hz).floor() as usize;
        start.min(bins)..last.saturating_add(1).min(bins)
    }

    /// Nearest center gives the union weight even if feathered bands
    /// overlap. Never compound gains in the same stroke.
    fn weight(&self, bin: usize) -> f32 {
        let mut hz = bin as f64 * self.bin_hz;
        let center = f64::from(self.band.center());
        if self.partials > 1 && center > 0. {
            let order = (hz / center).round().clamp(1., f64::from(self.partials));
            hz -= (order - 1.) * center;
        }
        let distance = (f64::from(self.band.low) - hz).max(hz - f64::from(self.band.high));
        if distance <= 0. {
            1.
        } else if self.feather == 0. {
            0.
        } else {
            smooth((1. - distance / self.feather) as f32)
        }
    }

    fn apply(&self, mode: Coefficients, bins: &mut [Complex32]) {
        let len = bins.len();
        let mut previous = 0;
        let mut range = self.selection(0, len);
        for i in 1..=self.partials {
            let next = if i == self.partials {
                len..len
            } else {
                self.selection(i, len)
            };
            if next.start <= range.end && i < self.partials {
                range.end = next.end;
                continue;
            }
            match mode {
                Coefficients::Isolate => {
                    bins[previous..range.start].fill(Complex32::default());
                    for j in range.clone() {
                        bins[j] *= self.weight(j);
                    }
                }
                Coefficients::Gain(level) => {
                    for j in range.clone() {
                        bins[j] *= 1. + (level - 1.) * self.weight(j);
                    }
                }
                Coefficients::Repair => self.repair(bins, range.clone(), previous..next.start),
            }
            previous = range.end;
            if next.start == len {
                break;
            }
            range = next;
        }
        if matches!(mode, Coefficients::Isolate) {
            bins[previous..].fill(Complex32::default());
        }
    }

    fn repair(&self, bins: &mut [Complex32], span: Range<usize>, bounds: Range<usize>) {
        const NEIGHBORS: usize = 4;
        let before = mean_magnitude(
            &bins[span.start.saturating_sub(NEIGHBORS).max(bounds.start)..span.start],
        );
        let after = mean_magnitude(&bins[span.end..(span.end + NEIGHBORS).min(bounds.end)]);
        let low = before.or(after).unwrap_or(0.);
        let high = after.or(before).unwrap_or(0.);
        let length = span.len().max(1) as f32;
        for (offset, bin) in bins[span.clone()].iter_mut().enumerate() {
            let magnitude = bin.norm();
            if magnitude > 0. {
                let t = (offset as f32 + 0.5) / length;
                let estimate = low + (high - low) * t;
                let weight = self.weight(span.start + offset);
                *bin = *bin * (1. - weight) + (*bin / magnitude) * (weight * estimate);
            }
        }
    }
}

fn mean_magnitude(bins: &[Complex32]) -> Option<f32> {
    (!bins.is_empty()).then(|| bins.iter().map(|bin| bin.norm()).sum::<f32>() / bins.len() as f32)
}
