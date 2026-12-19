//! Shared tone conventions for sampled optical planes.
use clip_optics::C;
use egui::{Color32, ecolor::Hsva};
pub(super) fn phase_color(z: C, limit: f64) -> [u8; 4] {
    if z.norm_sqr() <= limit {
        return [13, 15, 21, 255];
    }
    let hue = (z.arg() / std::f64::consts::TAU).rem_euclid(1.);
    Color32::from(Hsva::new(hue as f32, 0.82, 1., 1.)).to_array()
}

pub(super) fn log_intensity(normalized: f64, scale: f64) -> f64 {
    (normalized.max(0.) * scale).ln_1p() / scale.ln_1p()
}
