//! Graphical QMK/ZMK keymap editor, searchable keycode palette, combo/chord editor,
//! custom tester key assignment inspector, and live QMK/ZMK/JSON code preview.
use super::{
    formats::{
        MAX_IMPORT_LAYERS, export_custom_json, export_qmk_c, export_qmk_json, export_zmk_keymap,
        parse_qmk_binding, validate_import_binding_budget,
    },
    keymap::{
        Binding, Combo, ConditionalLayer, History, HoldTapBehavior, HoldTapFlavor, KEYCODES,
        KeyCategory, KeyOverride, KeycodeSpec, KeymapDoc, Layer, MODIFIERS, MacroDef, MacroStep,
        TapDanceDef, mod_short_label,
    },
    layouts::LayoutId,
    render::Mode,
    svg::export_svg_cheatsheet,
    vial::export_vial,
};
use egui::{ScrollArea, Ui, vec2};
use std::collections::HashMap;

mod inspector;
use inspector::show_key_inspector;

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
    preview: Option<CodePreview>,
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
            preview: None,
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
    if doc.layers.is_empty() || (doc.layers.len() == 1 && mode == Mode::Test) {
        return;
    }
    if *active_layer >= doc.layers.len() {
        *active_layer = 0;
    }
    let error_id = ui.make_persistent_id("layer_edit_error");
    let mut error = ui.data_mut(|data| {
        data.get_temp::<(u64, String)>(error_id)
            .filter(|(revision, _)| *revision == history.revision())
            .map(|(_, error)| error)
    });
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
                error = None;
            }
        }
        if mode == Mode::Edit {
            show_layer_actions(ui, doc, active_layer, history, &mut error);
        }
    });
    if let Some(err) = error {
        if mode == Mode::Edit {
            ui.colored_label(ui.visuals().error_fg_color, &err);
        }
        ui.data_mut(|data| data.insert_temp(error_id, (history.revision(), err)));
    } else {
        ui.data_mut(|data| data.remove::<(u64, String)>(error_id));
    }
}

