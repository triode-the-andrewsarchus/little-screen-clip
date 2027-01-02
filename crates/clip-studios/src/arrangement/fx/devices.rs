//! Parameter panels for the native signal tools and the isolated stock engine.
use super::{
    Ink,
    catalog::COMPRESSORS,
    controls::{Controls, db, knob},
};
use clip_timeline::{
    audacity::{Builtin, Effect},
    compression::Settings,
    effects::{Utility, modulation::Target::*},
};
use egui::{Align2, ComboBox, FontId, Rect, Sense, Ui, pos2, vec2};

pub(super) fn utility(ui: &mut Ui, u: &mut Utility, c: &mut Controls<'_>) {
    let ink = c.ink;
    let width = (u.width + c.delta(Width)).clamp(0., 3.);
    let pan = (u.pan + c.delta(Pan)).clamp(-1., 1.);
    let amp = (u.amplitude + c.delta(Amplitude)).clamp(0., 2.);
    let gain = (u.gain_db + c.delta(Gain)).clamp(-120., 36.);
    let (rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width().max(50.), 164.), Sense::hover());
    ui.painter().rect_filled(rect, 5., ink.canvas);
    let mid = rect.center();
    let axis = rect.shrink(20.);
    ui.painter().hline(axis.x_range(), mid.y, (1., ink.line));
    ui.painter().vline(mid.x, axis.y_range(), (1., ink.line));
    let center = mid.x + axis.width() * 0.28 * pan;
    let span = width * axis.width() * 0.12;
    for (i, sign) in [-1., 1.].into_iter().enumerate() {
        let x = center + sign * span;
        let db = gain + db(amp * (1. + (sign * pan).min(0.)));
        let y = egui::remap_clamp(db, -60.0..=18., axis.bottom()..=axis.top());
        let color = ink.track(i, None);
        let name = if (i == 0) ^ u.swap { "L" } else { "R" };
        let ch = if u.invert[i] {
            format!("−{name}")
        } else {
            name.into()
        };
        ui.painter()
            .line_segment([pos2(center, axis.bottom()), pos2(x, y)], (2.5, color));
        ui.painter().circle_filled(pos2(x, y), 4., color);
        ui.painter().text(
            pos2(x + 12. * sign, y),
            Align2::CENTER_CENTER,
            ch,
            FontId::proportional(14.),
            color,
        );
    }
    ui.add_space(8.);
    ui.horizontal_wrapped(|ui| {
        c.dial(
            ui,
            Gain,
            &mut u.gain_db,
            knob("Gain", -96.0..=36., " dB", 0.),
        );
        c.dial(
            ui,
            Amplitude,
            &mut u.amplitude,
            knob("Level", 0.0..=2., "×", 1.),
        );
        c.dial(ui, Pan, &mut u.pan, knob("Balance", -1.0..=1., "", 0.));
        c.dial(ui, Width, &mut u.width, knob("Width", 0.0..=3., "×", 1.));
    });
    ui.horizontal_wrapped(|ui| {
        ui.toggle_value(&mut u.swap, "Swap L/R");
        ui.toggle_value(&mut u.invert[0], "Invert L");
        ui.toggle_value(&mut u.invert[1], "Invert R");
        if ui.selectable_label(u.width == 0., "Mono").clicked() {
            u.width = if u.width == 0. { 1. } else { 0. };
        }
    });
}

pub(super) fn compressor(ui: &mut Ui, s: &mut Settings, key: &mut bool, c: &mut Controls<'_>) {
    let ink = c.ink;
    ui.horizontal_wrapped(|ui| {
        for (model, name) in COMPRESSORS {
            ui.selectable_value(&mut s.model, model, name);
        }
        if ui.small_button("Recall defaults").clicked() {
            *s = Settings::preset(s.model);
        }
        ui.separator();
        ui.toggle_value(key, "Use key");
        ui.toggle_value(&mut s.auto_release, "Auto release");
    });
    transfer(ui, *s, *key, c);
    let d = Settings::preset(s.model);
    ui.horizontal_wrapped(|ui| {
        c.dial(
            ui,
            Threshold,
            &mut s.threshold_db,
            knob("Threshold", -80.0..=0., " dB", d.threshold_db),
        );
        c.dial(
            ui,
            Ratio,
            &mut s.ratio,
            knob("Ratio", 1.0..=20., ":1", d.ratio).log(),
        );
        c.dial(
            ui,
            Attack,
            &mut s.attack_ms,
            knob("Attack", 0.05..=250., " ms", d.attack_ms).log(),
        );
        c.dial(
            ui,
            Release,
            &mut s.release_ms,
            knob("Release", 5.0..=3000., " ms", d.release_ms).log(),
        );
        c.dial(
            ui,
            Gain,
            &mut s.makeup_db,
            knob("Makeup", -24.0..=24., " dB", d.makeup_db),
        );
        c.dial(
            ui,
            Drive,
            &mut s.drive_db,
            knob("Drive", 0.0..=24., " dB", d.drive_db),
        );
        c.dial(ui, Mix, &mut s.mix, knob("Mix", 0.0..=1., "", d.mix));
    });
    ui.horizontal_wrapped(|ui| {
        knob("Knee", 0.0..=24., " dB", d.knee_db).plain(ui, &mut s.knee_db, ink);
        knob("Key HP", 0.0..=500., " Hz", d.sidechain_hz).plain(ui, &mut s.sidechain_hz, ink);
        knob("L/R link", 0.0..=1., "", d.link).plain(ui, &mut s.link, ink);
    });
}

