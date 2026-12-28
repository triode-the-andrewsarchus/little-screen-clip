use super::{layer_combo, modifier_combo};
use crate::tools::hardware::keys::{
    formats::parse_qmk_binding,
    keymap::{
        Binding, CustomAssign, EncoderBinding, History, HoldTapBehavior, KeymapDoc, SpaceCadetKind,
        qmk_to_spec,
    },
};
use egui::Ui;
use std::collections::HashMap;

pub(super) fn show_key_inspector(
    ui: &mut Ui,
    doc: &mut KeymapDoc,
    active_layer: usize,
    selected: Option<usize>,
    listening: bool,
    history: &mut History,
) -> bool {
    let mut toggle_listen = false;
    let Some(idx) = selected.filter(|&i| {
        doc.board.keys.get(i).is_some()
            && doc
                .layers
                .get(active_layer)
                .is_some_and(|layer| i < layer.bindings.len())
    }) else {
        ui.vertical(|ui| {
            ui.strong("Selected key");
            ui.add_space(6.);
            ui.weak("Click any key on the keyboard above to edit its QMK / ZMK binding or assign a custom tester key.");
        });
        return false;
    };

    let key = &doc.board.keys[idx];
    let matrix = key
        .matrix
        .map_or_else(String::new, |[r, c]| format!("  ·  Matrix R{r}C{c}"));

    let mut quick_binding = None;
    ui.horizontal_wrapped(|ui| {
        ui.strong(format!("Key #{idx}{matrix}"));
        ui.separator();
        if ui
            .selectable_label(
                listening,
                if listening {
                    "Listening… (press key)"
                } else {
                    "Listen for key"
                },
            )
            .on_hover_text("Press any physical key to assign its keycode & tester mapping")
            .clicked()
        {
            toggle_listen = true;
        }
        if ui.button("▽ Trans").clicked() {
            quick_binding = Some(Binding::Trans);
        }
        if ui.button("✕ None").clicked() {
            quick_binding = Some(Binding::None);
        }
    });

    ui.add_space(6.);
    let current = doc.binding_at(active_layer, idx);
    let mut next = quick_binding
        .unwrap_or_else(|| choose_binding_kind(ui, current, &key.default_qmk, doc.layers.len()));
    show_binding_inputs(ui, doc, idx, &mut next);
    if &next != current {
        history.push(doc);
        doc.layers[active_layer].bindings[idx] = next;
    }

    let binding = doc.binding_at(active_layer, idx);
    ui.add_space(4.);
    ui.horizontal_wrapped(|ui| {
        ui.weak(format!(
            "QMK: {}   ·   ZMK: {}",
            binding.to_qmk(),
            binding.to_zmk()
        ));
    });
    show_encoder_inspector(ui, doc, active_layer, idx, history);
    show_tester_override(ui, doc, idx, history);
    toggle_listen
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Key,
    ModTap,
    LayerTap,
    Layer,
    Modified,
    StickyMod,
    SpaceCadet,
    GraveEsc,
    TapDance,
    KeyToggle,
    Macro,
    Trans,
    None,
    Raw,
}
fn binding_kind(binding: &Binding) -> Kind {
    match binding {
        Binding::Key(_) => Kind::Key,
        Binding::ModTap { .. } => Kind::ModTap,
        Binding::LayerTap { .. } => Kind::LayerTap,
        Binding::MomentaryLayer(_)
        | Binding::ToggleLayer(_)
        | Binding::ToLayer(_)
        | Binding::StickyLayer(_)
        | Binding::TapToggleLayer(_)
        | Binding::DefaultLayer(_)
        | Binding::LayerMod { .. } => Kind::Layer,
        Binding::Modified { .. } => Kind::Modified,
        Binding::StickyMod(_) => Kind::StickyMod,
        Binding::SpaceCadet(_) => Kind::SpaceCadet,
        Binding::GraveEsc => Kind::GraveEsc,
        Binding::TapDance(_) => Kind::TapDance,
        Binding::KeyToggle(_) => Kind::KeyToggle,
        Binding::Macro(_) => Kind::Macro,
        Binding::Trans => Kind::Trans,
        Binding::None => Kind::None,
        Binding::Raw { .. } => Kind::Raw,
    }
}

