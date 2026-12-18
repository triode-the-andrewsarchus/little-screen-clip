//! Point values are evaluated on native pupil data. Preview resolution
//! and tone selection never enter these measurements.
use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Metric {
    Spots,
    Strehl,
    Horizontal,
    Vertical,
    Error,
    Focus,
    Power,
    Color,
}

impl Metric {
    fn label(self) -> &'static str {
        match self {
            Self::Spots => "Spot shapes",
            Self::Strehl => "Sampled Strehl",
            Self::Horizontal => "MTF horizontal",
            Self::Vertical => "MTF vertical",
            Self::Error => "RMS wavefront",
            Self::Focus => "Best focus",
            Self::Power => "Throughput",
            Self::Color => "Red–blue shift",
        }
    }
    pub fn is_mtf(self) -> bool {
        matches!(self, Self::Horizontal | Self::Vertical)
    }

    pub fn menu(&mut self, ui: &mut Ui, rgb: bool) {
        if !rgb && *self == Self::Color {
            *self = Self::Spots;
        }
        egui::ComboBox::from_id_salt("survey-map")
            .width(138.)
            .selected_text(self.label())
            .show_ui(ui, |ui| {
                for m in [
                    Self::Spots,
                    Self::Strehl,
                    Self::Horizontal,
                    Self::Vertical,
                    Self::Error,
                    Self::Focus,
                    Self::Power,
                    Self::Color,
                ] {
                    if rgb || m != Self::Color {
                        ui.selectable_value(self, m, m.label());
                    }
                }
            });
    }

    pub fn text(self, value: f64) -> String {
        match self {
            Self::Focus => format!("{value:+.4} mm"),
            Self::Color | Self::Error => format!("{value:.3} µm"),
            Self::Power => format!("{:.2}%", value * 100.),
            _ => format!("{value:.4}"),
        }
    }
    pub fn legend(self) -> &'static str {
        match self {
            Self::Spots => "Rear view · per-spot peak",
            Self::Strehl => "Sampled peak / flat peak",
            Self::Horizontal | Self::Vertical => "Modulation transfer",
            Self::Error => "RMS path error",
            Self::Focus => "Plate shift at minimum RMS",
            Self::Power => "Power through the pupil",
            Self::Color => "Red–blue separation",
        }
    }
}

impl Grid {
    pub(super) fn values(&self, film: &Film, channel: usize) -> Vec<Option<f64>> {
        let survey = &film.survey;
        let band = survey.band(channel);
        let d = film.detector;
        let width = if self.sensor {
            d.pitch_mm * d.fill.sqrt()
        } else {
            0.
        };
        let position = |color, i: usize| {
            survey.band(color).models[WAVE].spots()[i]
                .as_ref()
                .map(|s| V::from(s.position()))
        };
        let value = |k: usize| {
            let m = band.fields[k].as_ref()?;
            let p = &m.profile;
            match self.metric {
                Metric::Spots | Metric::Strehl => Some(p.strehl),
                Metric::Power => Some(band.models[WAVE].spots()[k].as_ref()?.power()),
                Metric::Error => Some(p.stats.rms_um),
                Metric::Focus => m.focus_mm,
                Metric::Horizontal | Metric::Vertical => {
                    let axis = usize::from(self.metric == Metric::Vertical);
                    Some(p.at(self.cycles, width)[axis].norm())
                }
                Metric::Color => Some(1000. * (position(0, k)? - position(2, k)?).norm()),
            }
        };
        (0..band.fields.len()).map(value).collect()
    }
}

pub(super) struct Scale {
    pub low: f64,
    pub high: f64,
}
impl Scale {
    pub fn new(metric: Metric, values: &[Option<f64>]) -> Self {
        let max = values.iter().flatten().map(|v| v.abs()).fold(0., f64::max);
        match metric {
            Metric::Focus => Self {
                low: -max,
                high: max,
            },
            Metric::Error | Metric::Color => Self { low: 0., high: max },
            _ => Self {
                low: 0.,
                high: max.max(1.),
            },
        }
    }
    pub fn tint(&self, value: f64) -> Color32 {
        let midnight = Color32::from_rgb(25, 34, 57);
        let end = if value < 0. { GOLD } else { AQUA };
        midnight.lerp_to_gamma(
            end,
            (value.abs() / self.high.max(1e-12)).clamp(0., 1.) as f32,
        )
    }
}
