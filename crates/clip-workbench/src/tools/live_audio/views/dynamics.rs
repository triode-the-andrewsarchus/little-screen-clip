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

fn slider(
    ui: &mut Ui,
    label: &str,
    v: &mut f32,
    default: f32,
    range: std::ops::RangeInclusive<f32>,
    unit: &str,
) -> bool {
    ui.horizontal(|ui| {
        let name = ui.add_sized(
            [83., 23.],
            egui::Label::new(label).halign(egui::Align::LEFT),
        );
        let widest = match unit {
            " dBFS" => "−88.8 dBFS",
            " ms" => "8888.8 ms",
            " dB" => "−88.8 dB",
            " %" => "888.8 %",
            _ => "88.8:1",
        };
        ui.spacing_mut().slider_width = 125.;
        value_slider(
            ui,
            widest,
            // Opening a panel must not round linked gains or create manual trims.
            v,
            default,
            |val| {
                egui::Slider::new(val, range)
                    .clamping(egui::SliderClamping::Edits)
                    .logarithmic(unit == " ms")
                    .suffix(unit)
                    .max_decimals(1)
            },
        )
        .labelled_by(name.id)
        .changed()
    })
    .inner
}

fn mini_knob(ui: &mut Ui, name: &str, position: f32, ink: Color32) -> egui::Response {
    let (r, response) = ui.allocate_exact_size(vec2(29., 29.), Sense::click_and_drag());
    draw_knob(ui, r.center(), 12., position, ink);
    response
        .accessible_name(name)
        .on_hover_cursor(egui::CursorIcon::ResizeVertical)
}

fn adjusted(response: &egui::Response, position: f32) -> f32 {
    if response.double_clicked() {
        return 0.5;
    }
    let delta = response.drag_delta();
    (position + (delta.x - delta.y) / 150.).clamp(0., 1.)
}

// A manual input or output edit establishes a new center. Stop both gains
// at the first limit so sweeping back to zero restores that exact pair.
fn set_drive(s: &mut Signal, drive: &mut f32, requested: f32) {
    // Saturating stages compress the added input. Compensate half of it in dB.
    const COMPENSATION: f32 = 0.5;
    let delta = (requested - *drive).clamp(
        (-24. - s.amp_in).max((s.amp_out - 24.) / COMPENSATION),
        (24. - s.amp_in).min((s.amp_out + 24.) / COMPENSATION),
    );
    s.amp_in += delta;
    s.amp_out -= delta * COMPENSATION;
    *drive += delta;
}

