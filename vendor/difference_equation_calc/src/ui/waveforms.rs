use crate::query::SearchResult;
use crate::sim::SimulationResult;
use crate::ui::format::format_compact_value;
use egui::{pos2, vec2, Color32, FontId, Painter, Rect, Response, Sense, Stroke, Ui};

pub const TRACE_COLORS: [Color32; 6] = [
    Color32::from_rgb(0, 220, 255),   // Cyan (a)
    Color32::from_rgb(255, 95, 175),  // Magenta / Pink (b)
    Color32::from_rgb(255, 200, 60),  // Amber / Gold (c)
    Color32::from_rgb(70, 240, 150),  // Emerald / Mint (d)
    Color32::from_rgb(180, 130, 255), // Purple
    Color32::from_rgb(255, 120, 80),  // Coral
];

#[derive(Debug, Clone)]
pub struct WaveformViewport {
    pub sample_rate: Option<f64>,
    pub x_min: f64,
    pub x_max: f64,
    pub is_dragging_selection: bool,
    pub drag_start_n: Option<usize>,
    pub is_dragging_init_cond: Option<(String, usize)>,
    pub is_goal_seeking: bool,
    pub overlay_mode: bool,
    pub show_sample_dots: bool,
    pub wheel: WheelZoom,
}

impl Default for WaveformViewport {
    fn default() -> Self {
        Self {
            sample_rate: None,
            x_min: 0.0,
            x_max: 600.0,
            is_dragging_selection: false,
            drag_start_n: None,
            is_dragging_init_cond: None,
            is_goal_seeking: false,
            overlay_mode: false,
            show_sample_dots: false,
            wheel: WheelZoom::default(),
        }
    }
}

pub struct WaveformRowInfo<'a> {
    pub name: String,
    pub color: Color32,
    pub values: &'a [f64],
    pub ghost_values: Option<&'a [f64]>,
    pub family_traces: Vec<&'a [f64]>,
    pub clamp_threshold: Option<f64>,
    pub is_clamped: bool,
    pub max_peak: f64,
}

#[derive(Debug, Clone)]
pub struct GoalSeekAction {
    pub target_var: String,
    pub target_step: usize,
    pub target_value: f64,
}

pub struct WaveformGridResponse {
    pub new_selection: Option<Option<(usize, usize)>>,
    pub hovered_step: Option<usize>,
    pub new_initial_condition: Option<(String, f64)>,
    pub goal_seek: Option<GoalSeekAction>,
}