fn choose_binding_kind(
    ui: &mut Ui,
    current: &Binding,
    fallback: &str,
    layer_count: usize,
) -> Binding {
    let cur_kind = binding_kind(current);
    let mut chosen_kind = cur_kind;
    ui.horizontal_wrapped(|ui| {
        ui.label("Action");
        for (k, lbl) in [
            (Kind::Key, "Key"),
            (Kind::ModTap, "Mod-Tap"),
            (Kind::LayerTap, "Layer-Tap"),
            (Kind::Layer, "Layer"),
            (Kind::Modified, "Chord"),
            (Kind::StickyMod, "Sticky"),
            (Kind::SpaceCadet, "Space Cadet"),
            (Kind::GraveEsc, "Grave Esc"),
            (Kind::TapDance, "Tap Dance"),
            (Kind::KeyToggle, "Key Toggle"),
            (Kind::Macro, "Macro"),
            (Kind::Raw, "Raw"),
        ] {
            if ui.selectable_label(chosen_kind == k, lbl).clicked() {
                chosen_kind = k;
            }
        }
    });

    if chosen_kind == cur_kind {
        return current.clone();
    }
    let base_qmk = current_tap_qmk(current, fallback);
    let target = u8::from(layer_count > 1);
    match chosen_kind {
        Kind::Key => Binding::Key(base_qmk),
        Kind::ModTap => Binding::mod_tap("LCTL", base_qmk),
        Kind::LayerTap => Binding::layer_tap(target, base_qmk),
        Kind::Layer => Binding::MomentaryLayer(target),
        Kind::Modified => Binding::Modified {
            modifier: "LCS".into(),
            key: base_qmk,
        },
        Kind::StickyMod => Binding::StickyMod("LSFT".into()),
        Kind::SpaceCadet => Binding::SpaceCadet(SpaceCadetKind::Lspo),
        Kind::GraveEsc => Binding::GraveEsc,
        Kind::TapDance => Binding::TapDance("TD0".into()),
        Kind::KeyToggle => Binding::KeyToggle(base_qmk),
        Kind::Macro => Binding::Macro("M0".into()),
        Kind::Trans => Binding::Trans,
        Kind::None => Binding::None,
        Kind::Raw => Binding::Raw {
            qmk: current.to_qmk(),
            zmk: current.to_zmk(),
            label: "Custom".into(),
        },
    }
}

fn show_binding_inputs(ui: &mut Ui, doc: &KeymapDoc, idx: usize, next_binding: &mut Binding) {
    let layer_count = doc.layers.len();
    ui.add_space(4.);
    match next_binding {
        Binding::Key(qmk) => {
            qmk_code_row(ui, "QMK keycode", idx, qmk);
        }
        Binding::ModTap {
            modifier,
            tap,
            behavior,
        } => {
            modifier_combo(ui, "Hold mod", ("mt_mod", idx), modifier);
            qmk_code_row(ui, "Tap keycode", idx, tap);
            hold_tap_behavior_combo(ui, ("mt_bhv", idx), behavior, &doc.hold_taps);
        }
        Binding::LayerTap {
            layer,
            tap,
            behavior,
        } => {
            layer_combo(ui, "Hold layer", ("lt_layer", idx), layer, layer_count);
            qmk_code_row(ui, "Tap keycode", idx, tap);
            hold_tap_behavior_combo(ui, ("lt_bhv", idx), behavior, &doc.hold_taps);
        }
        Binding::MomentaryLayer(_)
        | Binding::ToggleLayer(_)
        | Binding::ToLayer(_)
        | Binding::StickyLayer(_)
        | Binding::TapToggleLayer(_)
        | Binding::DefaultLayer(_)
        | Binding::LayerMod { .. } => {
            show_layer_action(ui, idx, next_binding, layer_count);
        }
        Binding::Modified { modifier, key } => {
            modifier_combo(ui, "Chord mods", ("mod_fn", idx), modifier);
            qmk_code_row(ui, "Base key", idx, key);
        }
        Binding::StickyMod(m) => {
            modifier_combo(ui, "One-shot mod", ("osm_mod", idx), m);
        }
        Binding::SpaceCadet(sc) => {
            ui.horizontal(|ui| {
                ui.label("Variant");
                egui::ComboBox::from_id_salt(("sc_kind", idx))
                    .selected_text(sc.label())
                    .show_ui(ui, |ui| {
                        for &cand in SpaceCadetKind::ALL {
                            ui.selectable_value(sc, cand, cand.label());
                        }
                    });
            });
        }
        Binding::GraveEsc => {
            ui.weak("Tap sends Esc (`Escape`). Shift/GUI + tap sends ~ / `.");
        }
        Binding::TapDance(name) => {
            ui.horizontal_wrapped(|ui| {
                ui.label("Tap dance ID");
                ui.add(egui::TextEdit::singleline(name).desired_width(110.));
                for td in &doc.tap_dances {
                    if ui.selectable_label(name == &td.name, &td.name).clicked() {
                        *name = td.name.clone();
                    }
                }
            });
        }
        Binding::KeyToggle(k) => {
            qmk_code_row(ui, "Toggle key", idx, k);
        }
        Binding::Macro(name) => {
            ui.horizontal_wrapped(|ui| {
                ui.label("Macro ID");
                ui.add(egui::TextEdit::singleline(name).desired_width(110.));
                for m in &doc.macros {
                    if ui.selectable_label(name == &m.name, &m.name).clicked() {
                        *name = m.name.clone();
                    }
                }
            });
        }
        Binding::Raw { qmk, zmk, label } => {
            ui.horizontal(|ui| {
                ui.label("Label");
                ui.add(egui::TextEdit::singleline(label).desired_width(120.));
            });
            ui.horizontal(|ui| {
                ui.label("QMK ");
                ui.add(egui::TextEdit::singleline(qmk).desired_width(190.));
            });
            ui.horizontal(|ui| {
                ui.label("ZMK ");
                ui.add(egui::TextEdit::singleline(zmk).desired_width(190.));
            });
        }
        Binding::Trans | Binding::None => {}
    }
}

