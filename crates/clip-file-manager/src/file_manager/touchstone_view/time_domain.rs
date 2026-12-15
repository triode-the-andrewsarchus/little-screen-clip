use super::{Band, Capture, Trace, read_job};
use crate::file_manager::read_job::KeyedJob;
use crate::{
    file_manager::{
        preview_copy::Copies,
        scope_view::plot,
        signal_view::{
            frequency_plot::{amplitude_ticks, choose_window},
            take_query_result, timeline,
        },
    },
    ui_appearance::WorkbenchColors,
};
use egui::{Color32, Context, PointerButton, Rect, Sense, Stroke, Ui, vec2};
use little_clip_core::engineering::{
    analysis::SpectrumWindow,
    touchstone::{GateMode, ImpulseResponse, Index, TracePoint},
    waveforms::{Peak, display_value},
};
use little_clip_core::jobs::task::AsyncSlot;
use std::{ops::Range, sync::Arc, time::Duration};

pub(super) const GATE_COLOR: Color32 = Color32::from_rgb(231, 168, 88);
const LIGHT_SPEED_METERS_PER_SECOND: f64 = 299_792_458.0;
type GateResponse = Arc<Vec<TracePoint>>;

pub(super) struct SweepInput<'a> {
    pub trace: Trace,
    pub viewport: Band,
    pub full: Band,
    pub capture: &'a Arc<Capture>,
    pub index: Option<&'a Arc<Index>>,
}

pub(super) struct TimeDomain {
    band: Option<Band>,
    window: SpectrumWindow,
    result: Option<(Sweep, Result<Arc<Response>, String>)>,
    read: KeyedJob<Sweep, Arc<Response>>,
    view: Option<Range<f64>>,
    anchor: Option<f64>,
    draft: Option<Range<f64>>,
    show_distance: bool,
    velocity_factor: f64,
    echo: Option<usize>,
    gate: Option<Range<f64>>,
    gate_mode: GateMode,
    gate_read: KeyedJob<Gate, GateResponse>,
    gated: Option<(Gate, Result<GateResponse, String>)>,
}

#[derive(Clone, PartialEq)]
struct Gate {
    range: Range<f64>,
    mode: GateMode,
}

#[derive(Clone, PartialEq)]
struct Sweep {
    trace: Trace,
    band: Band,
    window: SpectrumWindow,
}

struct Response {
    impulse: ImpulseResponse,
    magnitudes: Vec<f32>,
    bounds: Peak,
}

impl Default for TimeDomain {
    fn default() -> Self {
        Self {
            band: None,
            window: SpectrumWindow::Rectangular,
            result: None,
            read: None,
            view: None,
            anchor: None,
            draft: None,
            show_distance: false,
            velocity_factor: 1.0,
            echo: None,
            gate: None,
            gate_mode: GateMode::Keep,
            gate_read: None,
            gated: None,
        }
    }
}

impl TimeDomain {
    pub(super) fn gated(&self) -> Option<&[TracePoint]> {
        self.gated_points().map(|points| points.as_slice())
    }

    pub(super) fn gated_points(&self) -> Option<&Arc<Vec<TracePoint>>> {
        let (gate, result) = self.gated.as_ref()?;
        (self.gate.as_ref() == Some(&gate.range) && self.gate_mode == gate.mode)
            .then(|| result.as_ref().ok())
            .flatten()
    }

    pub(super) fn invalidate(&mut self) {
        self.suspend();
        self.result = None;
        self.view = None;
        self.echo = None;
        self.gate = None;
        self.gated = None;
    }

    pub(super) fn suspend(&mut self) {
        self.read = None;
        self.gate_read = None;
        self.anchor = None;
        self.draft = None;
    }

    pub(super) fn pending(&self) -> bool {
        self.read.is_some() || self.gate_read.is_some()
    }

    pub(super) fn content(
        &mut self,
        ui: &mut Ui,
        input: SweepInput<'_>,
        colors: WorkbenchColors,
        copies: &mut Copies,
    ) {
        let SweepInput {
            trace,
            viewport,
            full,
            capture,
            index,
        } = input;
        let reflection = trace[0] == trace[1];
        self.controls(ui, viewport, copies, reflection);
        let Some(index) = index else {
            ui.weak("Indexing the measurement sweep…");
            return;
        };
        let key = Sweep {
            trace,
            band: self.band.unwrap_or(full),
            window: self.window,
        };
        self.update(ui.ctx(), &key, capture, index);
        let Some((_, result)) = self.result.as_ref().filter(|(ready, _)| ready == &key) else {
            ui.weak("Transforming the measured band…");
            return;
        };
        let response = match result {
            Ok(response) => response.clone(),
            Err(error) => {
                ui.colored_label(ui.visuals().error_fg_color, error);
                return;
            }
        };
        self.plot(ui, &response, colors, reflection && self.show_distance);
        self.update_gate(ui.ctx(), &response);
    }

