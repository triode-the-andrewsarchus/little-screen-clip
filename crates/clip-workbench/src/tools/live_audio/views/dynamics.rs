use super::*;
use compressor::Settings;
use std::f32::consts::PI;

pub(super) fn draw_knob(ui: &Ui, c: egui::Pos2, radius: f32, value: f32, color: Color32) {
    let p = ui.painter();
    let ink = ui.visuals().text_color();
    let at = |x: f32| egui::Vec2::angled(PI * (0.75 + x * 1.5));
    p.circle_filled(c, radius - 3., ui.visuals().widgets.inactive.bg_fill);
    for (end, color) in [(1., ui.visuals().weak_text_color()), (value, color)] {
        let points = (0..=48)
            .map(|i| c + at(end * i as f32 / 48.) * radius)
            .collect();
        p.add(egui::Shape::line(points, Stroke::new(2.5, color)));
    }
    p.line_segment([c, c + at(value) * (radius - 5.)], (2.5, ink));
}

pub(super) fn can_pluck(ctx: &egui::Context) -> bool {
    !egui::Popup::is_any_open(ctx)
        || [
            "Compressor",
            "Amp & pedal",
            "Tone circuit",
            "Volume circuit",
        ]
        .iter()
        .any(|title| egui::Popup::is_id_open(ctx, egui::Id::unique(("instrument controls", title))))
}

pub(super) fn popover(
    button: &egui::Response,
    title: &str,
    width: f32,
    body: impl FnOnce(&mut Ui),
) {
    egui::Popup::from_toggle_button_response(button)
        .id(egui::Id::unique(("instrument controls", title)))
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .width(width)
        .show(|ui| {
            ui.set_width(width);
            ui.spacing_mut().interact_size.y = 25.;
            ui.spacing_mut().button_padding.y = 2.;
            ui.spacing_mut().item_spacing.y = 5.;
            ui.strong(title);
            ui.separator();
            body(ui);
        });
}

fn slider(ui: &mut Ui, label: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>, unit: &str) {
    ui.horizontal(|ui| {
        let name = ui.add_sized(
            [83., 23.],
            egui::Label::new(label).halign(egui::Align::LEFT),
        );
        ui.spacing_mut().slider_width = 135.;
        ui.add(
            egui::Slider::new(v, range)
                .logarithmic(unit == " ms")
                .suffix(unit)
                .max_decimals(1),
        )
        .labelled_by(name.id);
    });
}

pub(super) fn amp_eq(ui: &mut Ui, s: &mut Signal, active: bool) {
    let response = ui
        .add_enabled(active, egui::Button::new("EQ ▾"))
        .on_disabled_hover_text("Choose an amp or pedal first")
        .on_hover_text("Adjust drive, three-band EQ and output");
    popover(&response, "Amp & pedal", 327., |ui| {
        slider(ui, "Input", &mut s.amp_in, -24.0..=24., " dB");
        ui.separator();
        for (band, label) in s.eq.iter_mut().zip(["Low", "Mid", "High"]) {
            slider(ui, label, band, -12.0..=12., " dB");
        }
        ui.separator();
        slider(ui, "Output", &mut s.amp_out, -24.0..=24., " dB");
        if ui.button("Reset amp controls").clicked() {
            s.eq = [0.; 3];
            s.amp_in = 0.;
            s.amp_out = 0.;
        }
    });
}

pub(super) fn controls(ui: &mut Ui, c: &mut Settings) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.;
        ui.toggle_value(&mut c.enabled, "Comp")
            .on_hover_text("Compression before the amp · stereo linked");
        let (r, response) = ui.allocate_exact_size(vec2(29., 29.), Sense::click_and_drag());
        if response.dragged() {
            let delta = response.drag_delta();
            c.threshold = (c.threshold - (delta.x - delta.y) * 0.36).clamp(-54., 0.);
            c.enabled = true;
        }
        if response.double_clicked() {
            c.threshold = Settings::default().threshold;
        }
        let amount = -c.threshold / 54.;
        let color = if c.enabled {
            trace_color(ui, AQUA)
        } else {
            ui.visuals().weak_text_color()
        };
        draw_knob(ui, r.center(), 12., amount, color);
        response
            .accessible_name("Compression amount")
            .on_hover_cursor(egui::CursorIcon::ResizeVertical)
            .on_hover_text(format!(
                "Compression {:.0}% · {:.1} dBFS\nDrag up for more. Double-click to reset.",
                amount * 100.,
                c.threshold
            ));
        let settings = ui
            .button("▾")
            .accessible_name("Compressor settings")
            .on_hover_text("Compressor settings");
        popover(&settings, "Compressor", 327., |ui| settings_panel(ui, c));
    });
}

fn settings_panel(ui: &mut Ui, c: &mut Settings) {
    slider(ui, "Threshold", &mut c.threshold, -54.0..=0., " dBFS");
    slider(ui, "Ratio", &mut c.ratio, 1.0..=20., ":1");
    slider(ui, "Attack", &mut c.attack, 0.2..=100., " ms");
    slider(ui, "Release", &mut c.release, 15.0..=1500., " ms");
    ui.checkbox(&mut c.high_pass, "80 Hz high-pass on detector")
        .on_hover_text("Reduce pumping on low notes. The audio keeps its full bass response.");
    ui.separator();
    if c.auto {
        c.makeup = c.makeup_gain();
    }
    ui.checkbox(&mut c.auto, "Auto makeup");
    ui.add_enabled_ui(!c.auto, |ui| {
        slider(ui, "Makeup", &mut c.makeup, 0.0..=24., " dB")
    });
    slider(ui, "Blend", &mut c.blend, 0.0..=100., " %");
    slider(ui, "Level", &mut c.level, -24.0..=12., " dB");
    ui.separator();
    ui.horizontal(|ui| {
        ui.checkbox(&mut c.enabled, "Enabled");
        if ui.button("Reset compressor").clicked() {
            *c = Settings {
                enabled: c.enabled,
                ..Default::default()
            };
        }
    });
}
