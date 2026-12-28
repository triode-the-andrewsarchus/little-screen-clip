//! Graphical QMK/ZMK keymap editor, searchable keycode palette, combo/chord editor,
//! custom tester key assignment inspector, and live QMK/ZMK/JSON code preview.
use super::{
    formats::{
        export_custom_json, export_qmk_c, export_qmk_json, export_zmk_keymap, parse_qmk_binding,
    },
    keymap::{
        Binding, Combo, ConditionalLayer, CustomAssign, EncoderBinding, History, HoldTapBehavior,
        HoldTapFlavor, KEYCODES, KeyCategory, KeyOverride, KeymapDoc, MODIFIERS, MacroDef,
        MacroStep, SpaceCadetKind, TapDanceDef, mod_short_label, qmk_to_spec,
    },
    layouts::LayoutId,
    render::Mode,
    svg::export_svg_cheatsheet,
    vial::export_vial,
};
use egui::{ScrollArea, Ui, vec2};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::tools::hardware::keys) enum RightPane {
    #[default]
    Palette,
    Combos,
    Behaviors,
    Code,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::tools::hardware::keys) enum BehaviorTab {
    #[default]
    HoldTap,
    TapDance,
    Overrides,
    Macros,
    TriLayers,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::tools::hardware::keys) enum PreviewFormat {
    #[default]
    QmkJson,
    QmkC,
    Zmk,
    Vial,
    Svg,
    CustomJson,
}

impl PreviewFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::QmkJson => "QMK JSON",
            Self::QmkC => "QMK keymap.c",
            Self::Zmk => "ZMK .keymap",
            Self::Vial => "Vial .vil",
            Self::Svg => "SVG cheat-sheet",
            Self::CustomJson => "Tester JSON",
        }
    }
}

pub(in crate::tools::hardware::keys) struct EditorState {
    pub right_pane: RightPane,
    pub behavior_tab: BehaviorTab,
    pub search: String,
    pub category: Option<KeyCategory>,
    pub auto_advance: bool,
    pub preview_format: PreviewFormat,
    pub selected_combo: Option<usize>,
    pub picking_combo_keys: bool,
}

impl Default for EditorState {
    fn default() -> Self {
        Self {
            right_pane: RightPane::Palette,
            behavior_tab: BehaviorTab::HoldTap,
            search: String::new(),
            category: None,
            auto_advance: true,
            preview_format: PreviewFormat::QmkJson,
            selected_combo: None,
            picking_combo_keys: false,
        }
    }
}

pub(in crate::tools::hardware::keys) fn show_layer_bar(
    ui: &mut Ui,
    doc: &mut KeymapDoc,
    active_layer: &mut usize,
    history: &mut History,
    mode: Mode,
) {
    if doc.layers.len() <= 1 && mode == Mode::Test {
        return;
    }
    if *active_layer >= doc.layers.len() {
        *active_layer = 0;
    }
    ui.horizontal_wrapped(|ui| {
        ui.label("Layer");
        for i in 0..doc.layers.len() {
            let tri = doc
                .conditional_layers
                .iter()
                .find(|c| c.then_layer as usize == i)
                .map(|c| {
                    let lhs: Vec<String> = c.if_layers.iter().map(u8::to_string).collect();
                    format!(" [{}→{i}]", lhs.join("+"))
                })
                .unwrap_or_default();
            let label = format!("{i}: {}{tri}", doc.layers[i].name);
            if ui.selectable_label(*active_layer == i, label).clicked() {
                *active_layer = i;
            }
        }
        if mode == Mode::Edit {
            ui.separator();
            if ui.button("+ Layer").clicked() {
                history.push(doc);
                let idx = doc.layers.len();
                let enc_count = doc.board.encoder_indices().len();
                doc.layers.push(super::keymap::Layer {
                    name: format!("Layer {idx}"),
                    bindings: vec![Binding::Trans; doc.board.keys.len()],
                    encoders: vec![Default::default(); enc_count],
                });
                *active_layer = idx;
            }
            if ui.button("Duplicate").clicked() {
                history.push(doc);
                let mut cloned = doc.layers[*active_layer].clone();
                cloned.name = format!("{} copy", cloned.name);
                let next_idx = *active_layer + 1;
                doc.layers.insert(next_idx, cloned);
                *active_layer = next_idx;
            }
            if ui
                .add_enabled(doc.layers.len() > 1, egui::Button::new("Delete"))
                .clicked()
            {
                history.push(doc);
                doc.layers.remove(*active_layer);
                if *active_layer >= doc.layers.len() {
                    *active_layer = doc.layers.len().saturating_sub(1);
                }
            }
            ui.separator();
            ui.label("Name");
            let mut name = doc.layers[*active_layer].name.clone();
            if ui
                .add(egui::TextEdit::singleline(&mut name).desired_width(110.))
                .changed()
            {
                history.push(doc);
                doc.layers[*active_layer].name = name;
            }
        }
    });
}