fn transfer(ui: &mut Ui, mut s: Settings, key: bool, c: &Controls<'_>) {
    let ink = c.ink;
    let w = ui.available_width().max(96.);
    let (rect, response) =
        ui.allocate_exact_size(vec2(w, (w * 0.34).clamp(130., 242.)), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 5., ink.canvas);
    let axis = rect.shrink2(vec2(26., 20.));
    let xy = |x: f32, y: f32| {
        pos2(
            egui::remap_clamp(x, -80.0..=0., axis.x_range()),
            egui::remap_clamp(y, -80.0..=0., axis.bottom()..=axis.top()),
        )
    };
    for db in [-80., -60., -40., -20., 0.] {
        let pt = xy(db, db);
        p.vline(pt.x, axis.y_range(), (1., ink.line));
        p.hline(axis.x_range(), pt.y, (1., ink.line));
        p.text(
            pos2(pt.x, axis.bottom() + 3.),
            Align2::CENTER_TOP,
            format!("{db:.0}"),
            FontId::monospace(10.),
            ink.soft,
        );
    }
    s.threshold_db = (s.threshold_db + c.delta(Threshold)).clamp(-80., 0.);
    s.ratio = (s.ratio + c.delta(Ratio)).clamp(1., 20.);
    let curve = s.transfer(key);
    let point = |x: f32| xy(x, x - curve(x));
    p.line_segment([axis.left_bottom(), axis.right_top()], (1., ink.dim));
    p.vline(xy(s.threshold_db, 0.).x, axis.y_range(), (1., ink.warm));
    p.add(egui::Shape::line(
        (0..=160).map(|i| point(i as f32 * 0.5 - 80.)).collect(),
        (2., ink.focus),
    ));
    if !key && c.levels.peaks[0] > 0. {
        p.circle_filled(point(db(c.levels.peaks[0])), 4., ink.text);
    }
    let gr = c.levels.meters[0];
    p.text(
        axis.left_top() + vec2(6., 6.),
        Align2::LEFT_TOP,
        format!("Reduction    {gr:.1} dB"),
        FontId::monospace(13.),
        ink.warm,
    );
    let start = axis.left_top() + vec2(6., 25.);
    p.rect_filled(
        Rect::from_min_size(
            start,
            vec2((-gr / 30.).clamp(0., 1.) * axis.width() * 0.6, 4.),
        ),
        2.,
        ink.warm,
    );
    response.on_hover_text(
        "Steady-state gain curve before makeup and blend. The meter shows actual reduction.",
    );
}

pub(super) fn stock(ui: &mut Ui, e: &mut Effect, ink: Ink) {
    ui.horizontal_wrapped(|ui| {
        ui.strong(format!("Audacity {}   /   {}", e.version, e.kind.name()));
        if ui.small_button("Reset").clicked() {
            e.parameters.clear();
        }
    });
    ui.small("Runs in the isolated Audacity worker. Changes apply on release.");
    ui.add_space(9.);
    ui.spacing_mut().slider_width = (ui.available_width() - 215.).clamp(78., 360.);
    match e.kind {
        Builtin::Reverb => reverb(ui, e),
        Builtin::Distortion => distortion(ui, e),
        Builtin::Compressor => dynamics(ui, e),
        Builtin::Limiter => limiter(ui, e),
        Builtin::Phaser => phaser(ui, e),
        _ => {
            ui.colored_label(ink.warm, "This recipe is available as a parametric EQ.");
        }
    }
}

