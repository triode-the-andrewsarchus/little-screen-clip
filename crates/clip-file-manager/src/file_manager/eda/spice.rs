//! Interactive viewer panels for SPICE netlists (`.cir`, `.sp`, `.spice`),
//! SPICE/LTspice simulation waveforms (`.raw`), and LTspice plot settings (`.plt`).

use super::ViewerState;
use crate::ui_ext::PlotAxis;
use crate::{
    file_manager::engineering_plot::{self, Labels, Scale},
    ui_appearance::WorkbenchColors,
};
use egui::{Align2, Color32, FontId, Rect, Stroke, Ui, pos2, vec2};
use little_clip_core::eda::spice::{
    LtspicePlotDocument, RawAnalysisKind, SpiceNetlistDocument, SpicePreviewSample,
    SpiceRawDocument, SpiceRawPlot, TRACE_PALETTE,
};

pub(super) fn netlist_outline(source: &str) -> Vec<(usize, String)> {
    source
        .lines()
        .enumerate()
        .filter_map(|(index, line)| {
            let line = line.trim();
            let command = line.split_whitespace().next()?.to_ascii_lowercase();
            matches!(
                command.as_str(),
                ".op"
                    | ".tran"
                    | ".ac"
                    | ".dc"
                    | ".noise"
                    | ".tf"
                    | ".sens"
                    | ".step"
                    | ".meas"
                    | ".subckt"
                    | ".include"
                    | ".inc"
                    | ".lib"
                    | ".model"
                    | ".param"
                    | ".control"
            )
            .then(|| (index + 1, line.chars().take(120).collect()))
        })
        .take(1024)
        .collect()
}