pub fn render_waveform_grid(
    ui: &mut Ui,
    viewport: &mut WaveformViewport,
    rows: &[WaveformRowInfo],
    sim_result: &SimulationResult,
    search_result: &SearchResult,
    selection: Option<(usize, usize)>,
) -> WaveformGridResponse {
    let ink = super::PlotStyle::new(ui.visuals());
    let mut response_action = WaveformGridResponse {
        new_selection: None,
        hovered_step: None,
        new_initial_condition: None,
        goal_seek: None,
    };

    if rows.is_empty() {
        ui.label(egui::RichText::new("No active equations to display.").italics());
        return response_action;
    }

    let sample_count = sim_result.sample_count.max(2);

    // Compact Waveform Viewport Toolbar
    ui.horizontal_wrapped(|ui| {
        ui.label(
            egui::RichText::new(format!(
                "View n: [{:.0} .. {:.0}]",
                viewport.x_min.max(0.0),
                viewport.x_max
            ))
            .monospace()
            .size(11.0)
            .color(ink.label),
        );

        let is_zoomed = (viewport.x_min - 0.0).abs() > 0.5
            || (viewport.x_max - sample_count as f64).abs() > 0.5;
        if ui
            .add_enabled(is_zoomed, egui::Button::new("Fit").small())
            .on_hover_text("Reset horizontal zoom to full timeline (or double-click canvas)")
            .clicked()
        {
            viewport.x_min = 0.0;
            viewport.x_max = sample_count as f64;
        }

        if let Some((s0, s1)) = selection {
            if s1 > s0
                && ui
                    .small_button("Zoom selection")
                    .on_hover_text("Zoom horizontal viewport to active selection range")
                    .clicked()
            {
                let pad = ((s1 - s0) as f64 * 0.1).max(2.0);
                viewport.x_min = (s0 as f64 - pad).max(0.0);
                viewport.x_max = (s1 as f64 + pad).min(sample_count as f64);
            }
        }

        ui.separator();

        ui.selectable_value(&mut viewport.overlay_mode, false, "Stacked")
            .on_hover_text("Show each variable in its own aligned horizontal row");
        ui.selectable_value(&mut viewport.overlay_mode, true, "Overlay")
            .on_hover_text("Overlay all state variables on a single shared vertical axis");

        ui.checkbox(&mut viewport.show_sample_dots, "Stems")
            .on_hover_text(
                "Highlight discrete timestep samples n (automatically shown when zoomed in)",
            );

        ui.weak("Gestures").on_hover_text("Drag to select · Scroll to zoom · Right-drag to pan\nDrag the first point to set its value · Alt-drag to seek a parameter");
    });

    ui.add_space(2.0);

    let total_width = ui.available_width().max(200.0);
    let row_height = ((ui.available_height() - 18.) / rows.len() as f32).max(68.);
    let total_height = if viewport.overlay_mode {
        ui.available_height().max(190.0)
    } else {
        (rows.len() as f32) * row_height + 18.
    };

    let (response, painter) =
        ui.allocate_painter(vec2(total_width, total_height), Sense::click_and_drag());

    // Reserve label gutters outside the data area. Use this same rectangle
    // for drawing, selection, zoom and dragging.
    let canvas_rect = Rect::from_min_max(
        response.rect.min + vec2(43., 0.),
        response.rect.max - vec2(74., 18.),
    );
    painter.rect_filled(response.rect, 4., ink.bg);

    if response.double_clicked() {
        viewport.x_min = 0.0;
        viewport.x_max = sample_count as f64;
    }

    // Viewport pan & zoom interaction
    handle_viewport_input(ui, &response, viewport, sample_count, canvas_rect);

    // Coordinate conversion closures
    let x_to_screen = |n: f64| -> f32 {
        let span = (viewport.x_max - viewport.x_min).max(1.0);
        let norm = (n - viewport.x_min) / span;
        canvas_rect.left() + (norm as f32) * canvas_rect.width()
    };

    let screen_to_x = |sx: f32| -> f64 {
        let norm = (sx - canvas_rect.left()) / canvas_rect.width();
        let span = viewport.x_max - viewport.x_min;
        viewport.x_min + (norm as f64) * span
    };

    // Background
    painter.rect_filled(canvas_rect, 4.0, ink.bg);

    // Draw search highlight regions (spans all rows vertically)
    for region in &search_result.regions {
        let x0 = x_to_screen(region.start as f64);
        let x1 = x_to_screen(region.end as f64);
        if x1 > canvas_rect.left() && x0 < canvas_rect.right() {
            let clamped_x0 = x0.max(canvas_rect.left());
            let clamped_x1 = x1.min(canvas_rect.right());
            let highlight_rect = Rect::from_min_max(
                pos2(clamped_x0, canvas_rect.top()),
                pos2(clamped_x1, canvas_rect.bottom()),
            );
            // Glowing amber-teal highlight for search matches
            painter.rect_filled(
                highlight_rect,
                0.0,
                Color32::from_rgba_unmultiplied(0, 150, 180, 45),
            );
            // Top/bottom indicator ticks
            painter.line_segment(
                [
                    pos2(clamped_x0, canvas_rect.top()),
                    pos2(clamped_x1, canvas_rect.top()),
                ],
                Stroke::new(2.0_f32, ink.trace),
            );
        }
    }

    // Draw selection highlight (spans all rows vertically)
    if let Some((sel_start, sel_end)) = selection {
        let x0 = x_to_screen(sel_start as f64);
        let x1 = x_to_screen((sel_end + 1) as f64);
        let clamped_x0 = x0.max(canvas_rect.left());
        let clamped_x1 = x1.min(canvas_rect.right());
        if clamped_x1 > clamped_x0 {
            let sel_rect = Rect::from_min_max(
                pos2(clamped_x0, canvas_rect.top()),
                pos2(clamped_x1, canvas_rect.bottom()),
            );
            // Selection band
            painter.rect_filled(sel_rect, 0.0, ink.selected.gamma_multiply_u8(40));
            // Selection boundary lines
            painter.line_segment(
                [
                    pos2(clamped_x0, canvas_rect.top()),
                    pos2(clamped_x0, canvas_rect.bottom()),
                ],
                Stroke::new(1.5_f32, ink.selected),
            );
            painter.line_segment(
                [
                    pos2(clamped_x1, canvas_rect.top()),
                    pos2(clamped_x1, canvas_rect.bottom()),
                ],
                Stroke::new(1.5_f32, ink.selected),
            );
        }
    }

    // Grid lines for time/n
    draw_time_grid(&painter, canvas_rect, viewport, &x_to_screen);

    // Render individual waveform rows or shared overlay
    if viewport.overlay_mode {
        render_overlay_rows(&painter, canvas_rect, rows, viewport, &x_to_screen);
    } else {
        for (idx, row) in rows.iter().enumerate() {
            let row_top = canvas_rect.top() + (idx as f32) * row_height;
            let row_bottom = row_top + row_height;
            let row_rect = Rect::from_min_max(
                pos2(canvas_rect.left(), row_top),
                pos2(canvas_rect.right(), row_bottom),
            );

            // Separator line
            if idx > 0 {
                painter.line_segment(
                    [
                        pos2(canvas_rect.left(), row_top),
                        pos2(canvas_rect.right(), row_top),
                    ],
                    Stroke::new(1.0_f32, ink.grid),
                );
            }

            if painter.clip_rect().intersects(row_rect) {
                render_single_row(&painter, row_rect, row, viewport, &x_to_screen);
            }
        }
    }

    // Draw failure marker if simulation failed at some step
    if let Some(ref failure) = sim_result.failure {
        let fail_x = x_to_screen(failure.step as f64);
        if fail_x >= canvas_rect.left() && fail_x <= canvas_rect.right() {
            painter.line_segment(
                [
                    pos2(fail_x, canvas_rect.top()),
                    pos2(fail_x, canvas_rect.bottom()),
                ],
                Stroke::new(2.0_f32, ink.alert),
            );
            painter.text(
                pos2(fail_x + 4.0, canvas_rect.bottom() - 16.0),
                egui::Align2::LEFT_BOTTOM,
                format!("Failed at n={}: {}", failure.step, failure.message),
                FontId::proportional(11.0),
                ink.alert,
            );
        }
    }

    // Helper closures for row geometry
    let get_row_index = |py: f32| -> Option<usize> {
        if py < canvas_rect.top() || py > canvas_rect.bottom() {
            return None;
        }
        let idx = ((py - canvas_rect.top()) / row_height).floor() as usize;
        if idx < rows.len() {
            Some(idx)
        } else {
            None
        }
    };

    let get_row_rect = |idx: usize| -> Rect {
        let top = canvas_rect.top() + (idx as f32) * row_height;
        Rect::from_min_max(
            pos2(canvas_rect.left(), top),
            pos2(canvas_rect.right(), top + row_height),
        )
    };

    let (vx_min, vx_max) = (viewport.x_min, viewport.x_max);
    let screen_to_row_val = |r_idx: usize, sy: f32| -> f64 {
        let r_rect = get_row_rect(r_idx);
        let row_info = &rows[r_idx];
        let (p_min, p_max) =
            get_row_bounds(row_info.values, vx_min, vx_max, row_info.clamp_threshold);
        let norm = ((r_rect.bottom() - sy) / r_rect.height()).clamp(0.0, 1.0);
        let raw = p_min + (norm as f64) * (p_max - p_min);
        if let Some(th) = row_info.clamp_threshold {
            raw.clamp(-th, th)
        } else {
            raw
        }
    };

    // Handle mouse drag start: Alt+drag (Goal-Seek), Near n=0 (Initial Condition), or Range Selection
    let alt_down = ui.input(|i| i.modifiers.alt);
    if let Some(ptr) = response
        .interact_pointer_pos()
        .filter(|_| response.drag_started_by(egui::PointerButton::Primary))
    {
        let row = get_row_index(ptr.y).filter(|_| !viewport.overlay_mode);
        match row {
            Some(_) if alt_down => viewport.is_goal_seeking = true,
            Some(idx) if (ptr.x - x_to_screen(0.)).abs() <= 16. => {
                viewport.is_dragging_init_cond = Some((rows[idx].name.to_string(), idx));
            }
            _ => {
                viewport.is_dragging_selection = true;
                viewport.drag_start_n = Some(
                    screen_to_x(ptr.x)
                        .round()
                        .clamp(0., (sample_count - 1) as f64) as usize,
                );
            }
        }
    }

    if viewport
        .is_dragging_init_cond
        .as_ref()
        .is_some_and(|(name, idx)| rows.get(*idx).is_none_or(|row| row.name != *name))
    {
        viewport.is_dragging_init_cond = None;
    }
    if let Some((ref var_name, r_idx)) = viewport.is_dragging_init_cond.clone() {
        if let Some(ptr) = response.interact_pointer_pos() {
            let new_val = screen_to_row_val(r_idx, ptr.y);
            response_action.new_initial_condition = Some((var_name.clone(), new_val));

            // HUD overlay at n=0
            let x0 = x_to_screen(0.0);
            painter.circle_filled(pos2(x0, ptr.y), 5.0, ink.start);
            painter.circle_stroke(pos2(x0, ptr.y), 9.0, Stroke::new(1.5_f32, ink.text));
            painter.text(
                pos2(x0 + 12.0, ptr.y - 10.0),
                egui::Align2::LEFT_BOTTOM,
                format!("{}[0] = {}", var_name, format_compact_value(new_val)),
                FontId::monospace(11.0),
                ink.start,
            );
        }
        if response.drag_stopped() {
            viewport.is_dragging_init_cond = None;
        }
    } else if viewport.is_goal_seeking {
        if let Some(ptr) = response.interact_pointer_pos() {
            if let Some(r_idx) = get_row_index(ptr.y) {
                let n_raw = screen_to_x(ptr.x).round() as i64;
                let target_step = n_raw.clamp(0, (sample_count - 1) as i64) as usize;
                let target_var = rows[r_idx].name.to_string();
                let target_value = screen_to_row_val(r_idx, ptr.y);
                response_action.goal_seek = Some(GoalSeekAction {
                    target_var: target_var.clone(),
                    target_step,
                    target_value,
                });

                // Draw crosshair indicator on canvas
                let sx = x_to_screen(target_step as f64);
                let sy = ptr.y;
                painter.line_segment(
                    [pos2(sx - 12.0, sy), pos2(sx + 12.0, sy)],
                    Stroke::new(1.5_f32, ink.selected),
                );
                painter.line_segment(
                    [pos2(sx, sy - 12.0), pos2(sx, sy + 12.0)],
                    Stroke::new(1.5_f32, ink.selected),
                );
                painter.circle_stroke(pos2(sx, sy), 8.0, Stroke::new(1.5_f32, ink.selected));
                painter.text(
                    pos2(sx + 14.0, sy - 12.0),
                    egui::Align2::LEFT_BOTTOM,
                    format!(
                        "Goal: {}[{}] = {}",
                        target_var,
                        target_step,
                        format_compact_value(target_value)
                    ),
                    FontId::monospace(11.0),
                    ink.selected,
                );
            }
        }
        if response.drag_stopped() {
            viewport.is_goal_seeking = false;
        }
    } else if viewport.is_dragging_selection {
        if let (Some(start_n), Some(ptr)) = (viewport.drag_start_n, response.interact_pointer_pos())
        {
            let n_raw = screen_to_x(ptr.x).round() as i64;
            let current_n = n_raw.clamp(0, (sample_count - 1) as i64) as usize;
            let s0 = start_n.min(current_n);
            let s1 = start_n.max(current_n);
            response_action.new_selection = Some(Some((s0, s1)));
        }

        if response.drag_stopped() {
            viewport.is_dragging_selection = false;
        }
    }

    // Click without drag clears selection
    if response.clicked_by(egui::PointerButton::Primary)
        && !viewport.is_dragging_selection
        && viewport.is_dragging_init_cond.is_none()
        && !viewport.is_goal_seeking
    {
        if let Some(ptr) = response.interact_pointer_pos() {
            let n_raw = screen_to_x(ptr.x).round() as i64;
            let clicked_n = n_raw.clamp(0, (sample_count - 1) as i64) as usize;
            // Point selection
            response_action.new_selection = Some(Some((clicked_n, clicked_n)));
        }
    }

    // Synchronized Cursor across ALL rows
    if let Some(ptr) = response.hover_pos() {
        if canvas_rect.contains(ptr) {
            let n_raw = screen_to_x(ptr.x).round() as i64;
            if n_raw >= 0 && (n_raw as usize) < sample_count {
                let step = n_raw as usize;
                response_action.hovered_step = Some(step);

                let cursor_x = x_to_screen(step as f64);
                // Vertical cursor line
                painter.line_segment(
                    [
                        pos2(cursor_x, canvas_rect.top()),
                        pos2(cursor_x, canvas_rect.bottom()),
                    ],
                    Stroke::new(1.0_f32, ink.text.gamma_multiply_u8(180)),
                );

                // Cursor readout tooltip/overlay
                draw_cursor_readout(&painter, canvas_rect, cursor_x, ptr.y, step, rows);
            }
        }
    }

    response_action
}

