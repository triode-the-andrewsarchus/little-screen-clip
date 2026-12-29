//! Numeric axis and label helpers shared by the chart tools.
pub(super) struct Extent {
    min: f64,
    span: f64,
    precision: f64,
}

impl Extent {
    pub fn for_bars(values: &[f64]) -> Option<Self> {
        let min = values.iter().copied().fold(0., f64::min) * 1.25;
        let max = values.iter().copied().fold(0., f64::max) * 1.25;
        Self::between(min, if max == min { min + 1. } else { max })
    }

    pub fn between(min: f64, max: f64) -> Option<Self> {
        let span = max - min;
        let precision = if span < 1. {
            10f64.powf(2. - span.log10().floor())
        } else {
            100.
        };
        (span.is_finite() && span > 0. && precision.is_finite()).then_some(Self {
            min,
            span,
            precision,
        })
    }

    /// Keep tick spacing readable at any zoom, with the baseline at zero.
    pub fn ticks(&self, count: f64) -> impl Iterator<Item = f64> {
        let target = self.span / count.clamp(2., 16.);
        let power = 10f64.powf(target.log10().floor());
        let multiple = match target / power {
            x if x < 1.5 => 1.,
            x if x < 3.5 => 2.,
            x if x < 7.5 => 5.,
            _ => 10.,
        };
        let step = power * multiple;
        let first = (self.min / step).ceil();
        let last = self.min + self.span;
        (0..32)
            .map(move |i| (first + f64::from(i)) * step)
            .take_while(move |&v| v <= last)
            .map(|v| (v * self.precision).round() / self.precision)
    }

    pub fn fraction(&self, v: f64) -> f32 {
        ((v - self.min) / self.span) as f32
    }

    pub fn value(&self, t: f32) -> f64 {
        let v = self.min + f64::from(t.clamp(0., 1.)) * self.span;
        (v * self.precision).round() / self.precision
    }
}

pub(super) fn compact_number(value: f64, w: f32) -> String {
    let text = value.to_string();
    if text.len() as f32 * 7. > w - 2. {
        format!("{value:.1e}")
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn axis_ticks_are_anchored_at_zero_and_stay_in_range() {
        let scale = Extent::between(-15., 29.).unwrap();
        assert_eq!(
            scale.ticks(8.).collect::<Vec<_>>(),
            [-15., -10., -5., 0., 5., 10., 15., 20., 25.]
        );
        let tiny = Extent::between(0.0007, 0.0013).unwrap();
        let ticks = tiny.ticks(6.).collect::<Vec<_>>();
        assert!(ticks.len() >= 5);
        assert!(ticks.iter().all(|v| (0.0007..=0.0013).contains(v)));
        assert!(Extent::between(3., -2.).is_none());
    }
}
