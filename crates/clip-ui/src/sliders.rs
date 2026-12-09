//! Reusable sliders for compact headers, tool sidebars and drawers.

use crate::ui_appearance::WorkbenchColors;
use egui::{self, Pos2, Rect, Stroke, Vec2};
use little_clip_core::palette::AppPalette;

/// Renders a unified labeled numeric slider with editable readout, default tick mark,
/// and double-click reset.
///
/// Returns whether the value changed. The caller supplies its units, range and
/// reset value; this control does not own the surrounding document's undo state.
/// A `%` suffix displays normalized values as percentages and parses edits in
/// displayed percentage units. Other suffixes retain the underlying value units.
#[allow(clippy::too_many_arguments)]
pub fn render_context_slider(
    ui: &mut egui::Ui,
    label: impl Into<crate::icons::IconLabel>,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    default_val: f32,
    suffix: &str,
    slider_width: f32,
    palette: &AppPalette,
) -> bool {
    let label = label.into();
    let mut changed = false;
    let colors = WorkbenchColors::from_palette(palette);
    let width = slider_width.min(ui.available_width().max(48.0)).max(48.0);
    let min_val = *range.start();
    let max_val = *range.end();
    let span = (max_val - min_val).abs().max(1e-5);

    let def_display = if suffix == "%" {
        format!("{:.0}%", default_val * 100.0)
    } else if suffix.is_empty() {
        format!("{:.2}", default_val)
    } else {
        format!("{:.2}{}", default_val, suffix)
    };

    ui.vertical(|ui| {
        ui.set_max_width(width);
        ui.allocate_ui_with_layout(
            Vec2::new(width, 20.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                let label_resp = label.show_response(ui, colors.text_secondary);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let mut cur_val = *value;
                    let drag = egui::DragValue::new(&mut cur_val)
                        .range(range.clone())
                        .speed(span * 0.005)
                        .min_decimals(2)
                        .max_decimals(2)
                        .custom_parser(|text| {
                            let text = text.trim();
                            let parsed = text
                                .strip_suffix(suffix.trim())
                                .unwrap_or(text)
                                .trim()
                                .parse::<f64>()
                                .ok()?;
                            let parsed = if suffix == "%" {
                                parsed / 100.0
                            } else {
                                parsed
                            };
                            parsed.is_finite().then_some(parsed)
                        })
                        .custom_formatter(|n, _| {
                            if suffix.is_empty() {
                                format!("{:.2}", n)
                            } else if suffix == "%" {
                                format!("{:.0}%", n * 100.0)
                            } else {
                                format!("{:.2}{}", n, suffix)
                            }
                        });
                    let dv_resp = ui.add(drag).labelled_by(label_resp.id);
                    if dv_resp.changed() {
                        *value = cur_val;
                        changed = true;
                    }
                });
            },
        );

        let (rect, mut track_response) =
            ui.allocate_exact_size(Vec2::new(width, 20.0), egui::Sense::click_and_drag());
        let track = Rect::from_min_max(
            Pos2::new(rect.min.x + 7.0, rect.center().y - 3.0),
            Pos2::new(rect.max.x - 7.0, rect.center().y + 3.0),
        );
        let double_clicked = track_response.double_clicked();
        if double_clicked {
            if (*value - default_val).abs() > f32::EPSILON {
                *value = default_val;
                track_response.mark_changed();
                changed = true;
            } else {
                *value = default_val;
                changed = true;
            }
        } else if (track_response.clicked() || track_response.dragged())
            && let Some(pointer) = track_response.interact_pointer_pos()
        {
            let next = track_value_at_x(pointer.x, track, &range);
            if (*value - next).abs() > f32::EPSILON {
                *value = next;
                track_response.mark_changed();
                changed = true;
            }
        }
        if keyboard_step_slider(ui, &track_response, value, &range) {
            track_response.mark_changed();
            changed = true;
        }
        track_response.widget_info(|| {
            egui::WidgetInfo::slider(track_response.enabled(), f64::from(*value), label.text())
        });
        paint_slider_track_with_state(
            ui.painter(),
            track,
            *value,
            range.clone(),
            default_val,
            Some(default_val),
            if track_response.hovered() || track_response.dragged() {
                6.0
            } else {
                5.0
            },
            track_response.has_focus(),
            palette,
        );
        track_response.on_hover_text(format!("Double-click to reset (default: {})", def_display));
    });

    changed
}