/// Signed wheel travel in points, weighted toward recent motion.
#[derive(Debug, Clone, Default)]
pub struct WheelZoom {
    travel: f64,
    last_time: f64,
}

impl WheelZoom {
    fn scale(&mut self, delta: f64, now: f64) -> f64 {
        // egui spreads a notch across frames. Accumulate distance, not frame
        // count, and release the extra gain immediately on a reversal.
        let elapsed = (now - self.last_time).max(0.);
        self.last_time = now;
        let previous = if self.travel.signum() == delta.signum() && elapsed < 0.3 {
            self.travel.abs() * (-elapsed / 0.14).exp()
        } else {
            0.
        };
        let distance = delta.abs();
        self.travel = (previous + distance).min(320.).copysign(delta);
        // A single notch stays in the precision range. Estimate speed at
        // the midpoint of this frame's motion, including batched notches.
        let burst = ((previous + distance * 0.5 - 65.) / 115.).clamp(0., 1.);
        let rate = 0.0011 + 0.0027 * burst;
        (-delta * rate).clamp(-1., 1.).exp()
    }
}

fn handle_viewport_input(
    ui: &Ui,
    response: &Response,
    viewport: &mut WaveformViewport,
    sample_count: usize,
    canvas_rect: Rect,
) {
    let scroll_delta = if response.hovered() {
        ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y))
    } else {
        0.0
    };
    if scroll_delta != 0.0 {
        let zoom_factor = viewport
            .wheel
            .scale(f64::from(scroll_delta), ui.input(|i| i.time));
        let pointer_x = response.hover_pos().map_or(canvas_rect.center().x, |p| p.x);
        let norm = (pointer_x - canvas_rect.left()) / canvas_rect.width();
        let current_span = viewport.x_max - viewport.x_min;
        let new_span = (current_span * zoom_factor).clamp(
            10.0_f64.min(sample_count as f64),
            (sample_count as f64) * 2.0,
        );

        let center_n = viewport.x_min + (norm as f64) * current_span;
        viewport.x_min = center_n - (norm as f64) * new_span;
        viewport.x_max = viewport.x_min + new_span;
        ui.ctx().request_repaint();
    }

    // Pan with secondary mouse button or middle mouse button
    if response.dragged_by(egui::PointerButton::Secondary)
        || response.dragged_by(egui::PointerButton::Middle)
    {
        let drag_delta = response.drag_delta().x;
        let span = viewport.x_max - viewport.x_min;
        let delta_n = -(drag_delta as f64) * (span / (canvas_rect.width() as f64));
        viewport.x_min += delta_n;
        viewport.x_max += delta_n;
    }
}