/// Renders the graphical binding inspector + keycode palette / combo editor / code preview.
/// Returns `true` if the user clicked to toggle "Listen for key".
pub(in crate::tools::hardware::keys) fn show_editor(
    ui: &mut Ui,
    state: &mut EditorState,
    doc: &mut KeymapDoc,
    active_layer: usize,
    selected: &mut Option<usize>,
    listening: bool,
    history: &mut History,
) -> bool {
    let mut toggle_listen = false;
    let wide = ui.available_width() >= 760.;

    ui.group(|ui| {
        if wide {
            ui.columns(2, |cols| {
                toggle_listen = show_key_inspector(
                    &mut cols[0],
                    doc,
                    active_layer,
                    *selected,
                    listening,
                    history,
                );
                show_right_pane(&mut cols[1], state, doc, active_layer, selected, history);
            });
        } else {
            toggle_listen =
                show_key_inspector(ui, doc, active_layer, *selected, listening, history);
            ui.separator();
            show_right_pane(ui, state, doc, active_layer, selected, history);
        }
    });
    toggle_listen
}

fn show_key_inspector(
    ui: &mut Ui,
    doc: &mut KeymapDoc,
    active_layer: usize,
    selected: Option<usize>,
    listening: bool,
    history: &mut History,
) -> bool {
    let mut toggle_listen = false;
    let Some(idx) = selected.filter(|&i| i < doc.board.keys.len()) else {
        ui.vertical(|ui| {
            ui.strong("Selected key");
            ui.add_space(6.);
            ui.weak("Click any key on the keyboard above to edit its QMK / ZMK binding or assign a custom tester key.");
        });
        return false;
    };

    let key = doc.board.keys[idx].clone();
    let matrix = key
        .matrix
        .map_or_else(String::new, |[r, c]| format!("  ·  Matrix R{r}C{c}"));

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
            history.push(doc);
            doc.layers[active_layer].bindings[idx] = Binding::Trans;
        }
        if ui.button("✕ None").clicked() {
            history.push(doc);
            doc.layers[active_layer].bindings[idx] = Binding::None;
        }
    });

    ui.add_space(6.);
    let current = doc.layers[active_layer].bindings[idx].clone();
    let mut next_binding = current.clone();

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
    let cur_kind = match &current {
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
    };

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

    if chosen_kind != cur_kind {
        let base_qmk = current_tap_qmk(&current, &key.default_qmk);
        next_binding = match chosen_kind {
            Kind::Key => Binding::Key(base_qmk),
            Kind::ModTap => Binding::mod_tap("LCTL", base_qmk),
            Kind::LayerTap => Binding::layer_tap(1, base_qmk),
            Kind::Layer => Binding::MomentaryLayer(1),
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
        };
    }

    let layer_count = doc.layers.len().max(1) as u8;
    ui.add_space(4.);
    match &mut next_binding {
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
            let (mut mode_idx, mut layer_num, mut lm_mod) = match &next_binding {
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
            next_binding = match mode_idx {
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

    if next_binding != current {
        history.push(doc);
        doc.layers[active_layer].bindings[idx] = next_binding;
    }

    let b = doc.binding_at(active_layer, idx);
    ui.add_space(4.);
    ui.horizontal_wrapped(|ui| {
        ui.weak(format!("QMK: {}   ·   ZMK: {}", b.to_qmk(), b.to_zmk()));
    });

    if key.encoder
        && let Some(enc_slot) = doc.board.encoder_indices().iter().position(|&ki| ki == idx)
    {
        ui.add_space(4.);
        let mut enc = doc.layers[active_layer]
            .encoders
            .get(enc_slot)
            .cloned()
            .unwrap_or_default();
        let orig_enc = enc.clone();
        egui::CollapsingHeader::new(format!("Encoder #{enc_slot} Rotation (CCW / CW)"))
            .id_salt(("enc_edit", idx))
            .default_open(true)
            .show(ui, |ui| {
                let mut ccw_txt = enc.ccw.to_qmk();
                ui.horizontal(|ui| {
                    ui.label("↺ CCW");
                    if ui
                        .add(egui::TextEdit::singleline(&mut ccw_txt).desired_width(130.))
                        .changed()
                    {
                        enc.ccw = parse_qmk_binding(&ccw_txt, &HashMap::new());
                    }
                    ui.weak(enc.ccw.to_zmk());
                });
                let mut cw_txt = enc.cw.to_qmk();
                ui.horizontal(|ui| {
                    ui.label("↻ CW ");
                    if ui
                        .add(egui::TextEdit::singleline(&mut cw_txt).desired_width(130.))
                        .changed()
                    {
                        enc.cw = parse_qmk_binding(&cw_txt, &HashMap::new());
                    }
                    ui.weak(enc.cw.to_zmk());
                });
            });
        if enc != orig_enc {
            history.push(doc);
            if enc_slot >= doc.layers[active_layer].encoders.len() {
                doc.layers[active_layer]
                    .encoders
                    .resize_with(enc_slot + 1, EncoderBinding::default);
            }
            doc.layers[active_layer].encoders[enc_slot] = enc;
        }
    }

    ui.add_space(4.);
    let has_custom = doc.custom_assigns.contains_key(&idx);
    let default_code = key.default_code.clone();
    let mut clear_override = false;
    let mut updated_assign: Option<CustomAssign> = None;
    let mut existing = doc.custom_assigns.get(&idx).cloned().unwrap_or_default();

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
            existing.code = (!code_txt.trim().is_empty()).then(|| code_txt.trim().to_owned());
            existing.label = (!label_txt.trim().is_empty()).then_some(label_txt);
            updated_assign = Some(existing.clone());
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

    toggle_listen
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

fn modifier_combo(ui: &mut Ui, label: &str, id: (&str, usize), current: &mut String) {
    ui.horizontal(|ui| {
        ui.label(label);
        egui::ComboBox::from_id_salt(id)
            .selected_text(mod_short_label(current))
            .show_ui(ui, |ui| {
                for &(tok, _, zmk, short) in MODIFIERS {
                    ui.selectable_value(
                        current,
                        tok.to_owned(),
                        format!("{short} ({tok} / {zmk})"),
                    );
                }
            });
    });
}

fn layer_combo(ui: &mut Ui, label: &str, id: (&str, usize), layer: &mut u8, count: u8) {
    ui.horizontal(|ui| {
        ui.label(label);
        egui::ComboBox::from_id_salt(id)
            .selected_text(format!("Layer {layer}"))
            .show_ui(ui, |ui| {
                for l in 0..count.max(4).min(16) {
                    ui.selectable_value(layer, l, format!("Layer {l}"));
                }
            });
    });
}

fn show_right_pane(
    ui: &mut Ui,
    state: &mut EditorState,
    doc: &mut KeymapDoc,
    active_layer: usize,
    selected: &mut Option<usize>,
    history: &mut History,
) {
    ui.horizontal_wrapped(|ui| {
        if ui
            .selectable_label(state.right_pane == RightPane::Palette, "Keycodes")
            .clicked()
        {
            state.right_pane = RightPane::Palette;
            state.picking_combo_keys = false;
        }
        if ui
            .selectable_label(
                state.right_pane == RightPane::Combos,
                format!("Combos ({})", doc.combos.len()),
            )
            .clicked()
        {
            state.right_pane = RightPane::Combos;
        }
        let bhv_total = doc.hold_taps.len()
            + doc.tap_dances.len()
            + doc.overrides.len()
            + doc.macros.len()
            + doc.conditional_layers.len();
        if ui
            .selectable_label(
                state.right_pane == RightPane::Behaviors,
                format!("Behaviors ({bhv_total})"),
            )
            .clicked()
        {
            state.right_pane = RightPane::Behaviors;
            state.picking_combo_keys = false;
        }
        if ui
            .selectable_label(state.right_pane == RightPane::Code, "Live code")
            .clicked()
        {
            state.right_pane = RightPane::Code;
            state.picking_combo_keys = false;
        }
        if state.right_pane == RightPane::Palette {
            ui.separator();
            ui.checkbox(&mut state.auto_advance, "Auto-advance")
                .on_hover_text("Automatically advance selection to next key after picking");
        }
    });
    ui.add_space(4.);

    match state.right_pane {
        RightPane::Palette => show_palette(ui, state, doc, active_layer, selected, history),
        RightPane::Combos => show_combos(ui, state, doc, active_layer, history),
        RightPane::Behaviors => show_behaviors(ui, state, doc, history),
        RightPane::Code => show_code_preview(ui, state, doc),
    }
}

fn show_palette(
    ui: &mut Ui,
    state: &mut EditorState,
    doc: &mut KeymapDoc,
    active_layer: usize,
    selected: &mut Option<usize>,
    history: &mut History,
) {
    ui.horizontal(|ui| {
        ui.label("Filter");
        ui.add(
            egui::TextEdit::singleline(&mut state.search)
                .hint_text("QMK, ZMK, key name…")
                .desired_width(170.),
        );
        if !state.search.is_empty() && ui.button("×").clicked() {
            state.search.clear();
        }
    });

    ui.horizontal_wrapped(|ui| {
        if ui
            .selectable_label(state.category.is_none(), "All")
            .clicked()
        {
            state.category = None;
        }
        for &cat in KeyCategory::ALL {
            if ui
                .selectable_label(state.category == Some(cat), cat.label())
                .clicked()
            {
                state.category = Some(cat);
            }
        }
    });

    ui.add_space(4.);
    let query = state.search.trim().to_ascii_lowercase();
    let max_h = ui.available_height().clamp(140., 220.);
    ScrollArea::vertical()
        .id_salt("keycode_palette_scroll")
        .max_height(max_h)
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for spec in KEYCODES {
                    if let Some(cat) = state.category
                        && spec.category != cat
                    {
                        continue;
                    }
                    if !query.is_empty()
                        && !spec.qmk.to_ascii_lowercase().contains(&query)
                        && !spec.zmk.to_ascii_lowercase().contains(&query)
                        && !spec.short_label.to_ascii_lowercase().contains(&query)
                        && !spec.os_code.to_ascii_lowercase().contains(&query)
                    {
                        continue;
                    }
                    let btn = ui
                        .add_sized(vec2(54., 26.), egui::Button::new(spec.short_label))
                        .on_hover_text(format!("{}  ·  ZMK: {}", spec.qmk, spec.zmk));
                    if btn.clicked()
                        && let Some(idx) = *selected
                        && idx < doc.board.keys.len()
                    {
                        history.push(doc);
                        apply_palette_pick(&mut doc.layers[active_layer].bindings[idx], spec.qmk);
                        if state.auto_advance && idx + 1 < doc.board.keys.len() {
                            *selected = Some(idx + 1);
                        }
                    }
                }
            });
        });
}