pub(super) fn render_netlist_details(
    ui: &mut Ui,
    net: &SpiceNetlistDocument,
    state: &mut ViewerState,
) {
    ui.strong(&net.title);
    let mut jump = None;
    if !state.spice_outline.is_empty() {
        ui.collapsing("Deck outline", |ui| {
            egui::ScrollArea::vertical()
                .id_salt("deck-outline")
                .max_height(180.0)
                .show_rows(
                    ui,
                    ui.spacing().interact_size.y,
                    state.spice_outline.len(),
                    |ui, rows| {
                        for index in rows {
                            let (line, label) = &state.spice_outline[index];
                            if ui
                                .add(
                                    egui::Button::selectable(
                                        state.selected_line == Some(*line),
                                        label,
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(label)
                                .clicked()
                            {
                                jump = Some(*line);
                            }
                        }
                    },
                );
        });
    }
    if let Some(element) = net
        .components
        .iter()
        .find(|element| Some(element.source_line) == state.selected_line)
    {
        ui.separator();
        ui.strong(format!("{} · {}", element.name, element.kind));
        if let Some(name) = element.subcircuit_name() {
            if let Some(definition) = net
                .subcircuits
                .iter()
                .find(|definition| definition.name.eq_ignore_ascii_case(name))
            {
                if ui
                    .link(format!("Definition · {}", definition.name))
                    .clicked()
                {
                    jump = Some(definition.source_line);
                }
                for (port, node) in definition.ports.iter().zip(&element.nodes) {
                    if ui
                        .add(
                            clip_ui::buttons::ButtonRole::Secondary
                                .for_ui(ui, format!("{port} → {node}")),
                        )
                        .clicked()
                    {
                        state.spice_node = Some(node.clone());
                    }
                }
                if definition.ports.len() != element.nodes.len() {
                    ui.weak("Port count differs from the definition");
                }
            } else {
                ui.weak(format!("Definition unavailable · {name}"));
                node_buttons(ui, &element.nodes, &mut state.spice_node);
            }
        } else {
            node_buttons(ui, &element.nodes, &mut state.spice_node);
        }
        if element.inferred_nodes {
            ui.weak("Connections read from the card");
        }
    }
    ui.separator();
    ui.strong("Find connected elements");
    node_picker(ui, net, &mut state.spice_node);
    ui.add(
        egui::TextEdit::singleline(&mut state.filter_query)
            .hint_text("Element, net, model or value"),
    );
    let query = state.filter_query.trim().to_ascii_lowercase();
    let matches: Vec<_> = net
        .components
        .iter()
        .filter(|element| {
            state.spice_node.as_ref().is_none_or(|node| {
                element
                    .nodes
                    .iter()
                    .any(|candidate| candidate.eq_ignore_ascii_case(node))
            }) && (query.is_empty() || element.card.to_ascii_lowercase().contains(&query))
        })
        .collect();
    if matches.is_empty() {
        ui.weak("No matching top-level elements");
    }
    egui::ScrollArea::vertical()
        .id_salt("connected-elements")
        .max_height(280.0)
        .show_rows(
            ui,
            ui.spacing().interact_size.y,
            matches.len(),
            |ui, rows| {
                for index in rows {
                    let element = matches[index];
                    if ui
                        .add(
                            egui::Button::selectable(
                                state.selected_line == Some(element.source_line),
                                &element.name,
                            )
                            .truncate(),
                        )
                        .on_hover_text(&element.card)
                        .clicked()
                    {
                        jump = Some(element.source_line);
                    }
                }
            },
        );
    if net.components.len() < net.component_count {
        ui.weak(format!(
            "{} of {} top-level cards retained",
            net.components.len(),
            net.component_count
        ));
    }
    if let Some(line) = jump {
        state.select_line(line);
    }
}

fn node_buttons(ui: &mut Ui, nodes: &[String], selected: &mut Option<String>) {
    ui.horizontal_wrapped(|ui| {
        for node in nodes {
            if ui
                .add(clip_ui::buttons::ButtonRole::Secondary.for_ui(ui, node))
                .clicked()
            {
                *selected = Some(node.clone());
            }
        }
    });
}

pub(super) fn source_search(ui: &mut Ui, source: &str, state: &mut ViewerState) {
    ui.horizontal(|ui| {
        ui.label("Source");
        let search = ui.add(
            egui::TextEdit::singleline(&mut state.spice_find)
                .hint_text("Find in deck")
                .desired_width(160.0),
        );
        if search.changed() {
            state.spice_find_missed = false;
        }
        let query = state.spice_find.trim().to_ascii_lowercase();
        let enabled = !query.is_empty();
        let next = ui
            .add_enabled(enabled, egui::Button::new("Find next"))
            .clicked()
            || (enabled
                && search.lost_focus()
                && ui.input(|input| input.key_pressed(egui::Key::Enter)));
        if next {
            let start = state
                .selected_line
                .unwrap_or(0)
                .min(state.source_lines.len());
            let found = (start..state.source_lines.len())
                .chain(0..start)
                .find(|&index| {
                    source[state.source_lines[index].clone()]
                        .to_ascii_lowercase()
                        .contains(&query)
                });
            state.spice_find_missed = found.is_none();
            if let Some(index) = found {
                state.select_line(index + 1);
            }
        }
        if state.spice_find_missed {
            ui.weak("No matching source lines");
        }
    });
    ui.separator();
}

fn node_picker(ui: &mut Ui, net: &SpiceNetlistDocument, selected: &mut Option<String>) {
    egui::ComboBox::new("spice_netlist_node", "Node")
        .selected_text(selected.as_deref().unwrap_or("All nodes"))
        .show_ui(ui, |ui| {
            ui.selectable_value(selected, None, "All nodes");
            let height = ui.spacing().interact_size.y;
            egui::ScrollArea::vertical().max_height(240.0).show_rows(
                ui,
                height,
                net.nodes.len(),
                |ui, range| {
                    for index in range {
                        let node = &net.nodes[index];
                        if ui
                            .selectable_label(selected.as_ref() == Some(node), node)
                            .clicked()
                        {
                            *selected = Some(node.clone());
                            ui.close();
                        }
                    }
                },
            );
        });
}

pub(super) fn render_raw_details(ui: &mut Ui, raw: &SpiceRawDocument, state: &mut ViewerState) {
    if raw.plots.len() > 1 {
        ui.strong("Simulation Plots");
        for (idx, p) in raw.plots.iter().enumerate() {
            let selected = state.selected_plot == idx;
            let label = format!("#{} {} ({})", idx + 1, p.kind.label(), p.plot_name);
            if ui.selectable_label(selected, label).clicked() && !selected {
                state.selected_plot = idx;
                state.hidden_traces.clear();
            }
        }
        ui.separator();
    }

    let Some(plot) = raw.plots.get(state.selected_plot).or_else(|| raw.primary()) else {
        clip_ui::ui_ext::empty_state(
            ui,
            crate::icons::Icon::Info,
            "No plots found in .raw file.",
            None,
            clip_ui::ui_appearance::palette_for_ui(ui),
        );
        return;
    };

    ui.strong(&plot.title);
    ui.label(format!("Analysis: {}", plot.kind.label()));
    if !plot.plot_name.is_empty() {
        ui.add(egui::Label::new(&plot.plot_name).wrap());
    }
    if plot.x_name.is_empty() {
        ui.label(format!("{} signals", plot.total_vars));
    } else {
        ui.label(format!(
            "Points: {} · Vars: {} · Axis: {}",
            plot.total_points, plot.total_vars, plot.x_name
        ));
    }
    if plot.is_complex {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut state.show_phase, false, "Magnitude (dB)");
            ui.selectable_value(&mut state.show_phase, true, "Phase (deg)");
        });
    }

    ui.separator();
    ui.strong(format!("Traces ({})", plot.traces.len()));
    for (idx, trace) in plot.traces.iter().enumerate() {
        let [r, g, b] = TRACE_PALETTE[idx % TRACE_PALETTE.len()];
        let mut visible = !state.hidden_traces.contains(&idx);
        let summary = if plot.kind == RawAnalysisKind::DcOperatingPoint {
            let val = trace.samples().first().map_or(0.0, |s| s.value);
            format!("{} = {}", trace.name, fmt_num(val))
        } else {
            format!(
                "{} [{}..{}]",
                trace.name,
                fmt_num(trace.min),
                fmt_num(trace.max)
            )
        };
        ui.horizontal(|ui| {
            let (swatch, _) = ui.allocate_exact_size(vec2(10.0, 10.0), egui::Sense::hover());
            ui.painter()
                .rect_filled(swatch, 2.0, Color32::from_rgb(r, g, b));
            if ui.checkbox(&mut visible, summary).changed() {
                if visible {
                    state.hidden_traces.remove(&idx);
                } else {
                    state.hidden_traces.insert(idx);
                }
            }
        });
    }
}