/// Returns true if the primary mouse button was double-clicked over the slider.
pub fn slider_double_clicked(ui: &egui::Ui, slider_response: &egui::Response) -> bool {
    slider_double_clicked_in(ui, slider_response, slider_response.rect)
}

/// Returns true if the primary mouse button was double-clicked over the given interactive rect,
/// taking into account pointer position, clipping, occlusion, and avoiding resets during text editing.
pub fn slider_double_clicked_in(
    ui: &egui::Ui,
    slider_response: &egui::Response,
    interactive_rect: Rect,
) -> bool {
    if !ui.input(|i| {
        i.pointer
            .button_double_clicked(egui::PointerButton::Primary)
    }) {
        return false;
    }
    if slider_response.has_focus() {
        return false;
    }
    ui.rect_contains_pointer(interactive_rect.expand(2.0)) || slider_response.hovered()
}

/// Draws the range baseline, endpoint and default ticks, and current value below a slider.
/// The caller owns the interactive slider so this works in compact headers and full panels.
pub fn render_slider_track(
    ui: &mut egui::Ui,
    value: f32,
    range: std::ops::RangeInclusive<f32>,
    default_val: f32,
    slider_width: f32,
    palette: &AppPalette,
) -> Rect {
    let (track_rect, _) =
        ui.allocate_exact_size(Vec2::new(slider_width, 6.0), egui::Sense::hover());
    paint_slider_track(
        ui.painter(),
        track_rect,
        value,
        range,
        default_val,
        Some(default_val),
        2.5,
        palette,
    );
    track_rect
}

fn keyboard_step_slider(
    ui: &mut egui::Ui,
    response: &egui::Response,
    value: &mut f32,
    range: &std::ops::RangeInclusive<f32>,
) -> bool {
    if !response.has_focus() {
        return false;
    }
    ui.memory_mut(|memory| {
        memory.set_focus_lock_filter(
            response.id,
            egui::EventFilter {
                horizontal_arrows: true,
                ..Default::default()
            },
        );
    });
    let span = (*range.end() - *range.start()).abs().max(1e-5);
    let next = ui.input_mut(|input| {
        let step = if input.modifiers.shift {
            span * 0.1
        } else {
            span * 0.01
        };
        if input.consume_key(egui::Modifiers::NONE, egui::Key::Home) {
            Some(*range.start())
        } else if input.consume_key(egui::Modifiers::NONE, egui::Key::End) {
            Some(*range.end())
        } else if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft)
            || input.consume_key(egui::Modifiers::SHIFT, egui::Key::ArrowLeft)
        {
            Some(*value - step)
        } else if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight)
            || input.consume_key(egui::Modifiers::SHIFT, egui::Key::ArrowRight)
        {
            Some(*value + step)
        } else {
            None
        }
    });
    if let Some(next) = next {
        let clamped = next.clamp(*range.start(), *range.end());
        if (*value - clamped).abs() > f32::EPSILON {
            *value = clamped;
            return true;
        }
    }
    false
}

/// A compact interactive slider whose thumb and fill share the same track geometry.
/// Its fixed allocation prevents neighboring header controls from moving at the endpoints.
pub fn render_track_slider(
    ui: &mut egui::Ui,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    width: f32,
    palette: &AppPalette,
) -> egui::Response {
    let (rect, mut response) =
        ui.allocate_exact_size(Vec2::new(width, 24.0), egui::Sense::click_and_drag());
    let track = Rect::from_min_max(
        Pos2::new(rect.min.x + 8.0, rect.center().y - 3.0),
        Pos2::new(rect.max.x - 8.0, rect.center().y + 3.0),
    );
    if (response.clicked() || response.dragged())
        && let Some(pointer) = response.interact_pointer_pos()
    {
        let next = track_value_at_x(pointer.x, track, &range);
        if (*value - next).abs() > f32::EPSILON {
            *value = next;
            response.mark_changed();
        }
    }
    if keyboard_step_slider(ui, &response, value, &range) {
        response.mark_changed();
    }
    response.widget_info(|| egui::WidgetInfo::slider(response.enabled(), f64::from(*value), ""));
    paint_slider_track_with_state(
        ui.painter(),
        track,
        *value,
        range.clone(),
        *range.start(),
        None,
        if response.hovered() || response.dragged() {
            6.0
        } else {
            5.0
        },
        response.has_focus(),
        palette,
    );
    response
}

fn track_value_at_x(x: f32, track: Rect, range: &std::ops::RangeInclusive<f32>) -> f32 {
    let fraction = ((x - track.min.x) / track.width().max(1.0)).clamp(0.0, 1.0);
    *range.start() + fraction * (*range.end() - *range.start())
}

