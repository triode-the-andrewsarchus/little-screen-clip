//! Linked representations of a saved reflection measurement.

use super::{
    capture::Band,
    plot::{self, Projection, Smith},
};
use crate::ui_appearance::WorkbenchColors;
use egui::{Align2, Color32, FontId, PointerButton, Rect, Response, Sense, Stroke, Ui, pos2, vec2};
use little_clip_core::engineering::{
    touchstone::{Complex64, TracePoint},
    waveforms::{display_axis_value, display_value},
};

pub(super) struct Sweep<'a> {
    pub points: &'a [TracePoint],
    pub reference: f64,
    pub color: Color32,
}

pub(super) struct Marker<'a> {
    pub hz: f64,
    pub value: Complex64,
    pub reference: f64,
    pub label: &'a str,
    pub color: Color32,
    pub exact: bool,
}

pub(super) type Guide<'a> = (f64, &'a str, Color32);

pub(super) struct PlotInteraction {
    pub smith_pick: Option<TracePoint>,
    pub frequency: Option<(Rect, Response)>,
}

pub(super) fn primary(projection: Projection) -> bool {
    matches!(projection, Projection::Decibels | Projection::Vswr)
}

/// Returns whether the user opened the linked layout.
pub(super) fn controls(
    ui: &mut Ui,
    enabled: &mut bool,
    projection: &mut Projection,
    available: bool,
) -> bool {
    clip_ui::buttons::choice(ui, projection, Projection::Vswr, "VSWR");
    ui.separator();
    let open = *enabled && available && primary(*projection);
    if !ui
        .add_enabled(
            available,
            clip_ui::buttons::selection_button(
                None,
                "Antenna analysis",
                open,
                clip_ui::ui_appearance::palette_for_ui(ui),
            ),
        )
        .clicked()
    {
        return false;
    }
    *enabled = !open;
    if *enabled && !primary(*projection) {
        *projection = Projection::Decibels;
    }
    *enabled
}

pub(super) fn impedance(value: Complex64, reference: f64) -> Option<Complex64> {
    let denominator = 1.0 - value;
    if denominator.norm() <= 1e-12 {
        return None;
    }
    let result = reference * (1.0 + value) / denominator;
    (result.re.is_finite() && result.im.is_finite()).then_some(result)
}

pub(super) fn frequency(hz: f64) -> String {
    display_axis_value(hz, 1.0, "Hz")
}

pub(super) fn readout(hz: f64, value: Complex64, reference: f64) -> String {
    let db = plot::decibels(value);
    let db = if db <= -160.0 {
        "≤ −160 dB".into()
    } else {
        format!("{db:.3} dB")
    };
    let vswr = Projection::Vswr.coordinate(value);
    let vswr = if vswr.is_finite() {
        format!("{vswr:.3}")
    } else {
        "—".into()
    };
    let z = impedance(value, reference).map_or_else(
        || "Z —".to_owned(),
        |z| format!("{:.3} {:+.3}j Ω", z.re, z.im),
    );
    format!("{} · {db} · VSWR {vswr} · {z}", frequency(hz))
}

pub(super) fn smith_probe(
    painter: &egui::Painter,
    chart: &Smith,
    point: TracePoint,
    reference: Option<f64>,
    color: Color32,
) {
    let Some(position) = chart.screen(point.value) else {
        return;
    };
    let units = if reference.is_some() { "Ω" } else { "Z/Z₀" };
    let z = impedance(point.value, reference.unwrap_or(1.0)).map_or_else(
        || "Z —".to_owned(),
        |z| format!("{:.3} {:+.3}j {units}", z.re, z.im),
    );
    crate::file_manager::scope_view::hover::paint_point_readout(
        painter,
        position,
        format!("{} · {z}", display_value(point.frequency_hz, "Hz")),
        color,
    );
}