pub(super) fn apply_trace_names(
    settings: &LtspicePlotDocument,
    raw: &SpiceRawDocument,
    state: &mut ViewerState,
) -> String {
    for section in &settings.sections {
        let analysis = section.analysis.to_ascii_lowercase();
        let kind = match analysis.as_str() {
            "transient analysis" => RawAnalysisKind::Transient,
            "ac analysis" => RawAnalysisKind::AcSweep,
            "dc sweep" | "dc transfer characteristic" => RawAnalysisKind::DcSweep,
            "dc operating point" => RawAnalysisKind::DcOperatingPoint,
            "noise analysis" => RawAnalysisKind::Noise,
            _ => continue,
        };
        let names: std::collections::BTreeSet<_> = section
            .panes
            .iter()
            .flat_map(|pane| &pane.traces)
            .map(|name| name.to_ascii_lowercase())
            .collect();
        for (index, plot) in raw
            .plots
            .iter()
            .enumerate()
            .filter(|(_, plot)| plot.kind == kind)
        {
            let mut matched = std::collections::BTreeSet::new();
            let hidden = plot
                .traces
                .iter()
                .enumerate()
                .filter_map(|(index, trace)| {
                    let name = trace.name.to_ascii_lowercase();
                    if names.contains(&name) {
                        matched.insert(name);
                        None
                    } else {
                        Some(index)
                    }
                })
                .collect();
            if !matched.is_empty() {
                state.selected_plot = index;
                state.hidden_traces = hidden;
                return format!(
                    "Matched {} of {} saved traces · View fitted to visible traces",
                    matched.len(),
                    names.len()
                );
            }
        }
    }
    "No saved trace names matched a compatible analysis · Showing the recorded traces".into()
}

