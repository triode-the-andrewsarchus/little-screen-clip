//! Voltage divider, including a removable parallel load.
use super::Scrub;
use super::{Axis, Electronics, Graph, Ui, bands, quantity, reading, room, row, unit, view, warn};
use egui::{Align2, FontId, Pos2, Rect, Sense, Stroke, TextEdit, pos2, vec2};

struct Divider {
    vin: f64,
    top: f64,
    bottom: f64,
    load: f64,
}
impl Divider {
    fn source_r(&self) -> f64 {
        self.top * self.bottom / (self.top + self.bottom)
    }
    fn at(&self, load: f64) -> f64 {
        self.vin / (1. + self.top / self.bottom + self.top / load)
    }
    fn results(&self, ui: &mut Ui, h: f32) -> Option<f64> {
        let open = self.at(f64::INFINITY);
        let out = self.at(self.load);
        let current = out / self.bottom + out / self.load;
        reading(ui, "Output voltage", unit(out, "V"));
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{:.2}% of supply", 100. * out / self.vin));
            ui.weak(format!(
                "·  {:.2}% drop from loading",
                100. * (1. - out / open)
            ));
        });
        ui.separator();
        row(ui, "Unloaded", unit(open, "V"));
        row(ui, "Output resistance", unit(self.source_r(), "Ω"));
        row(ui, "Supply current", unit(current, "A"));
        row(ui, "Load current", unit(out / self.load, "A"));
        row(ui, "R1 power", unit(current.powi(2) * self.top, "W"));
        row(ui, "R2 power", unit(out.powi(2) / self.bottom, "W"));
        ui.separator();
        ui.strong("Output vs. load resistance");
        let center = self.source_r();
        let span = if self.load.is_finite() {
            (self.load / center).log10().abs().ceil().clamp(2., 36.)
        } else {
            2.
        };
        let g = Graph::new(
            ui,
            (h - 339.).max(116.),
            Axis::decades(center, span, "Ω"),
            Axis::linear(0., open, "V"),
            Scrub::Horizontal,
        );
        g.trace(ui.visuals().hyperlink_color, |r| self.at(r));
        g.mark(self.load, out, ui.visuals().warn_fg_color);
        if let Some(load) = g.hover {
            ui.monospace(format!(
                "{}  →  {}",
                unit(load, "Ω"),
                unit(self.at(load), "V")
            ));
        } else {
            ui.weak("Drag on the graph to connect a load.");
        }
        g.drag.map(|r| r.clamp(1e-18, 1e18))
    }
}
fn edit(ui: &mut Ui, pos: Pos2, text: &mut String, label: &str, hint: &str) {
    let ink = ui.visuals().text_color();
    ui.painter().text(
        pos - vec2(0., 6.),
        Align2::LEFT_BOTTOM,
        label,
        FontId::proportional(16.),
        ink,
    );
    let rect = Rect::from_min_size(pos, vec2(138., 34.));
    ui.place(
        rect,
        TextEdit::singleline(text)
            .hint_text(hint)
            .font(egui::TextStyle::Monospace)
            .char_limit(32)
            .desired_width(rect.width())
            .align(Align2::LEFT_CENTER),
    );
}
fn schematic(ui: &mut Ui, text: &mut [String; 4], h: f32) -> Option<Divider> {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    let p = ui.painter_at(r);
    p.rect_filled(r, 8., view::plot_bg(ui));
    let x = r.left() + r.width() * 0.40;
    let load_x = r.right() - 46.;
    let top = r.top() + 54.;
    let gnd = r.bottom() - 53.;
    let tap = (top + gnd) * 0.5;
    let wire = Stroke::new(2.5, ui.visuals().text_color());
    let hot = Stroke::new(2.5, ui.visuals().hyperlink_color);
    let left = r.left() + 18.;
    let [a, b, c, d] = text;
    edit(ui, pos2(left, top - 6.), a, "Supply · V", "V");
    edit(ui, pos2(left, (top + tap) * 0.5 - 6.), b, "R1 · Ω", "Top");
    edit(
        ui,
        pos2(left, (gnd + tap) * 0.5 - 6.),
        c,
        "R2 · Ω",
        "Bottom",
    );
    edit(
        ui,
        pos2(load_x - 175., (gnd + tap) * 0.5 - 6.),
        d,
        "Load · Ω",
        "Open",
    );
    let top_r = quantity(b, "Ω");
    let bottom = quantity(c, "Ω");
    let load = quantity(d, "Ω");
    p.hline(left + 142.0..=x, top, wire);
    p.vline(x, top..=gnd, wire);
    p.hline(x..=load_x, tap, hot);
    p.circle_filled(pos2(x, top), 4., wire.color);
    p.circle_filled(pos2(x, tap), 5., hot.color);
    p.circle_filled(pos2(load_x, tap), 4., hot.color);
    let body = vec2(33., ((tap - top) * 0.62).min(150.));
    let resistor = |x, y, v| bands::vertical(ui, Rect::from_center_size(pos2(x, y), body), v);
    resistor(x, (top + tap) * 0.5, top_r);
    resistor(x, (gnd + tap) * 0.5, bottom);
    if load.is_some() {
        p.vline(load_x, tap..=gnd, wire);
        p.hline(x..=load_x, gnd, wire);
        resistor(load_x, (tap + gnd) * 0.5, load);
    }
    for (i, w) in [18., 12., 5.].into_iter().enumerate() {
        p.hline(x - w..=x + w, gnd + i as f32 * 6., wire);
    }
    p.text(
        pos2(x + 31., gnd + 9.),
        Align2::LEFT_CENTER,
        "0 V",
        FontId::monospace(15.),
        wire.color,
    );
    let divider = Divider {
        vin: quantity(a, "V")?,
        top: top_r?,
        bottom: bottom?,
        load: if d.trim().is_empty() {
            f64::INFINITY
        } else {
            load?
        },
    };
    p.text(
        pos2(x + 22., tap - 13.),
        Align2::LEFT_BOTTOM,
        format!("Out  {}", unit(divider.at(divider.load), "V")),
        FontId::monospace(18.),
        hot.color,
    );
    Some(divider)
}

impl Electronics {
    pub(super) fn divider(&mut self, ui: &mut Ui) {
        let h = room(ui);
        let columns = if ui.available_width() < 1000. { 1 } else { 2 };
        ui.columns(columns, |cols| {
            let circuit=schematic(&mut cols[0],&mut self.divider,h-57.);
            cols[0].weak("Enter Ω, k or M directly. Blank load = open circuit. Bands show nominal values when exact, without tolerance.");
            let ui=&mut cols[columns-1];
            if let Some(circuit)=circuit{
                if let Some(load)=circuit.results(ui,h){self.divider[3]=super::number(load);}
            }else{warn(ui,"Use positive values for supply and resistances. Leave the load empty to disconnect it.");}
        });
    }
}
#[test]
fn loaded_and_open_outputs() {
    let d = Divider {
        vin: 12.,
        top: 1000.,
        bottom: 1000.,
        load: 1000.,
    };
    assert_eq!(d.at(f64::INFINITY), 6.);
    assert_eq!(d.at(d.load), 4.);
    assert_eq!(d.source_r(), 500.);
}