    fn controls(&mut self, ui: &mut Ui, viewport: Band, copies: &mut Copies, reflection: bool) {
        ui.separator();
        ui.scope(|ui| {
            let spacing = ui.spacing_mut();
            spacing.interact_size.y = 24.0;
            spacing.item_spacing = vec2(4.0, 4.0);
            ui.horizontal_wrapped(|ui| {
                ui.strong("Band-pass impulse");
                choose_window(ui, &mut self.window);
                if ui
                    .add(
                        clip_ui::buttons::ButtonRole::Secondary
                            .for_ui(ui, "Use visible band")
                            .small(),
                    )
                    .clicked()
                {
                    self.band = Some(viewport);
                }
                if ui
                    .add(
                        clip_ui::buttons::ButtonRole::Secondary
                            .for_ui(ui, "Whole sweep")
                            .small(),
                    )
                    .clicked()
                {
                    self.band = None;
                }
                if ui
                    .add(
                        clip_ui::buttons::ButtonRole::Secondary
                            .for_ui(ui, "Fit delay")
                            .small(),
                    )
                    .clicked()
                {
                    self.view = None;
                }
                ui.weak("Gate");
                for (mode, label) in [(GateMode::Keep, "Keep"), (GateMode::Reject, "Reject")] {
                    let button = clip_ui::buttons::selection_button(
                        None,
                        label,
                        self.gate_mode == mode,
                        clip_ui::ui_appearance::palette_for_ui(ui),
                    )
                    .small()
                    .min_size(egui::Vec2::ZERO);
                    if ui
                        .add_enabled(self.gate.is_some(), button)
                        .on_hover_text(format!("{label} the selected delay interval"))
                        .clicked()
                    {
                        self.gate_mode = mode;
                    }
                }
                if ui
                    .add_enabled(self.gate.is_some(), egui::Button::new("Clear gate").small())
                    .clicked()
                {
                    self.gate = None;
                    ui.ctx().request_repaint();
                }
                if ui
                    .add_enabled(
                        self.gated().is_some() && !copies.busy(),
                        egui::Button::new("Copy gated CSV").small(),
                    )
                    .clicked()
                    && let Some((_, Ok(points))) = &self.gated
                {
                    let points = points.clone();
                    copies.start(ui.ctx(), move |_| copy_trace(&points));
                }
                if reflection {
                    self.distance_controls(ui);
                }
            });
        });
    }

    fn distance_controls(&mut self, ui: &mut Ui) {
        clip_ui::buttons::toggle(ui, &mut self.show_distance, "Reflection distance")
            .on_hover_text("Show the one-way distance from the calibration plane");
        if self.show_distance {
            ui.weak("Cable velocity factor");
            ui.add(
                egui::DragValue::new(&mut self.velocity_factor)
                    .range(0.001..=1.0)
                    .speed(0.001)
                    .fixed_decimals(3),
            )
            .on_hover_text("Propagation speed divided by the speed of light");
        }
    }

    fn update(&mut self, ctx: &Context, key: &Sweep, capture: &Arc<Capture>, index: &Arc<Index>) {
        if let Some(result) = take_query_result(&mut self.read) {
            self.result = Some(result);
        }
        if self.result.as_ref().is_some_and(|(ready, _)| ready == key)
            || self
                .read
                .as_ref()
                .is_some_and(|AsyncSlot { key: loading, .. }| loading == key)
        {
            return;
        }
        self.gate = None;
        self.gated = None;
        self.gate_read = None;
        self.view = None;
        self.echo = None;
        let requested = key.clone();
        let capture = capture.clone();
        let index = index.clone();
        self.read = Some(AsyncSlot::new(
            key.clone(),
            read_job(ctx, Duration::from_secs(20), move |cancel| {
                let input =
                    capture.exact_band(&index, requested.band, requested.trace, 0, cancel)?;
                let impulse = ImpulseResponse::from_trace(&input, requested.window)
                    .map_err(|err| err.to_string())?;
                Ok(Arc::new(Response::new(impulse)))
            }),
        ));
    }