fn show_combos(
    ui: &mut Ui,
    state: &mut EditorState,
    doc: &mut KeymapDoc,
    active_layer: usize,
    history: &mut History,
) {
    ui.horizontal_wrapped(|ui| {
        if ui.button("+ Add combo").clicked() {
            history.push(doc);
            let n = doc.combos.len();
            doc.combos.push(Combo {
                name: format!("combo_{n}"),
                keys: Vec::new(),
                output: Binding::Key("KC_ESC".into()),
                layers: Vec::new(),
                timeout_ms: Some(50),
            });
            state.selected_combo = Some(n);
            state.picking_combo_keys = true;
        }
        if let Some(ci) = state.selected_combo
            && ci < doc.combos.len()
            && ui.button("Delete combo").clicked()
        {
            history.push(doc);
            doc.combos.remove(ci);
            state.selected_combo = (!doc.combos.is_empty()).then(|| ci.min(doc.combos.len() - 1));
            state.picking_combo_keys = false;
        }
    });

    if doc.combos.is_empty() {
        ui.add_space(6.);
        ui.weak("No multi-key combos defined yet. Click `+ Add combo`, then pick 2 or more trigger keys on the board.");
        return;
    }

    if state.selected_combo.is_none_or(|ci| ci >= doc.combos.len()) {
        state.selected_combo = Some(0);
    }

    ui.horizontal_wrapped(|ui| {
        for (i, combo) in doc.combos.iter().enumerate() {
            let (lbl, _) = combo
                .output
                .short_labels(super::layouts::LayoutId::QwertyUs);
            if ui
                .selectable_label(
                    state.selected_combo == Some(i),
                    format!("{} ({lbl})", combo.name),
                )
                .clicked()
            {
                state.selected_combo = Some(i);
            }
        }
    });

    let Some(ci) = state.selected_combo.filter(|&i| i < doc.combos.len()) else {
        return;
    };
    ui.separator();
    let mut combo = doc.combos[ci].clone();
    let orig = combo.clone();

    ui.horizontal(|ui| {
        ui.label("Name");
        ui.add(egui::TextEdit::singleline(&mut combo.name).desired_width(110.));
        ui.toggle_value(&mut state.picking_combo_keys, "Pick keys on board")
            .on_hover_text(
                "When active, clicking keys on the board adds or removes them from this combo",
            );
    });

    ui.horizontal_wrapped(|ui| {
        ui.label("Triggers");
        if combo.keys.is_empty() {
            ui.weak("click keys on the keyboard above");
        }
        let mut remove_pos = None;
        for (pos, &ki) in combo.keys.iter().enumerate() {
            let (lbl, _) = doc.legends(active_layer, ki, super::layouts::LayoutId::QwertyUs);
            if ui
                .button(format!("#{ki} ({lbl}) ×"))
                .on_hover_text("Remove key from combo")
                .clicked()
            {
                remove_pos = Some(pos);
            }
        }
        if let Some(pos) = remove_pos {
            combo.keys.remove(pos);
        }
    });

    let mut out_qmk = combo.output.to_qmk();
    ui.horizontal(|ui| {
        ui.label("Output (QMK)");
        if ui
            .add(egui::TextEdit::singleline(&mut out_qmk).desired_width(140.))
            .changed()
        {
            combo.output = parse_qmk_binding(&out_qmk, &HashMap::new());
        }
        ui.weak(format!("ZMK: {}", combo.output.to_zmk()));
    });

    ui.horizontal(|ui| {
        let mut ms = combo.timeout_ms.unwrap_or(50) as u32;
        ui.label("Timeout (ms)");
        if ui
            .add(egui::DragValue::new(&mut ms).range(10..=500).speed(1))
            .changed()
        {
            combo.timeout_ms = Some(ms as u16);
        }
    });

    if combo != orig {
        history.push(doc);
        doc.combos[ci] = combo;
    }
}

