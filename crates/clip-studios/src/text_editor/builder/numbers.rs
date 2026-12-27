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
        let span = if min == max { 1. } else { max - min };
        let precision = if span < 1. {
            10f64.powf(2. - span.log10().floor())
        } else {
            100.
        };
        (span.is_finite() && precision.is_finite()).then_some(Self {
            min,
            span,
            precision,
        })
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