fn show_layer_action(ui: &mut Ui, idx: usize, binding: &mut Binding, layer_count: usize) {
    let (mut mode_idx, mut layer_num, mut lm_mod) = match &*binding {
        Binding::MomentaryLayer(l) => (0_usize, *l, "LSFT".to_owned()),
        Binding::ToggleLayer(l) => (1, *l, "LSFT".to_owned()),
        Binding::ToLayer(l) => (2, *l, "LSFT".to_owned()),
        Binding::StickyLayer(l) => (3, *l, "LSFT".to_owned()),
        Binding::TapToggleLayer(l) => (4, *l, "LSFT".to_owned()),
        Binding::DefaultLayer(l) => (5, *l, "LSFT".to_owned()),
        Binding::LayerMod { layer, modifier } => (6, *layer, modifier.clone()),
        _ => (0, 0, "LSFT".to_owned()),
    };
    ui.horizontal_wrapped(|ui| {
        ui.label("Layer mode");
        for (i, lbl) in [
            (0, "MO (hold)"),
            (1, "TG (toggle)"),
            (2, "TO (jump)"),
            (3, "OSL (one-shot)"),
            (4, "TT (tap-tog)"),
            (5, "DF (default)"),
            (6, "LM (layer+mod)"),
        ] {
            if ui.selectable_label(mode_idx == i, lbl).clicked() {
                mode_idx = i;
            }
        }
    });
    layer_combo(
        ui,
        "Target layer",
        ("lyr_target", idx),
        &mut layer_num,
        layer_count,
    );
    if mode_idx == 6 {
        modifier_combo(ui, "Hold mod", ("lm_mod", idx), &mut lm_mod);
    }
    *binding = match mode_idx {
        1 => Binding::ToggleLayer(layer_num),
        2 => Binding::ToLayer(layer_num),
        3 => Binding::StickyLayer(layer_num),
        4 => Binding::TapToggleLayer(layer_num),
        5 => Binding::DefaultLayer(layer_num),
        6 => Binding::LayerMod {
            layer: layer_num,
            modifier: lm_mod,
        },
        _ => Binding::MomentaryLayer(layer_num),
    };
}

fn show_encoder_inspector(
    ui: &mut Ui,
    doc: &mut KeymapDoc,
    active_layer: usize,
    idx: usize,
    history: &mut History,
) {
    if !doc.board.keys[idx].encoder {
        return;
    }
    let Some(enc_slot) = doc
        .board
        .encoder_indices()
        .iter()
        .position(|&key| key == idx)
    else {
        return;
    };
    ui.add_space(4.);
    let mut encoder = doc.layers[active_layer]
        .encoders
        .get(enc_slot)
        .cloned()
        .unwrap_or_default();
    let original = encoder.clone();
    egui::CollapsingHeader::new(format!("Encoder #{enc_slot} Rotation (CCW / CW)"))
        .id_salt(("enc_edit", idx))
        .default_open(true)
        .show(ui, |ui| {
            encoder_direction(ui, "↺ CCW", &mut encoder.ccw);
            encoder_direction(ui, "↻ CW", &mut encoder.cw);
        });
    if encoder != original {
        history.push(doc);
        let encoders = &mut doc.layers[active_layer].encoders;
        if enc_slot >= encoders.len() {
            encoders.resize_with(enc_slot + 1, EncoderBinding::default);
        }
        encoders[enc_slot] = encoder;
    }
}

