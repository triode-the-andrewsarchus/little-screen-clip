//! Resettable numeric fields and sliders for the optical bench inspector.
use super::view;
use egui::{DragValue, Label, Sense, Slider, Ui, emath::Numeric};
use std::ops::RangeInclusive;

/// Numeric drag field matching `science::field`, adding double-click on the
/// label, middle/Alt-click on the box, and a subtle inline `↺` reset button
/// while leaving double-click on the number free for keyboard entry.
pub(super) fn reset_field(
    ui: &mut Ui,
    label: &str,
    number: &mut f64,
    default: f64,
    range: RangeInclusive<f64>,
    unit: &str,
    speed: f64,
) {
    let unit = unit.trim();
    let inline = ui.layout().main_dir().is_horizontal();
    let changed = (*number - default).abs() > 1e-6;
    ui.horizontal(|ui| {
        let mut lbl_resp = None;
        if !inline {
            let w = (ui.available_width() - 126.).clamp(112., 196.);
            let resp = view::aligned(ui, w, 28., Label::new(label).sense(Sense::click()));
            lbl_resp = Some(resp);
        } else if !label.is_empty() {
            let resp = ui.add(Label::new(label).sense(Sense::click()));
            lbl_resp = Some(resp);
        }
        if let Some(resp) = lbl_resp {
            if resp.double_clicked() {
                *number = default;
            }
            resp.on_hover_text(format!(
                "Double-click label to reset (default: {default:.4}{}{})",
                if unit.is_empty() { "" } else { " " },
                unit.trim()
            ));
        }

        let r = ui.add(
            DragValue::new(number)
                .min_size(view::number_size(ui, "−8888.8888"))
                .range(range)
                .speed(speed)
                .max_decimals(6)
                .suffix(if unit.is_empty() {
                    String::new()
                } else {
                    format!(" {unit}")
                }),
        );
        if r.middle_clicked() || (r.clicked() && ui.input(|i| i.modifiers.alt)) {
            *number = default;
        }
        if changed
            && ui
                .small_button("↺")
                .on_hover_text(format!(
                    "Reset to {default:.4}{}{}",
                    if unit.is_empty() { "" } else { " " },
                    unit.trim()
                ))
                .clicked()
        {
            *number = default;
        }
    });
}

pub(super) use crate::tools::view::slider_double_clicked;

/// Standard `egui::Slider` wrapper that resets to `default` on double-click.
pub(super) fn reset_slider<T: Numeric + PartialEq + std::fmt::Display>(
    ui: &mut Ui,
    value: &mut T,
    default: T,
    range: RangeInclusive<T>,
    text: &str,
) -> egui::Response {
    view::value_slider(ui, "", value, default, |v| Slider::new(v, range).text(text))
}

/// Keep double-click on the value for typing. Double-click its label or middle-click the value to reset.
pub(super) fn reset_drag<T: Numeric + std::fmt::Display>(
    ui: &mut Ui,
    label: &str,
    value: &mut T,
    default: T,
    configure: impl FnOnce(DragValue<'_>) -> DragValue<'_>,
) -> egui::Response {
    let label = ui
        .add(Label::new(label).sense(Sense::click()))
        .on_hover_text(format!("Double-click to reset ({default})"));
    let mut r = ui
        .add(configure(DragValue::new(value)))
        .labelled_by(label.id);
    if label.double_clicked() || r.middle_clicked() {
        *value = default;
        r.mark_changed();
    }
    r
}

/// `view::value_slider` wrapper that resets to `default` on double-click.
pub(super) fn reset_value_slider(
    ui: &mut Ui,
    widest: &str,
    value: &mut f64,
    default: f64,
    range: RangeInclusive<f64>,
    text: &str,
) -> egui::Response {
    view::value_slider(ui, widest, value, default, |v| {
        Slider::new(v, range).text(text).max_decimals(4)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::science::optics::bench::trace::{Kind, Part};

    #[test]
    fn canonical_part_defaults_stay_valid_and_in_range() {
        for kind in [
            Kind::Source,
            Kind::Thin,
            Kind::Thick,
            Kind::Mirror,
            Kind::Retroreflector,
            Kind::Prism,
            Kind::GlassShape,
            Kind::Grin,
            Kind::Fresnel,
            Kind::Stop,
            Kind::Blocker,
            Kind::SlitMask,
            Kind::Grating,
            Kind::Diffuser,
            Kind::Probe,
            Kind::Plate,
            Kind::Flat,
            Kind::Slab,
            Kind::Filter,
            Kind::Slide,
            Kind::Polarizer,
            Kind::Retarder,
            Kind::Rotator,
            Kind::Depolarizer,
            Kind::Splitter,
            Kind::CopyBeam,
            Kind::PolarSplit,
            Kind::Dichroic,
        ] {
            let p = Part::new(kind, 100.);
            assert!(p.angle.abs() <= 180.);
            assert!(p.half >= 1. && p.focal >= 5. && p.radius >= 5.);
        }
    }

    #[test]
    fn reset_field_and_slider_double_click_restore_defaults() {
        let ctx = egui::Context::default();
        let mut val = 42.0_f64;
        let mut s_val = 0.75_f64;
        let mut label_rect = egui::Rect::NOTHING;
        let mut slider_rect = egui::Rect::NOTHING;

        // First frame: measure widget rects with identical layout across frames.
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            reset_field(ui, "Tilt", &mut val, 0.0, -180.0..=180., "°", 0.5);
            label_rect = ui.min_rect();
            let resp = reset_slider(ui, &mut s_val, 0.5, 0.0..=1., "Split");
            slider_rect = resp.rect;
        });
        out.textures_delta.clear();

        // Simulate double-click on the slider track/handle area.
        let slider_pt = slider_rect.left_center() + egui::vec2(30., 0.);
        for (pressed, t) in [(true, 0.01), (false, 0.02), (true, 0.05), (false, 0.06)] {
            let input = egui::RawInput {
                time: Some(t),
                events: vec![
                    egui::Event::PointerMoved(slider_pt),
                    egui::Event::PointerButton {
                        pos: slider_pt,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            };
            let mut o = ctx.run_ui(input, |ui| {
                reset_field(ui, "Tilt", &mut val, 0.0, -180.0..=180., "°", 0.5);
                let _ = reset_slider(ui, &mut s_val, 0.5, 0.0..=1., "Split");
            });
            o.textures_delta.clear();
        }
        assert!((s_val - 0.5).abs() < 1e-6);

        // Simulate double-click on the field label ("Tilt"), well after the previous click.
        let label_pt = label_rect.left_center() + egui::vec2(10., 0.);
        for (pressed, t) in [(true, 1.01), (false, 1.02), (true, 1.05), (false, 1.06)] {
            let input = egui::RawInput {
                time: Some(t),
                events: vec![
                    egui::Event::PointerMoved(label_pt),
                    egui::Event::PointerButton {
                        pos: label_pt,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            };
            let mut o = ctx.run_ui(input, |ui| {
                reset_field(ui, "Tilt", &mut val, 0.0, -180.0..=180., "°", 0.5);
                let _ = reset_slider(ui, &mut s_val, 0.5, 0.0..=1., "Split");
            });
            o.textures_delta.clear();
        }
        assert!((val - 0.0).abs() < 1e-6);
    }
}