#[expect(
    clippy::too_many_arguments,
    reason = "Drawing keeps target, geometry, content and palette explicit at the rendering boundary"
)]
fn paint_slider_track(
    painter: &egui::Painter,
    track_rect: Rect,
    value: f32,
    range: std::ops::RangeInclusive<f32>,
    fill_origin: f32,
    default_val: Option<f32>,
    thumb_radius: f32,
    palette: &AppPalette,
) {
    paint_slider_track_with_state(
        painter,
        track_rect,
        value,
        range,
        fill_origin,
        default_val,
        thumb_radius,
        false,
        palette,
    );
}

#[expect(
    clippy::too_many_arguments,
    reason = "Drawing keeps target, geometry, content, state and palette explicit at the rendering boundary"
)]
fn paint_slider_track_with_state(
    painter: &egui::Painter,
    track_rect: Rect,
    value: f32,
    range: std::ops::RangeInclusive<f32>,
    fill_origin: f32,
    default_val: Option<f32>,
    thumb_radius: f32,
    focused: bool,
    palette: &AppPalette,
) {
    let colors = WorkbenchColors::from_palette(palette);
    let min_val = *range.start();
    let max_val = *range.end();
    let span = (max_val - min_val).max(1e-5);

    let y_bar = track_rect.center().y;
    let x_start = track_rect.min.x;
    let x_end = track_rect.max.x;

    // Flat recessed baseline track
    let groove = Rect::from_min_max(
        Pos2::new(x_start, y_bar - 3.0),
        Pos2::new(x_end, y_bar + 3.0),
    );
    painter.rect(
        groove,
        3.0,
        colors.recessed,
        Stroke::new(1.0_f32, colors.border_subtle),
        egui::StrokeKind::Inside,
    );

    if let Some(default_val) = default_val {
        let def_norm = ((default_val - min_val) / span).clamp(0.0, 1.0);
        let x_def = x_start + def_norm * (x_end - x_start);
        painter.line_segment(
            [Pos2::new(x_def, y_bar - 4.0), Pos2::new(x_def, y_bar + 4.0)],
            Stroke::new(1.5_f32, colors.border),
        );
    }

    // Solid accent fill bar from fill_origin to current value
    let cur_norm = ((value - min_val) / span).clamp(0.0, 1.0);
    let x_cur = x_start + cur_norm * (x_end - x_start);

    let origin_norm = ((fill_origin - min_val) / span).clamp(0.0, 1.0);
    let x_origin = x_start + origin_norm * (x_end - x_start);
    let (g_start, g_end) = (x_origin.min(x_cur), x_origin.max(x_cur));
    if (g_end - g_start).abs() > 0.5 {
        let fill = Rect::from_min_max(
            Pos2::new(g_start, y_bar - 2.0),
            Pos2::new(g_end, y_bar + 2.0),
        );
        painter.rect_filled(fill, 2.0, colors.accent);
    }

    // Clean elevated thumb
    let thumb = Pos2::new(x_cur, y_bar);
    if focused {
        painter.circle_stroke(
            thumb,
            thumb_radius + 2.5,
            Stroke::new(1.5_f32, colors.focus),
        );
    }
    painter.circle_filled(thumb, thumb_radius, colors.raised);
    painter.circle_stroke(thumb, thumb_radius, Stroke::new(1.5_f32, colors.accent));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_slider_values_use_the_displayed_units() {
        for (suffix, displayed, entered, expected) in [
            ("%", "50%", "25%", 0.25),
            ("%", "50%", "25", 0.25),
            ("dB", "0.50dB", "-3dB", -3.0),
            (" px", "0.50 px", "3px", 3.0),
            (" px", "0.50 px", "3 px", 3.0),
            ("%", "50%", "NaN", 0.5),
        ] {
            let ctx = egui::Context::default();
            crate::ui_ext::configure_workbench_style(&ctx);
            let palette = AppPalette::default();
            let mut value = 0.5;
            let mut render = |input| {
                crate::test_support::run_frame(&ctx, input, |ctx| {
                    ctx.root_ui(|ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            render_context_slider(
                                ui,
                                "Amount",
                                &mut value,
                                -12.0..=12.0,
                                0.0,
                                suffix,
                                120.0,
                                &palette,
                            );
                        })
                    });
                })
            };
            let _ = render(egui::RawInput::default());
            let output = render(egui::RawInput::default());
            let center = output
                .shapes
                .iter()
                .find_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(text) if text.galley.text() == displayed => {
                        Some(Rect::from_min_size(text.pos, text.galley.size()).center())
                    }
                    _ => None,
                })
                .expect("editable slider readout must be visible");
            for pressed in [true, false] {
                let _ = render(egui::RawInput {
                    events: vec![
                        egui::Event::PointerMoved(center),
                        egui::Event::PointerButton {
                            pos: center,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                });
            }
            let _ = render(egui::RawInput {
                events: vec![
                    egui::Event::Text(entered.into()),
                    egui::Event::Key {
                        key: egui::Key::Enter,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            });
            assert!(
                (value - expected).abs() < 0.0001,
                "{entered} with {suffix} produced {value}"
            );
        }
    }

    #[test]
    fn compact_slider_uses_the_painted_track_endpoints() {
        let track = Rect::from_min_max(Pos2::new(8.0, 0.0), Pos2::new(108.0, 6.0));
        assert_eq!(track_value_at_x(8.0, track, &(0.0..=100.0)), 0.0);
        assert_eq!(track_value_at_x(108.0, track, &(0.0..=100.0)), 100.0);
        assert_eq!(track_value_at_x(58.0, track, &(0.0..=100.0)), 50.0);
        assert_eq!(track_value_at_x(120.0, track, &(0.0..=100.0)), 100.0);
    }

    #[test]
    fn slider_double_click_resets_render_context_slider_to_default() {
        let ctx = egui::Context::default();
        let palette = AppPalette::default();
        let mut val = 0.85f32;
        let default_val = 0.0f32;

        // Pass 1: Initial layout — discover the rendered slider track center
        let raw_input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 300.0))),
            ..Default::default()
        };
        let initial = crate::test_support::run_frame(&ctx, raw_input.clone(), |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    render_context_slider(
                        ui,
                        "Exposure",
                        &mut val,
                        -1.0..=1.0,
                        default_val,
                        "",
                        120.0,
                        &palette,
                    );
                })
            });
        });

        assert_eq!(val, 0.85);

        let track_rect = initial
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Rect(r) if (r.rect.height() - 6.0).abs() < 0.2 => Some(r.rect),
                _ => None,
            })
            .expect("slider groove must be painted");
        let click_pos = Pos2::new(track_rect.left() + 30.0, track_rect.center().y);
        let mut click1_down = raw_input.clone();
        click1_down.time = Some(0.01);
        click1_down.events.push(egui::Event::PointerButton {
            pos: click_pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = crate::test_support::run_frame(&ctx, click1_down, |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    render_context_slider(
                        ui,
                        "Exposure",
                        &mut val,
                        -1.0..=1.0,
                        default_val,
                        "",
                        120.0,
                        &palette,
                    );
                })
            });
        });

        let mut click1_up = raw_input.clone();
        click1_up.time = Some(0.05);
        click1_up.events.push(egui::Event::PointerButton {
            pos: click_pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = crate::test_support::run_frame(&ctx, click1_up, |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    render_context_slider(
                        ui,
                        "Exposure",
                        &mut val,
                        -1.0..=1.0,
                        default_val,
                        "",
                        120.0,
                        &palette,
                    );
                })
            });
        });

        // Value changed by first click, not reset yet
        assert_ne!(val, 0.85);

        // Click 2 at (50.0, 20.0) within double-click threshold (e.g. 0.15s later)
        let mut click2_down = raw_input.clone();
        click2_down.time = Some(0.15);
        click2_down.events.push(egui::Event::PointerButton {
            pos: click_pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = crate::test_support::run_frame(&ctx, click2_down, |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    render_context_slider(
                        ui,
                        "Exposure",
                        &mut val,
                        -1.0..=1.0,
                        default_val,
                        "",
                        120.0,
                        &palette,
                    );
                })
            });
        });

        let mut click2_up = raw_input.clone();
        click2_up.time = Some(0.20);
        click2_up.events.push(egui::Event::PointerButton {
            pos: click_pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        let mut changed_on_double_click = false;
        let _ = crate::test_support::run_frame(&ctx, click2_up, |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    changed_on_double_click = render_context_slider(
                        ui,
                        "Exposure",
                        &mut val,
                        -1.0..=1.0,
                        default_val,
                        "",
                        120.0,
                        &palette,
                    );
                })
            });
        });

        // Double click must have reset the value to default_val!
        assert!(changed_on_double_click);
        assert_eq!(val, default_val);
    }

    #[test]
    fn single_click_on_slider_does_not_reset_to_default() {
        let ctx = egui::Context::default();
        let palette = AppPalette::default();
        let mut val = 0.85f32;
        let default_val = 0.0f32;

        let raw_input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 300.0))),
            ..Default::default()
        };

        // Pass 1: Initial layout — locate track center
        let initial = crate::test_support::run_frame(&ctx, raw_input.clone(), |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    render_context_slider(
                        ui,
                        "Exposure",
                        &mut val,
                        -1.0..=1.0,
                        default_val,
                        "",
                        120.0,
                        &palette,
                    );
                })
            });
        });

        let track_rect = initial
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Rect(r) if (r.rect.height() - 6.0).abs() < 0.2 => Some(r.rect),
                _ => None,
            })
            .expect("slider groove must be painted");
        let click_pos = Pos2::new(track_rect.left() + 30.0, track_rect.center().y);
        let mut click_down = raw_input.clone();
        click_down.time = Some(0.01);
        click_down.events.push(egui::Event::PointerButton {
            pos: click_pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = crate::test_support::run_frame(&ctx, click_down, |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    render_context_slider(
                        ui,
                        "Exposure",
                        &mut val,
                        -1.0..=1.0,
                        default_val,
                        "",
                        120.0,
                        &palette,
                    );
                })
            });
        });

        let mut click_up = raw_input.clone();
        click_up.time = Some(0.05);
        click_up.events.push(egui::Event::PointerButton {
            pos: click_pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = crate::test_support::run_frame(&ctx, click_up, |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    render_context_slider(
                        ui,
                        "Exposure",
                        &mut val,
                        -1.0..=1.0,
                        default_val,
                        "",
                        120.0,
                        &palette,
                    );
                })
            });
        });

        // After a single click, value should NOT be default_val
        assert_ne!(val, default_val);
    }

    #[test]
    fn slider_double_clicked_helper_resets_standalone_slider() {
        let ctx = egui::Context::default();
        let mut seed = 500;
        let default_seed = 100;

        let raw_input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 300.0))),
            ..Default::default()
        };

        // Pass 1: Initial layout
        let _ = crate::test_support::run_frame(&ctx, raw_input.clone(), |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let resp = ui.add(egui::Slider::new(&mut seed, 0..=1000));
                    let is_dc = slider_double_clicked(ui, &resp);
                    if is_dc {
                        seed = default_seed;
                    }
                })
            });
        });

        assert_eq!(seed, 500);

        // Click 1
        let click_pos = Pos2::new(50.0, 10.0);
        let mut click1_down = raw_input.clone();
        click1_down.time = Some(0.01);
        click1_down.events.push(egui::Event::PointerButton {
            pos: click_pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = crate::test_support::run_frame(&ctx, click1_down, |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let resp = ui.add(egui::Slider::new(&mut seed, 0..=1000));
                    let is_dc = slider_double_clicked(ui, &resp);
                    if is_dc {
                        seed = default_seed;
                    }
                })
            });
        });

        let mut click1_up = raw_input.clone();
        click1_up.time = Some(0.05);
        click1_up.events.push(egui::Event::PointerButton {
            pos: click_pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = crate::test_support::run_frame(&ctx, click1_up, |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let resp = ui.add(egui::Slider::new(&mut seed, 0..=1000));
                    let is_dc = slider_double_clicked(ui, &resp);
                    if is_dc {
                        seed = default_seed;
                    }
                })
            });
        });

        // Click 2
        let mut click2_down = raw_input.clone();
        click2_down.time = Some(0.15);
        click2_down.events.push(egui::Event::PointerButton {
            pos: click_pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = crate::test_support::run_frame(&ctx, click2_down, |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let resp = ui.add(egui::Slider::new(&mut seed, 0..=1000));
                    let is_dc = slider_double_clicked(ui, &resp);
                    if is_dc {
                        seed = default_seed;
                    }
                })
            });
        });

        let mut click2_up = raw_input.clone();
        click2_up.time = Some(0.20);
        click2_up.events.push(egui::Event::PointerButton {
            pos: click_pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = crate::test_support::run_frame(&ctx, click2_up, |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let resp = ui.add(egui::Slider::new(&mut seed, 0..=1000));
                    let is_dc = slider_double_clicked(ui, &resp);
                    if is_dc {
                        seed = default_seed;
                    }
                })
            });
        });

        assert_eq!(seed, default_seed);
    }
}