fn apply_palette_pick(binding: &mut Binding, qmk: &str) {
    match binding {
        Binding::ModTap { tap, .. } | Binding::LayerTap { tap, .. } => {
            *tap = qmk.to_owned();
        }
        Binding::Modified { key, .. } => {
            *key = qmk.to_owned();
        }
        _ => *binding = Binding::Key(qmk.to_owned()),
    }
}

fn show_behaviors(
    ui: &mut Ui,
    state: &mut EditorState,
    doc: &mut KeymapDoc,
    history: &mut History,
) {
    ui.horizontal_wrapped(|ui| {
        for (tab, label) in [
            (
                BehaviorTab::HoldTap,
                format!("Hold-Tap ({})", doc.hold_taps.len()),
            ),
            (
                BehaviorTab::TapDance,
                format!("Tap Dance ({})", doc.tap_dances.len()),
            ),
            (
                BehaviorTab::Overrides,
                format!("Overrides ({})", doc.overrides.len()),
            ),
            (
                BehaviorTab::Macros,
                format!("Macros ({})", doc.macros.len()),
            ),
            (
                BehaviorTab::TriLayers,
                format!("Tri-Layers ({})", doc.conditional_layers.len()),
            ),
        ] {
            ui.selectable_value(&mut state.behavior_tab, tab, label);
        }
    });
    ui.separator();
    let max_h = ui.available_height().clamp(140., 225.);
    ScrollArea::vertical()
        .id_salt(("behaviors_scroll", state.behavior_tab as u8))
        .max_height(max_h)
        .show(ui, |ui| match state.behavior_tab {
            BehaviorTab::HoldTap => show_hold_tap_tab(ui, doc, history),
            BehaviorTab::TapDance => show_tap_dance_tab(ui, doc, history),
            BehaviorTab::Overrides => show_overrides_tab(ui, doc, history),
            BehaviorTab::Macros => show_macros_tab(ui, doc, history),
            BehaviorTab::TriLayers => show_tri_layers_tab(ui, doc, history),
        });
}