fn encoder_direction(ui: &mut Ui, label: &str, binding: &mut Binding) {
    let mut text = binding.to_qmk();
    ui.horizontal(|ui| {
        ui.label(label);
        if ui
            .add(egui::TextEdit::singleline(&mut text).desired_width(130.))
            .changed()
        {
            *binding = parse_qmk_binding(&text, &HashMap::new());
        }
        ui.weak(binding.to_zmk());
    });
}

fn show_tester_override(ui: &mut Ui, doc: &mut KeymapDoc, idx: usize, history: &mut History) {
    ui.add_space(4.);
    let has_custom = doc.custom_assigns.contains_key(&idx);
    let default_code = &doc.board.keys[idx].default_code;
    let mut clear_override = false;
    let mut updated_assign: Option<CustomAssign> = None;
    let existing = doc.custom_assigns.get(&idx).cloned().unwrap_or_default();

    egui::CollapsingHeader::new(if has_custom {
        "Tester override (active)"
    } else {
        "Tester override (custom assignment)"
    })
    .id_salt(("tester_override", idx))
    .default_open(has_custom)
    .show(ui, |ui| {
        let mut code_txt = existing.code.clone().unwrap_or_default();
        let mut label_txt = existing.label.clone().unwrap_or_default();
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.label("PhysicalKey");
            changed |= ui
                .add(
                    egui::TextEdit::singleline(&mut code_txt)
                        .hint_text(default_code.as_str())
                        .desired_width(130.),
                )
                .changed();
        });
        ui.horizontal(|ui| {
            ui.label("Custom label");
            changed |= ui
                .add(
                    egui::TextEdit::singleline(&mut label_txt)
                        .hint_text("optional legend")
                        .desired_width(130.),
                )
                .changed();
            if has_custom && ui.button("Clear override").clicked() {
                clear_override = true;
            }
        });
        if changed && !clear_override {
            let assignment = CustomAssign {
                code: (!code_txt.trim().is_empty()).then(|| code_txt.trim().to_owned()),
                label: (!label_txt.trim().is_empty()).then_some(label_txt),
            };
            if assignment != existing {
                updated_assign = Some(assignment);
            }
        }
    });

    if clear_override {
        history.push(doc);
        doc.custom_assigns.remove(&idx);
    } else if let Some(entry) = updated_assign {
        history.push(doc);
        if entry == CustomAssign::default() {
            doc.custom_assigns.remove(&idx);
        } else {
            doc.custom_assigns.insert(idx, entry);
        }
    }
}

fn current_tap_qmk(b: &Binding, fallback: &str) -> String {
    match b {
        Binding::Key(k)
        | Binding::ModTap { tap: k, .. }
        | Binding::LayerTap { tap: k, .. }
        | Binding::Modified { key: k, .. } => k.clone(),
        _ if fallback != "KC_NO" => fallback.to_owned(),
        _ => "KC_A".into(),
    }
}

fn qmk_code_row(ui: &mut Ui, title: &str, idx: usize, code: &mut String) {
    ui.horizontal(|ui| {
        ui.label(title);
        ui.push_id(("qmk_input", idx, title), |ui| {
            let mut text = code.clone();
            if ui
                .add(egui::TextEdit::singleline(&mut text).desired_width(130.))
                .changed()
            {
                let normalized = parse_qmk_binding(&text, &HashMap::new());
                if let Binding::Key(k) = normalized {
                    *code = k;
                } else {
                    *code = text;
                }
            }
        });
        if let Some(spec) = qmk_to_spec(code) {
            ui.weak(format!("{} · ZMK {}", spec.short_label, spec.zmk));
        }
    });
}

fn hold_tap_behavior_combo(
    ui: &mut Ui,
    id: (&str, usize),
    current: &mut Option<String>,
    behaviors: &[HoldTapBehavior],
) {
    ui.horizontal(|ui| {
        ui.label("Behavior");
        let label = current.as_deref().unwrap_or("Default (&mt / &lt)");
        egui::ComboBox::from_id_salt(id)
            .selected_text(label)
            .show_ui(ui, |ui| {
                ui.selectable_value(current, None, "Default (&mt / &lt)");
                for bhv in behaviors {
                    ui.selectable_value(
                        current,
                        Some(bhv.name.clone()),
                        format!(
                            "&{} ({} · {}ms)",
                            bhv.name,
                            bhv.flavor.label(),
                            bhv.tapping_term_ms
                        ),
                    );
                }
            });
    });
}