fn draw_time_grid(
    painter: &Painter,
    rect: Rect,
    viewport: &WaveformViewport,
    x_to_screen: &impl Fn(f64) -> f32,
) {
    let ink = super::PlotStyle::new(&painter.ctx().global_style().visuals);
    let span = viewport.x_max - viewport.x_min;
    let step_n = if span < 50.0 {
        5.0
    } else if span < 150.0 {
        10.0
    } else if span < 400.0 {
        25.0
    } else if span < 1000.0 {
        50.0
    } else {
        100.0
    };

    let step_n = step_n
        * (span * 44.0 / (rect.width() as f64 * step_n))
            .ceil()
            .max(1.);
    let start_tick = (viewport.x_min / step_n).floor() * step_n;
    let mut t = start_tick;

    while t <= viewport.x_max {
        if t >= 0.0 {
            let sx = x_to_screen(t);
            if sx >= rect.left() && sx <= rect.right() {
                painter.line_segment(
                    [pos2(sx, rect.top()), pos2(sx, rect.bottom())],
                    Stroke::new(1.0_f32, ink.grid),
                );
                // Grid label at bottom
                painter.text(
                    pos2(sx + 2.0, rect.bottom() + 17.0),
                    egui::Align2::LEFT_BOTTOM,
                    viewport
                        .sample_rate
                        .map_or_else(|| format!("{t:.0}"), |fs| format!("{:.5}s", t / fs)),
                    FontId::monospace(12.),
                    ink.label,
                );
            }
        }
        t += step_n;
    }
}