fn show_hold_tap_tab(ui: &mut Ui, doc: &mut KeymapDoc, history: &mut History) {
    if ui.button("+ Add hold-tap behavior").clicked() {
        history.push(doc);
        let n = doc.hold_taps.len();
        doc.hold_taps.push(HoldTapBehavior {
            name: if n == 0 {
                "hm".into()
            } else {
                format!("hm_{n}")
            },
            flavor: HoldTapFlavor::Balanced,
            tapping_term_ms: 200,
            quick_tap_ms: Some(150),
            require_prior_idle_ms: Some(125),
        });
    }
    let mut del = None;
    for (i, orig) in doc.hold_taps.clone().iter().enumerate() {
        let mut cur = orig.clone();
        ui.group(|ui| {
            ui.horizontal(|ui| {
                ui.label("Name &");
                ui.add(egui::TextEdit::singleline(&mut cur.name).desired_width(80.));
                egui::ComboBox::from_id_salt(("ht_flavor", i))
                    .selected_text(cur.flavor.label())
                    .show_ui(ui, |ui| {
                        for &fl in HoldTapFlavor::ALL {
                            ui.selectable_value(&mut cur.flavor, fl, fl.label());
                        }
                    });
                if ui.button("×").clicked() {
                    del = Some(i);
                }
            });
            ui.horizontal_wrapped(|ui| {
                let mut term = cur.tapping_term_ms as u32;
                ui.label("Tap term");
                if ui
                    .add(
                        egui::DragValue::new(&mut term)
                            .range(50..=1000)
                            .suffix("ms"),
                    )
                    .changed()
                {
                    cur.tapping_term_ms = term as u16;
                }
                let mut qt_on = cur.quick_tap_ms.is_some();
                if ui.checkbox(&mut qt_on, "Quick-tap").changed() {
                    cur.quick_tap_ms = qt_on.then_some(150);
                }
                if let Some(qt) = cur.quick_tap_ms.as_mut() {
                    let mut v = *qt as u32;
                    if ui
                        .add(egui::DragValue::new(&mut v).range(0..=1000).suffix("ms"))
                        .changed()
                    {
                        *qt = v as u16;
                    }
                }
                let mut idle_on = cur.require_prior_idle_ms.is_some();
                if ui.checkbox(&mut idle_on, "Prior idle").changed() {
                    cur.require_prior_idle_ms = idle_on.then_some(125);
                }
                if let Some(idle) = cur.require_prior_idle_ms.as_mut() {
                    let mut v = *idle as u32;
                    if ui
                        .add(egui::DragValue::new(&mut v).range(0..=1000).suffix("ms"))
                        .changed()
                    {
                        *idle = v as u16;
                    }
                }
            });
        });
        if &cur != orig {
            history.push(doc);
            doc.hold_taps[i] = cur;
        }
    }
    if let Some(i) = del {
        history.push(doc);
        doc.hold_taps.remove(i);
    }
}