pub(super) fn best_button(ui: &mut Ui, point: TracePoint) -> Response {
    let vswr = Projection::Vswr.coordinate(point.value);
    ui.add(
        clip_ui::buttons::ButtonRole::Secondary
            .for_ui(
                ui,
                format!("{} · VSWR {vswr:.3}", frequency(point.frequency_hz)),
            )
            .small(),
    )
    .on_hover_text(format!(
        "Select measured row {} at {:.6} Hz",
        point.index + 1,
        point.frequency_hz
    ))
}

pub(super) struct Window {
    pub visible: Band,
    pub selected: Option<Band>,
}

pub(super) fn companions(
    ui: &mut Ui,
    window: Window,
    height: f32,
    sweeps: &[Sweep<'_>],
    markers: &[Marker<'_>],
    guides: &[Guide<'_>],
    colors: WorkbenchColors,
) -> PlotInteraction {
    let (outer, frame) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let split = outer.left() + outer.width() * 0.33;
    let smith_rect = Rect::from_min_max(
        outer.min + vec2(0.0, 22.0),
        pos2(split - 5.0, outer.bottom() - 2.0),
    );
    let impedance_rect = Rect::from_min_max(
        pos2(split + 59.0, outer.top() + 22.0),
        outer.max - vec2(10.0, 22.0),
    );
    let painter = ui.painter_at(outer);
    for (at, title) in [
        (outer.left() + 4.0, "Smith · Z/Z₀"),
        (split + 8.0, "Impedance (Ω) · R bright, X muted"),
    ] {
        painter.text(
            pos2(at, outer.top() + 2.0),
            Align2::LEFT_TOP,
            title,
            FontId::proportional(13.0),
            colors.text_secondary,
        );
    }
    let smith_pick = smith_rect
        .is_positive()
        .then(|| {
            let hit = ui.interact(smith_rect, frame.id.with("Smith"), Sense::click_and_drag());
            smith_chart(
                &painter,
                smith_rect,
                hit,
                window.visible,
                sweeps,
                markers,
                colors,
            )
        })
        .flatten();
    let frequency = impedance_rect.is_positive().then(|| {
        let hit = ui.interact(
            impedance_rect,
            frame.id.with("Impedance"),
            Sense::click_and_drag(),
        );
        impedance_plot(
            &painter,
            impedance_rect,
            window,
            sweeps,
            markers,
            guides,
            colors,
        );
        (impedance_rect, hit)
    });
    PlotInteraction {
        smith_pick,
        frequency,
    }
}

fn smith_chart(
    painter: &egui::Painter,
    rect: Rect,
    hit: Response,
    band: Band,
    sweeps: &[Sweep<'_>],
    markers: &[Marker<'_>],
    colors: WorkbenchColors,
) -> Option<TracePoint> {
    painter.rect_filled(rect, 3.0, colors.recessed);
    let painter = painter.with_clip_rect(rect);
    let chart = Smith::interactive(rect, &hit);
    chart.grid(&painter, colors.text_muted);
    for sweep in sweeps {
        chart.trace(
            &painter,
            plot::visible(sweep.points, band, false),
            sweep.color,
        );
    }
    for marker in markers
        .iter()
        .filter(|marker| (band[0]..=band[1]).contains(&marker.hz))
    {
        chart.mark_sample(
            &painter,
            marker.value,
            marker.label,
            marker.color,
            marker.exact,
            marker.label == "A",
        );
    }
    let pointer = hit.hover_pos().filter(|pointer| rect.contains(*pointer))?;
    let (picked, sweep, _) = sweeps
        .iter()
        .filter_map(|sweep| {
            let points = plot::visible(sweep.points, band, false);
            let point = chart.nearest(pointer, points.iter().copied())?;
            let distance = chart.screen(point.value)?.distance_sq(pointer);
            Some((point, sweep, distance))
        })
        .min_by(|(_, _, a), (_, _, b)| a.total_cmp(b))?;
    smith_probe(&painter, &chart, picked, Some(sweep.reference), sweep.color);
    (hit.clicked_by(PointerButton::Primary) && !hit.double_clicked_by(PointerButton::Primary))
        .then_some(picked)
}

fn impedance_plot(
    painter: &egui::Painter,
    rect: Rect,
    Window {
        visible: band,
        selected,
    }: Window,
    sweeps: &[Sweep<'_>],
    markers: &[Marker<'_>],
    guides: &[Guide<'_>],
    colors: WorkbenchColors,
) {
    painter.rect_filled(rect, 3.0, colors.recessed);
    if let Some(selected) = selected {
        plot::highlight(painter, rect, band, selected, colors.accent);
    }
    plot::axes(painter, rect, band, colors.text_muted);
    let curves: Vec<_> = sweeps
        .iter()
        .map(|sweep| {
            let data = plot::visible(sweep.points, band, true);
            let mut parts = [
                Vec::with_capacity(data.len()),
                Vec::with_capacity(data.len()),
            ];
            for point in data {
                let z = impedance(point.value, sweep.reference);
                parts[0].push((point.frequency_hz, z.map_or(f64::NAN, |z| z.re)));
                parts[1].push((point.frequency_hz, z.map_or(f64::NAN, |z| z.im)));
            }
            (parts, sweep.color)
        })
        .collect();
    let values = impedance_range(band, &curves);
    plot::scale(painter, rect, values, |value| display_value(value, "Ω"));
    let inside = painter.with_clip_rect(rect);
    for ([r, x], color) in &curves {
        plot::paint_curve(
            &inside,
            rect,
            band,
            r.iter().copied(),
            values,
            false,
            *color,
        );
        plot::paint_curve(
            &inside,
            rect,
            band,
            x.iter().copied(),
            values,
            false,
            color.gamma_multiply(0.68),
        );
    }
    for &(hz, label, color) in guides {
        plot::marker(painter, rect, band, hz, label, color);
    }
    for marker in markers
        .iter()
        .filter(|marker| (band[0]..=band[1]).contains(&marker.hz))
    {
        let Some(z) = impedance(marker.value, marker.reference) else {
            continue;
        };
        for value in [z.re, z.im] {
            let y = plot::fraction(values, value);
            if (0.0..=1.0).contains(&y) {
                let at = pos2(
                    plot::x_at(rect, band, marker.hz),
                    rect.bottom() - y * rect.height(),
                );
                if marker.exact {
                    inside.circle_filled(at, 3.0, marker.color);
                } else {
                    inside.circle_stroke(at, 3.4, Stroke::new(1.3, marker.color));
                }
            }
        }
    }
}

type ImpedanceCurves = [Vec<(f64, f64)>; 2];

fn impedance_range(band: Band, curves: &[(ImpedanceCurves, Color32)]) -> Band {
    let [lo, hi] = curves
        .iter()
        .flat_map(|(parts, _)| parts.iter().flatten())
        .filter(|(hz, value)| (band[0]..=band[1]).contains(hz) && value.is_finite())
        .fold([0.0_f64, 0.0_f64], |[lo, hi], &(_, value)| {
            [lo.min(value), hi.max(value)]
        });
    let pad = ((hi - lo) * 0.05).max(0.1);
    [lo - pad, hi + pad]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn impedance_interaction_returns_when_the_panel_has_room_again() {
        let ctx = egui::Context::default();
        let palette =
            crate::ui_appearance::palette(little_clip_core::config::WorkbenchAppearance::Dark);
        let colors = WorkbenchColors::from_palette(&palette);
        for (width, height, expected) in [
            (80.0, 100.0, false),
            (340.0, 40.0, false),
            (340.0, 100.0, true),
        ] {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 180.0))),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                let interaction = companions(
                    ui,
                    Window {
                        visible: [1e6, 2e6],
                        selected: None,
                    },
                    height,
                    &[],
                    &[],
                    &[],
                    colors,
                );
                assert_eq!(interaction.frequency.is_some(), expected);
                if let Some((rect, response)) = interaction.frequency {
                    assert!(rect.is_positive());
                    assert!(response.rect.is_positive());
                }
            });
            output.textures_delta.clear();
        }
    }
}