pub(super) fn render_plt_details(ui: &mut Ui, plt: &LtspicePlotDocument) {
    let scale = |log| if log { "logarithmic" } else { "linear" };
    for section in &plt.sections {
        ui.strong(&section.analysis);
        for (idx, pane) in section.panes.iter().enumerate() {
            ui.label(format!(
                "Pane {} · X {} · Y {}",
                idx + 1,
                scale(pane.log_x),
                scale(pane.log_y),
            ));
            if pane.traces.is_empty() {
                ui.weak("No traces configured");
            }
            for tr in &pane.traces {
                ui.monospace(tr);
            }
        }
        ui.add_space(ui.spacing().item_spacing.y);
    }
}

pub(in crate::file_manager) fn raw_plot_rect(rect: Rect) -> Rect {
    Rect::from_min_max(rect.min + vec2(28.0, 14.0), rect.max - vec2(14.0, 28.0))
}

pub(super) fn paint_raw_center(
    ui: &mut Ui,
    rect: Rect,
    raw: &SpiceRawDocument,
    state: &ViewerState,
    colors: WorkbenchColors,
) -> String {
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    painter.rect_filled(rect, 3., colors.recessed);

    let Some(plot) = raw.plots.get(state.selected_plot).or_else(|| raw.primary()) else {
        return "Empty SPICE rawfile".into();
    };
    if plot.kind == RawAnalysisKind::DcOperatingPoint {
        paint_op_table(&painter, rect, plot, state, colors);
        return format!("{} · {} signals", plot.kind.label(), plot.traces.len());
    }

    let Some(x_range) = plot.x_range else {
        return format!("{} · No finite axis samples", plot.kind.label());
    };
    let log_x = plot.log_x();
    let [xmin, xmax] = x_range.map(|x| Scale::decades(log_x).position(x));
    let (ymin, ymax) = compute_y_bounds(plot, state);
    let plot_rect = raw_plot_rect(rect);
    if plot_rect.width() <= 4.0 || plot_rect.height() <= 4.0 {
        return "Drag to pan · scroll to zoom".into();
    }

    let drawn = Rect::from_center_size(
        plot_rect.center() + state.pan,
        plot_rect.size() * state.zoom,
    );
    let x = PlotAxis::new([xmin, xmax], [drawn.left(), drawn.right()]);
    let y = PlotAxis::new([ymin, ymax], [drawn.bottom(), drawn.top()]);
    paint_scope_grid(&painter, plot_rect, colors.border_subtle);
    paint_trace_curves(&painter, plot_rect, plot, [x, y], state, colors.recessed);

    paint_axis_labels(&painter, plot_rect, [x, y], log_x, colors);
    hover_readout(ui, &painter, plot_rect, plot, [x, y], state)
}

fn compute_y_bounds(plot: &SpiceRawPlot, state: &ViewerState) -> (f64, f64) {
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for (idx, tr) in plot.traces.iter().enumerate() {
        if state.hidden_traces.contains(&idx) {
            continue;
        }
        for sample in tr.samples() {
            let v = sample.ordinate(state.show_phase && plot.is_complex);
            if v.is_finite() {
                lo = lo.min(v);
                hi = hi.max(v);
            }
        }
    }
    if !lo.is_finite() || !hi.is_finite() {
        return (-1.0, 1.0);
    }
    if (hi - lo).abs() < 1e-9 {
        (lo - 1.0, hi + 1.0)
    } else {
        (lo, hi)
    }
}

pub(in crate::file_manager) fn paint_scope_grid(
    painter: &egui::Painter,
    rect: Rect,
    color: Color32,
) {
    let grid = Stroke::new(1., color);
    painter.rect_stroke(rect, 0.0, grid, egui::StrokeKind::Inside);
    for i in 1..4 {
        let f = i as f32 / 4.0;
        let x = rect.left() + rect.width() * f;
        let y = rect.top() + rect.height() * f;
        painter.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], grid);
        painter.line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], grid);
    }
}