fn show_tap_dance_tab(ui: &mut Ui, doc: &mut KeymapDoc, history: &mut History) {
    if ui.button("+ Add tap dance").clicked() {
        history.push(doc);
        let n = doc.tap_dances.len();
        doc.tap_dances.push(TapDanceDef {
            name: format!("TD{n}"),
            on_tap: Binding::Key("KC_ESC".into()),
            on_hold: Binding::None,
            on_double_tap: Binding::Key("KC_GRV".into()),
            on_tap_hold: Binding::None,
            tapping_term_ms: 200,
        });
    }
    let mut del = None;
    for (i, orig) in doc.tap_dances.clone().iter().enumerate() {
        let mut cur = orig.clone();
        ui.group(|ui| {
            ui.horizontal(|ui| {
                ui.label("ID");
                ui.add(egui::TextEdit::singleline(&mut cur.name).desired_width(70.));
                let mut term = cur.tapping_term_ms as u32;
                if ui
                    .add(
                        egui::DragValue::new(&mut term)
                            .range(50..=1000)
                            .suffix("ms"),
                    )
                    .changed()
                {
                    cur.tapping_term_ms = term as u16;
                }
                if ui.button("×").clicked() {
                    del = Some(i);
                }
            });
            ui.horizontal_wrapped(|ui| {
                for (lbl, slot) in [
                    ("1×Tap", &mut cur.on_tap),
                    ("Hold", &mut cur.on_hold),
                    ("2×Tap", &mut cur.on_double_tap),
                    ("Tap+Hold", &mut cur.on_tap_hold),
                ] {
                    ui.label(lbl);
                    let mut q = slot.to_qmk();
                    if ui
                        .add(egui::TextEdit::singleline(&mut q).desired_width(78.))
                        .changed()
                    {
                        *slot = parse_qmk_binding(&q, &HashMap::new());
                    }
                }
            });
        });
        if &cur != orig {
            history.push(doc);
            doc.tap_dances[i] = cur;
        }
    }
    if let Some(i) = del {
        history.push(doc);
        doc.tap_dances.remove(i);
    }
}

