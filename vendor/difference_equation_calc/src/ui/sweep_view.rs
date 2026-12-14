use crate::document::Document;
use crate::measure::MeasurementType;
use crate::sweep::{AttractorSweepResult, Sweep2DResult, SweepMode, SweepResult};
use crate::ui::format::format_compact_value;
use egui::{pos2, vec2, Color32, FontId, Rect, Sense, Stroke, Ui};

pub struct SweepPlotResponse {
    pub param_changed: Option<(String, f64)>,
    pub param_y_changed: Option<(String, f64)>,
}

#[allow(clippy::too_many_arguments)]
pub fn render_sweep_panel(
    ui: &mut Ui,
    doc: &mut Document,
    sweep_result: &SweepResult,
    attractor_sweep: Option<&AttractorSweepResult>,
    sweep_2d_result: Option<&Sweep2DResult>,
    sweep_mode: &mut SweepMode,
    bifurcation_var: &mut String,
    sweep_param_y: &mut String,
    available_vars: &[String],
) -> SweepPlotResponse {
    let ink = super::PlotStyle::new(ui.visuals());
    let mut response_action = SweepPlotResponse {
        param_changed: None,
        param_y_changed: None,
    };

    ui.group(|ui| {
        ui.horizontal_wrapped(|ui| {
            // Mode switch
            ui.selectable_value(sweep_mode, SweepMode::Measurement, "Measurement")
                .on_hover_text("Sweep 1 parameter against any selection measurement");
            ui.selectable_value(sweep_mode, SweepMode::AttractorBifurcation, "Bifurcation")
                .on_hover_text("Plot steady-state attractor / orbit values across parameter range");
            ui.selectable_value(sweep_mode, SweepMode::Heatmap2D, "2D map")
                .on_hover_text(
                    "2D parameter space heatmap: drag in 2D to scrub two parameters simultaneously",
                );

            ui.separator();

            // Parameter X selector
            ui.label(if *sweep_mode == SweepMode::Heatmap2D {
                "Param X:"
            } else {
                "Parameter:"
            });
            let current_param = doc.state.sweep_config.parameter_name.clone();
            egui::ComboBox::from_id_salt("sweep_param_select")
                .selected_text(&current_param)
                .show_ui(ui, |ui| {
                    for p in &doc.state.parameters {
                        if ui
                            .selectable_value(
                                &mut doc.state.sweep_config.parameter_name,
                                p.name.clone(),
                                &p.name,
                            )
                            .clicked()
                        {
                            doc.state.sweep_config.min_val = p.min;
                            doc.state.sweep_config.max_val = p.max;
                        }
                    }
                });

            if *sweep_mode == SweepMode::Heatmap2D {
                ui.label("Param Y:");
                if doc
                    .state
                    .parameters
                    .iter()
                    .all(|p| &p.name != sweep_param_y)
                {
                    if let Some(second) = doc
                        .state
                        .parameters
                        .iter()
                        .find(|p| p.name != doc.state.sweep_config.parameter_name)
                        .or_else(|| doc.state.parameters.first())
                    {
                        *sweep_param_y = second.name.clone();
                    }
                }
                egui::ComboBox::from_id_salt("sweep_param_y_select")
                    .selected_text(sweep_param_y.as_str())
                    .show_ui(ui, |ui| {
                        for p in &doc.state.parameters {
                            ui.selectable_value(sweep_param_y, p.name.clone(), &p.name);
                        }
                    });
            }

            match *sweep_mode {
                SweepMode::Measurement | SweepMode::Heatmap2D => {
                    // Interactive Measurement Type & Variable selectors right in the header
                    ui.label("Metric:");
                    egui::ComboBox::from_id_salt("sweep_metric_kind")
                        .selected_text(doc.state.sweep_config.measurement.kind.name())
                        .show_ui(ui, |ui| {
                            for &kind in MeasurementType::ALL {
                                ui.selectable_value(
                                    &mut doc.state.sweep_config.measurement.kind,
                                    kind,
                                    kind.name(),
                                );
                            }
                        });

                    if doc.state.sweep_config.measurement.kind != MeasurementType::Duration {
                        ui.label("of");
                        if !available_vars.is_empty()
                            && !available_vars
                                .contains(&doc.state.sweep_config.measurement.variable)
                        {
                            doc.state.sweep_config.measurement.variable = available_vars[0].clone();
                        }
                        egui::ComboBox::from_id_salt("sweep_metric_var")
                            .selected_text(&doc.state.sweep_config.measurement.variable)
                            .show_ui(ui, |ui| {
                                for v in available_vars {
                                    ui.selectable_value(
                                        &mut doc.state.sweep_config.measurement.variable,
                                        v.clone(),
                                        v,
                                    );
                                }
                            });
                    }
                }
                SweepMode::AttractorBifurcation => {
                    ui.label("Variable:");
                    if !available_vars.is_empty() && !available_vars.contains(bifurcation_var) {
                        *bifurcation_var = available_vars[0].clone();
                    }
                    egui::ComboBox::from_id_salt("bifurcation_var_select")
                        .selected_text(bifurcation_var.as_str())
                        .show_ui(ui, |ui| {
                            for v in available_vars {
                                ui.selectable_value(bifurcation_var, v.clone(), v);
                            }
                        });
                }
            }

            // Min and max sweep range for X
            ui.label("Range X:");
            ui.add(
                egui::DragValue::new(&mut doc.state.sweep_config.min_val)
                    .speed(0.01)
                    .prefix("["),
            );
            ui.add(
                egui::DragValue::new(&mut doc.state.sweep_config.max_val)
                    .speed(0.01)
                    .prefix("..")
                    .suffix("]"),
            );
        });

        ui.add_space(4.0);

        // Current parameter value in document
        let current_param_val = doc
            .state
            .parameters
            .iter()
            .find(|p| p.name == doc.state.sweep_config.parameter_name)
            .map(|p| p.value)
            .unwrap_or(doc.state.sweep_config.min_val);

        // Render sweep 2D curve / points
        let plot_height = (ui.available_height() - 16.).max(160.);
        let plot_width = ui.available_width().max(200.0);

        let (response, painter) =
            ui.allocate_painter(vec2(plot_width, plot_height), Sense::click_and_drag());

        let rect = response.rect;

        // Background
        painter.rect_filled(rect, 4.0_f32, ink.bg);
        painter.rect_stroke(
            rect,
            4.0_f32,
            Stroke::new(1.0_f32, ink.grid),
            egui::StrokeKind::Outside,
        );

        let p_min = doc.state.sweep_config.min_val;
        let p_max = doc.state.sweep_config.max_val;

        let margin_left = 60.0;
        let margin_bottom = 24.0;
        let margin_top = 16.0;
        let margin_right = 20.0;

        let plot_rect = Rect::from_min_max(
            pos2(rect.left() + margin_left, rect.top() + margin_top),
            pos2(rect.right() - margin_right, rect.bottom() - margin_bottom),
        );

        if !p_min.is_finite() || !p_max.is_finite() || p_max <= p_min {
            painter.text(
                plot_rect.center(),
                egui::Align2::CENTER_CENTER,
                "Set the sweep end above its start.",
                FontId::proportional(14.),
                ink.label,
            );
            return;
        }

        let to_screen_x = |pval: f64| -> f32 {
            let norm = (pval - p_min) / (p_max - p_min);
            plot_rect.left() + (norm as f32) * plot_rect.width()
        };

        let screen_to_param = |sx: f32| -> f64 {
            let norm = ((sx - plot_rect.left()) / plot_rect.width()).clamp(0.0, 1.0);
            p_min + (norm as f64) * (p_max - p_min)
        };
        // The curve and attractor plots share the same projection, both
        // axis labels, zero reference and parameter scrubber.
        let vertical_axis = |low: f64, high: f64| {
            let (low, high) = if low.is_finite() && high.is_finite() && low <= high {
                (low, high)
            } else {
                (-1., 1.)
            };
            let margin = (high - low).max(1e-4) * 0.05;
            let (low, high) = (low - margin, high + margin);
            let screen_y = move |v: f64| {
                let fraction = (v.clamp(low, high) - low) / (high - low).max(f64::EPSILON);
                egui::lerp(plot_rect.bottom()..=plot_rect.top(), fraction as f32)
            };
            for (value, anchor) in [
                (high, egui::Align2::LEFT_TOP),
                (low, egui::Align2::LEFT_BOTTOM),
            ] {
                painter.text(
                    pos2(rect.left() + 6., screen_y(value)),
                    anchor,
                    format_compact_value(value),
                    FontId::monospace(11.5),
                    ink.label,
                );
            }
            if (low..=high).contains(&0.) {
                painter.hline(plot_rect.x_range(), screen_y(0.), Stroke::new(1., ink.grid));
            }
            screen_y
        };
        let scrubber = |stroke: Stroke| {
            let x = to_screen_x(current_param_val);
            if !plot_rect.x_range().contains(x) {
                return None;
            }
            painter.vline(x, plot_rect.y_range(), stroke);
            Some(x)
        };
        match *sweep_mode {
            SweepMode::Measurement => {
                let to_screen_y = vertical_axis(sweep_result.min_measure, sweep_result.max_measure);

                // Measurement line curve
                let mut path_points = Vec::new();
                for pt in &sweep_result.points {
                    if let Some(mval) = pt.measurement_value {
                        let sx = to_screen_x(pt.param_value);
                        let sy = to_screen_y(mval);
                        path_points.push(pos2(sx, sy));
                    } else {
                        painter.add(egui::Shape::line(
                            std::mem::take(&mut path_points),
                            Stroke::new(2.0_f32, ink.trace),
                        ));
                    }
                }
                if path_points.len() >= 2 {
                    painter.add(egui::Shape::line(
                        path_points,
                        Stroke::new(2.0_f32, ink.trace),
                    ));
                }

                // Handle dot and vertical line
                if let Some(cur_x) = scrubber(Stroke::new(1., ink.selected.gamma_multiply_u8(160)))
                {
                    if let Some(measured) = sweep_result.interpolate(current_param_val) {
                        let cur_y = to_screen_y(measured);
                        painter.circle_filled(
                            pos2(cur_x, cur_y),
                            7.0,
                            ink.selected.gamma_multiply_u8(80),
                        );
                        painter.circle_filled(pos2(cur_x, cur_y), 4.5, ink.selected);

                        let label = format!(
                            "{} = {} · M ≈ {}",
                            doc.state.sweep_config.parameter_name,
                            format_compact_value(current_param_val),
                            format_compact_value(measured)
                        );
                        let right = cur_x > plot_rect.center().x;
                        painter.text(
                            pos2(
                                cur_x + if right { -8. } else { 8. },
                                (cur_y - 12.).max(plot_rect.top() + 12.),
                            ),
                            if right {
                                egui::Align2::RIGHT_BOTTOM
                            } else {
                                egui::Align2::LEFT_BOTTOM
                            },
                            label,
                            FontId::monospace(12.),
                            ink.selected,
                        );
                    }
                }
            }
            SweepMode::AttractorBifurcation => {
                if let Some(attractor) = attractor_sweep {
                    let to_screen_y = vertical_axis(attractor.state_min, attractor.state_max);

                    // Render attractor point cloud
                    let pt_color = ink.trace.gamma_multiply_u8(160);
                    for pt in &attractor.points {
                        let sx = to_screen_x(pt.param_val);
                        let sy = to_screen_y(pt.state_val);
                        if sx >= plot_rect.left()
                            && sx <= plot_rect.right()
                            && sy >= plot_rect.top()
                            && sy <= plot_rect.bottom()
                        {
                            painter.circle_filled(pos2(sx, sy), 1.2, pt_color);
                        }
                    }

                    // Vertical parameter scrub line
                    if scrubber(Stroke::new(1.2, ink.selected)).is_some() {
                        painter.text(
                            pos2(plot_rect.center().x, plot_rect.top() - 2.0),
                            egui::Align2::CENTER_BOTTOM,
                            format!(
                                "{} = {}",
                                doc.state.sweep_config.parameter_name,
                                format_compact_value(current_param_val)
                            ),
                            FontId::monospace(11.5),
                            ink.selected,
                        );
                    }
                } else {
                    painter.text(
                        plot_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "Calculating attractor bifurcation map...",
                        FontId::proportional(12.0),
                        ink.label,
                    );
                }
            }
            SweepMode::Heatmap2D => {
                if let Some(hm) = sweep_2d_result {
                    heatmap(&response, &painter, rect, plot_rect, hm);
                    // Current (Param X, Param Y) crosshair handle
                    let cur_y_val = doc
                        .state
                        .parameters
                        .iter()
                        .find(|p| p.name == hm.config.param_y_name)
                        .map(|p| p.value)
                        .unwrap_or(hm.config.y_min);

                    let cur_x = to_screen_x(current_param_val);
                    let norm_y = ((cur_y_val - hm.config.y_min)
                        / (hm.config.y_max - hm.config.y_min).max(1e-6))
                    .clamp(0.0, 1.0) as f32;
                    let cur_y = plot_rect.bottom() - norm_y * plot_rect.height();

                    painter.line_segment(
                        [
                            pos2(cur_x, plot_rect.top()),
                            pos2(cur_x, plot_rect.bottom()),
                        ],
                        Stroke::new(1.0_f32, ink.text.gamma_multiply_u8(160)),
                    );
                    painter.line_segment(
                        [
                            pos2(plot_rect.left(), cur_y),
                            pos2(plot_rect.right(), cur_y),
                        ],
                        Stroke::new(1.0_f32, ink.text.gamma_multiply_u8(160)),
                    );
                    painter.circle_stroke(pos2(cur_x, cur_y), 6.5, Stroke::new(1.8_f32, ink.text));
                    painter.circle_filled(pos2(cur_x, cur_y), 3.5, ink.selected);

                    // 2D direct drag manipulation
                    if response.dragged() || response.clicked() {
                        if let Some(ptr) = response.interact_pointer_pos() {
                            let new_px = screen_to_param(ptr.x);
                            let ny = ((plot_rect.bottom() - ptr.y) / plot_rect.height().max(1.0))
                                .clamp(0.0, 1.0) as f64;
                            let new_py = hm.config.y_min + ny * (hm.config.y_max - hm.config.y_min);
                            response_action.param_changed =
                                Some((hm.config.param_x_name.clone(), new_px));
                            response_action.param_y_changed =
                                Some((hm.config.param_y_name.clone(), new_py));
                        }
                    }
                } else {
                    painter.text(
                        plot_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        "Calculating 2D parameter map...",
                        FontId::proportional(12.0),
                        ink.label,
                    );
                }
            }
        }

        // Horizontal axis labels
        painter.text(
            pos2(plot_rect.left(), plot_rect.bottom() + 4.0),
            egui::Align2::LEFT_TOP,
            format_compact_value(p_min),
            FontId::monospace(11.5),
            ink.label,
        );
        painter.text(
            pos2(plot_rect.right(), plot_rect.bottom() + 4.0),
            egui::Align2::RIGHT_TOP,
            format_compact_value(p_max),
            FontId::monospace(11.5),
            ink.label,
        );

        // Parameter name label at center bottom
        painter.text(
            pos2(plot_rect.center().x, plot_rect.bottom() + 4.0),
            egui::Align2::CENTER_TOP,
            &doc.state.sweep_config.parameter_name,
            FontId::monospace(11.0),
            ink.text,
        );

        // Direct manipulation: Dragging horizontally updates parameter live in 1D modes
        if *sweep_mode != SweepMode::Heatmap2D && (response.dragged() || response.clicked()) {
            if let Some(ptr) = response.interact_pointer_pos() {
                let new_param_val = screen_to_param(ptr.x);
                response_action.param_changed =
                    Some((doc.state.sweep_config.parameter_name.clone(), new_param_val));
            }
        }
    });

    response_action
}