fn paint_trace_curves(
    painter: &egui::Painter,
    plot_rect: Rect,
    plot: &SpiceRawPlot,
    [x, y]: [PlotAxis; 2],
    state: &ViewerState,
    surface: Color32,
) {
    let scope_painter = painter.with_clip_rect(plot_rect);
    let phase = state.show_phase && plot.is_complex;
    let log_x = plot.log_x();
    let point = |sample: &SpicePreviewSample| {
        pos2(
            x.screen_at(Scale::decades(log_x).position(sample.x)),
            y.screen_at(sample.ordinate(phase)),
        )
    };

    for (idx, tr) in plot.traces.iter().enumerate() {
        if state.hidden_traces.contains(&idx) {
            continue;
        }
        let [r, g, b] = TRACE_PALETTE[idx % TRACE_PALETTE.len()];
        let stroke = Stroke::new(
            1.7,
            clip_ui::ui_ext::trace_ink(surface, Color32::from_rgb(r, g, b)),
        );
        for run in tr
            .sweeps()
            .flat_map(|sweep| sweep.chunk_by(SpicePreviewSample::shares_run_with))
        {
            engineering_plot::runs(
                run,
                |sample| Some(point(sample)),
                |_, _| false,
                |run| engineering_plot::paint_run(&scope_painter, run, stroke, stroke.width * 0.5),
            );
        }
    }
}

pub(in crate::file_manager) fn paint_axis_labels(
    painter: &egui::Painter,
    rect: Rect,
    [x, y]: [PlotAxis; 2],
    log_x: bool,
    colors: WorkbenchColors,
) {
    let scale = Scale::decades(log_x);
    let marks = [(rect.left(), 0.0), (rect.right(), 1.0)].map(|(pixel, fraction)| {
        let value = scale.value(x.value_at(pixel));
        (pixel, fraction, format!("{value:.3e}"))
    });
    engineering_plot::x_ticks(
        painter,
        rect.bottom(),
        Labels {
            font: FontId::proportional(10.0),
            color: colors.text_secondary,
            offset: 4.0,
        },
        std::iter::empty(),
        Stroke::NONE,
        marks,
    );
    paint_ordinate_labels(painter, rect, y, colors.text_secondary);
}

pub(in crate::file_manager) fn paint_ordinate_labels(
    painter: &egui::Painter,
    rect: Rect,
    y: PlotAxis,
    color: Color32,
) {
    let font = FontId::proportional(10.0);
    painter.text(
        pos2(rect.left() + 4.0, rect.top() + 2.0),
        Align2::LEFT_TOP,
        fmt_num(y.value_at(rect.top())),
        font.clone(),
        color,
    );
    painter.text(
        pos2(rect.left() + 4.0, rect.bottom() - 2.0),
        Align2::LEFT_BOTTOM,
        fmt_num(y.value_at(rect.bottom())),
        font,
        color,
    );
}

fn fmt_num(v: f64) -> String {
    if !v.is_finite() {
        return v.to_string();
    }
    if v != 0.0 && (v.abs() >= 1e4 || v.abs() < 1e-3) {
        format!("{v:.3e}")
    } else {
        format!("{v:.4}")
    }
}

fn paint_op_table(
    painter: &egui::Painter,
    rect: Rect,
    plot: &SpiceRawPlot,
    state: &ViewerState,
    colors: WorkbenchColors,
) {
    let mut y = rect.top() + 14.0;
    for (idx, tr) in plot
        .traces
        .iter()
        .enumerate()
        .filter(|(i, _)| !state.hidden_traces.contains(i))
        .take(24)
    {
        let [r, g, b] = TRACE_PALETTE[idx % TRACE_PALETTE.len()];
        let val = tr.samples().first().map_or(0.0, |s| s.value);
        painter.text(
            pos2(rect.left() + 16.0, y),
            Align2::LEFT_TOP,
            format!("{:<24} = {} {}", tr.name, fmt_num(val), tr.unit_type),
            FontId::monospace(12.0),
            clip_ui::ui_ext::trace_ink(colors.recessed, Color32::from_rgb(r, g, b)),
        );
        y += 20.0;
        if y + 16.0 > rect.bottom() {
            break;
        }
    }
    painter.text(
        pos2(rect.left() + 16.0, rect.bottom() - 16.0),
        Align2::LEFT_BOTTOM,
        "DC Operating Point",
        FontId::proportional(11.0),
        colors.text_secondary,
    );
}