fn show_layer_actions(
    ui: &mut Ui,
    doc: &mut KeymapDoc,
    active_layer: &mut usize,
    history: &mut History,
    error: &mut Option<String>,
) {
    ui.separator();
    let blocked = validate_import_binding_budget(doc.layers.len() + 1, doc.board.keys.len()).err();
    let can_insert = blocked.is_none();
    let disabled_reason = blocked.as_deref().unwrap_or_default();
    if ui
        .add_enabled(can_insert, egui::Button::new("+ Layer"))
        .on_disabled_hover_text(disabled_reason)
        .clicked()
    {
        history.push(doc);
        let idx = doc.layers.len();
        let enc_count = doc.board.encoder_indices().len();
        doc.layers.push(Layer {
            name: format!("Layer {idx}"),
            bindings: vec![Binding::Trans; doc.board.keys.len()],
            encoders: vec![Default::default(); enc_count],
        });
        *active_layer = idx;
        *error = None;
    }
    let edit = if ui
        .add_enabled(can_insert, egui::Button::new("Duplicate"))
        .on_disabled_hover_text(disabled_reason)
        .clicked()
    {
        Some(doc.duplicate_layer(*active_layer, history))
    } else if ui
        .add_enabled(*active_layer > 0, egui::Button::new("Delete"))
        .on_disabled_hover_text("The base layer supplies transparent keys.")
        .clicked()
    {
        Some(doc.delete_layer(*active_layer, history))
    } else {
        None
    };
    if let Some(result) = edit {
        match result {
            Ok(layer) => {
                *active_layer = layer;
                *error = None;
            }
            Err(err) => *error = Some(err),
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

fn layer_combo(ui: &mut Ui, label: &str, id: impl egui::AsIdSalt, layer: &mut u8, count: usize) {
    ui.horizontal(|ui| {
        ui.label(label);
        egui::ComboBox::from_id_salt(id)
            .selected_text(format!("Layer {layer}"))
            .show_ui(ui, |ui| {
                for l in 0..count.min(MAX_IMPORT_LAYERS) as u8 {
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
        RightPane::Code => show_code_preview(ui, state, doc, history.revision()),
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
                    if !palette_matches(spec, state.category, &query) {
                        continue;
                    }
                    let btn = ui
                        .add_sized(vec2(54., 26.), egui::Button::new(spec.short_label))
                        .on_hover_text(format!("{}  ·  ZMK: {}", spec.qmk, spec.zmk));
                    if btn.clicked()
                        && let Some(idx) = *selected
                        && let Some(current) = doc
                            .layers
                            .get(active_layer)
                            .and_then(|layer| layer.bindings.get(idx))
                    {
                        let mut picked = current.clone();
                        apply_palette_pick(&mut picked, spec.qmk);
                        if &picked != current {
                            history.push(doc);
                            doc.layers[active_layer].bindings[idx] = picked;
                        }
                        if state.auto_advance && idx + 1 < doc.board.keys.len() {
                            *selected = Some(idx + 1);
                        }
                    }
                }
            });
        });
}

fn palette_matches(spec: &KeycodeSpec, category: Option<KeyCategory>, query: &str) -> bool {
    category.is_none_or(|category| spec.category == category)
        && (query.is_empty()
            || [spec.qmk, spec.zmk, spec.short_label, spec.os_code]
                .iter()
                .any(|text| text.to_ascii_lowercase().contains(query)))
}

fn show_combos(
    ui: &mut Ui,
    state: &mut EditorState,
    doc: &mut KeymapDoc,
    active_layer: usize,
    history: &mut History,
) {
    show_combo_actions(ui, state, doc, history);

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

    if combo != doc.combos[ci] {
        history.push(doc);
        doc.combos[ci] = combo;
    }
}

fn show_combo_actions(
    ui: &mut Ui,
    state: &mut EditorState,
    doc: &mut KeymapDoc,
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
    for i in 0..doc.hold_taps.len() {
        let mut cur = doc.hold_taps[i].clone();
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
        if cur != doc.hold_taps[i] {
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
    for i in 0..doc.tap_dances.len() {
        let mut cur = doc.tap_dances[i].clone();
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
        if cur != doc.tap_dances[i] {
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
    for i in 0..doc.overrides.len() {
        let mut cur = doc.overrides[i].clone();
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
        if cur != doc.overrides[i] {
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
    for i in 0..doc.macros.len() {
        let mut cur = doc.macros[i].clone();
        ui.group(|ui| {
            if show_macro_actions(ui, &mut cur) {
                del = Some(i);
            }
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
        if cur != doc.macros[i] {
            history.push(doc);
            doc.macros[i] = cur;
        }
    }
    if let Some(i) = del {
        history.push(doc);
        doc.macros.remove(i);
    }
}

fn show_macro_actions(ui: &mut Ui, cur: &mut MacroDef) -> bool {
    let mut deleted = false;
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
            deleted = true;
        }
    });
    deleted
}

fn show_tri_layers_tab(ui: &mut Ui, doc: &mut KeymapDoc, history: &mut History) {
    let layer_count = doc.layers.len();
    if ui
        .add_enabled(
            layer_count >= 4,
            egui::Button::new("+ Add conditional / tri-layer"),
        )
        .on_disabled_hover_text("Add layers for both triggers and the destination.")
        .clicked()
    {
        history.push(doc);
        let n = doc.conditional_layers.len();
        doc.conditional_layers.push(ConditionalLayer {
            name: if n == 0 {
                "adjust".into()
            } else {
                format!("tri_{n}")
            },
            if_layers: vec![1, 2],
            then_layer: 3,
        });
    }
    let mut del = None;
    for i in 0..doc.conditional_layers.len() {
        let mut cur = doc.conditional_layers[i].clone();
        ui.group(|ui| {
            ui.horizontal_wrapped(|ui| {
                ui.add(egui::TextEdit::singleline(&mut cur.name).desired_width(80.));
                for (position, layer) in cur.if_layers.iter_mut().enumerate() {
                    let label = if position == 0 { "If" } else { "+" };
                    layer_combo(ui, label, ("tri_if", i, position), layer, layer_count);
                }
                layer_combo(ui, "→", ("tri_then", i), &mut cur.then_layer, layer_count);
                if ui.button("×").clicked() {
                    del = Some(i);
                }
            });
        });
        if cur != doc.conditional_layers[i] {
            history.push(doc);
            doc.conditional_layers[i] = cur;
        }
    }
    if let Some(i) = del {
        history.push(doc);
        doc.conditional_layers.remove(i);
    }
}

struct CodePreview {
    format: PreviewFormat,
    revision: u64,
    content: Result<String, String>,
}

impl CodePreview {
    fn new(doc: &KeymapDoc, format: PreviewFormat, revision: u64) -> Self {
        let content = match format {
            PreviewFormat::QmkJson => export_qmk_json(doc),
            PreviewFormat::QmkC => export_qmk_c(doc),
            PreviewFormat::Zmk => export_zmk_keymap(doc),
            PreviewFormat::Vial => export_vial(doc),
            PreviewFormat::Svg => Ok(export_svg_cheatsheet(doc, LayoutId::QwertyUs, true)),
            PreviewFormat::CustomJson => export_custom_json(doc),
        };
        Self {
            format,
            revision,
            content,
        }
    }
}

fn show_code_preview(ui: &mut Ui, state: &mut EditorState, doc: &KeymapDoc, revision: u64) {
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
        if state
            .preview
            .as_ref()
            .is_none_or(|p| p.revision != revision || p.format != state.preview_format)
        {
            state.preview = Some(CodePreview::new(doc, state.preview_format, revision));
        }
        if let Some(Ok(text)) = state.preview.as_ref().map(|p| &p.content) {
            ui.separator();
            if ui.button("Copy").clicked() {
                ui.ctx().copy_text(text.clone());
            }
        }
    });
    let Some(preview) = &state.preview else {
        return;
    };
    let mut text = match &preview.content {
        Ok(text) => text.as_str(),
        Err(error) => {
            ui.colored_label(ui.visuals().error_fg_color, error);
            return;
        }
    };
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