fn field(
    ui: &mut Ui,
    e: &mut Effect,
    key: &str,
    name: &str,
    (lo, hi, default): (f32, f32, f32),
    unit: &str,
) {
    let mut v = e.number(key, default);
    let mut slider = egui::Slider::new(&mut v, lo..=hi).suffix(unit).text(name);
    if matches!(key, "Repeats" | "DryWet" | "Depth" | "Feedback") {
        slider = slider.integer();
    }
    if key == "Stages" {
        slider = slider.integer().step_by(2.);
    }
    if key == "Freq" {
        slider = slider.logarithmic(true);
    }
    if ui.add(slider).changed() {
        e.parameters.insert(key.into(), v.to_string());
    }
}
fn flag(ui: &mut Ui, e: &mut Effect, key: &str, label: &str) {
    let mut v = e
        .parameters
        .get(key)
        .is_some_and(|s| s == "1" || s.eq_ignore_ascii_case("true"));
    if ui.checkbox(&mut v, label).changed() {
        e.parameters.insert(key.into(), u8::from(v).to_string());
    }
}
fn reverb(ui: &mut Ui, e: &mut Effect) {
    for (key, name, default) in [
        ("RoomSize", "Room size", 75.),
        ("Reverberance", "Reverberance", 50.),
        ("HfDamping", "HF damping", 50.),
        ("ToneLow", "Low tone", 100.),
        ("ToneHigh", "High tone", 100.),
        ("StereoWidth", "Stereo width", 100.),
    ] {
        field(ui, e, key, name, (0., 100., default), " %");
    }
    field(ui, e, "Delay", "Pre-delay", (0., 200., 10.), " ms");
    field(ui, e, "WetGain", "Wet gain", (-20., 10., -1.), " dB");
    field(ui, e, "DryGain", "Dry gain", (-20., 10., -1.), " dB");
    flag(ui, e, "WetOnly", "Wet only");
}
fn distortion(ui: &mut Ui, e: &mut Effect) {
    let mut mode = e
        .parameters
        .get("Type")
        .cloned()
        .unwrap_or_else(|| "Hard Clipping".into());
    ComboBox::from_label("Curve")
        .selected_text(&mode)
        .show_ui(ui, |ui| {
            for name in [
                "Hard Clipping",
                "Soft Clipping",
                "Soft Overdrive",
                "Medium Overdrive",
                "Hard Overdrive",
                "Cubic Curve (odd harmonics)",
                "Even Harmonics",
                "Expand and Compress",
                "Leveller",
                "Rectifier Distortion",
                "Hard Limiter 1413",
            ] {
                if ui.selectable_value(&mut mode, name.into(), name).changed() {
                    e.parameters.insert("Type".into(), mode.clone());
                }
            }
        });
    field(ui, e, "Threshold_dB", "Threshold", (-100., 0., -6.), " dB");
    field(
        ui,
        e,
        "Noise_Floor",
        "Noise floor",
        (-80., -20., -70.),
        " dB",
    );
    field(ui, e, "Parameter_1", "Amount 1", (0., 100., 50.), " %");
    field(ui, e, "Parameter_2", "Amount 2", (0., 100., 50.), " %");
    field(ui, e, "Repeats", "Repeats", (0., 5., 1.), "");
    flag(ui, e, "DC_Block", "Block DC");
}
fn dynamics(ui: &mut Ui, e: &mut Effect) {
    let default = if e.version == 3 {
        [-10., 0., 5., 10., 1., 30., 150., 1000.]
    } else {
        [-12., 9., 6., 4., 3., 3., 100., 100.]
    };
    let [threshold, gain, knee, ratio, look, attack, release, limit] = default;
    field(
        ui,
        e,
        "thresholdDb",
        "Threshold",
        (-60., 0., threshold),
        " dB",
    );
    field(ui, e, "makeupGainDb", "Makeup", (-30., 30., gain), " dB");
    field(ui, e, "kneeWidthDb", "Knee", (0., 30., knee), " dB");
    field(ui, e, "compressionRatio", "Ratio", (1., 100., ratio), ":1");
    field(ui, e, "lookaheadMs", "Lookahead", (0., limit, look), " ms");
    field(ui, e, "attackMs", "Attack", (0., 200., attack), " ms");
    field(ui, e, "releaseMs", "Release", (0., 1000., release), " ms");
}
fn limiter(ui: &mut Ui, e: &mut Effect) {
    let threshold = if e.version == 3 { -5. } else { -6. };
    field(
        ui,
        e,
        "thresholdDb",
        "Threshold",
        (-30., 0., threshold),
        " dB",
    );
    field(
        ui,
        e,
        "makeupTargetDb",
        "Makeup target",
        (-30., 0., -1.),
        " dB",
    );
    field(ui, e, "kneeWidthDb", "Knee", (0., 10., 2.), " dB");
    field(ui, e, "lookaheadMs", "Lookahead", (0., 50., 1.), " ms");
    field(ui, e, "releaseMs", "Release", (0., 1000., 20.), " ms");
}
fn phaser(ui: &mut Ui, e: &mut Effect) {
    field(ui, e, "Stages", "Stages", (2., 24., 2.), "");
    field(ui, e, "DryWet", "Dry/wet", (0., 255., 128.), "");
    field(ui, e, "Freq", "LFO", (0.001, 4., 0.4), " Hz");
    field(ui, e, "Phase", "Phase", (0., 360., 0.), "°");
    field(ui, e, "Depth", "Depth", (0., 255., 100.), "");
    field(ui, e, "Feedback", "Feedback", (-100., 100., 0.), " %");
    field(ui, e, "Gain", "Output", (-30., 30., -6.), " dB");
}