    fn update_gate(&mut self, ctx: &Context, response: &Arc<Response>) {
        if let Some(result) = take_query_result(&mut self.gate_read) {
            self.gated = Some(result);
            ctx.request_repaint();
        }
        let Some(range) = self.gate.clone() else {
            self.gate_read = None;
            self.gated = None;
            return;
        };
        let key = Gate {
            range,
            mode: self.gate_mode,
        };
        if self.gated.as_ref().is_some_and(|(ready, _)| ready == &key)
            || self
                .gate_read
                .as_ref()
                .is_some_and(|AsyncSlot { key: loading, .. }| loading == &key)
        {
            return;
        }
        let response = response.clone();
        let requested = key.clone();
        self.gate_read = Some(AsyncSlot::new(
            key,
            read_job(ctx, Duration::from_secs(10), move |_| {
                response
                    .impulse
                    .apply_gate(requested.range, requested.mode)
                    .map(Arc::new)
                    .map_err(|err| err.to_string())
            }),
        ));
    }

    fn plot(&mut self, ui: &mut Ui, response: &Response, colors: WorkbenchColors, distance: bool) {
        let min_height = if distance { 76.0 } else { 88.0 };
        let height =
            (ui.available_height() - ui.spacing().interact_size.y - ui.spacing().item_spacing.y)
                .max(min_height);
        let (area, hit) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
        let rect = Rect::from_min_max(area.min + vec2(64.0, 2.0), area.max - vec2(9.0, 19.0));
        let start = response.impulse.start_seconds();
        let step = response.impulse.step_seconds();
        let domain = start..start + response.magnitudes.len() as f64 * step;
        let mut span = self.view.clone().unwrap_or_else(|| domain.clone());
        if let Some(next) = timeline::navigate(rect, &hit, &span, &domain, step, false) {
            span = next;
            self.view = Some(span.clone());
        }
        self.brush(ui, rect, &hit, &span);
        let painter = ui.painter_at(area);
        painter.rect_filled(rect, 3.0, colors.recessed);
        plot::axes(&painter, rect, &span, colors.text_muted);
        amplitude_ticks(&painter, rect, response.bounds, "|h|", colors.text_muted);
        let clipped = painter.with_clip_rect(rect);
        if let Some(gate) = self.draft.as_ref().or(self.gate.as_ref()) {
            plot::highlight(
                &clipped,
                rect,
                &span,
                gate.clone(),
                GATE_COLOR.gamma_multiply(0.25),
            );
        }
        plot::draw_raw(
            &clipped,
            rect,
            &span,
            plot::SampleSeries {
                start,
                step,
                values: &response.magnitudes,
            },
            response.bounds,
            colors.accent,
        );
        let hovered = hit
            .hover_pos()
            .filter(|pointer| rect.contains(*pointer))
            .map(|pointer| {
                let time = plot::at(rect, &span, pointer.x);
                ((time - start) / step)
                    .round()
                    .clamp(0.0, response.magnitudes.len().saturating_sub(1) as f64)
                    as usize
            });
        let marker = |row, color, width| {
            let x = plot::x_at(rect, &span, response.delay(row));
            clipped.vline(x, rect.y_range(), Stroke::new(width, color));
        };
        if let Some(row) = hovered {
            marker(row, colors.text_primary, 1.1);
        }
        if distance {
            if hit.clicked()
                && let Some(row) = hovered.filter(|&row| response.delay(row) >= 0.0)
            {
                self.echo = (self.echo != Some(row)).then_some(row);
            }
            if let Some(row) = self.echo {
                marker(row, colors.success, 1.8);
            }
        }
        ui.scope(|ui| {
            ui.spacing_mut().interact_size.y = 20.0;
            self.readout(ui, response, hovered, distance.then_some(colors.success));
        });
        hit.on_hover_text(
            "Drag to select a delay interval · Right-click to clear · Scroll to zoom",
        );
    }

    fn echo_readout(&self, ui: &mut Ui, response: &Response, color: Color32) {
        if let Some(text) = self.echo_text(response) {
            ui.colored_label(color, text).on_hover_text(
                "Distance from the calibration plane. Click the marked sample to clear it.",
            );
        } else {
            ui.weak("Click a nonnegative delay to mark a reflection");
        }
    }

    fn echo_text(&self, response: &Response) -> Option<String> {
        let row = self.echo?;
        let delay = response.delay(row);
        let distance = delay * self.velocity_factor * LIGHT_SPEED_METERS_PER_SECOND / 2.0;
        Some(format!(
            "Echo {} · |h| {:.5} · One-way distance {}",
            display_value(delay, "s"),
            response.magnitudes[row],
            display_value(distance, "m")
        ))
    }