fn heatmap_colormap(t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    // Smooth perceptual dark-indigo -> teal -> emerald -> gold colormap
    if t < 0.33 {
        let u = t / 0.33;
        Color32::from_rgb(
            (18.0 + u * 10.0) as u8,
            (24.0 + u * 110.0) as u8,
            (58.0 + u * 115.0) as u8,
        )
    } else if t < 0.66 {
        let u = (t - 0.33) / 0.33;
        Color32::from_rgb(
            (28.0 + u * 50.0) as u8,
            (134.0 + u * 85.0) as u8,
            (173.0 - u * 55.0) as u8,
        )
    } else {
        let u = (t - 0.66) / 0.34;
        Color32::from_rgb(
            (78.0 + u * 177.0) as u8,
            (219.0 + u * 15.0) as u8,
            (118.0 - u * 48.0) as u8,
        )
    }
}

fn heatmap(
    response: &egui::Response,
    painter: &egui::Painter,
    rect: Rect,
    plot_rect: Rect,
    hm: &Sweep2DResult,
) {
    let ink = super::PlotStyle::new(&painter.ctx().global_style().visuals);
    let rows = hm.grid.len().max(2);
    let cols = hm.grid.first().map_or(2, |r| r.len()).max(2);
    let cell_w = plot_rect.width() / ((cols - 1) as f32);
    let cell_h = plot_rect.height() / ((rows - 1) as f32);
    let m_span = (hm.max_measure - hm.min_measure).max(1e-9);
    // Divergent recurrences can span hundreds of decades. Keep stable
    // regions distinguishable, with the unscaled measurement on hover.
    let mut values: Vec<_> = hm.grid.iter().flatten().flatten().copied().collect();
    values.sort_by(f64::total_cmp);
    let ranked = values.len() > 1
        && values[values.len() * 3 / 4] - values[values.len() / 4] < m_span * 1e-5
        && values.first() != values.last();
    let scale = if ranked { "percentile" } else { "linear" };

    for (r, row_vals) in hm.grid.iter().enumerate() {
        for (c, &cell_opt) in row_vals.iter().enumerate() {
            // Samples include both endpoints. Center each cell at
            // the parameter value used by the simulation.
            let center = pos2(
                plot_rect.left() + c as f32 * cell_w,
                plot_rect.bottom() - r as f32 * cell_h,
            );
            let cell_rect = Rect::from_center_size(center, vec2(cell_w + 0.5, cell_h + 0.5))
                .intersect(plot_rect);

            let color = if let Some(val) = cell_opt {
                let t = if ranked {
                    values.partition_point(|v| *v < val) as f32 / (values.len() - 1) as f32
                } else {
                    ((val - hm.min_measure) / m_span).clamp(0., 1.) as f32
                };
                heatmap_colormap(t)
            } else {
                ink.bg.lerp_to_gamma(ink.alert, 0.15)
            };
            painter.rect_filled(cell_rect, 0.0, color);
        }
    }

    // Y-axis parameter labels
    painter.text(
        pos2(rect.left() + 6.0, plot_rect.top()),
        egui::Align2::LEFT_TOP,
        format!(
            "{}={}",
            hm.config.param_y_name,
            format_compact_value(hm.config.y_max)
        ),
        FontId::monospace(11.5),
        ink.label,
    );
    painter.text(
        pos2(rect.left() + 6.0, plot_rect.bottom()),
        egui::Align2::LEFT_BOTTOM,
        format!(
            "{}={}",
            hm.config.param_y_name,
            format_compact_value(hm.config.y_min)
        ),
        FontId::monospace(11.5),
        ink.label,
    );
    painter.text(
        pos2(plot_rect.center().x, plot_rect.top() - 2.),
        egui::Align2::CENTER_BOTTOM,
        format!(
            "{}  ·  {} to {}  ·  {scale} colors",
            hm.config.measurement.display_name(),
            format_compact_value(hm.min_measure),
            format_compact_value(hm.max_measure)
        ),
        FontId::monospace(11.5),
        ink.trace,
    );

    if let Some(pointer) = response.hover_pos().filter(|p| plot_rect.contains(*p)) {
        let col = ((pointer.x - plot_rect.left()) / cell_w).round() as usize;
        let row = ((plot_rect.bottom() - pointer.y) / cell_h).round() as usize;
        let config = &hm.config;
        let x = config.x_min + col as f64 * (config.x_max - config.x_min) / (cols - 1) as f64;
        let y = config.y_min + row as f64 * (config.y_max - config.y_min) / (rows - 1) as f64;
        let value = hm
            .grid
            .get(row)
            .and_then(|r| r.get(col))
            .copied()
            .flatten()
            .map(format_compact_value)
            .unwrap_or_else(|| "No finite result".into());
        response.clone().on_hover_text(format!(
            "{} = {}   {} = {}\n{} = {}",
            config.param_x_name,
            format_compact_value(x),
            config.param_y_name,
            format_compact_value(y),
            config.measurement.display_name(),
            value
        ));
    }
}