/// Use the same sample interval for autoscaling, stacked rows and overlays.
fn visible_indices(len: usize, min: f64, max: f64) -> std::ops::Range<usize> {
    let start = (min.floor() as usize).min(len);
    let end = (max.ceil() as usize).clamp(start, len);
    start..end
}

/// Keep the original time index even across multiple missing samples.
fn finite_runs(
    values: &[f64],
    visible: std::ops::Range<usize>,
) -> impl Iterator<Item = (usize, &[f64])> {
    let mut index = visible.start;
    values[visible]
        .split(|x| !x.is_finite())
        .filter_map(move |run| {
            let first = index;
            index += run.len() + 1;
            (!run.is_empty()).then_some((first, run))
        })
}

/// Each continuous run owns its polyline. Draw its sample markers before
/// handing the points to egui, including short runs on either side of a gap.
fn draw_trace(
    painter: &Painter,
    viewport: &WaveformViewport,
    values: &[f64],
    project: &impl Fn(usize, f64) -> egui::Pos2,
    stroke: Stroke,
    mut marker: impl FnMut(egui::Pos2, f64),
) {
    let range = visible_indices(values.len(), viewport.x_min, viewport.x_max);
    for (start, run) in finite_runs(values, range) {
        let points = run
            .iter()
            .enumerate()
            .map(|(i, &value)| {
                let pos = project(start + i, value);
                marker(pos, value);
                pos
            })
            .collect::<Vec<_>>();
        if points.len() > 1 {
            painter.add(egui::Shape::line(points, stroke));
        }
    }
}

