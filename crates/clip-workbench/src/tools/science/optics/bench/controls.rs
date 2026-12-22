//! Resettable numeric fields, sliders, section cards, and studio headers for optical tools.
use super::view;
use egui::{DragValue, Label, RichText, Sense, Slider, Ui, emath::Numeric};
use std::ops::RangeInclusive;

fn format_default(value: f64) -> String {
    if value == 0. {
        return "0".to_owned();
    }
    let mut s = format!("{value:.4}");
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    s
}

/// Collapsible section card with an optional active indicator dot and muted right summary.
pub(in super::super) fn studio_header(
    ui: &mut Ui,
    title: &str,
    subtitle: Option<&str>,
    actions: impl FnOnce(&mut Ui),
) -> bool {
    let mut back = false;
    ui.horizontal_wrapped(|ui| {
        back = super::back_to_bench(ui);
        ui.separator();
        ui.strong(title);
        if let Some(sub) = subtitle {
            ui.weak(sub);
        }
        actions(ui);
    });
    back
}

pub(in super::super) fn section(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    title: &str,
    summary: &str,
    dirty: bool,
    default_open: bool,
    body: impl FnOnce(&mut Ui),
) {
    let id = ui.make_persistent_id(id_salt);
    let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(
        ui.ctx(),
        id,
        default_open,
    );
    let fill = view::plot_bg(ui).gamma_multiply(0.55);
    let stroke = ui.visuals().widgets.noninteractive.bg_stroke;
    egui::Frame::new()
        .fill(fill)
        .stroke(stroke)
        .corner_radius(6.)
        .inner_margin(egui::Margin::symmetric(8, 6))
        .show(ui, |ui| {
            let header = ui.horizontal(|ui| {
                state.show_toggle_button(ui, egui::collapsing_header::paint_default_icon);
                let title_resp =
                    ui.add(Label::new(RichText::new(title).strong()).sense(Sense::click()));
                if title_resp.clicked() {
                    state.toggle(ui);
                }
                if dirty {
                    let (dot, _) = ui.allocate_exact_size(egui::vec2(8., 8.), Sense::hover());
                    ui.painter()
                        .circle_filled(dot.center(), 3., ui.visuals().hyperlink_color);
                }
                if !summary.is_empty() {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let r = ui.add(
                            Label::new(RichText::new(summary).weak().small())
                                .truncate()
                                .sense(Sense::click()),
                        );
                        if r.clicked() {
                            state.toggle(ui);
                        }
                    });
                }
            });
            if header.response.double_clicked() {
                state.toggle(ui);
            }
            if state.is_open() {
                ui.add_space(4.);
                body(ui);
            }
        });
    state.store(ui.ctx());
}

/// Numeric drag field matching `science::field`, adding double-click on the
/// label, middle/Alt-click on the box, and a subtle inline reset button
/// while leaving double-click on the number free for keyboard entry.
pub(in super::super) fn reset_field(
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
    let number_size = view::number_size(ui, "−888.88 mm");
    let reset_size = egui::Vec2::splat(number_size.y);
    let gutter = reset_size.x + 2. * ui.spacing().item_spacing.x;
    let def_text = format_default(default);
    ui.horizontal(|ui| {
        let mut lbl_resp = None;
        if !inline {
            let w = (ui.available_width() - number_size.x - gutter).max(1.);
            let resp = view::aligned(
                ui,
                w,
                number_size.y,
                Label::new(label).wrap().sense(Sense::click()),
            );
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
                "Double-click label to reset (default: {def_text}{}{})",
                if unit.is_empty() { "" } else { " " },
                unit
            ));
        }

        let r = ui.add(
            DragValue::new(number)
                .min_size(number_size)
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
                .add_sized(
                    reset_size,
                    egui::Button::image(
                        clip_ui::icons::Icon::RotateCcw
                            .image_tinted(
                                clip_ui::ui_ext::CONTROL_ICON_SIZE,
                                ui.visuals().text_color(),
                            )
                            .alt_text("Reset"),
                    )
                    .frame(false),
                )
                .on_hover_text(format!(
                    "Reset to {def_text}{}{}",
                    if unit.is_empty() { "" } else { " " },
                    unit
                ))
                .clicked()
        {
            *number = default;
        }
    });
}

pub(in super::super) use crate::tools::view::slider_double_clicked;

/// Standard `egui::Slider` wrapper that resets to `default` on double-click.
pub(in super::super) fn reset_slider<T: Numeric + PartialEq + std::fmt::Display>(
    ui: &mut Ui,
    value: &mut T,
    default: T,
    range: RangeInclusive<T>,
    text: &str,
) -> egui::Response {
    view::value_slider(ui, "", value, default, |v| Slider::new(v, range).text(text))
}

/// Keep double-click on the value for typing. Double-click its label or middle-click the value to reset.
pub(in super::super) fn reset_drag<T: Numeric + std::fmt::Display>(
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
pub(in super::super) fn reset_value_slider(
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
        let label_pt = label_rect.left_center() + egui::vec2(10., 0.);
        for (pos, start) in [(slider_pt, 0.), (label_pt, 1.)] {
            for (pressed, t) in [(true, 0.01), (false, 0.02), (true, 0.05), (false, 0.06)] {
                let input = egui::RawInput {
                    time: Some(t + start),
                    events: vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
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
        }
        assert!((s_val - 0.5).abs() < 1e-6);
        assert!((val - 0.0).abs() < 1e-6);
    }
}
