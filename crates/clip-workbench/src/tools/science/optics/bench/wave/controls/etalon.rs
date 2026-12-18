//! A local scan of one free spectral range at the center of the wedge.
use super::super::super::imaging::plots::{AQUA, GOLD};
use super::*;
use egui::{Color32, Sense, pos2, vec2};

pub(super) fn gap(ui: &mut Ui, e: &mut Experiment, nm: f64) {
    let period = 0.0005 * nm;
    let order = (e.delay_um / period).round();
    let resonance = order.clamp(1., (1e6 / period).floor()) * period;
    let label = ui.label(format!("Central gap · {nm:.1} nm"));
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 78.), Sense::click_and_drag());
    let response = response.labelled_by(label.id);
    let id = response.id.with("gap-origin");
    let left = ((order - 0.5) * period).clamp(0.01, 1e6 - period);
    // Hold the plotted interval fixed while dragging through a boundary.
    let start = ui.data_mut(|d| {
        if response.drag_started() {
            d.insert_temp(id, left);
        }
        if response.dragged() {
            d.get_temp::<f64>(id).unwrap_or(left)
        } else {
            left
        }
    });
    let delta = |x: f32| {
        start + period * f64::from(((x - rect.left()) / rect.width().max(1.)).clamp(0., 1.))
    };
    if (response.clicked() || response.dragged())
        && let Some(p) = response.interact_pointer_pos()
    {
        e.delay_um = delta(p.x).clamp(0.01, 1e6);
    }
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4., ui.visuals().extreme_bg_color);
    let power = |gap: f64| e.etalon_transmission(0.002 * gap, nm);
    let point = |gap: f64, value: f64| {
        pos2(
            rect.left() + rect.width() * ((gap - start) / period) as f32,
            rect.bottom() - 3. - (rect.height() - 6.) * value as f32,
        )
    };
    // Even intervals put the central resonance exactly on a sample.
    let curve = (0..=192)
        .map(|j| {
            let g = start + period * f64::from(j) / 192.;
            (g, power(g))
        })
        .collect::<Vec<_>>();
    for (reflect, color) in [(true, GOLD), (false, AQUA)] {
        let points = curve
            .iter()
            .map(|&(d, t)| point(d, if reflect { 1. - t } else { t }))
            .collect();
        let width = if reflect == e.bright_port { 2. } else { 1.1 };
        painter.add(egui::Shape::line(points, (width, color)));
    }
    let t = power(e.delay_um);
    let mark = point(e.delay_um, if e.bright_port { 1. - t } else { t });
    painter.vline(mark.x, rect.y_range(), (1., Color32::LIGHT_GRAY));
    painter.circle_filled(mark, 3., Color32::WHITE);
    response.on_hover_ui_at_pointer(|ui| {
        if let Some(p) = ui.input(|i| i.pointer.hover_pos()) {
            let d = delta(p.x);
            let t = power(d);
            ui.label(format!("{d:.6} µm · T {t:.4} · R {:.4}", 1. - t));
        }
    });
    ui.horizontal_wrapped(|ui| {
        for (reflect, label, power, color) in [(false, "T", t, AQUA), (true, "R", 1. - t, GOLD)] {
            let (marker, _) = ui.allocate_exact_size(vec2(9., 14.), Sense::hover());
            ui.painter().circle_filled(marker.center(), 3.5, color);
            ui.selectable_value(
                &mut e.bright_port,
                reflect,
                format!("{label} {:.2}%", 100. * power),
            );
        }
    });
    ui.horizontal_wrapped(|ui| {
        if ui.small_button("Snap to resonance").clicked() {
            e.delay_um = resonance;
        }
        ui.weak(format!("Δd = {period:.4} µm"));
    });
    ui.weak(format!("Drag to scan one fringe. Select T or R to change port. Values precede the analyzer. Round-trip |γ| {:.3} · Beam adjusts coherence.",e.coherence(e.opd_mm(0.,0.))));
}

#[test]
fn dragging_an_airy_fringe_moves_the_gap_and_the_reflected_port_can_be_selected() {
    use egui_kittest::{Harness, kittest::Queryable};
    let mut h = Harness::builder()
        .with_size(vec2(320., 320.))
        .build_ui_state(
            |ui, e: &mut Experiment| gap(ui, e, 500.),
            Experiment::preset(Demo::Etalon),
        );
    h.run_steps(2);
    super::super::super::drag_between(&mut h, pos2(160., 60.), pos2(232., 60.));
    assert!(
        (12.05..12.07).contains(&h.state().delay_um),
        "{}",
        h.state().delay_um
    );
    h.get_by_label("Snap to resonance").click();
    h.run_steps(3);
    assert_eq!(h.state().delay_um, 12.);
    h.get_by_label("R 0.00%").click();
    h.run_steps(2);
    assert!(h.state().bright_port);
}