pub fn get_row_bounds(
    values: &[f64],
    x_min: f64,
    x_max: f64,
    clamp_threshold: Option<f64>,
) -> (f64, f64) {
    let visible = visible_indices(values.len(), x_min, x_max);

    let mut min_val = f64::INFINITY;
    let mut max_val = f64::NEG_INFINITY;

    for v in &values[visible] {
        if v.is_finite() {
            let val = if let Some(th) = clamp_threshold {
                v.clamp(-th, th)
            } else {
                *v
            };
            min_val = min_val.min(val);
            max_val = max_val.max(val);
        }
    }

    if !min_val.is_finite() || !max_val.is_finite() {
        min_val = -1.0;
        max_val = 1.0;
    }

    if let Some(th) = clamp_threshold {
        let abs_peak = min_val.abs().max(max_val.abs()).max(th * 0.2);
        let plot_min = if min_val >= 0.0 && max_val <= th {
            -th * 0.05
        } else {
            (-abs_peak * 1.08).max(-th * 1.08)
        };
        let plot_max = (abs_peak * 1.08).min(th * 1.08);
        (plot_min, plot_max)
    } else {
        // Natural dynamic range with breathing room
        let abs_peak = min_val.abs().max(max_val.abs()).max(0.1);
        let plot_min = if min_val >= 0.0 {
            -abs_peak * 0.05
        } else {
            -abs_peak * 1.12
        };
        let plot_max = abs_peak * 1.12;
        (plot_min, plot_max)
    }
}

fn render_single_row(
    painter: &Painter,
    row_rect: Rect,
    row: &WaveformRowInfo,
    viewport: &WaveformViewport,
    x_to_screen: &impl Fn(f64) -> f32,
) {
    let ink = super::PlotStyle::new(&painter.ctx().global_style().visuals);
    let values = row.values;
    if values.is_empty() {
        return;
    }

    let (plot_min, plot_max) =
        get_row_bounds(values, viewport.x_min, viewport.x_max, row.clamp_threshold);

    let y_to_screen = |val: f64| -> f32 {
        let actual = if let Some(th) = row.clamp_threshold {
            val.clamp(-th, th)
        } else {
            val
        };
        let norm = (actual - plot_min) / (plot_max - plot_min).max(1e-6);
        row_rect.bottom() - (norm as f32) * row_rect.height()
    };

    // Zero-axis baseline
    let zero_y = y_to_screen(0.0);
    if zero_y >= row_rect.top() && zero_y <= row_rect.bottom() {
        painter.line_segment(
            [
                pos2(row_rect.left(), zero_y),
                pos2(row_rect.right(), zero_y),
            ],
            Stroke::new(1.0_f32, ink.grid),
        );
    }

    // Rail Lines & Clamping Visual Feedback
    if let Some(th) = row.clamp_threshold {
        let top_rail_y = y_to_screen(th);
        let bottom_rail_y = y_to_screen(-th);

        let rail_stroke = if row.is_clamped {
            Stroke::new(1.2_f32, ink.alert.gamma_multiply_u8(210))
        } else {
            Stroke::new(1.0_f32, ink.label.gamma_multiply_u8(80))
        };

        if top_rail_y >= row_rect.top() && top_rail_y <= row_rect.bottom() {
            painter.line_segment(
                [
                    pos2(row_rect.left(), top_rail_y),
                    pos2(row_rect.right(), top_rail_y),
                ],
                rail_stroke,
            );
            if row.is_clamped {
                painter.text(
                    pos2(row_rect.right() + 69.0, top_rail_y + 2.0),
                    egui::Align2::RIGHT_TOP,
                    format!("+{} [RAIL]", format_compact_value(th)),
                    FontId::monospace(8.5),
                    ink.alert,
                );
            }
        }

        if bottom_rail_y >= row_rect.top() && bottom_rail_y <= row_rect.bottom() {
            painter.line_segment(
                [
                    pos2(row_rect.left(), bottom_rail_y),
                    pos2(row_rect.right(), bottom_rail_y),
                ],
                rail_stroke,
            );
            if row.is_clamped {
                painter.text(
                    pos2(row_rect.right() + 69.0, bottom_rail_y - 2.0),
                    egui::Align2::RIGHT_BOTTOM,
                    format!("-{} [RAIL]", format_compact_value(th)),
                    FontId::monospace(8.5),
                    ink.alert,
                );
            }
        }
    }

    // Variable badge / name
    painter.text(
        pos2(row_rect.left() - 39., row_rect.top() + 6.0),
        egui::Align2::LEFT_TOP,
        &row.name,
        FontId::proportional(14.0),
        row.color,
    );

    // Visual badge showing clamping activity
    if row.is_clamped {
        let badge_rect = Rect::from_min_size(
            pos2(row_rect.left() + 32.0, row_rect.top() + 6.0),
            vec2(138.0, 16.0),
        );
        painter.rect_filled(
            badge_rect,
            3.0_f32,
            Color32::from_rgba_unmultiplied(160, 30, 30, 220),
        );
        painter.text(
            badge_rect.center(),
            egui::Align2::CENTER_CENTER,
            format!("CLAMPED (Peak: {})", format_compact_value(row.max_peak)),
            FontId::monospace(9.5),
            Color32::from_rgb(255, 230, 230),
        );
    }

    // Min / max labels
    painter.text(
        pos2(row_rect.right() + 69.0, row_rect.top() + 4.0),
        egui::Align2::RIGHT_TOP,
        format_compact_value(plot_max),
        FontId::monospace(12.),
        ink.label,
    );
    painter.text(
        pos2(row_rect.right() + 69.0, row_rect.bottom() - 4.0),
        egui::Align2::RIGHT_BOTTOM,
        format_compact_value(plot_min),
        FontId::monospace(12.),
        ink.label,
    );

    let project = |i: usize, v| pos2(x_to_screen(i as f64), y_to_screen(v));
    let comparison = |values: &[f64], width: f32, alpha: u8| {
        let stroke = Stroke::new(width, row.color.gamma_multiply_u8(alpha));
        draw_trace(painter, viewport, values, &project, stroke, |_, _| {});
    };
    if let Some(ghost) = row.ghost_values {
        comparison(ghost, 1.2, 75);
    }
    for (index, trace) in row.family_traces.iter().enumerate() {
        let alpha = 35 + (index * 45 / row.family_traces.len()) as u8;
        comparison(trace, 1., alpha);
    }

    let span = visible_indices(values.len(), viewport.x_min, viewport.x_max).len();
    let dots = (viewport.show_sample_dots || span <= 75) && span <= 300;
    let stem_zero = zero_y.clamp(row_rect.top(), row_rect.bottom());
    let mut clipped = Vec::new();
    draw_trace(
        painter,
        viewport,
        values,
        &project,
        Stroke::new(1.8, row.color),
        |pt, val| {
            if dots {
                if viewport.show_sample_dots && span <= 140 {
                    painter.line_segment(
                        [pos2(pt.x, stem_zero), pt],
                        Stroke::new(1., row.color.gamma_multiply_u8(65)),
                    );
                }
                painter.circle_filled(pt, 2.6, row.color);
            }
            if row.clamp_threshold.is_some_and(|th| val.abs() >= th - 1e-4) {
                clipped.push(pt);
            }
        },
    );
    for pt in clipped {
        painter.circle_filled(pt, 2.5, ink.alert);
    }

    // Draggable initial condition handle at n = 0
    let x0 = x_to_screen(0.0);
    if x0 >= row_rect.left() - 8.0 && x0 <= row_rect.right() + 8.0 && values[0].is_finite() {
        let y0 = y_to_screen(values[0]);
        let handle_pos = pos2(x0, y0);
        painter.circle_stroke(handle_pos, 5.5, Stroke::new(1.2_f32, ink.selected));
        painter.circle_filled(handle_pos, 3.5, ink.start);
    }
}