    fn brush(&mut self, ui: &Ui, rect: Rect, hit: &egui::Response, span: &Range<f64>) {
        if hit.secondary_clicked() {
            self.gate = None;
            self.draft = None;
            self.anchor = None;
            ui.ctx().request_repaint();
        }
        if hit.drag_started_by(PointerButton::Primary) {
            self.draft = None;
            self.anchor = ui
                .input(|input| input.pointer.press_origin())
                .filter(|point| rect.contains(*point))
                .map(|point| plot::at(rect, span, point.x));
        }
        if let Some(anchor) = self.anchor
            && let Some(pointer) = hit.interact_pointer_pos()
        {
            let time = plot::at(rect, span, pointer.x);
            self.draft = Some(anchor.min(time)..anchor.max(time));
        }
        if hit.drag_stopped_by(PointerButton::Primary) {
            self.anchor = None;
            self.gate = self.draft.take().filter(|range| !range.is_empty());
        }
    }

    fn readout(
        &self,
        ui: &mut Ui,
        response: &Response,
        hovered: Option<usize>,
        echo_ink: Option<Color32>,
    ) {
        ui.horizontal_wrapped(|ui| {
            let dt = response.impulse.step_seconds();
            if let Some(row) = hovered {
                ui.monospace(format!(
                    "{} · |h| {:.5}",
                    display_value(response.delay(row), "s"),
                    response.magnitudes[row]
                ));
            } else if let Some(gate) = &self.gate {
                ui.monospace(format!(
                    "{} {} to {}",
                    match self.gate_mode {
                        GateMode::Keep => "Keep",
                        GateMode::Reject => "Reject",
                    },
                    display_value(gate.start, "s"),
                    display_value(gate.end, "s")
                ));
            } else {
                let [low, high] = response.impulse.band_hz();
                ui.weak(format!(
                    "{} to {} · Δt {}",
                    display_value(low, "Hz"),
                    display_value(high, "Hz"),
                    display_value(dt, "s")
                ));
            }
            if response.impulse.interpolated() {
                ui.weak("Uniform frequency grid interpolated");
            }
            if self.gated().is_some() {
                ui.colored_label(
                    clip_ui::ui_ext::trace_ink(ui.visuals().panel_fill, GATE_COLOR),
                    "Gated frequency trace",
                );
            }
            if let Some(color) = echo_ink {
                self.echo_readout(ui, response, color);
            }
            if let Some((gate, Err(error))) = &self.gated
                && self.gate.as_ref() == Some(&gate.range)
                && self.gate_mode == gate.mode
            {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
        });
    }
}

impl Response {
    fn new(impulse: ImpulseResponse) -> Self {
        let magnitudes = impulse
            .samples()
            .iter()
            .map(|value| value.norm() as f32)
            .collect::<Vec<_>>();
        let mut bounds = Peak::default();
        bounds.add(&magnitudes);
        Self {
            impulse,
            magnitudes,
            bounds,
        }
    }

    fn delay(&self, row: usize) -> f64 {
        (row as f64 - (self.magnitudes.len() / 2) as f64) * self.impulse.step_seconds()
    }
}

fn copy_trace(points: &[TracePoint]) -> Result<String, String> {
    use std::fmt::Write;
    let mut csv = String::from("frequency_hz,gated_real,gated_imaginary\n");
    for point in points {
        let _ = writeln!(
            csv,
            "{},{},{}",
            point.frequency_hz, point.value.re, point.value.im
        );
    }
    little_clip_core::copy_text_to_system_clipboard(&csv).map_err(|err| err.to_string())?;
    Ok(format!("Copied {} gated frequency points", points.len()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use little_clip_core::engineering::touchstone::Complex64;
    use std::f64::consts::TAU;

    #[test]
    fn selected_round_trip_echo_uses_the_entered_velocity_factor() {
        let count = 128;
        let spacing = 2.0e6;
        let delay = 5.0 / (count as f64 * spacing);
        let points: Vec<_> = (0..count)
            .map(|index| {
                let frequency_hz = 100.0e6 + index as f64 * spacing;
                TracePoint {
                    index,
                    frequency_hz,
                    value: Complex64::new(0.65, 0.0)
                        + Complex64::from_polar(0.23, -TAU * frequency_hz * delay),
                }
            })
            .collect();
        let impulse = ImpulseResponse::from_trace(&points, SpectrumWindow::Rectangular).unwrap();
        let response = Response::new(impulse);
        let mut state = TimeDomain {
            velocity_factor: 0.66,
            echo: Some(count as usize / 2 + 5),
            ..TimeDomain::default()
        };
        let readout = state.echo_text(&response).unwrap();
        assert_eq!(
            readout,
            "Echo 19.531 ns · |h| 0.23000 · One-way distance 1.932 m"
        );
        state.velocity_factor = 0.80;
        assert!(state.echo_text(&response).unwrap().ends_with("2.342 m"));
    }
}