pub(super) fn amp_eq(ui: &mut Ui, s: &mut Signal, drive: &mut f32, active: bool) {
    ui.add_enabled_ui(active, |ui| {
        ui.spacing_mut().item_spacing.x = 4.;
        ui.label("Drive");
        let position = (*drive + 24.) / 48.;
        let response = mini_knob(ui, "Amp drive", position, trace_color(ui, rig::VIOLET));
        if response.dragged() || response.double_clicked() {
            set_drive(s, drive, 48. * adjusted(&response, position) - 24.);
        }
        response
            .on_hover_text(format!(
                "Drive {:+.1} dB\nInput {:+.1} dB · Output {:+.1} dB\n\
            +6 dB input → −3 dB output\nDouble-click to restore manual gains.",
                *drive, s.amp_in, s.amp_out
            ))
            .on_disabled_hover_text("Choose an amp or pedal first");
    });
    let response = ui
        .add_enabled(active, egui::Button::new("EQ ▾"))
        .on_disabled_hover_text("Choose an amp or pedal first")
        .on_hover_text("Adjust input, three-band EQ and output");
    popover(&response, "Amp & pedal", 327., |ui| {
        let input_changed = slider(ui, "Input", &mut s.amp_in, 0., -24.0..=24., " dB");
        ui.separator();
        for (band, label) in s.eq.iter_mut().zip(["Low", "Mid", "High"]) {
            slider(ui, label, band, 0., -12.0..=12., " dB");
        }
        ui.separator();
        let output_changed = slider(ui, "Output", &mut s.amp_out, 0., -24.0..=24., " dB");
        if input_changed || output_changed {
            *drive = 0.;
        }
        if ui.button("Reset amp controls").clicked() {
            *drive = 0.;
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
        let color = if c.enabled {
            trace_color(ui, AQUA)
        } else {
            ui.visuals().weak_text_color()
        };
        let response = mini_knob(ui, "Compression amount", c.amount, color);
        if response.dragged() || response.double_clicked() {
            c.amount = adjusted(&response, c.amount);
            c.enabled = true;
        }
        let curve = c.curve();
        response.on_hover_text(format!(
            "Compression {:.0}% · {:.1} dBFS · {:.1}:1\nAttack {:.1} ms · Release {:.0} ms\n\
                 Drag up for more. Double-click for 50%.",
            c.amount * 100.,
            curve.threshold,
            curve.ratio,
            curve.attack,
            curve.release
        ));
        let settings = ui
            .button("▾")
            .accessible_name("Compressor settings")
            .on_hover_text("Compressor settings");
        popover(&settings, "Compressor", 327., |ui| {
            settings_panel(ui, c, true)
        });
    });
}

pub(super) fn settings_panel(ui: &mut Ui, c: &mut Settings, enable_control: bool) {
    let mut percent = c.amount * 100.;
    if slider(ui, "Amount", &mut percent, 50., 0.0..=100., " %") {
        c.amount = percent / 100.;
    }
    ui.separator();
    let curve = c.curve();
    let base = c.nominal();
    for (name, value, nominal, trim, range, unit) in [
        (
            "Threshold",
            curve.threshold,
            base.threshold,
            &mut c.trim.threshold,
            -54.0..=0.,
            " dBFS",
        ),
        (
            "Ratio",
            curve.ratio,
            base.ratio,
            &mut c.trim.ratio,
            1.0..=20.,
            ":1",
        ),
        (
            "Attack",
            curve.attack,
            base.attack,
            &mut c.trim.attack,
            0.2..=100.,
            " ms",
        ),
        (
            "Release",
            curve.release,
            base.release,
            &mut c.trim.release,
            15.0..=1500.,
            " ms",
        ),
    ] {
        let mut edited = value;
        if slider(ui, name, &mut edited, nominal, range, unit) {
            *trim = edited - nominal;
        }
    }
    ui.checkbox(&mut c.high_pass, "80 Hz high-pass on detector")
        .on_hover_text("Reduce pumping on low notes. The audio keeps its full bass response.");
    ui.separator();
    let automatic = c.makeup_gain(c.curve());
    if ui.checkbox(&mut c.auto, "Auto makeup").changed() && !c.auto {
        c.makeup = automatic;
    }
    let mut makeup = c.makeup_gain(c.curve());
    if ui
        .add_enabled_ui(!c.auto, |ui| {
            slider(ui, "Makeup", &mut makeup, 0., 0.0..=24., " dB")
        })
        .inner
    {
        c.makeup = makeup;
    }
    slider(ui, "Blend", &mut c.blend, 85., 0.0..=100., " %");
    slider(ui, "Level", &mut c.level, 0., -24.0..=12., " dB");
    ui.separator();
    ui.horizontal(|ui| {
        if enable_control {
            ui.checkbox(&mut c.enabled, "Enabled");
        }
        if ui.button("Reset compressor").clicked() {
            *c = Settings {
                enabled: c.enabled,
                ..Default::default()
            };
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drive_stops_at_either_limit_and_restores_the_manual_pair() {
        let mut signal = Signal {
            amp_in: 8.,
            amp_out: 16.,
            ..Default::default()
        };
        let mut drive = 0.;
        for (requested, expected) in [
            (6., (14., 13.)),
            (24., (24., 8.)),
            (-24., (-8., 24.)),
            (0., (8., 16.)),
        ] {
            set_drive(&mut signal, &mut drive, requested);
            assert_eq!((signal.amp_in, signal.amp_out), expected);
        }
    }
}