fn render_overlay_rows(
    painter: &Painter,
    rect: Rect,
    rows: &[WaveformRowInfo],
    viewport: &WaveformViewport,
    x_to_screen: &impl Fn(f64) -> f32,
) {
    let ink = super::PlotStyle::new(&painter.ctx().global_style().visuals);
    let mut global_min = f64::INFINITY;
    let mut global_max = f64::NEG_INFINITY;
    for row in rows {
        let (r_min, r_max) = get_row_bounds(
            row.values,
            viewport.x_min,
            viewport.x_max,
            row.clamp_threshold,
        );
        global_min = global_min.min(r_min);
        global_max = global_max.max(r_max);
    }
    if !global_min.is_finite() || !global_max.is_finite() {
        global_min = -1.0;
        global_max = 1.0;
    }

    let y_to_screen = |val: f64| -> f32 {
        let norm = ((val - global_min) / (global_max - global_min).max(1e-6)).clamp(0.0, 1.0);
        rect.bottom() - (norm as f32) * rect.height()
    };

    let zero_y = y_to_screen(0.0);
    if zero_y >= rect.top() && zero_y <= rect.bottom() {
        painter.line_segment(
            [pos2(rect.left(), zero_y), pos2(rect.right(), zero_y)],
            Stroke::new(1.0_f32, ink.grid),
        );
    }

    painter.text(
        pos2(rect.right() - 6.0, rect.top() + 4.0),
        egui::Align2::RIGHT_TOP,
        format_compact_value(global_max),
        FontId::monospace(12.),
        ink.label,
    );
    painter.text(
        pos2(rect.right() - 6.0, rect.bottom() - 4.0),
        egui::Align2::RIGHT_BOTTOM,
        format_compact_value(global_min),
        FontId::monospace(12.),
        ink.label,
    );

    for (r_idx, row) in rows.iter().enumerate() {
        // Legend badge at top left
        painter.text(
            pos2(rect.left() + 10.0 + (r_idx as f32) * 56.0, rect.top() + 6.0),
            egui::Align2::LEFT_TOP,
            &row.name,
            FontId::proportional(13.0),
            row.color,
        );

        let project = |i: usize, v: f64| {
            let y = row.clamp_threshold.map_or(v, |th| v.clamp(-th, th));
            pos2(x_to_screen(i as f64), y_to_screen(y))
        };
        let span = visible_indices(row.values.len(), viewport.x_min, viewport.x_max).len();
        let dots = (viewport.show_sample_dots || span <= 75) && span <= 300;
        draw_trace(
            painter,
            viewport,
            row.values,
            &project,
            Stroke::new(1.8, row.color),
            |pt, _| {
                if dots {
                    painter.circle_filled(pt, 2.5, row.color);
                }
            },
        );
    }
}

