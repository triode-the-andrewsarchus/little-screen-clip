pub mod export;
pub mod filter_designer;
pub mod format;
pub mod phase_view;
pub mod sweep_view;
pub mod waveforms;

use egui::Color32;

/// The difference-equation library can also be hosted outside the workbench.
/// Resolve the host's surfaces and contrasting marker inks once per plot.
struct PlotStyle {
    bg: Color32,
    grid: Color32,
    axis: Color32,
    label: Color32,
    text: Color32,
    trace: Color32,
    selected: Color32,
    start: Color32,
    alert: Color32,
    secondary: Color32,
}

impl PlotStyle {
    fn new(v: &egui::Visuals) -> Self {
        let bg = v.extreme_bg_color;
        let text = v.strong_text_color();
        let [trace, selected, start, alert, secondary] = if v.dark_mode {
            [
                Color32::from_rgb(88, 206, 252),
                Color32::from_rgb(255, 201, 82),
                Color32::from_rgb(95, 230, 165),
                Color32::from_rgb(255, 121, 119),
                Color32::from_rgb(246, 136, 194),
            ]
        } else {
            [
                Color32::from_rgb(0, 93, 130),
                Color32::from_rgb(135, 79, 0),
                Color32::from_rgb(0, 103, 63),
                Color32::from_rgb(170, 31, 46),
                Color32::from_rgb(156, 31, 95),
            ]
        };
        Self {
            bg,
            grid: bg.lerp_to_gamma(text, 0.14),
            axis: bg.lerp_to_gamma(text, 0.32),
            label: bg.lerp_to_gamma(text, 0.72),
            text,
            trace,
            selected,
            start,
            alert,
            secondary,
        }
    }
}