fn show_overrides_tab(ui: &mut Ui, doc: &mut KeymapDoc, history: &mut History) {
    if ui.button("+ Add key override / mod-morph").clicked() {
        history.push(doc);
        let n = doc.overrides.len();
        doc.overrides.push(KeyOverride {
            name: format!("ov_{n}"),
            trigger_mod: "LSFT".into(),
            trigger_key: "KC_BSPC".into(),
            replacement: Binding::Key("KC_DEL".into()),
            layers: Vec::new(),
        });
    }
    let mut del = None;
    for (i, orig) in doc.overrides.clone().iter().enumerate() {
        let mut cur = orig.clone();
        ui.group(|ui| {
            ui.horizontal_wrapped(|ui| {
                ui.add(egui::TextEdit::singleline(&mut cur.name).desired_width(75.));
                modifier_combo(ui, "Mod", ("ov_mod", i), &mut cur.trigger_mod);
                ui.label("Key");
                ui.add(egui::TextEdit::singleline(&mut cur.trigger_key).desired_width(78.));
                ui.label("→");
                let mut repl = cur.replacement.to_qmk();
                if ui
                    .add(egui::TextEdit::singleline(&mut repl).desired_width(82.))
                    .changed()
                {
                    cur.replacement = parse_qmk_binding(&repl, &HashMap::new());
                }
                if ui.button("×").clicked() {
                    del = Some(i);
                }
            });
        });
        if &cur != orig {
            history.push(doc);
            doc.overrides[i] = cur;
        }
    }
    if let Some(i) = del {
        history.push(doc);
        doc.overrides.remove(i);
    }
}

fn show_macros_tab(ui: &mut Ui, doc: &mut KeymapDoc, history: &mut History) {
    if ui.button("+ Add macro").clicked() {
        history.push(doc);
        let n = doc.macros.len();
        doc.macros.push(MacroDef {
            name: format!("M{n}"),
            steps: vec![MacroStep::Text("hello".into())],
        });
    }
    let mut del = None;
    for (i, orig) in doc.macros.clone().iter().enumerate() {
        let mut cur = orig.clone();
        ui.group(|ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("ID");
                ui.add(egui::TextEdit::singleline(&mut cur.name).desired_width(70.));
                if ui.button("+Text").clicked() {
                    cur.steps.push(MacroStep::Text("".into()));
                }
                if ui.button("+Tap").clicked() {
                    cur.steps.push(MacroStep::Tap("KC_ENT".into()));
                }
                if ui.button("+Down").clicked() {
                    cur.steps.push(MacroStep::Down("KC_LCTL".into()));
                }
                if ui.button("+Up").clicked() {
                    cur.steps.push(MacroStep::Up("KC_LCTL".into()));
                }
                if ui.button("+Delay").clicked() {
                    cur.steps.push(MacroStep::DelayMs(50));
                }
                if ui.button("×").clicked() {
                    del = Some(i);
                }
            });
            let mut rem_step = None;
            for (si, step) in cur.steps.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    match step {
                        MacroStep::Text(t) => {
                            ui.label("Text");
                            ui.add(egui::TextEdit::singleline(t).desired_width(140.));
                        }
                        MacroStep::Tap(k) => {
                            ui.label("Tap");
                            ui.add(egui::TextEdit::singleline(k).desired_width(90.));
                        }
                        MacroStep::Down(k) => {
                            ui.label("Down");
                            ui.add(egui::TextEdit::singleline(k).desired_width(90.));
                        }
                        MacroStep::Up(k) => {
                            ui.label("Up");
                            ui.add(egui::TextEdit::singleline(k).desired_width(90.));
                        }
                        MacroStep::DelayMs(ms) => {
                            ui.label("Delay");
                            let mut v = *ms as u32;
                            if ui
                                .add(egui::DragValue::new(&mut v).range(0..=5000).suffix("ms"))
                                .changed()
                            {
                                *ms = v as u16;
                            }
                        }
                    }
                    if ui.small_button("×").clicked() {
                        rem_step = Some(si);
                    }
                });
            }
            if let Some(si) = rem_step {
                cur.steps.remove(si);
            }
        });
        if &cur != orig {
            history.push(doc);
            doc.macros[i] = cur;
        }
    }
    if let Some(i) = del {
        history.push(doc);
        doc.macros.remove(i);
    }
}