fn draw_cursor_readout(
    painter: &Painter,
    canvas_rect: Rect,
    cursor_x: f32,
    cursor_y: f32,
    step: usize,
    rows: &[WaveformRowInfo],
) {
    let ink = super::PlotStyle::new(&painter.ctx().global_style().visuals);
    let has_any_ghost = rows.iter().any(|r| r.ghost_values.is_some());
    let box_width = if has_any_ghost { 170.0 } else { 120.0 };
    let box_height = 20.0 + (rows.len() as f32) * 16.0;

    let mut box_x = cursor_x + 12.0;
    if box_x + box_width > canvas_rect.right() {
        box_x = cursor_x - box_width - 12.0;
    }
    let box_y = cursor_y.clamp(
        canvas_rect.top() + 10.0,
        (canvas_rect.bottom() - box_height - 10.0).max(canvas_rect.top() + 10.0),
    );

    let readout_rect = Rect::from_min_size(pos2(box_x, box_y), vec2(box_width, box_height));

    painter.rect_filled(readout_rect, 6.0_f32, ink.bg);
    painter.rect_stroke(
        readout_rect,
        6.0_f32,
        Stroke::new(1.0_f32, ink.axis),
        egui::StrokeKind::Outside,
    );

    // Title: n
    painter.text(
        pos2(box_x + 8.0, box_y + 6.0),
        egui::Align2::LEFT_TOP,
        format!("n = {step}"),
        FontId::monospace(11.0),
        ink.text,
    );

    for (i, row) in rows.iter().enumerate() {
        if let Some(&val) = row.values.get(step) {
            let is_pt_clamped = if let Some(th) = row.clamp_threshold {
                val.abs() >= th - 1e-4
            } else {
                false
            };

            let label = if is_pt_clamped {
                format!("{}: {} [CLAMPED]", row.name, format_compact_value(val))
            } else if let Some(ghost) = row.ghost_values.and_then(|g| g.get(step)) {
                format!(
                    "{}: {} (ghost {})",
                    row.name,
                    format_compact_value(val),
                    format_compact_value(*ghost)
                )
            } else {
                format!("{}: {}", row.name, format_compact_value(val))
            };

            let color = if is_pt_clamped { ink.alert } else { row.color };

            painter.text(
                pos2(box_x + 8.0, box_y + 22.0 + (i as f32) * 15.0),
                egui::Align2::LEFT_TOP,
                label,
                FontId::monospace(12.),
                color,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{finite_runs, visible_indices, WheelZoom};
    #[test]
    fn visible_samples_keep_their_time_across_gaps() {
        let values = [
            0.,
            1.,
            2.,
            f64::NAN,
            f64::INFINITY,
            5.,
            f64::NEG_INFINITY,
            7.,
            8.,
            9.,
        ];
        let span = visible_indices(values.len(), 1.1, 8.7);
        let runs: Vec<_> = finite_runs(&values, span).collect();
        assert_eq!(
            runs,
            [(1, &values[1..3]), (5, &values[5..6]), (7, &values[7..9])]
        );
        assert!(visible_indices(1, 5., 3.).is_empty());
        assert!(finite_runs(&values, 3..5).next().is_none());
    }

    #[test]
    fn rapid_wheel_motion_accelerates_and_resets_after_pause_or_reversal() {
        let mut zoom = WheelZoom::default();
        let single = zoom.scale(80., 0.);
        let next = zoom.scale(80., 0.05);
        let rapid = zoom.scale(80., 0.10);
        assert!(single > 0.9 && single < 0.94);
        assert!(rapid < next && next < single);
        assert!((zoom.scale(-80., 0.15) * single - 1.).abs() < 1e-12);
        assert_eq!(zoom.scale(80., 0.2), single);
        zoom.scale(80., 0.25);
        assert_eq!(zoom.scale(80., 0.7), single);
    }

    #[test]
    fn smoothed_notch_stays_precise_and_fast_zoom_is_bounded() {
        let mut zoom = WheelZoom::default();
        let split: f64 = (0..8).map(|i| zoom.scale(10., i as f64 / 120.)).product();
        assert!((split - WheelZoom::default().scale(80., 0.)).abs() < 1e-12);
        assert!(zoom.scale(10000., 0.1) >= (-1.0f64).exp());
    }
}