fn hover_readout(
    ui: &egui::Ui,
    painter: &egui::Painter,
    plot_rect: Rect,
    plot: &SpiceRawPlot,
    [x, y]: [PlotAxis; 2],
    state: &ViewerState,
) -> String {
    let default_hint = "Drag to pan · scroll to zoom · hover a trace for values";
    let Some(pos) = super::super::ui::preview_hovered(ui, plot_rect)
        .then(|| ui.input(|input| input.pointer.hover_pos()))
        .flatten()
    else {
        return default_hint.into();
    };
    let axis = x.value_at(pos.x);
    let log_x = plot.log_x();
    let phase = state.show_phase && plot.is_complex;
    let x_actual = Scale::decades(log_x).value(axis);
    let Some([lo, hi]) = plot.x_range else {
        return default_hint.into();
    };
    if !(lo..=hi).contains(&x_actual) {
        return default_hint.into();
    }
    let mut hits = Vec::new();
    for (index, trace) in plot.traces.iter().enumerate() {
        if state.hidden_traces.contains(&index) {
            continue;
        }
        let [r, g, b] = TRACE_PALETTE[index % TRACE_PALETTE.len()];
        let color =
            clip_ui::ui_ext::trace_ink(ui.visuals().extreme_bg_color, Color32::from_rgb(r, g, b));
        let stepped = trace.sweeps().nth(1).is_some();
        let unit = if phase {
            "°"
        } else if plot.is_complex {
            " dB"
        } else {
            match trace.unit_type.to_ascii_lowercase().as_str() {
                "voltage" => " V",
                "current" => " A",
                _ => "",
            }
        };
        if let Some((step, value, screen_y)) = trace
            .sweeps()
            .enumerate()
            .flat_map(|(step, sweep)| {
                sweep_crossings(sweep, axis, log_x, phase)
                    .map(move |value| (step, value, y.screen_at(value)))
            })
            .filter(|&(_, _, screen_y)| plot_rect.y_range().contains(screen_y))
            .min_by(|a, b| (a.2 - pos.y).abs().total_cmp(&(b.2 - pos.y).abs()))
        {
            let step = if stepped {
                format!(" · Sweep {}", step + 1)
            } else {
                String::new()
            };
            hits.push((
                screen_y,
                format!("{}  {}{unit}{step}", trace.name, fmt_num(value)),
                color,
            ));
        }
    }
    hits.sort_by(|a, b| (a.0 - pos.y).abs().total_cmp(&(b.0 - pos.y).abs()));
    super::super::scope_view::hover::paint_intersections(
        painter,
        plot_rect,
        pos.x,
        hits.into_iter().take(12),
    );
    format!("{} = {x_actual:.6e}", plot.x_name)
}

fn sweep_crossings(
    sweep: &[SpicePreviewSample],
    target: f64,
    log_x: bool,
    phase: bool,
) -> impl Iterator<Item = f64> + '_ {
    let pairs = sweep.windows(2).filter_map(move |pair| {
        let [a, b] = [pair[0], pair[1]];
        if !a.shares_run_with(&b) {
            return None;
        }
        let [x0, x1] = [a.x, b.x].map(|x| Scale::decades(log_x).position(x));
        if x0 == x1 || !(x0.min(x1)..=x0.max(x1)).contains(&target) {
            return None;
        }
        let fraction = (target - x0) / (x1 - x0);
        Some(a.ordinate(phase) * (1.0 - fraction) + b.ordinate(phase) * fraction)
    });
    let exact = sweep.iter().filter_map(move |sample| {
        (Scale::decades(log_x).position(sample.x) == target).then_some(sample.ordinate(phase))
    });
    pairs.chain(exact).filter(|value| value.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_interpolates_the_visible_line_in_log_coordinates_without_extrapolating() {
        let raw = SpiceRawDocument::parse(
            b"Title: AC test\nPlotname: AC Analysis\nFlags: complex\nNo. Variables: 2\nNo. Points: 2\nVariables:\n0 frequency frequency\n1 v(out) voltage\nValues:\n0 1,0 1,0\n1 100,0 10,0\n",
            &std::sync::atomic::AtomicBool::new(false),
        ).unwrap();
        let sweep = raw.plots[0].traces[0].sweeps().next().unwrap();
        assert!((sweep_crossings(sweep, 1.0, true, false).next().unwrap() - 10.0).abs() < 1e-9);
        assert!(sweep_crossings(sweep, 3.0, true, false).next().is_none());
    }
}