fn show_tri_layers_tab(ui: &mut Ui, doc: &mut KeymapDoc, history: &mut History) {
    let layer_count = doc.layers.len().max(4) as u8;
    if ui.button("+ Add conditional / tri-layer").clicked() {
        history.push(doc);
        let n = doc.conditional_layers.len();
        doc.conditional_layers.push(ConditionalLayer {
            name: if n == 0 {
                "adjust".into()
            } else {
                format!("tri_{n}")
            },
            if_layers: vec![1, 2],
            then_layer: 3.min(doc.layers.len().saturating_sub(1)) as u8,
        });
    }
    let mut del = None;
    for (i, orig) in doc.conditional_layers.clone().iter().enumerate() {
        let mut cur = orig.clone();
        while cur.if_layers.len() < 2 {
            cur.if_layers.push(1);
        }
        ui.group(|ui| {
            ui.horizontal_wrapped(|ui| {
                ui.add(egui::TextEdit::singleline(&mut cur.name).desired_width(80.));
                layer_combo(ui, "If", ("tri_a", i), &mut cur.if_layers[0], layer_count);
                layer_combo(ui, "+", ("tri_b", i), &mut cur.if_layers[1], layer_count);
                layer_combo(ui, "→", ("tri_then", i), &mut cur.then_layer, layer_count);
                if ui.button("×").clicked() {
                    del = Some(i);
                }
            });
        });
        if &cur != orig {
            history.push(doc);
            doc.conditional_layers[i] = cur;
        }
    }
    if let Some(i) = del {
        history.push(doc);
        doc.conditional_layers.remove(i);
    }
}

fn show_code_preview(ui: &mut Ui, state: &mut EditorState, doc: &KeymapDoc) {
    let mut text = match state.preview_format {
        PreviewFormat::QmkJson => export_qmk_json(doc).unwrap_or_else(|e| e),
        PreviewFormat::QmkC => export_qmk_c(doc),
        PreviewFormat::Zmk => export_zmk_keymap(doc),
        PreviewFormat::Vial => export_vial(doc).unwrap_or_else(|e| e),
        PreviewFormat::Svg => export_svg_cheatsheet(doc, LayoutId::QwertyUs, true),
        PreviewFormat::CustomJson => export_custom_json(doc).unwrap_or_else(|e| e),
    };
    ui.horizontal_wrapped(|ui| {
        for fmt in [
            PreviewFormat::QmkJson,
            PreviewFormat::QmkC,
            PreviewFormat::Zmk,
            PreviewFormat::Vial,
            PreviewFormat::Svg,
            PreviewFormat::CustomJson,
        ] {
            ui.selectable_value(&mut state.preview_format, fmt, fmt.label());
        }
        ui.separator();
        if ui.button("Copy").clicked() {
            ui.ctx().copy_text(text.clone());
        }
    });
    ui.add_space(4.);
    let max_h = ui.available_height().clamp(140., 230.);
    ScrollArea::vertical()
        .id_salt("keymap_code_preview")
        .max_height(max_h)
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut text)
                    .code_editor()
                    .interactive(false)
                    .desired_width(f32::INFINITY),
            );
        });
}
