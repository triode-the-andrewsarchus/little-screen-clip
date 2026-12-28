//! Auto-detecting importers and exporters for QMK (`keymap.json`, `keymap.c`, `info.json`),
//! ZMK (`.keymap` devicetree), KLE (Keyboard Layout Editor `.json`), and custom tester JSON.
use super::{
    boards::{ALL_BOARDS, BoardDef, BoardId, KeyGeom},
    keymap::{
        Binding, Combo, ConditionalLayer, CustomAssign, Dialect, EncoderBinding, HoldTapBehavior,
        HoldTapFlavor, KEYCODES, KeyOverride, KeymapDoc, Layer, MacroDef, MacroStep,
        SpaceCadetKind, TapDanceDef, normalize_qmk_alias, normalize_zmk_alias, os_to_spec,
        qmk_to_spec, zmk_mod_to_qmk, zmk_to_spec,
    },
    vial,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

pub(in crate::tools::hardware::keys) enum ImportOutcome {
    Keymap(KeymapDoc, String),
    BoardOnly(BoardDef, String),
    CustomAssignments(
        BTreeMap<usize, CustomAssign>,
        Option<BoardId>,
        Option<String>,
        String,
    ),
}

pub(in crate::tools::hardware::keys) fn import_auto(
    filename: &str,
    text: &str,
    current_board: &BoardDef,
) -> Result<ImportOutcome, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("Empty configuration file.".into());
    }
    let ext = filename
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();

    if matches!(ext.as_str(), "vil") || trimmed.starts_with('{') || trimmed.starts_with('[') {
        return import_json(filename, trimmed, current_board);
    }
    if matches!(ext.as_str(), "keymap" | "dtsi" | "overlay")
        || trimmed.contains("zmk,keymap")
        || trimmed.contains("&kp")
        || trimmed.contains("bindings = <")
    {
        return import_zmk(filename, trimmed, current_board);
    }
    if matches!(ext.as_str(), "c" | "h")
        || trimmed.contains("keymaps[")
        || trimmed.contains("LAYOUT")
    {
        return import_qmk_c(filename, trimmed, current_board);
    }
    Err("Unrecognized file format. Expected QMK (.json/.c), ZMK (.keymap), KLE (.json), or custom tester JSON.".into())
}

// ---------------------------------------------------------------------------
// JSON codecs: QMK keymap.json, QMK info.json, KLE .json, Custom Tester JSON
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct QmkKeymapJson {
    #[serde(default)]
    keyboard: String,
    #[serde(default)]
    keymap: String,
    #[serde(default)]
    layout: String,
    layers: Vec<Vec<String>>,
}

#[derive(Deserialize)]
struct CustomKeyEntry {
    index: usize,
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    label: Option<String>,
}

#[derive(Deserialize)]
struct CustomFullSchema {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    board: Option<BoardId>,
    #[serde(default)]
    keys: Option<Vec<serde_json::Value>>,
    #[serde(default)]
    assignments: Option<BTreeMap<String, serde_json::Value>>,
    #[serde(default)]
    layers: Option<Vec<Layer>>,
    #[serde(default)]
    combos: Option<Vec<Combo>>,
    #[serde(default)]
    hold_taps: Option<Vec<HoldTapBehavior>>,
    #[serde(default)]
    overrides: Option<Vec<KeyOverride>>,
    #[serde(default)]
    conditional_layers: Option<Vec<ConditionalLayer>>,
    #[serde(default)]
    tap_dances: Option<Vec<TapDanceDef>>,
    #[serde(default)]
    macros: Option<Vec<MacroDef>>,
}

fn import_json(
    filename: &str,
    trimmed: &str,
    current_board: &BoardDef,
) -> Result<ImportOutcome, String> {
    let val: serde_json::Value =
        serde_json::from_str(trimmed).map_err(|e| format!("Invalid JSON · {e}"))?;

    // 1) KLE array format: top-level array of arrays.
    if let Some(arr) = val.as_array() {
        let board = parse_kle_array(filename, arr)?;
        let msg = format!("Loaded KLE board ({} keys)", board.keys.len());
        return Ok(ImportOutcome::BoardOnly(board, msg));
    }

    let Some(obj) = val.as_object() else {
        return Err("Expected JSON object or KLE layout array.".into());
    };

    // 2) Vial `.vil` JSON layout (matrix + encoders + macros + tap dances + overrides).
    if vial::is_vial_payload(filename, obj) {
        return vial::import_vial(filename, &val, current_board);
    }

    // 3) lsc-keyboard-layout custom schema / tester assignments.
    if obj.get("format").and_then(|v| v.as_str()) == Some("lsc-keyboard-layout")
        || obj.contains_key("keys")
        || obj.contains_key("assignments")
        || obj.keys().all(|k| k.parse::<usize>().is_ok())
    {
        return import_custom_json(&val, current_board);
    }

    // 4) QMK keymap.json (`layers` array of string arrays).
    if let Some(layers_val) = obj.get("layers").and_then(|v| v.as_array())
        && layers_val
            .first()
            .and_then(|l| l.as_array())
            .and_then(|l| l.first())
            .is_some_and(|item| item.is_string())
    {
        let parsed: QmkKeymapJson =
            serde_json::from_value(val).map_err(|e| format!("Invalid QMK keymap JSON · {e}"))?;
        let key_count = parsed.layers.first().map(|l| l.len());
        let board = resolve_board(
            &format!("{} {} {}", parsed.keyboard, parsed.layout, filename),
            key_count,
            current_board,
        );
        let mut doc = KeymapDoc::default_for(board.clone());
        doc.preferred_dialect = Dialect::Qmk;
        doc.name = if !parsed.keymap.is_empty() {
            parsed.keymap
        } else if !parsed.keyboard.is_empty() {
            parsed.keyboard
        } else {
            stem_name(filename)
        };
        doc.layers = parsed
            .layers
            .iter()
            .enumerate()
            .map(|(li, raw_layer)| {
                let mut bindings: Vec<Binding> = raw_layer
                    .iter()
                    .map(|tok| parse_qmk_binding(tok, &HashMap::new()))
                    .collect();
                if doc.board.id == Some(BoardId::Ergodox)
                    && parsed.layout.eq_ignore_ascii_case("LAYOUT_ergodox_pretty")
                    && bindings.len() == 76
                {
                    bindings = remap_ergodox_pretty_to_canonical(bindings);
                }
                Layer {
                    name: format!("Layer {li}"),
                    bindings,
                    encoders: Vec::new(),
                }
            })
            .collect();
        doc.resize_layers_to_board();
        let msg = format!(
            "Loaded QMK keymap ({} layers · {})",
            doc.layers.len(),
            doc.board.name
        );
        return Ok(ImportOutcome::Keymap(doc, msg));
    }

    // 4) QMK info.json physical geometry (`layouts.<name>.layout`).
    if let Some(layouts_obj) = obj.get("layouts").and_then(|v| v.as_object()) {
        let kb_name = obj
            .get("keyboard_name")
            .and_then(|v| v.as_str())
            .unwrap_or("Imported QMK Keyboard");
        if let Some((layout_name, board)) = parse_qmk_info_layouts(kb_name, layouts_obj) {
            let msg = format!(
                "Loaded QMK geometry {kb_name} · {layout_name} ({} keys)",
                board.keys.len()
            );
            return Ok(ImportOutcome::BoardOnly(board, msg));
        }
    }

    Err("Unrecognized keyboard JSON structure.".into())
}

fn import_custom_json(
    val: &serde_json::Value,
    current_board: &BoardDef,
) -> Result<ImportOutcome, String> {
    if let Some(obj) = val.as_object()
        && !obj.is_empty()
        && obj.keys().all(|k| k.parse::<usize>().is_ok())
    {
        let mut map = BTreeMap::new();
        for (k, v) in obj {
            let idx: usize = k.parse().map_err(|_| format!("Invalid key index `{k}`"))?;
            map.insert(idx, parse_assign_value(v));
        }
        let msg = format!("Applied {} custom key assignments", map.len());
        return Ok(ImportOutcome::CustomAssignments(map, None, None, msg));
    }

    let parsed: CustomFullSchema =
        serde_json::from_value(val.clone()).map_err(|e| format!("Invalid custom JSON · {e}"))?;

    let mut assigns = BTreeMap::new();
    if let Some(keys) = &parsed.keys {
        for (seq, item) in keys.iter().enumerate() {
            if let Some(s) = item.as_str() {
                assigns.insert(seq, resolve_assign_string(s));
            } else if item.is_object() {
                let entry: CustomKeyEntry = serde_json::from_value(item.clone())
                    .map_err(|e| format!("Invalid key assignment entry · {e}"))?;
                assigns.insert(
                    entry.index,
                    CustomAssign {
                        code: entry.code.map(|c| resolve_code_alias(&c)),
                        label: entry.label,
                    },
                );
            }
        }
    }
    if let Some(map_obj) = &parsed.assignments {
        for (k, v) in map_obj {
            let idx: usize = k.parse().map_err(|_| format!("Invalid index `{k}`"))?;
            assigns.insert(idx, parse_assign_value(v));
        }
    }

    if let Some(layers) = parsed.layers
        && !layers.is_empty()
    {
        let board = parsed
            .board
            .map(BoardId::build)
            .unwrap_or_else(|| current_board.clone());
        let mut doc = KeymapDoc::default_for(board);
        doc.name = parsed.name.unwrap_or_else(|| doc.board.name.clone());
        doc.layers = layers;
        doc.custom_assigns = assigns;
        doc.combos = parsed.combos.unwrap_or_default();
        doc.hold_taps = parsed.hold_taps.unwrap_or_default();
        doc.overrides = parsed.overrides.unwrap_or_default();
        doc.conditional_layers = parsed.conditional_layers.unwrap_or_default();
        doc.tap_dances = parsed.tap_dances.unwrap_or_default();
        doc.macros = parsed.macros.unwrap_or_default();
        doc.preferred_dialect = Dialect::Tester;
        doc.resize_layers_to_board();
        let msg = format!(
            "Loaded custom layout `{}` ({} layers)",
            doc.name,
            doc.layers.len()
        );
        return Ok(ImportOutcome::Keymap(doc, msg));
    }

    if assigns.is_empty() && parsed.board.is_none() {
        return Err("Custom layout JSON contained no assignments or layers.".into());
    }
    let msg = format!("Loaded {} custom tester assignments", assigns.len());
    Ok(ImportOutcome::CustomAssignments(
        assigns,
        parsed.board,
        parsed.name,
        msg,
    ))
}

fn parse_assign_value(v: &serde_json::Value) -> CustomAssign {
    if let Some(s) = v.as_str() {
        return resolve_assign_string(s);
    }
    if let Some(obj) = v.as_object() {
        let code = obj
            .get("code")
            .and_then(|c| c.as_str())
            .map(resolve_code_alias);
        let label = obj
            .get("label")
            .and_then(|l| l.as_str())
            .map(ToOwned::to_owned);
        return CustomAssign { code, label };
    }
    CustomAssign::default()
}

fn resolve_assign_string(raw: &str) -> CustomAssign {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return CustomAssign::default();
    }
    let code = resolve_code_alias(trimmed);
    let label = os_to_spec(&code)
        .map(|s| s.short_label.to_owned())
        .unwrap_or_else(|| trimmed.to_owned());
    CustomAssign {
        code: Some(code),
        label: Some(label),
    }
}

fn resolve_code_alias(tok: &str) -> String {
    let t = tok.trim();
    if let Some(spec) = os_to_spec(t) {
        return spec.os_code.to_owned();
    }
    if t.to_ascii_uppercase().starts_with("KC_")
        && let Some(spec) = qmk_to_spec(t)
        && !spec.os_code.is_empty()
    {
        return spec.os_code.to_owned();
    }
    if t.len() == 1 {
        let ch = t.chars().next().unwrap();
        if ch.is_ascii_alphabetic() {
            return format!("Key{}", ch.to_ascii_uppercase());
        }
        if ch.is_ascii_digit() {
            return format!("Digit{ch}");
        }
    }
    if let Some(spec) = KEYCODES
        .iter()
        .find(|s| s.short_label.eq_ignore_ascii_case(t) && !s.os_code.is_empty())
    {
        return spec.os_code.to_owned();
    }
    t.to_owned()
}

fn parse_qmk_info_layouts(
    kb_name: &str,
    layouts_obj: &serde_json::Map<String, serde_json::Value>,
) -> Option<(String, BoardDef)> {
    // Pick the layout with the most physical keys (usually LAYOUT_all / primary full layout).
    let mut best: Option<(String, Vec<KeyGeom>)> = None;
    for (name, body) in layouts_obj {
        let Some(arr) = body.get("layout").and_then(|v| v.as_array()) else {
            continue;
        };
        let mut keys = Vec::with_capacity(arr.len());
        for item in arr {
            let Some(obj) = item.as_object() else {
                continue;
            };
            let x = obj.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let y = obj.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let w = obj.get("w").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
            let h = obj.get("h").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
            let r = obj.get("r").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let rx = obj.get("rx").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let ry = obj.get("ry").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let label = obj.get("label").and_then(|v| v.as_str()).unwrap_or("");
            let code = guess_os_from_legend(label);
            let qmk = os_to_spec(&code).map_or("KC_NO", |s| s.qmk).to_owned();
            let matrix = obj.get("matrix").and_then(|m| {
                let a = m.as_array()?;
                Some([a.first()?.as_u64()? as u8, a.get(1)?.as_u64()? as u8])
            });
            keys.push(KeyGeom::custom(x, y, w, h, r, rx, ry, code, qmk, matrix));
        }
        if !keys.is_empty()
            && best
                .as_ref()
                .is_none_or(|(_, prev)| keys.len() > prev.len())
        {
            best = Some((name.clone(), keys));
        }
    }
    let (layout_name, keys) = best?;
    let qmk_name = kb_name.to_ascii_lowercase().replace(' ', "_");
    let def = BoardDef::from_keys(
        None,
        kb_name.to_owned(),
        qmk_name,
        layout_name.clone(),
        keys,
    );
    Some((layout_name, def))
}

fn parse_kle_array(filename: &str, rows: &[serde_json::Value]) -> Result<BoardDef, String> {
    let mut keys = Vec::new();
    let mut cur_y = 0.0_f32;
    let mut rot_angle = 0.0_f32;
    let mut rx = 0.0_f32;
    let mut ry = 0.0_f32;

    for row in rows {
        let Some(items) = row.as_array() else {
            continue;
        };
        let mut cur_x = rx;
        let mut next_w = 1.0_f32;
        let mut next_h = 1.0_f32;
        let mut decal = false;

        for item in items {
            if let Some(props) = item.as_object() {
                if let Some(r) = props.get("r").and_then(|v| v.as_f64()) {
                    rot_angle = r as f32;
                }
                if let Some(v) = props.get("rx").and_then(|v| v.as_f64()) {
                    rx = v as f32;
                    cur_x = rx;
                    cur_y = ry;
                }
                if let Some(v) = props.get("ry").and_then(|v| v.as_f64()) {
                    ry = v as f32;
                    cur_y = ry;
                }
                if let Some(dx) = props.get("x").and_then(|v| v.as_f64()) {
                    cur_x += dx as f32;
                }
                if let Some(dy) = props.get("y").and_then(|v| v.as_f64()) {
                    cur_y += dy as f32;
                }
                if let Some(w) = props.get("w").and_then(|v| v.as_f64()) {
                    next_w = w as f32;
                }
                if let Some(h) = props.get("h").and_then(|v| v.as_f64()) {
                    next_h = h as f32;
                }
                if let Some(d) = props.get("d").and_then(|v| v.as_bool()) {
                    decal = d;
                }
            } else if let Some(label) = item.as_str() {
                if !decal {
                    let top_legend = label.lines().next().unwrap_or("");
                    let code = guess_os_from_legend(top_legend);
                    let qmk = os_to_spec(&code).map_or("KC_NO", |s| s.qmk).to_owned();
                    let mut kg = KeyGeom::custom(
                        cur_x, cur_y, next_w, next_h, rot_angle, rx, ry, code, qmk, None,
                    );
                    if (next_w - 1.25).abs() < 0.05 && (next_h - 2.0).abs() < 0.05 {
                        kg.iso_enter = true;
                        kg.x -= 0.25;
                        kg.w = 1.5;
                        kg.h = 1.0;
                    }
                    keys.push(kg);
                }
                cur_x += next_w;
                next_w = 1.0;
                next_h = 1.0;
                decal = false;
            }
        }
        cur_y += 1.0;
    }

    if keys.is_empty() {
        return Err("KLE JSON contained no physical keys.".into());
    }
    Ok(BoardDef::from_keys(
        None,
        stem_name(filename),
        stem_name(filename).to_ascii_lowercase(),
        "LAYOUT".into(),
        keys,
    ))
}

fn guess_os_from_legend(legend: &str) -> String {
    let t = legend.trim();
    if t.is_empty() {
        return String::new();
    }
    let resolved = resolve_code_alias(t);
    if resolved != t || os_to_spec(&resolved).is_some() {
        return resolved;
    }
    match t.to_ascii_lowercase().as_str() {
        "esc" => "Escape".into(),
        "bksp" | "bs" | "backspace" => "Backspace".into(),
        "ret" | "return" | "enter" => "Enter".into(),
        "spc" | "space" => "Space".into(),
        "lctrl" | "ctrl" => "ControlLeft".into(),
        "lshft" | "lshift" | "shift" => "ShiftLeft".into(),
        "lalt" | "alt" => "AltLeft".into(),
        "lgui" | "super" | "win" | "cmd" => "SuperLeft".into(),
        "pgup" => "PageUp".into(),
        "pgdn" => "PageDown".into(),
        _ => t.to_owned(),
    }
}

// ---------------------------------------------------------------------------
// QMK keymap.c parser
// ---------------------------------------------------------------------------

fn strip_c_comments(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let b = input.as_bytes();
    let mut i = 0;
    let mut in_str = false;
    while i < b.len() {
        if in_str {
            out.push(b[i] as char);
            if b[i] == b'\\' && i + 1 < b.len() {
                i += 1;
                out.push(b[i] as char);
            } else if b[i] == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if b[i] == b'"' {
            in_str = true;
            out.push('"');
            i += 1;
        } else if i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'/' {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
        } else if i + 1 < b.len() && b[i] == b'/' && b[i + 1] == b'*' {
            i += 2;
            while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                if b[i] == b'\n' {
                    out.push('\n');
                }
                i += 1;
            }
            i += 2;
        } else {
            out.push(b[i] as char);
            i += 1;
        }
    }
    out
}

fn collect_c_defines_and_enums(clean: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let joined = clean.replace("\\\r\n", " ").replace("\\\n", " ");
    for line in joined.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("#define") {
            let mut parts = rest.split_ascii_whitespace();
            if let Some(name) = parts.next()
                && !name.contains('(')
            {
                let val = parts.collect::<Vec<_>>().join(" ");
                if !val.is_empty() {
                    map.insert(name.to_owned(), val);
                }
            }
        }
    }
    // Extract layer enums (assigning 0, 1, 2, ... unless explicitly assigned).
    let mut pos = 0;
    while let Some(idx) = clean[pos..].find("enum") {
        let start = pos + idx;
        if let Some(open) = clean[start..].find('{')
            && let Some(close) = clean[start + open..].find('}')
        {
            let body = &clean[start + open + 1..start + open + close];
            let mut next_num: usize = 0;
            for item in body.split(',') {
                let t = item.trim();
                if t.is_empty() {
                    continue;
                }
                if let Some((k, v)) = t.split_once('=') {
                    if let Ok(n) = v.trim().parse::<usize>() {
                        next_num = n;
                    }
                    map.insert(k.trim().to_owned(), next_num.to_string());
                } else if t.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    map.insert(t.to_owned(), next_num.to_string());
                }
                next_num += 1;
            }
            pos = start + open + close + 1;
        } else {
            break;
        }
    }
    map
}

fn resolve_alias_chained<'a>(tok: &'a str, aliases: &'a HashMap<String, String>) -> &'a str {
    let mut cur = tok.trim();
    for _ in 0..6 {
        let Some(next) = aliases.get(cur) else {
            break;
        };
        let next_t = next.trim();
        if next_t == cur || next_t.is_empty() {
            break;
        }
        cur = next_t;
    }
    cur
}

fn import_qmk_c(
    filename: &str,
    text: &str,
    current_board: &BoardDef,
) -> Result<ImportOutcome, String> {
    let clean = strip_c_comments(text);
    let aliases = collect_c_defines_and_enums(&clean);

    let mut parsed_slots: Vec<(Option<usize>, Layer)> = Vec::new();
    let mut layout_macro_name = String::new();
    let mut scan = 0;

    while let Some(rel) = clean[scan..].find("LAYOUT") {
        let start = scan + rel;
        // Skip `#define LAYOUT...` declarations or unrelated substrings before keymaps
        let line_start = clean[..start].rfind('\n').map_or(0, |i| i + 1);
        if clean[line_start..start].trim_start().starts_with("#define") {
            scan = start + 6;
            continue;
        }
        let after_layout = &clean[start..];
        let Some(open_rel) = after_layout.find('(') else {
            break;
        };
        let macro_id = after_layout[..open_rel].trim();
        if !macro_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            scan = start + 6;
            continue;
        }
        if layout_macro_name.is_empty() {
            layout_macro_name = macro_id.to_owned();
        }
        let paren_start = start + open_rel;
        let Some(paren_end) = matching_paren(&clean, paren_start) else {
            return Err("Unbalanced parentheses inside QMK LAYOUT macro.".into());
        };

        // Look backwards briefly for `[LAYER_NAME] =`
        let lookback_start = clean[..start]
            .rfind(|c| c == ',' || c == '{')
            .map_or(0, |i| i + 1);
        let prefix = clean[lookback_start..start].trim();
        let (layer_slot, layer_name) = if let Some(b1) = prefix.find('[')
            && let Some(b2) = prefix[b1 + 1..].find(']')
        {
            let tag = prefix[b1 + 1..b1 + 1 + b2].trim();
            let resolved_tag = resolve_alias_chained(tag, &aliases);
            let slot = resolved_tag.parse::<usize>().ok();
            (slot, tag.trim_start_matches('_').to_owned())
        } else {
            (None, format!("Layer {}", parsed_slots.len()))
        };

        let inner = &clean[paren_start + 1..paren_end];
        let tokens = split_top_level_args(inner);
        if !tokens.is_empty() {
            let mut bindings: Vec<Binding> = tokens
                .into_iter()
                .map(|t| parse_qmk_binding(&t, &aliases))
                .collect();
            if macro_id.eq_ignore_ascii_case("LAYOUT_ergodox_pretty") && bindings.len() == 76 {
                bindings = remap_ergodox_pretty_to_canonical(bindings);
            }
            parsed_slots.push((
                layer_slot,
                Layer {
                    name: layer_name,
                    bindings,
                    encoders: Vec::new(),
                },
            ));
        }
        scan = paren_end + 1;
    }

    if parsed_slots.is_empty() {
        return Err("No QMK LAYOUT(...) layer calls found in file.".into());
    }

    let total_layers = parsed_slots
        .iter()
        .filter_map(|(s, _)| *s)
        .max()
        .map_or(parsed_slots.len(), |m| (m + 1).max(parsed_slots.len()))
        .min(32);
    let mut ordered_slots: Vec<Option<Layer>> = vec![None; total_layers];
    let mut unplaced = Vec::new();
    for (slot, layer) in parsed_slots {
        if let Some(idx) = slot.filter(|&i| i < ordered_slots.len())
            && ordered_slots[idx].is_none()
        {
            ordered_slots[idx] = Some(layer);
        } else {
            unplaced.push(layer);
        }
    }
    let mut unplaced_iter = unplaced.into_iter();
    let key_count_hint = ordered_slots
        .iter()
        .flatten()
        .next()
        .map(|l| l.bindings.len())
        .unwrap_or(0);
    let parsed_layers: Vec<Layer> = ordered_slots
        .into_iter()
        .enumerate()
        .map(|(li, maybe)| {
            maybe
                .or_else(|| unplaced_iter.next())
                .unwrap_or_else(|| Layer {
                    name: format!("Layer {li}"),
                    bindings: vec![Binding::Trans; key_count_hint],
                    encoders: Vec::new(),
                })
        })
        .collect();

    let key_count = Some(parsed_layers[0].bindings.len());
    let board = resolve_board(
        &format!("{filename} {layout_macro_name}"),
        key_count,
        current_board,
    );
    let mut doc = KeymapDoc::default_for(board);
    doc.name = stem_name(filename);
    doc.layers = parsed_layers;
    doc.preferred_dialect = Dialect::Qmk;
    doc.combos = parse_qmk_c_combos(&clean, &aliases, &doc);
    parse_qmk_c_encoders(&clean, &aliases, &mut doc);
    doc.overrides = parse_qmk_c_overrides(&clean, &aliases);
    doc.conditional_layers = parse_qmk_c_tri_layers(&clean, &aliases);
    doc.tap_dances = parse_qmk_c_tap_dances(&clean, &aliases);
    doc.resize_layers_to_board();
    let msg = format!(
        "Loaded QMK C keymap ({} layers · {} combos · {})",
        doc.layers.len(),
        doc.combos.len(),
        doc.board.name
    );
    Ok(ImportOutcome::Keymap(doc, msg))
}

/// Reorders QMK's interleaved row-across-halves `LAYOUT_ergodox_pretty` (76 keys) into canonical
/// half-by-half `LAYOUT_ergodox` order matching `BoardId::Ergodox`.
fn remap_ergodox_pretty_to_canonical(pretty: Vec<Binding>) -> Vec<Binding> {
    const MAP: [usize; 76] = [
        // Row 0: L (0..7), R (7..14 -> 38..45)
        0, 1, 2, 3, 4, 5, 6, 38, 39, 40, 41, 42, 43, 44,
        // Row 1: L (14..21 -> 7..14), R (21..28 -> 45..52)
        7, 8, 9, 10, 11, 12, 13, 45, 46, 47, 48, 49, 50, 51,
        // Row 2: L (28..34 -> 14..20), R (34..40 -> 52..58)
        14, 15, 16, 17, 18, 19, 52, 53, 54, 55, 56, 57,
        // Row 3: L (40..47 -> 20..27), R (47..54 -> 58..65)
        20, 21, 22, 23, 24, 25, 26, 58, 59, 60, 61, 62, 63, 64,
        // Row 4: L (54..59 -> 27..32), R (59..64 -> 65..70)
        27, 28, 29, 30, 31, 65, 66, 67, 68, 69,
        // Thumbs top row: L (64..66 -> 32..34), R (66..68 -> 70..72)
        32, 33, 70, 71, // Thumbs home row outer: L (68 -> 34), R (69 -> 72)
        34, 72, // Thumbs bottom cluster: L (70..73 -> 35..38), R (73..76 -> 73..76)
        35, 36, 37, 73, 74, 75,
    ];
    let mut out = vec![Binding::Trans; 76];
    for (src_i, &dst_i) in MAP.iter().enumerate() {
        if let Some(b) = pretty.get(src_i) {
            out[dst_i] = b.clone();
        }
    }
    out
}

fn parse_qmk_c_encoders(clean: &str, aliases: &HashMap<String, String>, doc: &mut KeymapDoc) {
    let Some(em_pos) = clean.find("encoder_map") else {
        return;
    };
    let Some(eq_brace) = clean[em_pos..].find('{').map(|r| em_pos + r) else {
        return;
    };
    let Some(end_brace) = matching_brace(clean, eq_brace) else {
        return;
    };
    let body = &clean[eq_brace + 1..end_brace];
    let mut pos = 0;
    let mut seq_layer = 0_usize;
    while let Some(rel) = body[pos..].find('{') {
        let lo = pos + rel;
        let Some(lc) = matching_brace(body, lo) else {
            break;
        };
        let prefix = body[pos..lo].trim();
        let layer_idx = if let Some(b1) = prefix.rfind('[')
            && let Some(b2) = prefix[b1 + 1..].find(']')
        {
            let tag = prefix[b1 + 1..b1 + 1 + b2].trim();
            aliases
                .get(tag)
                .and_then(|v| v.parse::<usize>().ok())
                .or_else(|| {
                    let clean_tag = tag.trim_start_matches('_');
                    doc.layers
                        .iter()
                        .position(|l| l.name.eq_ignore_ascii_case(clean_tag))
                })
                .unwrap_or(seq_layer)
        } else {
            seq_layer
        };
        let entry = &body[lo + 1..lc];
        let mut encoders = Vec::new();
        let mut epos = 0;
        while let Some(erel) = entry[epos..].find("ENCODER_CCW_CW") {
            let cs = epos + erel;
            let Some(op) = entry[cs..].find('(').map(|r| cs + r) else {
                break;
            };
            let Some(cl) = matching_paren(entry, op) else {
                break;
            };
            let args = split_top_level_args(&entry[op + 1..cl]);
            if args.len() == 2 {
                encoders.push(EncoderBinding {
                    ccw: parse_qmk_binding(&args[0], aliases),
                    cw: parse_qmk_binding(&args[1], aliases),
                });
            }
            epos = cl + 1;
        }
        if let Some(layer) = doc.layers.get_mut(layer_idx)
            && !encoders.is_empty()
        {
            layer.encoders = encoders;
        }
        seq_layer += 1;
        pos = lc + 1;
    }
}

fn parse_qmk_c_overrides(clean: &str, aliases: &HashMap<String, String>) -> Vec<KeyOverride> {
    const CTORS: &[&str] = &[
        "ko_make_basic(",
        "ko_make_with_layers(",
        "ko_make_with_layers_and_negmods(",
        "ko_make_with_layers_negmods_and_options(",
    ];
    let mut out = Vec::new();
    let mut pos = 0;
    while let Some((rel, _ctor)) = CTORS
        .iter()
        .filter_map(|c| clean[pos..].find(c).map(|r| (r, *c)))
        .min_by_key(|(r, _)| *r)
    {
        let start = pos + rel;
        let Some(open) = clean[start..].find('(').map(|r| start + r) else {
            break;
        };
        let Some(close) = matching_paren(clean, open) else {
            break;
        };
        let args = split_top_level_args(&clean[open + 1..close]);
        if args.len() >= 3 {
            let mod_expr = resolve_alias_chained(&args[0], aliases);
            let trigger_mod = normalize_qmk_mod(mod_expr).unwrap_or("LSFT");
            let layers = args
                .get(3)
                .map(|expr| parse_qmk_layer_mask(expr, aliases))
                .unwrap_or_default();
            out.push(KeyOverride {
                name: format!("ko_{}", out.len()),
                trigger_mod: trigger_mod.to_owned(),
                trigger_key: normalize_qmk_key(&args[1], aliases),
                replacement: parse_qmk_binding(&args[2], aliases),
                layers,
            });
        }
        pos = close + 1;
    }
    out
}

fn parse_qmk_layer_mask(expr: &str, aliases: &HashMap<String, String>) -> Vec<u8> {
    let t = expr.trim();
    if t.is_empty() || t == "~0" || t == "~0U" || t.eq_ignore_ascii_case("0xFFFF") {
        return Vec::new();
    }
    let mut mask = 0_u32;
    for part in t.split('|') {
        let p = part
            .trim()
            .trim_start_matches('(')
            .trim_end_matches(')')
            .trim();
        if let Some((_, rhs)) = p.split_once("<<") {
            let bit_tok = resolve_alias_chained(rhs.trim(), aliases);
            if let Ok(bit) = bit_tok.parse::<u32>()
                && bit < 32
            {
                mask |= 1 << bit;
            }
        } else if let Some(hex) = p.strip_prefix("0x").or_else(|| p.strip_prefix("0X")) {
            if let Ok(v) = u32::from_str_radix(hex, 16) {
                mask |= v;
            }
        } else if let Ok(v) = resolve_alias_chained(p, aliases).parse::<u32>() {
            mask |= v;
        }
    }
    if mask == 0 || mask >= 0xFFFF {
        Vec::new()
    } else {
        (0..16_u8).filter(|b| (mask & (1 << b)) != 0).collect()
    }
}

fn parse_qmk_c_tri_layers(clean: &str, aliases: &HashMap<String, String>) -> Vec<ConditionalLayer> {
    let mut out = Vec::new();
    let resolve_l =
        |tok: &str| -> Option<u8> { resolve_alias_chained(tok, aliases).parse::<u8>().ok() };
    for (needle, expected_args, offset) in [
        ("update_tri_layer_state(", 4_usize, 1_usize),
        ("update_tri_layer(", 3, 0),
    ] {
        let mut pos = 0;
        while let Some(rel) = clean[pos..].find(needle) {
            let start = pos + rel;
            let Some(open) = clean[start..].find('(').map(|r| start + r) else {
                break;
            };
            let Some(close) = matching_paren(clean, open) else {
                break;
            };
            let args = split_top_level_args(&clean[open + 1..close]);
            if args.len() == expected_args
                && let (Some(l1), Some(l2), Some(then_l)) = (
                    resolve_l(&args[offset]),
                    resolve_l(&args[offset + 1]),
                    resolve_l(&args[offset + 2]),
                )
            {
                out.push(ConditionalLayer {
                    name: format!("tri_{l1}_{l2}_{then_l}"),
                    if_layers: vec![l1, l2],
                    then_layer: then_l,
                });
            }
            pos = close + 1;
        }
    }
    out
}

fn parse_qmk_c_tap_dances(clean: &str, aliases: &HashMap<String, String>) -> Vec<TapDanceDef> {
    const CTORS: &[&str] = &[
        "ACTION_TAP_DANCE_DOUBLE(",
        "ACTION_TAP_DANCE_LAYER_TOGGLE(",
        "ACTION_TAP_DANCE_FN_ADVANCED(",
        "ACTION_TAP_DANCE_FN(",
    ];
    let mut out = Vec::new();
    let mut pos = 0;
    while let Some((rel, ctor)) = CTORS
        .iter()
        .filter_map(|c| clean[pos..].find(c).map(|r| (r, *c)))
        .min_by_key(|(r, _)| *r)
    {
        let start = pos + rel;
        let Some(open) = clean[start..].find('(').map(|r| start + r) else {
            break;
        };
        let Some(close) = matching_paren(clean, open) else {
            break;
        };
        let args = split_top_level_args(&clean[open + 1..close]);
        let line_prefix = clean[..start]
            .rsplit(['{', ','])
            .next()
            .unwrap_or("")
            .trim();
        let name = line_prefix
            .find('[')
            .and_then(|b1| {
                line_prefix[b1 + 1..]
                    .find(']')
                    .map(|b2| line_prefix[b1 + 1..b1 + 1 + b2].trim())
            })
            .filter(|n| !n.is_empty())
            .map_or_else(|| format!("TD{}", out.len()), ToOwned::to_owned);
        match ctor {
            "ACTION_TAP_DANCE_DOUBLE(" if args.len() >= 2 => {
                out.push(TapDanceDef {
                    name,
                    on_tap: parse_qmk_binding(&args[0], aliases),
                    on_hold: Binding::None,
                    on_double_tap: parse_qmk_binding(&args[1], aliases),
                    on_tap_hold: Binding::None,
                    tapping_term_ms: 200,
                });
            }
            "ACTION_TAP_DANCE_LAYER_TOGGLE(" if args.len() >= 2 => {
                let layer = resolve_alias_chained(&args[1], aliases)
                    .parse::<u8>()
                    .unwrap_or(0);
                out.push(TapDanceDef {
                    name,
                    on_tap: parse_qmk_binding(&args[0], aliases),
                    on_hold: Binding::None,
                    on_double_tap: Binding::ToggleLayer(layer),
                    on_tap_hold: Binding::None,
                    tapping_term_ms: 200,
                });
            }
            "ACTION_TAP_DANCE_FN_ADVANCED(" | "ACTION_TAP_DANCE_FN(" => {
                out.push(TapDanceDef {
                    name,
                    on_tap: Binding::None,
                    on_hold: Binding::None,
                    on_double_tap: Binding::None,
                    on_tap_hold: Binding::None,
                    tapping_term_ms: 200,
                });
            }
            _ => {}
        }
        pos = close + 1;
    }
    out
}

fn matching_brace(s: &str, open_idx: usize) -> Option<usize> {
    let mut depth = 0_usize;
    for (off, ch) in s[open_idx..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(open_idx + off);
                }
            }
            _ => {}
        }
    }
    None
}

fn parse_qmk_c_combos(
    clean: &str,
    aliases: &HashMap<String, String>,
    doc: &KeymapDoc,
) -> Vec<Combo> {
    // 1) Collect `const uint16_t PROGMEM <name>[] = { ... COMBO_END };` arrays.
    let mut arrays: HashMap<String, Vec<String>> = HashMap::new();
    let mut pos = 0;
    while let Some(rel) = clean[pos..].find("COMBO_END") {
        let end_tok = pos + rel;
        let Some(open_brace) = clean[..end_tok].rfind('{') else {
            pos = end_tok + 9;
            continue;
        };
        let header = &clean[..open_brace];
        if let Some(brack) = header.rfind('[') {
            let before = header[..brack].trim_end();
            let name = before
                .rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .next()
                .unwrap_or("")
                .trim();
            if !name.is_empty() {
                let items = split_top_level_args(&clean[open_brace + 1..end_tok]);
                arrays.insert(name.to_owned(), items);
            }
        }
        pos = end_tok + 9;
    }

    // 2) Collect `COMBO(arr_name, output)` entries.
    let mut combos = Vec::new();
    let mut cpos = 0;
    let base_bindings = doc
        .layers
        .first()
        .map(|l| l.bindings.as_slice())
        .unwrap_or(&[]);
    while let Some(rel) = clean[cpos..].find("COMBO(") {
        let start = cpos + rel;
        let prev_char = clean[..start].chars().next_back();
        if prev_char.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') {
            cpos = start + 6;
            continue;
        }
        let Some(close) = matching_paren(clean, start + 5) else {
            break;
        };
        let args = split_top_level_args(&clean[start + 6..close]);
        if args.len() == 2 {
            let arr_name = args[0].trim();
            if let Some(trigger_tokens) = arrays.get(arr_name) {
                let mut key_indices = Vec::new();
                for tok in trigger_tokens {
                    let b = parse_qmk_binding(tok, aliases);
                    if let Some(idx) = base_bindings.iter().position(|kb| kb == &b) {
                        key_indices.push(idx);
                    } else if let Some(os) = b.os_code()
                        && let Some(idx) = doc.board.keys.iter().position(|k| k.default_code == os)
                    {
                        key_indices.push(idx);
                    }
                }
                if key_indices.len() >= 2 {
                    combos.push(Combo {
                        name: arr_name.trim_end_matches("_combo").to_owned(),
                        keys: key_indices,
                        output: parse_qmk_binding(&args[1], aliases),
                        layers: Vec::new(),
                        timeout_ms: None,
                    });
                }
            }
        }
        cpos = close + 1;
    }
    combos
}

fn matching_paren(s: &str, open_idx: usize) -> Option<usize> {
    let mut depth = 0_usize;
    for (off, ch) in s[open_idx..].char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(open_idx + off);
                }
            }
            _ => {}
        }
    }
    None
}

fn split_top_level_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0_usize;
    let mut start = 0_usize;
    for (i, ch) in s.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                let tok = s[start..i].trim();
                if !tok.is_empty() {
                    out.push(tok.to_owned());
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    let tail = s[start..].trim();
    if !tail.is_empty() {
        out.push(tail.to_owned());
    }
    out
}

pub(in crate::tools::hardware::keys) fn parse_qmk_binding(
    raw: &str,
    aliases: &HashMap<String, String>,
) -> Binding {
    let t = raw.trim();
    let resolved = resolve_alias_chained(t, aliases);
    if resolved == "_______"
        || resolved.eq_ignore_ascii_case("KC_TRNS")
        || resolved.eq_ignore_ascii_case("TRNS")
    {
        return Binding::Trans;
    }
    if resolved == "XXXXXXX"
        || resolved.eq_ignore_ascii_case("KC_NO")
        || matches!(resolved, "U_NP" | "U_NA" | "U_NU")
    {
        return Binding::None;
    }
    if let Some((op, inner)) = split_call(resolved) {
        let args = split_top_level_args(inner);
        let parse_layer =
            |s: &str| -> Option<u8> { resolve_alias_chained(s, aliases).parse::<u8>().ok() };
        match op.to_ascii_uppercase().as_str() {
            "MO" => {
                if let Some(l) = args.first().and_then(|s| parse_layer(s)) {
                    return Binding::MomentaryLayer(l);
                }
            }
            "TG" => {
                if let Some(l) = args.first().and_then(|s| parse_layer(s)) {
                    return Binding::ToggleLayer(l);
                }
            }
            "TO" => {
                if let Some(l) = args.first().and_then(|s| parse_layer(s)) {
                    return Binding::ToLayer(l);
                }
            }
            "DF" | "PDF" => {
                if let Some(l) = args.first().and_then(|s| parse_layer(s)) {
                    return Binding::DefaultLayer(l);
                }
            }
            "TT" => {
                if let Some(l) = args.first().and_then(|s| parse_layer(s)) {
                    return Binding::TapToggleLayer(l);
                }
            }
            "LM" if args.len() == 2 => {
                if let Some(l) = parse_layer(&args[0]) {
                    let mod_resolved = resolve_alias_chained(&args[1], aliases);
                    let m = normalize_qmk_mod(mod_resolved).unwrap_or("LCTL");
                    return Binding::LayerMod {
                        layer: l,
                        modifier: m.to_owned(),
                    };
                }
            }
            "OSL" => {
                if let Some(l) = args.first().and_then(|s| parse_layer(s)) {
                    return Binding::StickyLayer(l);
                }
            }
            "LT" if args.len() == 2 => {
                if let Some(l) = parse_layer(&args[0]) {
                    return Binding::layer_tap(l, normalize_qmk_key(&args[1], aliases));
                }
            }
            "MT" if args.len() == 2 => {
                let mod_resolved = resolve_alias_chained(&args[0], aliases);
                if let Some(m) = normalize_qmk_mod(mod_resolved) {
                    return Binding::mod_tap(m, normalize_qmk_key(&args[1], aliases));
                }
            }
            "LCTL_T" | "CTL_T" if args.len() == 1 => {
                return Binding::mod_tap("LCTL", normalize_qmk_key(&args[0], aliases));
            }
            "RCTL_T" if args.len() == 1 => {
                return Binding::mod_tap("RCTL", normalize_qmk_key(&args[0], aliases));
            }
            "LSFT_T" | "SFT_T" if args.len() == 1 => {
                return Binding::mod_tap("LSFT", normalize_qmk_key(&args[0], aliases));
            }
            "RSFT_T" if args.len() == 1 => {
                return Binding::mod_tap("RSFT", normalize_qmk_key(&args[0], aliases));
            }
            "LALT_T" | "ALT_T" | "LOPT_T" if args.len() == 1 => {
                return Binding::mod_tap("LALT", normalize_qmk_key(&args[0], aliases));
            }
            "RALT_T" | "ROPT_T" if args.len() == 1 => {
                return Binding::mod_tap("RALT", normalize_qmk_key(&args[0], aliases));
            }
            "LGUI_T" | "GUI_T" | "LCMD_T" | "LWIN_T" if args.len() == 1 => {
                return Binding::mod_tap("LGUI", normalize_qmk_key(&args[0], aliases));
            }
            "RGUI_T" | "RCMD_T" | "RWIN_T" if args.len() == 1 => {
                return Binding::mod_tap("RGUI", normalize_qmk_key(&args[0], aliases));
            }
            "SH_T" if args.len() == 1 => {
                let tap = normalize_qmk_key(&args[0], aliases);
                let short = qmk_to_spec(&tap).map_or(tap.as_str(), |s| s.short_label);
                return Binding::Raw {
                    qmk: format!("SH_T({tap})"),
                    zmk: "&none".into(),
                    label: format!("SH/{short}"),
                };
            }
            "OSM" if args.len() == 1 => {
                let mod_resolved = resolve_alias_chained(&args[0], aliases);
                if let Some(m) = normalize_qmk_mod(mod_resolved) {
                    return Binding::StickyMod(m.to_owned());
                }
            }
            "TD" if args.len() == 1 => {
                return Binding::TapDance(args[0].trim().to_owned());
            }
            "MC" if args.len() == 1 => {
                return Binding::Macro(args[0].trim().to_owned());
            }
            "MEH_T" if args.len() == 1 => {
                return Binding::mod_tap("MEH", normalize_qmk_key(&args[0], aliases));
            }
            "HYPR_T" | "ALL_T" if args.len() == 1 => {
                return Binding::mod_tap("HYPR", normalize_qmk_key(&args[0], aliases));
            }
            "C_S_T" | "LCS_T" if args.len() == 1 => {
                return Binding::mod_tap("LCS", normalize_qmk_key(&args[0], aliases));
            }
            "LCA_T" if args.len() == 1 => {
                return Binding::mod_tap("LCA", normalize_qmk_key(&args[0], aliases));
            }
            "LSA_T" if args.len() == 1 => {
                return Binding::mod_tap("LSA", normalize_qmk_key(&args[0], aliases));
            }
            "LSG_T" | "SGUI_T" if args.len() == 1 => {
                return Binding::mod_tap("LSG", normalize_qmk_key(&args[0], aliases));
            }
            "LCG_T" if args.len() == 1 => {
                return Binding::mod_tap("LCG", normalize_qmk_key(&args[0], aliases));
            }
            "LAG_T" if args.len() == 1 => {
                return Binding::mod_tap("LAG", normalize_qmk_key(&args[0], aliases));
            }
            _ => {
                if let Some((modifier, key)) = unwrap_qmk_mods(resolved, aliases) {
                    return Binding::Modified {
                        modifier: modifier.to_owned(),
                        key,
                    };
                }
            }
        }
        return Binding::Raw {
            qmk: resolved.to_owned(),
            zmk: "&none".into(),
            label: compact_raw_label(resolved),
        };
    }

    let norm = normalize_qmk_alias(resolved);
    match norm {
        "SC_LSPO" => return Binding::SpaceCadet(SpaceCadetKind::Lspo),
        "SC_RSPC" => return Binding::SpaceCadet(SpaceCadetKind::Rspc),
        "SC_LCPO" => return Binding::SpaceCadet(SpaceCadetKind::Lcpo),
        "SC_RCPC" => return Binding::SpaceCadet(SpaceCadetKind::Rcpc),
        "SC_LAPO" => return Binding::SpaceCadet(SpaceCadetKind::Lapo),
        "SC_RAPC" => return Binding::SpaceCadet(SpaceCadetKind::Rapc),
        "SC_SENT" => return Binding::SpaceCadet(SpaceCadetKind::Sent),
        "QK_GESC" => return Binding::GraveEsc,
        _ => {}
    }
    if norm.starts_with("MC_") && norm.len() > 3 {
        return Binding::Macro(norm[3..].to_ascii_lowercase());
    }
    if let Some(digits) = norm.strip_prefix('M')
        && !digits.is_empty()
        && digits.chars().all(|c| c.is_ascii_digit())
    {
        return Binding::Macro(norm.to_owned());
    }
    if qmk_to_spec(norm).is_some() {
        return Binding::Key(norm.to_owned());
    }
    Binding::Raw {
        qmk: resolved.to_owned(),
        zmk: "&none".into(),
        label: compact_raw_label(resolved),
    }
}

fn mod_mask_bit(op: &str) -> Option<u8> {
    match op.to_ascii_uppercase().as_str() {
        "C" | "LCTL" => Some(0b0001),
        "S" | "LSFT" => Some(0b0010),
        "A" | "LALT" | "LOPT" => Some(0b0100),
        "G" | "LGUI" | "LCMD" | "LWIN" => Some(0b1000),
        "LCS" | "C_S" => Some(0b0011),
        "LCA" => Some(0b0101),
        "LSA" => Some(0b0110),
        "LCG" => Some(0b1001),
        "LSG" | "SGUI" => Some(0b1010),
        "LAG" => Some(0b1100),
        "MEH" => Some(0b0111),
        "HYPR" | "ALL" => Some(0b1111),
        _ => None,
    }
}

fn mod_mask_to_label(mask: u8) -> Option<&'static str> {
    Some(match mask {
        0b0001 => "LCTL",
        0b0010 => "LSFT",
        0b0100 => "LALT",
        0b1000 => "LGUI",
        0b0011 => "LCS",
        0b0101 => "LCA",
        0b0110 => "LSA",
        0b1001 => "LCG",
        0b1010 => "LSG",
        0b1100 => "LAG",
        0b0111 => "MEH",
        0b1111 => "HYPR",
        _ => return None,
    })
}

fn unwrap_qmk_mods(
    expr: &str,
    aliases: &HashMap<String, String>,
) -> Option<(&'static str, String)> {
    // Handle single right-side wrappers (`RCTL`, `RSFT`, `RALT`, `RGUI`) directly.
    if let Some((op, inner)) = split_call(expr)
        && !inner.contains('(')
    {
        let right = match op.to_ascii_uppercase().as_str() {
            "RCTL" => Some("RCTL"),
            "RSFT" => Some("RSFT"),
            "RALT" | "ROPT" => Some("RALT"),
            "RGUI" | "RCMD" | "RWIN" => Some("RGUI"),
            _ => None,
        };
        if let Some(m) = right {
            return Some((m, normalize_qmk_key(inner, aliases)));
        }
    }

    let mut mask = 0_u8;
    let mut cur = expr.trim();
    let mut depth = 0;
    while let Some((op, inner)) = split_call(cur) {
        let Some(bit) = mod_mask_bit(op) else {
            break;
        };
        mask |= bit;
        cur = inner.trim();
        depth += 1;
        if depth > 4 {
            return None;
        }
    }
    if depth == 0 || cur.contains('(') {
        return None;
    }
    let modifier = mod_mask_to_label(mask)?;
    Some((modifier, normalize_qmk_key(cur, aliases)))
}

fn split_call(s: &str) -> Option<(&str, &str)> {
    let open = s.find('(')?;
    if !s.ends_with(')') {
        return None;
    }
    Some((s[..open].trim(), &s[open + 1..s.len() - 1]))
}

fn normalize_qmk_key(raw: &str, aliases: &HashMap<String, String>) -> String {
    let resolved = resolve_alias_chained(raw, aliases);
    normalize_qmk_alias(resolved).to_owned()
}

fn normalize_qmk_mod(raw: &str) -> Option<&'static str> {
    let mut s = raw.trim();
    while s.starts_with('(') && s.ends_with(')') && matching_paren(s, 0) == Some(s.len() - 1) {
        s = s[1..s.len() - 1].trim();
    }
    let t = s.to_ascii_uppercase();
    match t.as_str() {
        "MOD_LCTL" | "LCTL" | "MOD_MASK_CTRL" | "MOD_MASK_LCTL" => return Some("LCTL"),
        "MOD_LSFT" | "LSFT" | "MOD_MASK_SHIFT" | "MOD_MASK_LSFT" => return Some("LSFT"),
        "MOD_LALT" | "LALT" | "MOD_MASK_ALT" | "MOD_MASK_LALT" | "MOD_LOPT" => return Some("LALT"),
        "MOD_LGUI" | "LGUI" | "MOD_MASK_GUI" | "MOD_MASK_LGUI" | "MOD_LCMD" | "MOD_LWIN" => {
            return Some("LGUI");
        }
        "MOD_RCTL" | "RCTL" => return Some("RCTL"),
        "MOD_RSFT" | "RSFT" => return Some("RSFT"),
        "MOD_RALT" | "RALT" | "MOD_ROPT" => return Some("RALT"),
        "MOD_RGUI" | "RGUI" | "MOD_RCMD" | "MOD_RWIN" => return Some("RGUI"),
        "MOD_MEH" => return Some("MEH"),
        "MOD_HYPR" => return Some("HYPR"),
        _ => {}
    }
    let mut mask = 0_u8;
    let mut single_right = None;
    let parts: Vec<&str> = t.split('|').collect();
    for part in &parts {
        let p = part.trim();
        let atom = p
            .strip_prefix("MOD_BIT(")
            .and_then(|s| s.strip_suffix(')'))
            .map(str::trim)
            .unwrap_or(p);
        match atom {
            "MOD_LCTL" | "LCTL" | "KC_LCTL" | "MOD_MASK_CTRL" => mask |= 0b0001,
            "MOD_LSFT" | "LSFT" | "KC_LSFT" | "MOD_MASK_SHIFT" => mask |= 0b0010,
            "MOD_LALT" | "LALT" | "KC_LALT" | "MOD_LOPT" | "MOD_MASK_ALT" => mask |= 0b0100,
            "MOD_LGUI" | "LGUI" | "KC_LGUI" | "MOD_LCMD" | "MOD_LWIN" | "MOD_MASK_GUI" => {
                mask |= 0b1000
            }
            "MOD_MEH" => mask |= 0b0111,
            "MOD_HYPR" => mask |= 0b1111,
            "MOD_RCTL" | "RCTL" | "KC_RCTL" => single_right = Some("RCTL"),
            "MOD_RSFT" | "RSFT" | "KC_RSFT" => single_right = Some("RSFT"),
            "MOD_RALT" | "RALT" | "KC_RALT" | "MOD_ROPT" => single_right = Some("RALT"),
            "MOD_RGUI" | "RGUI" | "KC_RGUI" | "MOD_RCMD" | "MOD_RWIN" => {
                single_right = Some("RGUI")
            }
            _ => return None,
        }
    }
    if parts.len() == 1
        && mask == 0
        && let Some(r) = single_right
    {
        return Some(r);
    }
    mod_mask_to_label(mask)
}

// ---------------------------------------------------------------------------
// ZMK .keymap devicetree parser
// ---------------------------------------------------------------------------

fn extract_dt_block_with_compatible<'a>(clean: &'a str, compat: &str) -> Option<&'a str> {
    let needle = format!("\"{compat}\"");
    let pos = clean.find(&needle)?;
    let open = clean[..pos].rfind('{')?;
    let mut depth = 0_usize;
    for (off, ch) in clean[open..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&clean[open + 1..open + off]);
                }
            }
            _ => {}
        }
    }
    None
}

fn import_zmk(
    filename: &str,
    text: &str,
    current_board: &BoardDef,
) -> Result<ImportOutcome, String> {
    let clean = strip_c_comments(text);
    let aliases = collect_c_defines_and_enums(&clean);

    let hold_taps = parse_zmk_hold_taps(&clean, &aliases);
    let tap_dances = parse_zmk_tap_dances(&clean, &aliases);
    let overrides = parse_zmk_mod_morphs(&clean, &aliases);
    let macros = parse_zmk_macros(&clean, &aliases);
    let sticky_keys = parse_zmk_node_names(&clean, "zmk,behavior-sticky-key");
    let caps_words = parse_zmk_node_names(&clean, "zmk,behavior-caps-word");
    let conditional_layers = extract_dt_block_with_compatible(&clean, "zmk,conditional-layers")
        .map(|s| parse_zmk_conditional_layers(s, &aliases))
        .unwrap_or_default();

    let ctx = ZmkParseCtx {
        aliases: &aliases,
        hold_taps: hold_taps.iter().map(|h| h.name.as_str()).collect(),
        macros: macros.iter().map(|m| m.name.as_str()).collect(),
        tap_dances: tap_dances.iter().map(|t| t.name.as_str()).collect(),
        sticky_keys: sticky_keys.iter().map(String::as_str).collect(),
        caps_words: caps_words.iter().map(String::as_str).collect(),
        mod_morphs: overrides
            .iter()
            .map(|o| (o.name.as_str(), o.trigger_key.as_str()))
            .collect(),
    };

    let keymap_scope = extract_dt_block_with_compatible(&clean, "zmk,keymap").unwrap_or(&clean);
    let mut layers = Vec::new();
    let mut scan = 0;

    while let Some(rel) = keymap_scope[scan..].find("bindings") {
        let pos = scan + rel;
        let prev_ch = keymap_scope[..pos].chars().next_back();
        if prev_ch.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            scan = pos + 8;
            continue;
        }
        let after = keymap_scope[pos + "bindings".len()..].trim_start();
        let Some(after_eq) = after.strip_prefix('=') else {
            scan = pos + 8;
            continue;
        };
        let after_eq_trim = after_eq.trim_start();
        if !after_eq_trim.starts_with('<') {
            scan = pos + 8;
            continue;
        }
        let open_abs = keymap_scope.len() - after_eq_trim.len();
        let Some(close_rel) = keymap_scope[open_abs + 1..].find('>') else {
            return Err("Unclosed `bindings = < ... >` block in ZMK keymap.".into());
        };
        let body = &keymap_scope[open_abs + 1..open_abs + 1 + close_rel];

        // Extract enclosing layer node header (`name { display-name = "..."; ... bindings = <`)
        let prefix = &keymap_scope[..pos];
        let mut node_name = format!("Layer {}", layers.len());
        let mut display_name = None;
        let mut node_body_full = "";
        if let Some(brace) = prefix.rfind('{') {
            if let Some(end_brace) = matching_brace(keymap_scope, brace) {
                node_body_full = &keymap_scope[brace + 1..end_brace];
            }
            let block_hdr = prefix[..brace]
                .rsplit([';', '}', '{'])
                .next()
                .unwrap_or("")
                .trim();
            if !block_hdr.is_empty() && !block_hdr.contains("keymap") {
                node_name = block_hdr
                    .split_once(':')
                    .map_or(block_hdr, |(a, _)| a)
                    .trim()
                    .to_owned();
            }
            let block_body = &prefix[brace + 1..];
            for key in ["display-name", "label"] {
                if let Some(dn) = block_body.find(key)
                    && let Some(q1) = block_body[dn..].find('"')
                    && let Some(q2) = block_body[dn + q1 + 1..].find('"')
                {
                    display_name = Some(block_body[dn + q1 + 1..dn + q1 + 1 + q2].to_owned());
                    break;
                }
            }
        }

        let encoders = parse_zmk_sensor_bindings(node_body_full, &ctx);
        let bindings = parse_zmk_bindings_stream(body, &ctx);
        if !bindings.is_empty() {
            layers.push(Layer {
                name: display_name.unwrap_or(node_name),
                bindings,
                encoders,
            });
        }
        scan = open_abs + 1 + close_rel + 1;
    }

    if layers.is_empty() {
        return Err("No ZMK `bindings = < ... >` layers found in file.".into());
    }

    let combos = extract_dt_block_with_compatible(&clean, "zmk,combos")
        .map(|s| parse_zmk_combos(s, &ctx))
        .unwrap_or_default();

    let key_count = Some(layers[0].bindings.len());
    let board = resolve_board(filename, key_count, current_board);
    let mut doc = KeymapDoc::default_for(board);
    doc.name = stem_name(filename);
    doc.layers = layers;
    doc.combos = combos;
    doc.hold_taps = hold_taps;
    doc.overrides = overrides;
    doc.conditional_layers = conditional_layers;
    doc.tap_dances = tap_dances;
    doc.macros = macros;
    doc.preferred_dialect = Dialect::Zmk;
    doc.resize_layers_to_board();
    let msg = format!(
        "Loaded ZMK keymap ({} layers · {} combos · {})",
        doc.layers.len(),
        doc.combos.len(),
        doc.board.name
    );
    Ok(ImportOutcome::Keymap(doc, msg))
}

struct ZmkParseCtx<'a> {
    aliases: &'a HashMap<String, String>,
    hold_taps: Vec<&'a str>,
    macros: Vec<&'a str>,
    tap_dances: Vec<&'a str>,
    sticky_keys: Vec<&'a str>,
    caps_words: Vec<&'a str>,
    mod_morphs: Vec<(&'a str, &'a str)>,
}

impl<'a> ZmkParseCtx<'a> {
    fn empty(aliases: &'a HashMap<String, String>) -> Self {
        Self {
            aliases,
            hold_taps: Vec::new(),
            macros: Vec::new(),
            tap_dances: Vec::new(),
            sticky_keys: Vec::new(),
            caps_words: Vec::new(),
            mod_morphs: Vec::new(),
        }
    }
}

fn parse_zmk_node_names(clean: &str, compat: &str) -> Vec<String> {
    collect_dt_nodes_with_compatible(clean, compat)
        .into_iter()
        .map(|(n, _)| n)
        .filter(|n| !n.is_empty())
        .collect()
}

fn collect_dt_nodes_with_compatible<'a>(clean: &'a str, compat: &str) -> Vec<(String, &'a str)> {
    let needle = format!("\"{compat}\"");
    let mut out = Vec::new();
    let mut pos = 0;
    while let Some(rel) = clean[pos..].find(&needle) {
        let hit = pos + rel;
        let Some(open) = clean[..hit].rfind('{') else {
            pos = hit + needle.len();
            continue;
        };
        let Some(close) = matching_brace(clean, open) else {
            pos = hit + needle.len();
            continue;
        };
        let hdr = clean[..open]
            .rsplit([';', '}', '{'])
            .next()
            .unwrap_or("")
            .trim();
        let node = hdr
            .split_once(':')
            .map_or(hdr, |(a, _)| a)
            .trim()
            .to_owned();
        out.push((node, &clean[open + 1..close]));
        pos = close + 1;
    }
    out
}

fn parse_zmk_hold_taps(clean: &str, aliases: &HashMap<String, String>) -> Vec<HoldTapBehavior> {
    collect_dt_nodes_with_compatible(clean, "zmk,behavior-hold-tap")
        .into_iter()
        .filter(|(n, _)| !n.is_empty())
        .map(|(name, body)| {
            let flavor_raw = extract_dt_string_prop(body, "flavor").unwrap_or("balanced");
            let tapping_term_ms = parse_dt_int_prop(body, "tapping-term-ms", aliases)
                .first()
                .map_or(200, |&v| v.clamp(50, 1000) as u16);
            let quick_tap_ms = parse_dt_int_prop(body, "quick-tap-ms", aliases)
                .first()
                .map(|&v| v.clamp(0, 1000) as u16);
            let require_prior_idle_ms = parse_dt_int_prop(body, "require-prior-idle-ms", aliases)
                .first()
                .map(|&v| v.clamp(0, 1000) as u16);
            HoldTapBehavior {
                name,
                flavor: HoldTapFlavor::from_zmk(flavor_raw),
                tapping_term_ms,
                quick_tap_ms,
                require_prior_idle_ms,
            }
        })
        .collect()
}

fn parse_zmk_mod_morphs(clean: &str, aliases: &HashMap<String, String>) -> Vec<KeyOverride> {
    let empty_ctx = ZmkParseCtx::empty(aliases);
    collect_dt_nodes_with_compatible(clean, "zmk,behavior-mod-morph")
        .into_iter()
        .filter_map(|(name, body)| {
            let cells = extract_dt_angle_cells(body, "bindings");
            let bindings: Vec<Binding> = cells
                .into_iter()
                .flat_map(|cell| parse_zmk_bindings_stream(cell, &empty_ctx))
                .collect();
            if bindings.len() < 2 {
                return None;
            }
            let trigger_key = match &bindings[0] {
                Binding::Key(k) => k.clone(),
                other => other.to_qmk(),
            };
            let mods_raw = extract_dt_angle_prop(body, "mods").unwrap_or("MOD_LSFT");
            let trigger_mod = if mods_raw.contains("CTL") {
                "LCTL"
            } else if mods_raw.contains("ALT") {
                "LALT"
            } else if mods_raw.contains("GUI") {
                "LGUI"
            } else {
                "LSFT"
            };
            Some(KeyOverride {
                name: if name.is_empty() {
                    "morph".into()
                } else {
                    name
                },
                trigger_mod: trigger_mod.to_owned(),
                trigger_key,
                replacement: bindings[1].clone(),
                layers: Vec::new(),
            })
        })
        .collect()
}

fn parse_zmk_tap_dances(clean: &str, aliases: &HashMap<String, String>) -> Vec<TapDanceDef> {
    let empty_ctx = ZmkParseCtx::empty(aliases);
    collect_dt_nodes_with_compatible(clean, "zmk,behavior-tap-dance")
        .into_iter()
        .filter_map(|(name, body)| {
            let cells = extract_dt_angle_cells(body, "bindings");
            let bindings: Vec<Binding> = cells
                .into_iter()
                .flat_map(|cell| parse_zmk_bindings_stream(cell, &empty_ctx))
                .collect();
            if bindings.is_empty() {
                return None;
            }
            let term = parse_dt_int_prop(body, "tapping-term-ms", aliases)
                .first()
                .map_or(200, |&v| v.clamp(50, 1000) as u16);
            let clean_name = name.strip_prefix("td_").unwrap_or(&name).to_owned();
            Some(TapDanceDef {
                name: clean_name,
                on_tap: bindings.first().cloned().unwrap_or(Binding::None),
                on_hold: Binding::None,
                on_double_tap: bindings.get(1).cloned().unwrap_or(Binding::None),
                on_tap_hold: bindings.get(2).cloned().unwrap_or(Binding::None),
                tapping_term_ms: term,
            })
        })
        .collect()
}

fn parse_zmk_macros(clean: &str, aliases: &HashMap<String, String>) -> Vec<MacroDef> {
    let empty_ctx = ZmkParseCtx::empty(aliases);
    collect_dt_nodes_with_compatible(clean, "zmk,behavior-macro")
        .into_iter()
        .filter_map(|(name, body)| {
            let cells = extract_dt_angle_cells(body, "bindings");
            if cells.is_empty() {
                return None;
            }
            let raw = cells.join(" ");
            let mut steps = Vec::new();
            let mut mode = 0_u8; // 0=tap, 1=down, 2=up
            let mut cur_toks: Vec<String> = Vec::new();
            let flush = |toks: &mut Vec<String>, steps: &mut Vec<MacroStep>, m: u8| {
                if toks.is_empty() {
                    return;
                }
                let b = parse_zmk_behavior(std::mem::take(toks), &empty_ctx);
                let qmk = b.to_qmk();
                match m {
                    1 => steps.push(MacroStep::Down(qmk)),
                    2 => steps.push(MacroStep::Up(qmk)),
                    _ => steps.push(MacroStep::Tap(qmk)),
                }
            };
            let mut iter = raw.split_ascii_whitespace();
            while let Some(tok) = iter.next() {
                match tok {
                    "&macro_tap" => {
                        flush(&mut cur_toks, &mut steps, mode);
                        mode = 0;
                    }
                    "&macro_press" => {
                        flush(&mut cur_toks, &mut steps, mode);
                        mode = 1;
                    }
                    "&macro_release" => {
                        flush(&mut cur_toks, &mut steps, mode);
                        mode = 2;
                    }
                    "&macro_wait_time" => {
                        flush(&mut cur_toks, &mut steps, mode);
                        if let Some(ms_tok) = iter.next()
                            && let Ok(ms) = resolve_alias_chained(ms_tok, aliases).parse::<u16>()
                        {
                            steps.push(MacroStep::DelayMs(ms));
                        }
                    }
                    "&macro_pause_for_release" => {
                        flush(&mut cur_toks, &mut steps, mode);
                    }
                    _ if tok.starts_with('&') => {
                        flush(&mut cur_toks, &mut steps, mode);
                        cur_toks.push(tok.to_owned());
                    }
                    _ => {
                        if !cur_toks.is_empty() {
                            cur_toks.push(tok.to_owned());
                        }
                    }
                }
            }
            flush(&mut cur_toks, &mut steps, mode);
            (!steps.is_empty() && !name.is_empty()).then_some(MacroDef { name, steps })
        })
        .collect()
}

fn parse_zmk_conditional_layers(
    scope: &str,
    aliases: &HashMap<String, String>,
) -> Vec<ConditionalLayer> {
    let mut out = Vec::new();
    let mut scan = 0;
    while let Some(rel) = scope[scan..].find('{') {
        let open = scan + rel;
        let hdr = scope[scan..open]
            .rsplit([';', '}'])
            .next()
            .unwrap_or("")
            .trim();
        let Some(end) = matching_brace(scope, open) else {
            break;
        };
        let body = &scope[open + 1..end];
        let if_layers: Vec<u8> = parse_dt_int_prop(body, "if-layers", aliases)
            .into_iter()
            .map(|v| v as u8)
            .collect();
        let then_layer = parse_dt_int_prop(body, "then-layer", aliases)
            .first()
            .map(|&v| v as u8);
        if if_layers.len() >= 2
            && let Some(then_l) = then_layer
        {
            out.push(ConditionalLayer {
                name: if hdr.is_empty() {
                    format!("tri_{then_l}")
                } else {
                    hdr.to_owned()
                },
                if_layers,
                then_layer: then_l,
            });
        }
        scan = end + 1;
    }
    out
}

fn parse_zmk_sensor_bindings(node_body: &str, ctx: &ZmkParseCtx<'_>) -> Vec<EncoderBinding> {
    let cells = extract_dt_angle_cells(node_body, "sensor-bindings");
    if cells.is_empty() {
        return Vec::new();
    }
    let raw = cells.join(" ");
    let mut out = Vec::new();
    let mut chunks = Vec::new();
    let mut current: Vec<String> = Vec::new();
    for tok in raw.split_ascii_whitespace() {
        if tok.starts_with('&') && !current.is_empty() {
            chunks.push(std::mem::take(&mut current));
        }
        current.push(tok.to_owned());
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    for chunk in chunks {
        if chunk.len() >= 3 && chunk[0] == "&inc_dec_kp" {
            let cw = parse_zmk_behavior(vec!["&kp".into(), chunk[1].clone()], ctx);
            let ccw = parse_zmk_behavior(vec!["&kp".into(), chunk[2].clone()], ctx);
            out.push(EncoderBinding { cw, ccw });
        }
    }
    out
}

fn extract_dt_string_prop<'a>(body: &'a str, prop: &str) -> Option<&'a str> {
    let pos = body.find(prop)?;
    let q1 = body[pos..].find('"')?;
    let q2 = body[pos + q1 + 1..].find('"')?;
    Some(&body[pos + q1 + 1..pos + q1 + 1 + q2])
}

fn parse_zmk_combos(scope: &str, ctx: &ZmkParseCtx<'_>) -> Vec<Combo> {
    let mut out = Vec::new();
    let mut scan = 0;
    while let Some(rel) = scope[scan..].find('{') {
        let open = scan + rel;
        let header = scope[scan..open]
            .rsplit([';', '}'])
            .next()
            .unwrap_or("")
            .trim();
        let mut depth = 0_usize;
        let mut close = None;
        for (off, ch) in scope[open..].char_indices() {
            match ch {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        close = Some(open + off);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(end) = close else { break };
        let body = &scope[open + 1..end];
        let keys = parse_dt_int_prop(body, "key-positions", ctx.aliases)
            .into_iter()
            .map(|v| v as usize)
            .collect::<Vec<_>>();
        let bindings = extract_dt_angle_cells(body, "bindings")
            .into_iter()
            .flat_map(|cell| parse_zmk_bindings_stream(cell, ctx))
            .collect::<Vec<_>>();
        if keys.len() >= 2
            && let Some(output) = bindings.into_iter().next()
        {
            let layers = parse_dt_int_prop(body, "layers", ctx.aliases)
                .into_iter()
                .map(|v| v as u8)
                .collect();
            let timeout_ms = parse_dt_int_prop(body, "timeout-ms", ctx.aliases)
                .first()
                .map(|&v| v as u16);
            let name = header
                .split_once(':')
                .map_or(header, |(a, _)| a)
                .trim()
                .trim_start_matches("combo_")
                .to_owned();
            out.push(Combo {
                name: if name.is_empty() {
                    format!("combo_{}", out.len())
                } else {
                    name
                },
                keys,
                output,
                layers,
                timeout_ms,
            });
        }
        scan = end + 1;
    }
    out
}

fn extract_dt_prop_raw<'a>(body: &'a str, prop: &str) -> Option<&'a str> {
    let mut pos = 0;
    while let Some(rel) = body[pos..].find(prop) {
        let hit = pos + rel;
        let prev_ok = hit == 0
            || !body[..hit]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        let after = &body[hit + prop.len()..];
        let next_ok = after
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_whitespace() || c == '=');
        if prev_ok && next_ok {
            let trimmed = after.trim_start();
            if let Some(after_eq) = trimmed.strip_prefix('=') {
                let semi = after_eq.find(';').unwrap_or(after_eq.len());
                return Some(after_eq[..semi].trim());
            }
        }
        pos = hit + prop.len();
    }
    None
}

fn extract_dt_angle_cells<'a>(body: &'a str, prop: &str) -> Vec<&'a str> {
    let Some(raw) = extract_dt_prop_raw(body, prop) else {
        return Vec::new();
    };
    let mut cells = Vec::new();
    let mut scan = 0;
    while let Some(o_rel) = raw[scan..].find('<') {
        let open = scan + o_rel + 1;
        let Some(c_rel) = raw[open..].find('>') else {
            break;
        };
        cells.push(&raw[open..open + c_rel]);
        scan = open + c_rel + 1;
    }
    cells
}

fn extract_dt_angle_prop<'a>(body: &'a str, prop: &str) -> Option<&'a str> {
    extract_dt_angle_cells(body, prop).into_iter().next()
}

fn parse_dt_int_prop(body: &str, prop: &str, aliases: &HashMap<String, String>) -> Vec<u32> {
    extract_dt_angle_cells(body, prop)
        .into_iter()
        .flat_map(|cell| {
            cell.split_ascii_whitespace()
                .filter_map(|t| resolve_alias_chained(t, aliases).parse::<u32>().ok())
        })
        .collect()
}

fn parse_zmk_bindings_stream(body: &str, ctx: &ZmkParseCtx<'_>) -> Vec<Binding> {
    let mut expanded_toks: Vec<String> = Vec::new();
    for tok in body.split_ascii_whitespace() {
        let resolved = resolve_alias_chained(tok, ctx.aliases);
        if resolved == "___" {
            expanded_toks.push("&trans".into());
        } else if matches!(resolved, "XXX" | "U_NP" | "U_NA" | "U_NU") {
            expanded_toks.push("&none".into());
        } else if resolved.starts_with('&') && resolved.contains(char::is_whitespace) {
            for sub in resolved.split_ascii_whitespace() {
                expanded_toks.push(sub.to_owned());
            }
        } else {
            expanded_toks.push(resolved.to_owned());
        }
    }

    let mut chunks = Vec::new();
    let mut current: Vec<String> = Vec::new();
    for tok in expanded_toks {
        if tok.starts_with('&') && !current.is_empty() {
            chunks.push(std::mem::take(&mut current));
        }
        current.push(tok);
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
        .into_iter()
        .map(|toks| parse_zmk_behavior(toks, ctx))
        .collect()
}

fn parse_zmk_behavior(tokens: Vec<String>, ctx: &ZmkParseCtx<'_>) -> Binding {
    let raw = tokens.join(" ");
    let op = tokens[0].as_str();
    let args = &tokens[1..];
    let resolve_layer =
        |s: &str| -> Option<u8> { resolve_alias_chained(s, ctx.aliases).parse::<u8>().ok() };
    let z_to_qmk = |z: &str| -> String {
        let rz = resolve_alias_chained(z, ctx.aliases);
        zmk_to_spec(rz).map_or_else(
            || format!("KC_{}", normalize_zmk_alias(rz)),
            |s| s.qmk.to_owned(),
        )
    };
    let op_name = op.trim_start_matches('&');
    match op {
        "&trans" => Binding::Trans,
        "&none" => Binding::None,
        "&bootloader" => Binding::Key("QK_BOOT".into()),
        "&sys_reset" => Binding::Key("QK_RBT".into()),
        "&caps_word" => Binding::Key("CW_TOGG".into()),
        "&gresc" => Binding::GraveEsc,
        "&key_repeat" => Binding::Key("QK_REP".into()),
        "&studio_unlock" => Binding::Key("STUDIO_UNLOCK".into()),
        "&rgb_ug" | "&bl" if !args.is_empty() => {
            if let Some(spec) = zmk_to_spec(resolve_alias_chained(&args[0], ctx.aliases)) {
                Binding::Key(spec.qmk.to_owned())
            } else {
                raw_zmk(&raw)
            }
        }
        "&mkp" | "&mmv" | "&msc" if !args.is_empty() => {
            if let Some(spec) = zmk_to_spec(resolve_alias_chained(&args[0], ctx.aliases)) {
                Binding::Key(spec.qmk.to_owned())
            } else {
                raw_zmk(&raw)
            }
        }
        "&kt" if !args.is_empty() => Binding::KeyToggle(z_to_qmk(&args[0])),
        "&mo" => args
            .first()
            .and_then(|s| resolve_layer(s))
            .map_or_else(|| raw_zmk(&raw), Binding::MomentaryLayer),
        "&tog" => args
            .first()
            .and_then(|s| resolve_layer(s))
            .map_or_else(|| raw_zmk(&raw), Binding::ToggleLayer),
        "&to" => args
            .first()
            .and_then(|s| resolve_layer(s))
            .map_or_else(|| raw_zmk(&raw), Binding::ToLayer),
        "&sl" => args
            .first()
            .and_then(|s| resolve_layer(s))
            .map_or_else(|| raw_zmk(&raw), Binding::StickyLayer),
        "&lt" if args.len() >= 2 => {
            if let Some(layer) = resolve_layer(&args[0]) {
                Binding::layer_tap(layer, z_to_qmk(&args[1]))
            } else {
                raw_zmk(&raw)
            }
        }
        "&mt" if args.len() >= 2 => {
            let m_arg = resolve_alias_chained(&args[0], ctx.aliases);
            let t_arg = resolve_alias_chained(&args[1], ctx.aliases);
            let m = zmk_mod_to_qmk(m_arg);
            let t = normalize_zmk_alias(t_arg);
            match (m, t) {
                ("LSFT", "LPAR") => Binding::SpaceCadet(SpaceCadetKind::Lspo),
                ("RSFT", "RPAR") => Binding::SpaceCadet(SpaceCadetKind::Rspc),
                ("LCTL", "LPAR") => Binding::SpaceCadet(SpaceCadetKind::Lcpo),
                ("RCTL", "RPAR") => Binding::SpaceCadet(SpaceCadetKind::Rcpc),
                ("LALT", "LPAR") => Binding::SpaceCadet(SpaceCadetKind::Lapo),
                ("RALT", "RPAR") => Binding::SpaceCadet(SpaceCadetKind::Rapc),
                _ => Binding::mod_tap(m.to_owned(), z_to_qmk(t_arg)),
            }
        }
        "&sk" if !args.is_empty() => Binding::StickyMod(
            zmk_mod_to_qmk(resolve_alias_chained(&args[0], ctx.aliases)).to_owned(),
        ),
        "&kp" if !args.is_empty() => {
            let arg = resolve_alias_chained(&args[0], ctx.aliases);
            if let Some((modifier, key)) = unwrap_zmk_mods(arg, &z_to_qmk) {
                return Binding::Modified {
                    modifier: modifier.to_owned(),
                    key,
                };
            }
            if let Some(spec) = zmk_to_spec(arg) {
                Binding::Key(spec.qmk.to_owned())
            } else {
                raw_zmk(&raw)
            }
        }
        _ => {
            if let Some(&(_, trigger_qmk)) = ctx
                .mod_morphs
                .iter()
                .find(|(m, _)| m.eq_ignore_ascii_case(op_name))
            {
                Binding::Key(trigger_qmk.to_owned())
            } else if ctx
                .sticky_keys
                .iter()
                .any(|s| s.eq_ignore_ascii_case(op_name))
                && !args.is_empty()
            {
                Binding::StickyMod(
                    zmk_mod_to_qmk(resolve_alias_chained(&args[0], ctx.aliases)).to_owned(),
                )
            } else if ctx
                .caps_words
                .iter()
                .any(|c| c.eq_ignore_ascii_case(op_name))
            {
                Binding::Key("CW_TOGG".into())
            } else if let Some(td_match) = ctx.tap_dances.iter().find(|t| {
                op_name.eq_ignore_ascii_case(t)
                    || op_name
                        .strip_prefix("td_")
                        .is_some_and(|s| s.eq_ignore_ascii_case(t))
            }) {
                Binding::TapDance((*td_match).to_owned())
            } else if let Some(td) = op.strip_prefix("&td_") {
                Binding::TapDance(td.to_owned())
            } else if let Some(mac) = ctx.macros.iter().find(|m| op_name.eq_ignore_ascii_case(m)) {
                Binding::Macro((*mac).to_owned())
            } else if ctx
                .hold_taps
                .iter()
                .any(|h| h.eq_ignore_ascii_case(op_name))
                && args.len() >= 2
            {
                if let Some(layer) = resolve_layer(&args[0]) {
                    Binding::LayerTap {
                        layer,
                        tap: z_to_qmk(&args[1]),
                        behavior: Some(op_name.to_owned()),
                    }
                } else {
                    Binding::ModTap {
                        modifier: zmk_mod_to_qmk(resolve_alias_chained(&args[0], ctx.aliases))
                            .to_owned(),
                        tap: z_to_qmk(&args[1]),
                        behavior: Some(op_name.to_owned()),
                    }
                }
            } else if args.len() == 2
                && zmk_mod_to_qmk(resolve_alias_chained(&args[0], ctx.aliases))
                    != normalize_zmk_alias(resolve_alias_chained(&args[0], ctx.aliases))
            {
                Binding::ModTap {
                    modifier: zmk_mod_to_qmk(resolve_alias_chained(&args[0], ctx.aliases))
                        .to_owned(),
                    tap: z_to_qmk(&args[1]),
                    behavior: (!op_name.is_empty()).then(|| op_name.to_owned()),
                }
            } else {
                raw_zmk(&raw)
            }
        }
    }
}

fn unwrap_zmk_mods(arg: &str, z_to_qmk: &dyn Fn(&str) -> String) -> Option<(&'static str, String)> {
    if let Some((prefix, inner)) = split_call(arg)
        && !inner.contains('(')
    {
        let right = match prefix.to_ascii_uppercase().as_str() {
            "RC" => Some("RCTL"),
            "RS" => Some("RSFT"),
            "RA" => Some("RALT"),
            "RG" => Some("RGUI"),
            _ => None,
        };
        if let Some(m) = right {
            return Some((m, z_to_qmk(inner)));
        }
    }
    let mut mask = 0_u8;
    let mut cur = arg.trim();
    let mut depth = 0;
    while let Some((prefix, inner)) = split_call(cur) {
        let bit = match prefix.to_ascii_uppercase().as_str() {
            "LC" => Some(0b0001),
            "LS" => Some(0b0010),
            "LA" => Some(0b0100),
            "LG" => Some(0b1000),
            _ => None,
        };
        let Some(bit) = bit else { break };
        mask |= bit;
        cur = inner.trim();
        depth += 1;
        if depth > 4 {
            return None;
        }
    }
    if depth == 0 || cur.contains('(') {
        return None;
    }
    let modifier = match mask {
        0b0001 => "LCTL",
        0b0010 => "LSFT",
        0b0100 => "LALT",
        0b1000 => "LGUI",
        0b0011 => "LCS",
        0b0101 => "LCA",
        0b0110 => "LSA",
        0b1001 => "LCG",
        0b1010 => "LSG",
        0b1100 => "LAG",
        0b0111 => "MEH",
        0b1111 => "HYPR",
        _ => return None,
    };
    Some((modifier, z_to_qmk(cur)))
}

fn raw_zmk(raw: &str) -> Binding {
    let label = if raw.starts_with("&bt BT_SEL ") {
        format!("BT{}", raw.trim_start_matches("&bt BT_SEL "))
    } else if raw == "&bt BT_CLR" {
        "BT Clr".into()
    } else if raw == "&bt BT_CLR_ALL" {
        "BT Clr*".into()
    } else if raw == "&bt BT_NXT" {
        "BT+".into()
    } else if raw == "&bt BT_PRV" {
        "BT-".into()
    } else if raw == "&out OUT_TOG" {
        "USB/BLE".into()
    } else if raw == "&out OUT_USB" {
        "USB".into()
    } else if raw == "&out OUT_BLE" {
        "BLE".into()
    } else if raw.starts_with("&ext_power ") {
        "ExtPwr".into()
    } else if raw == "&soft_off" {
        "SoftOff".into()
    } else {
        compact_raw_label(raw)
    };
    Binding::Raw {
        qmk: "KC_NO".into(),
        zmk: raw.to_owned(),
        label,
    }
}

fn compact_raw_label(raw: &str) -> String {
    let clean = raw.trim().trim_start_matches('&');
    if clean.chars().count() <= 10 {
        clean.to_owned()
    } else {
        clean.chars().take(9).collect::<String>() + "…"
    }
}

pub(in crate::tools::hardware::keys) fn resolve_board(
    hint: &str,
    key_count: Option<usize>,
    fallback: &BoardDef,
) -> BoardDef {
    if let Some(id) = BoardId::guess_from_hint(hint, key_count) {
        return id.build();
    }
    if key_count.is_some_and(|n| fallback.keys.len() == n) {
        return fallback.clone();
    }
    if let Some(n) = key_count
        && let Some(id) = ALL_BOARDS
            .iter()
            .copied()
            .find(|id| id.build().keys.len() == n)
    {
        return id.build();
    }
    fallback.clone()
}

pub(in crate::tools::hardware::keys) fn stem_name(filename: &str) -> String {
    let base = filename.rsplit(['/', '\\']).next().unwrap_or(filename);
    base.rsplit_once('.').map_or(base, |(s, _)| s).to_owned()
}

// ---------------------------------------------------------------------------
// Exporters
// ---------------------------------------------------------------------------

#[derive(Serialize)]
struct QmkExport<'a> {
    version: u8,
    keyboard: &'a str,
    keymap: String,
    layout: &'a str,
    layers: Vec<Vec<String>>,
}

pub(in crate::tools::hardware::keys) fn export_qmk_json(doc: &KeymapDoc) -> Result<String, String> {
    let keymap = doc.name.to_ascii_lowercase().replace(' ', "_");
    let export = QmkExport {
        version: 1,
        keyboard: &doc.board.qmk_name,
        keymap,
        layout: &doc.board.qmk_layout,
        layers: doc
            .layers
            .iter()
            .map(|l| l.bindings.iter().map(Binding::to_qmk).collect())
            .collect(),
    };
    serde_json::to_string_pretty(&export).map_err(|e| e.to_string())
}

pub(in crate::tools::hardware::keys) fn export_qmk_c(doc: &KeymapDoc) -> String {
    let mut out = String::new();
    out.push_str("#include QMK_KEYBOARD_H\n\n");
    out.push_str("enum layers {\n");
    let layer_ids: Vec<String> = doc
        .layers
        .iter()
        .enumerate()
        .map(|(i, l)| sanitize_c_ident(&l.name, i))
        .collect();
    for id in &layer_ids {
        out.push_str(&format!("    _{id},\n"));
    }
    out.push_str("};\n\n");
    out.push_str("const uint16_t PROGMEM keymaps[][MATRIX_ROWS][MATRIX_COLS] = {\n");
    for (i, layer) in doc.layers.iter().enumerate() {
        out.push_str(&format!(
            "    [_{}] = {}(\n",
            layer_ids[i], doc.board.qmk_layout
        ));
        let keys: Vec<String> = layer.bindings.iter().map(Binding::to_qmk).collect();
        for (idx, chunk) in keys.chunks(6).enumerate() {
            let suffix = if idx * 6 + chunk.len() < keys.len() {
                ","
            } else {
                ""
            };
            out.push_str(&format!("        {}{}\n", chunk.join(", "), suffix));
        }
        out.push_str("    ),\n");
    }
    out.push_str("};\n");
    let valid_combos: Vec<(usize, &Combo)> = doc
        .combos
        .iter()
        .enumerate()
        .filter(|(_, c)| c.keys.len() >= 2)
        .collect();
    if !valid_combos.is_empty() {
        out.push('\n');
        let base = doc
            .layers
            .first()
            .map(|l| l.bindings.as_slice())
            .unwrap_or(&[]);
        for &(ci, combo) in &valid_combos {
            let ident = sanitize_c_ident(&combo.name, ci).to_ascii_lowercase();
            let elems: Vec<String> = combo
                .keys
                .iter()
                .map(|&ki| base.get(ki).map_or_else(|| "KC_NO".into(), Binding::to_qmk))
                .collect();
            out.push_str(&format!(
                "const uint16_t PROGMEM {ident}_combo[] = {{ {}, COMBO_END }};\n",
                elems.join(", ")
            ));
        }
        out.push_str("combo_t key_combos[] = {\n");
        for &(ci, combo) in &valid_combos {
            let ident = sanitize_c_ident(&combo.name, ci).to_ascii_lowercase();
            out.push_str(&format!(
                "    COMBO({ident}_combo, {}),\n",
                combo.output.to_qmk()
            ));
        }
        out.push_str("};\n");
    }
    if doc.layers.iter().any(|l| !l.encoders.is_empty()) {
        out.push_str("\n#if defined(ENCODER_MAP_ENABLE)\nconst uint16_t PROGMEM encoder_map[][NUM_ENCODERS][NUM_DIRECTIONS] = {\n");
        for (i, layer) in doc.layers.iter().enumerate() {
            if layer.encoders.is_empty() {
                continue;
            }
            let pairs: Vec<String> = layer
                .encoders
                .iter()
                .map(|enc| format!("ENCODER_CCW_CW({}, {})", enc.ccw.to_qmk(), enc.cw.to_qmk()))
                .collect();
            out.push_str(&format!(
                "    [_{}] = {{ {} }},\n",
                layer_ids[i],
                pairs.join(", ")
            ));
        }
        out.push_str("};\n#endif\n");
    }
    if !doc.overrides.is_empty() {
        out.push('\n');
        for (oi, ov) in doc.overrides.iter().enumerate() {
            let ident = sanitize_c_ident(&ov.name, oi).to_ascii_lowercase();
            let mod_mask = match ov.trigger_mod.as_str() {
                "LCTL" | "RCTL" => "MOD_MASK_CTRL",
                "LALT" | "RALT" => "MOD_MASK_ALT",
                "LGUI" | "RGUI" => "MOD_MASK_GUI",
                _ => "MOD_MASK_SHIFT",
            };
            out.push_str(&format!(
                "const key_override_t {ident}_ov = ko_make_basic({mod_mask}, {}, {});\n",
                ov.trigger_key,
                ov.replacement.to_qmk()
            ));
        }
        out.push_str("const key_override_t *key_overrides[] = {\n");
        for (oi, ov) in doc.overrides.iter().enumerate() {
            let ident = sanitize_c_ident(&ov.name, oi).to_ascii_lowercase();
            out.push_str(&format!("    &{ident}_ov,\n"));
        }
        out.push_str("};\n");
    }
    if !doc.conditional_layers.is_empty() {
        out.push_str("\nlayer_state_t layer_state_set_user(layer_state_t state) {\n");
        for cl in &doc.conditional_layers {
            if cl.if_layers.len() >= 2 {
                out.push_str(&format!(
                    "    state = update_tri_layer_state(state, {}, {}, {});\n",
                    cl.if_layers[0], cl.if_layers[1], cl.then_layer
                ));
            }
        }
        out.push_str("    return state;\n}\n");
    }
    if !doc.tap_dances.is_empty() {
        out.push_str("\ntap_dance_action_t tap_dance_actions[] = {\n");
        for td in &doc.tap_dances {
            out.push_str(&format!(
                "    [{}] = ACTION_TAP_DANCE_DOUBLE({}, {}),\n",
                td.name,
                td.on_tap.to_qmk(),
                td.on_double_tap.to_qmk()
            ));
        }
        out.push_str("};\n");
    }
    out
}

pub(in crate::tools::hardware::keys) fn export_zmk_keymap(doc: &KeymapDoc) -> String {
    let mut out = String::new();
    out.push_str("#include <behaviors.dtsi>\n");
    out.push_str("#include <dt-bindings/zmk/keys.h>\n");
    out.push_str("#include <dt-bindings/zmk/bt.h>\n");
    out.push_str("#include <dt-bindings/zmk/outputs.h>\n\n");
    out.push_str("/ {\n");
    let has_behaviors =
        !doc.hold_taps.is_empty() || !doc.tap_dances.is_empty() || !doc.overrides.is_empty();
    if has_behaviors {
        out.push_str("    behaviors {\n");
        for ht in &doc.hold_taps {
            let node = ht.name.to_ascii_lowercase();
            let bindings = if node.contains("lt") {
                "<&mo>, <&kp>"
            } else {
                "<&kp>, <&kp>"
            };
            out.push_str(&format!(
                "        {node}: {node} {{\n            compatible = \"zmk,behavior-hold-tap\";\n            #binding-cells = <2>;\n            flavor = \"{}\";\n            tapping-term-ms = <{}>;\n",
                ht.flavor.label(),
                ht.tapping_term_ms
            ));
            if let Some(qt) = ht.quick_tap_ms {
                out.push_str(&format!("            quick-tap-ms = <{qt}>;\n"));
            }
            if let Some(idle) = ht.require_prior_idle_ms {
                out.push_str(&format!("            require-prior-idle-ms = <{idle}>;\n"));
            }
            out.push_str(&format!(
                "            bindings = {bindings};\n        }};\n"
            ));
        }
        for td in &doc.tap_dances {
            let node = format!("td_{}", td.name.to_ascii_lowercase());
            let mut cells = vec![format!("<{}>", td.on_tap.to_zmk())];
            if !matches!(td.on_double_tap, Binding::None | Binding::Trans) {
                cells.push(format!("<{}>", td.on_double_tap.to_zmk()));
            }
            if !matches!(td.on_tap_hold, Binding::None | Binding::Trans) {
                cells.push(format!("<{}>", td.on_tap_hold.to_zmk()));
            }
            out.push_str(&format!(
                "        {node}: {node} {{\n            compatible = \"zmk,behavior-tap-dance\";\n            #binding-cells = <0>;\n            tapping-term-ms = <{}>;\n            bindings = {};\n        }};\n",
                td.tapping_term_ms,
                cells.join(", ")
            ));
        }
        for (oi, ov) in doc.overrides.iter().enumerate() {
            let node = sanitize_dts_ident(&ov.name, oi)
                .trim_end_matches("_layer")
                .to_owned();
            let trig = Binding::Key(ov.trigger_key.clone()).to_zmk();
            let zmod = match ov.trigger_mod.as_str() {
                "LCTL" | "RCTL" => "(MOD_LCTL|MOD_RCTL)",
                "LALT" | "RALT" => "(MOD_LALT|MOD_RALT)",
                "LGUI" | "RGUI" => "(MOD_LGUI|MOD_RGUI)",
                _ => "(MOD_LSFT|MOD_RSFT)",
            };
            out.push_str(&format!(
                "        {node}: {node} {{\n            compatible = \"zmk,behavior-mod-morph\";\n            #binding-cells = <0>;\n            bindings = <{trig}>, <{}>;\n            mods = <{zmod}>;\n        }};\n",
                ov.replacement.to_zmk()
            ));
        }
        out.push_str("    };\n\n");
    }
    if !doc.macros.is_empty() {
        out.push_str("    macros {\n");
        for m in &doc.macros {
            let node = m.name.to_ascii_lowercase();
            let mut cells = Vec::new();
            for step in &m.steps {
                match step {
                    MacroStep::Text(txt) => {
                        for ch in txt.chars() {
                            if let Some(qmk) = char_to_qmk_hint(ch) {
                                let b = Binding::Key(qmk.to_owned()).to_zmk();
                                cells.push(format!("<&macro_tap {b}>"));
                            }
                        }
                    }
                    MacroStep::Tap(k) => {
                        let b = Binding::Key(k.clone()).to_zmk();
                        cells.push(format!("<&macro_tap {b}>"));
                    }
                    MacroStep::Down(k) => {
                        let b = Binding::Key(k.clone()).to_zmk();
                        cells.push(format!("<&macro_press {b}>"));
                    }
                    MacroStep::Up(k) => {
                        let b = Binding::Key(k.clone()).to_zmk();
                        cells.push(format!("<&macro_release {b}>"));
                    }
                    MacroStep::DelayMs(ms) => {
                        cells.push(format!("<&macro_wait_time {ms}>"));
                    }
                }
            }
            if cells.is_empty() {
                cells.push("<&macro_tap &kp SPACE>".into());
            }
            out.push_str(&format!(
                "        {node}: {node} {{\n            compatible = \"zmk,behavior-macro\";\n            #binding-cells = <0>;\n            bindings = {};\n        }};\n",
                cells.join(", ")
            ));
        }
        out.push_str("    };\n\n");
    }
    if !doc.conditional_layers.is_empty() {
        out.push_str(
            "    conditional_layers {\n        compatible = \"zmk,conditional-layers\";\n",
        );
        for (ci, cl) in doc.conditional_layers.iter().enumerate() {
            let node = sanitize_dts_ident(&cl.name, ci)
                .trim_end_matches("_layer")
                .to_owned();
            let ifs: Vec<String> = cl.if_layers.iter().map(u8::to_string).collect();
            out.push_str(&format!(
                "        {node} {{\n            if-layers = <{}>;\n            then-layer = <{}>;\n        }};\n",
                ifs.join(" "),
                cl.then_layer
            ));
        }
        out.push_str("    };\n\n");
    }
    let valid_combos: Vec<(usize, &Combo)> = doc
        .combos
        .iter()
        .enumerate()
        .filter(|(_, c)| c.keys.len() >= 2)
        .collect();
    if !valid_combos.is_empty() {
        out.push_str("    combos {\n        compatible = \"zmk,combos\";\n");
        for (ci, combo) in valid_combos {
            let node = format!(
                "combo_{}",
                sanitize_dts_ident(&combo.name, ci).trim_end_matches("_layer")
            );
            let pos_list: Vec<String> = combo.keys.iter().map(|k| k.to_string()).collect();
            out.push_str(&format!("        {node} {{\n"));
            if let Some(ms) = combo.timeout_ms {
                out.push_str(&format!("            timeout-ms = <{ms}>;\n"));
            }
            out.push_str(&format!(
                "            key-positions = <{}>;\n",
                pos_list.join(" ")
            ));
            if !combo.layers.is_empty() {
                let ls: Vec<String> = combo.layers.iter().map(|l| l.to_string()).collect();
                out.push_str(&format!("            layers = <{}>;\n", ls.join(" ")));
            }
            out.push_str(&format!(
                "            bindings = <{}>;\n        }};\n",
                combo.output.to_zmk()
            ));
        }
        out.push_str("    };\n\n");
    }
    out.push_str("    keymap {\n        compatible = \"zmk,keymap\";\n\n");
    for (i, layer) in doc.layers.iter().enumerate() {
        let node = sanitize_dts_ident(&layer.name, i);
        out.push_str(&format!("        {node} {{\n"));
        out.push_str(&format!("            display-name = \"{}\";\n", layer.name));
        out.push_str("            bindings = <\n");
        let keys: Vec<String> = layer.bindings.iter().map(Binding::to_zmk).collect();
        for chunk in keys.chunks(6) {
            out.push_str(&format!("                {}\n", chunk.join(" ")));
        }
        out.push_str("            >;\n");
        if !layer.encoders.is_empty() {
            let encs: Vec<String> = layer
                .encoders
                .iter()
                .map(|e| {
                    let cw = e.cw.to_zmk();
                    let cw_k = cw.strip_prefix("&kp ").unwrap_or("C_VOL_UP");
                    let ccw = e.ccw.to_zmk();
                    let ccw_k = ccw.strip_prefix("&kp ").unwrap_or("C_VOL_DN");
                    format!("&inc_dec_kp {cw_k} {ccw_k}")
                })
                .collect();
            out.push_str(&format!(
                "            sensor-bindings = <{}>;\n",
                encs.join(" ")
            ));
        }
        out.push_str("        };\n");
    }
    out.push_str("    };\n};\n");
    out
}

#[derive(Serialize)]
struct CustomExportKey<'a> {
    index: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    label: Option<&'a str>,
}

#[derive(Serialize)]
struct CustomExport<'a> {
    format: &'static str,
    name: &'a str,
    board: Option<BoardId>,
    keys: Vec<CustomExportKey<'a>>,
    layers: &'a [Layer],
    #[serde(skip_serializing_if = "Vec::is_empty")]
    combos: &'a Vec<Combo>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    hold_taps: &'a Vec<HoldTapBehavior>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    overrides: &'a Vec<KeyOverride>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    conditional_layers: &'a Vec<ConditionalLayer>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tap_dances: &'a Vec<TapDanceDef>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    macros: &'a Vec<MacroDef>,
}

pub(in crate::tools::hardware::keys) fn export_custom_json(
    doc: &KeymapDoc,
) -> Result<String, String> {
    let keys = doc
        .custom_assigns
        .iter()
        .map(|(&index, a)| CustomExportKey {
            index,
            code: a.code.as_deref(),
            label: a.label.as_deref(),
        })
        .collect();
    let payload = CustomExport {
        format: "lsc-keyboard-layout",
        name: &doc.name,
        board: doc.board.id,
        keys,
        layers: &doc.layers,
        combos: &doc.combos,
        hold_taps: &doc.hold_taps,
        overrides: &doc.overrides,
        conditional_layers: &doc.conditional_layers,
        tap_dances: &doc.tap_dances,
        macros: &doc.macros,
    };
    serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())
}

fn char_to_qmk_hint(ch: char) -> Option<&'static str> {
    Some(match ch {
        'a'..='z' | 'A'..='Z' => match ch.to_ascii_lowercase() {
            'a' => "KC_A",
            'b' => "KC_B",
            'c' => "KC_C",
            'd' => "KC_D",
            'e' => "KC_E",
            'f' => "KC_F",
            'g' => "KC_G",
            'h' => "KC_H",
            'i' => "KC_I",
            'j' => "KC_J",
            'k' => "KC_K",
            'l' => "KC_L",
            'm' => "KC_M",
            'n' => "KC_N",
            'o' => "KC_O",
            'p' => "KC_P",
            'q' => "KC_Q",
            'r' => "KC_R",
            's' => "KC_S",
            't' => "KC_T",
            'u' => "KC_U",
            'v' => "KC_V",
            'w' => "KC_W",
            'x' => "KC_X",
            'y' => "KC_Y",
            'z' => "KC_Z",
            _ => return None,
        },
        '0' => "KC_0",
        '1' => "KC_1",
        '2' => "KC_2",
        '3' => "KC_3",
        '4' => "KC_4",
        '5' => "KC_5",
        '6' => "KC_6",
        '7' => "KC_7",
        '8' => "KC_8",
        '9' => "KC_9",
        ' ' => "KC_SPC",
        '-' => "KC_MINS",
        '=' => "KC_EQL",
        '.' => "KC_DOT",
        ',' => "KC_COMM",
        '/' => "KC_SLSH",
        '\n' => "KC_ENT",
        _ => return None,
    })
}

fn sanitize_c_ident(name: &str, idx: usize) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = s.trim_matches('_');
    if trimmed.is_empty() {
        format!("LAYER_{idx}")
    } else {
        trimmed.to_owned()
    }
}

fn sanitize_dts_ident(name: &str, idx: usize) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = s.trim_matches('_');
    if trimmed.is_empty() {
        format!("layer_{idx}")
    } else {
        format!("{trimmed}_layer")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qmk_json_roundtrip_preserves_layers_and_bindings() {
        let board = BoardId::Corne42.build();
        let mut doc = KeymapDoc::default_for(board.clone());
        doc.layers[0].bindings[0] = Binding::mod_tap("LCTL", "KC_ESC");
        doc.layers[0].bindings[37] = Binding::layer_tap(1, "KC_SPC");
        doc.layers[1].bindings[0] = Binding::Key("QK_BOOT".into());

        let json = export_qmk_json(&doc).unwrap();
        let outcome = import_auto("corne.json", &json, &board).unwrap();
        let ImportOutcome::Keymap(reloaded, _) = outcome else {
            panic!("expected keymap");
        };
        assert_eq!(reloaded.board.id, Some(BoardId::Corne42));
        assert_eq!(reloaded.layers[0].bindings[0], doc.layers[0].bindings[0]);
        assert_eq!(reloaded.layers[0].bindings[37], doc.layers[0].bindings[37]);
        assert_eq!(
            reloaded.layers[1].bindings[0],
            Binding::Key("QK_BOOT".into())
        );
    }

    #[test]
    fn qmk_c_keymap_parses_macros_and_roundtrips() {
        let src = r#"
        #include QMK_KEYBOARD_H
        enum custom_layers { _BASE = 0, _NAV };
        #define MY_SPC LT(_NAV, KC_SPC)
        const uint16_t PROGMEM keymaps[][MATRIX_ROWS][MATRIX_COLS] = {
            [_BASE] = LAYOUT_split_3x6_3(
                /* Left top */ KC_TAB, KC_Q, KC_W, KC_E, KC_R, KC_T,   KC_Y, KC_U, KC_I, KC_O, KC_P, KC_BSPC,
                LCTL_T(KC_ESC), KC_A, KC_S, KC_D, KC_F, KC_G,          KC_H, KC_J, KC_K, KC_L, KC_SCLN, KC_QUOT,
                KC_LSFT, KC_Z, KC_X, KC_C, KC_V, KC_B,                 KC_N, KC_M, KC_COMM, KC_DOT, KC_SLSH, KC_ENT,
                               KC_LGUI, MO(_NAV), MY_SPC,              KC_ENT, C(KC_C), KC_BSPC
            ),
            [_NAV] = LAYOUT_split_3x6_3(
                _______, KC_1, KC_2, KC_3, KC_4, KC_5,                 KC_6, KC_7, KC_8, KC_9, KC_0, QK_BOOT,
                _______, KC_TRNS, KC_NO, XXXXXXX, KC_TRNS, KC_TRNS,    KC_LEFT, KC_DOWN, KC_UP, KC_RGHT, KC_TRNS, KC_TRNS,
                KC_TRNS, KC_TRNS, KC_TRNS, KC_TRNS, KC_TRNS, KC_TRNS,  KC_HOME, KC_PGDN, KC_PGUP, KC_END, KC_TRNS, KC_TRNS,
                               KC_TRNS, KC_TRNS, KC_TRNS,              KC_TRNS, KC_TRNS, KC_TRNS
            )
        };
        "#;
        let board = BoardId::Ansi104.build();
        let ImportOutcome::Keymap(doc, _) = import_auto("keymap.c", src, &board).unwrap() else {
            panic!("expected keymap");
        };
        assert_eq!(doc.board.id, Some(BoardId::Corne42));
        assert_eq!(doc.layers.len(), 2);
        assert_eq!(
            doc.layers[0].bindings[12],
            Binding::mod_tap("LCTL", "KC_ESC")
        );
        assert_eq!(doc.layers[0].bindings[38], Binding::layer_tap(1, "KC_SPC"));
        assert_eq!(
            doc.layers[0].bindings[40],
            Binding::Modified {
                modifier: "LCTL".into(),
                key: "KC_C".into()
            }
        );

        let exported = export_qmk_c(&doc);
        let ImportOutcome::Keymap(reparsed, _) =
            import_auto("keymap.c", &exported, &board).unwrap()
        else {
            panic!("expected keymap");
        };
        assert_eq!(reparsed.layers[0].bindings, doc.layers[0].bindings);
    }

    #[test]
    fn zmk_keymap_roundtrips_behaviors_and_bluetooth() {
        let board = BoardId::Corne42.build();
        let mut doc = KeymapDoc::default_for(board.clone());
        doc.layers[0].bindings[12] = Binding::mod_tap("LGUI", "KC_A");
        doc.layers[1].bindings[0] = Binding::Raw {
            qmk: "KC_NO".into(),
            zmk: "&bt BT_SEL 0".into(),
            label: "BT0".into(),
        };
        doc.layers[1].bindings[1] = Binding::Raw {
            qmk: "KC_NO".into(),
            zmk: "&out OUT_TOG".into(),
            label: "USB/BLE".into(),
        };
        let zmk = export_zmk_keymap(&doc);
        let ImportOutcome::Keymap(parsed, _) = import_auto("corne.keymap", &zmk, &board).unwrap()
        else {
            panic!("expected ZMK keymap");
        };
        assert_eq!(parsed.layers.len(), 2);
        assert_eq!(parsed.layers[0].bindings[12], doc.layers[0].bindings[12]);
        assert_eq!(parsed.layers[1].bindings[0], doc.layers[1].bindings[0]);
        assert_eq!(parsed.layers[1].bindings[1], doc.layers[1].bindings[1]);
    }

    #[test]
    fn qmk_info_kle_and_custom_assignment_formats_parse() {
        let fallback = BoardId::Ansi104.build();
        let info = r#"{
            "keyboard_name": "Mini Split",
            "layouts": {
                "LAYOUT": {
                    "layout": [
                        {"x": 0, "y": 0, "matrix": [0, 0], "label": "Q"},
                        {"x": 1.25, "y": 0.2, "r": 12, "rx": 1, "ry": 1, "matrix": [0, 1], "label": "Space"}
                    ]
                }
            }
        }"#;
        let ImportOutcome::BoardOnly(board, _) = import_auto("info.json", info, &fallback).unwrap()
        else {
            panic!("expected board");
        };
        assert_eq!(board.keys.len(), 2);
        assert_eq!(board.keys[0].default_code, "KeyQ");
        assert_eq!(board.keys[1].default_code, "Space");
        assert_eq!(board.keys[1].r, 12.0);

        let kle = r#"[["Esc",{"w":1.5},"Tab"],[{"y":0.5,"x":1,"r":15},"A"]]"#;
        let ImportOutcome::BoardOnly(kle_board, _) =
            import_auto("custom_kle.json", kle, &fallback).unwrap()
        else {
            panic!("expected KLE board");
        };
        assert_eq!(kle_board.keys.len(), 3);
        assert_eq!(kle_board.keys[1].w, 1.5);
        assert_eq!(kle_board.keys[2].r, 15.0);

        let custom = r#"{"keys": ["Escape", {"index": 3, "code": "F13", "label": "Macro 1"}]}"#;
        let ImportOutcome::CustomAssignments(assigns, _, _, _) =
            import_auto("tester.json", custom, &fallback).unwrap()
        else {
            panic!("expected custom assignments");
        };
        assert_eq!(assigns[&0].code.as_deref(), Some("Escape"));
        assert_eq!(assigns[&3].code.as_deref(), Some("F13"));
        assert_eq!(assigns[&3].label.as_deref(), Some("Macro 1"));

        let map_short = r#"{"0": "KeyA", "5": {"code": "Enter", "label": "Go"}}"#;
        let ImportOutcome::CustomAssignments(assigns2, _, _, _) =
            import_auto("map.json", map_short, &fallback).unwrap()
        else {
            panic!("expected custom assignments");
        };
        assert_eq!(assigns2[&0].code.as_deref(), Some("KeyA"));
        assert_eq!(assigns2[&5].label.as_deref(), Some("Go"));

        assert!(import_auto("bad.json", "{broken", &fallback).is_err());
    }

    #[test]
    fn space_cadet_chords_and_combos_roundtrip_qmk_and_zmk() {
        let board = BoardId::Corne42.build();
        let mut doc = KeymapDoc::default_for(board.clone());
        doc.layers[0].bindings[24] = Binding::SpaceCadet(SpaceCadetKind::Lspo);
        doc.layers[0].bindings[35] = Binding::SpaceCadet(SpaceCadetKind::Rspc);
        doc.layers[0].bindings[0] = Binding::GraveEsc;
        doc.layers[0].bindings[1] = Binding::Modified {
            modifier: "LCS".into(),
            key: "KC_TAB".into(),
        };
        doc.layers[0].bindings[2] = Binding::Modified {
            modifier: "HYPR".into(),
            key: "KC_SPC".into(),
        };
        doc.layers[0].bindings[3] = Binding::mod_tap("MEH", "KC_E");
        doc.combos.push(Combo {
            name: "jk_esc".into(),
            keys: vec![19, 20],
            output: Binding::Key("KC_ESC".into()),
            layers: vec![],
            timeout_ms: Some(50),
        });

        let c_code = export_qmk_c(&doc);
        let ImportOutcome::Keymap(from_c, _) = import_auto("corne.c", &c_code, &board).unwrap()
        else {
            panic!("expected QMK C keymap");
        };
        assert_eq!(
            from_c.layers[0].bindings[24],
            Binding::SpaceCadet(SpaceCadetKind::Lspo)
        );
        assert_eq!(from_c.layers[0].bindings[0], Binding::GraveEsc);
        assert_eq!(from_c.layers[0].bindings[1], doc.layers[0].bindings[1]);
        assert_eq!(from_c.layers[0].bindings[2], doc.layers[0].bindings[2]);
        assert_eq!(from_c.layers[0].bindings[3], doc.layers[0].bindings[3]);
        assert_eq!(from_c.combos.len(), 1);
        assert_eq!(from_c.combos[0].keys, vec![19, 20]);
        assert_eq!(from_c.combos[0].output, Binding::Key("KC_ESC".into()));

        // Nested C(S(...)) parses directly into LCS chord.
        assert_eq!(
            parse_qmk_binding("C(S(KC_Z))", &HashMap::new()),
            Binding::Modified {
                modifier: "LCS".into(),
                key: "KC_Z".into()
            }
        );

        let zmk_code = export_zmk_keymap(&doc);
        let ImportOutcome::Keymap(from_zmk, _) =
            import_auto("corne.keymap", &zmk_code, &board).unwrap()
        else {
            panic!("expected ZMK keymap");
        };
        assert_eq!(from_zmk.layers.len(), 2);
        assert_eq!(
            from_zmk.layers[0].bindings[24],
            Binding::SpaceCadet(SpaceCadetKind::Lspo)
        );
        assert_eq!(
            from_zmk.layers[0].bindings[35],
            Binding::SpaceCadet(SpaceCadetKind::Rspc)
        );
        assert_eq!(from_zmk.layers[0].bindings[0], Binding::GraveEsc);
        assert_eq!(from_zmk.layers[0].bindings[1], doc.layers[0].bindings[1]);
        assert_eq!(from_zmk.layers[0].bindings[2], doc.layers[0].bindings[2]);
        assert_eq!(from_zmk.combos.len(), 1);
        assert_eq!(from_zmk.combos[0].keys, vec![19, 20]);
        assert_eq!(from_zmk.combos[0].timeout_ms, Some(50));
    }

    #[test]
    fn encoders_overrides_trilayers_tap_dances_holdtaps_roundtrip_qmk_and_zmk() {
        let board = BoardId::Sofle.build();
        let mut doc = KeymapDoc::default_for(board.clone());
        doc.hold_taps.push(HoldTapBehavior {
            name: "hml".into(),
            flavor: HoldTapFlavor::Balanced,
            tapping_term_ms: 210,
            quick_tap_ms: Some(150),
            require_prior_idle_ms: Some(120),
        });
        doc.layers[0].bindings[14] = Binding::ModTap {
            modifier: "LCTL".into(),
            tap: "KC_D".into(),
            behavior: Some("hml".into()),
        };
        doc.layers[0].bindings[0] = Binding::LayerMod {
            layer: 1,
            modifier: "LSFT".into(),
        };
        doc.layers[0].bindings[1] = Binding::TapToggleLayer(1);
        doc.layers[0].bindings[2] = Binding::DefaultLayer(2);
        doc.layers[0].bindings[3] = Binding::KeyToggle("KC_SPC".into());
        doc.layers[0].bindings[4] = Binding::TapDance("td_esc".into());
        doc.layers[0].encoders[0] = EncoderBinding {
            cw: Binding::Key("KC_VOLU".into()),
            ccw: Binding::Key("KC_VOLD".into()),
        };
        doc.overrides.push(KeyOverride {
            name: "shift_bspc".into(),
            trigger_mod: "LSFT".into(),
            trigger_key: "KC_BSPC".into(),
            replacement: Binding::Key("KC_DEL".into()),
            layers: vec![],
        });
        doc.conditional_layers.push(ConditionalLayer {
            name: "adjust".into(),
            if_layers: vec![1, 2],
            then_layer: 3,
        });
        doc.tap_dances.push(TapDanceDef {
            name: "td_esc".into(),
            on_tap: Binding::Key("KC_ESC".into()),
            on_hold: Binding::None,
            on_double_tap: Binding::Key("KC_GRV".into()),
            on_tap_hold: Binding::None,
            tapping_term_ms: 190,
        });
        doc.macros.push(MacroDef {
            name: "m_hi".into(),
            steps: vec![MacroStep::Text("hi".into())],
        });
        doc.layers[0].bindings[5] = Binding::Macro("m_hi".into());

        let c_code = export_qmk_c(&doc);
        let ImportOutcome::Keymap(from_c, _) = import_auto("sofle.c", &c_code, &board).unwrap()
        else {
            panic!("expected QMK C");
        };
        assert_eq!(from_c.layers[0].encoders[0], doc.layers[0].encoders[0]);
        assert_eq!(from_c.overrides.len(), 1);
        assert_eq!(from_c.overrides[0].trigger_key, "KC_BSPC");
        assert_eq!(from_c.conditional_layers.len(), 1);
        assert_eq!(from_c.conditional_layers[0].then_layer, 3);
        assert_eq!(from_c.tap_dances.len(), 1);
        assert_eq!(from_c.layers[0].bindings[0], doc.layers[0].bindings[0]);
        assert_eq!(from_c.layers[0].bindings[1], doc.layers[0].bindings[1]);
        assert_eq!(from_c.layers[0].bindings[2], doc.layers[0].bindings[2]);

        let zmk_code = export_zmk_keymap(&doc);
        let ImportOutcome::Keymap(from_zmk, _) =
            import_auto("sofle.keymap", &zmk_code, &board).unwrap()
        else {
            panic!("expected ZMK");
        };
        assert_eq!(from_zmk.hold_taps.len(), 1);
        assert_eq!(from_zmk.hold_taps[0].tapping_term_ms, 210);
        assert_eq!(from_zmk.layers[0].bindings[14], doc.layers[0].bindings[14]);
        assert_eq!(from_zmk.layers[0].bindings[3], doc.layers[0].bindings[3]);
        assert_eq!(from_zmk.layers[0].bindings[5], doc.layers[0].bindings[5]);
        assert_eq!(from_zmk.layers[0].encoders[0], doc.layers[0].encoders[0]);
        assert_eq!(from_zmk.overrides.len(), 1);
        assert_eq!(from_zmk.conditional_layers.len(), 1);
        assert_eq!(from_zmk.tap_dances.len(), 1);
        assert_eq!(from_zmk.macros.len(), 1);
    }

    #[test]
    fn vegadeftwing_ergodox_keymap_c_imports_exports_and_matches_hardware() {
        let src = r#"
#include QMK_KEYBOARD_H

enum layer_names {
    BASE,
    QWER,
    FNLR
};

const uint16_t PROGMEM keymaps[][MATRIX_ROWS][MATRIX_COLS] = {

[BASE] = LAYOUT_ergodox(
        KC_ESC, KC_1, KC_2, KC_3, KC_4, KC_5, KC_GRV,
        KC_TAB, KC_QUOT, KC_COMM, KC_DOT, KC_P, KC_Y, KC_BSLS,
        KC_EQL, KC_A, KC_O, KC_E, KC_U, KC_I,
        SC_LSPO, KC_SCLN, KC_Q, KC_J, KC_K, KC_X, KC_AMPR,
        KC_WWW_BACK, KC_WWW_FORWARD, KC_LEFT_ALT, KC_UP, KC_DOWN,
        KC_LBRC, KC_HOME, KC_INS, KC_SPC, KC_LGUI, KC_DEL,

        OSL(FNLR), KC_6, KC_7, KC_8, KC_9, KC_0, KC_BSPC,
        KC_PGUP, KC_F, KC_G, KC_C, KC_R, KC_L, KC_SLSH,
        KC_D, KC_H, KC_T, KC_N, KC_S, KC_MINS,
        KC_PGDN, KC_B, KC_M, KC_W, KC_V, KC_Z, SC_RSPC,
        KC_LEFT, KC_RIGHT, KC_RALT, KC_MENU, TT(QWER),
        KC_END, KC_RBRC, KC_PSCR, KC_RALT, KC_RCTL, KC_ENT
),

[FNLR] = LAYOUT_ergodox(
       KC_NO, KC_F1,  KC_F2,  KC_F3,  KC_F4,  KC_F5,  KC_NO,
       KC_NO, KC_F11, KC_F12, KC_F13,KC_F14, KC_F15,  KC_NO,
       KC_NO,KC_F21, KC_F22, KC_F23,KC_F24, KC_NO,
       KC_NO,KC_PAUSE,KC_NO,KC_LSCR,KC_NO,KC_NO,KC_NO,
          KC_NO,TO(BASE),TO(BASE),TO(BASE),TO(BASE),
                                       KC_NO,KC_NO,
                                               KC_NO,
                               KC_NO,KC_NO,KC_NO,
       TO(BASE), KC_F6,   KC_F7,  KC_F8,   KC_F9,   KC_F10,  KC_NO,
       KC_NO, KC_F16,  KC_F17,KC_F18,   KC_F19,  KC_F20,  KC_NO,
                KC_NO, KC_NO,   KC_NO,    KC_NO,    KC_NO, KC_NO,
       KC_NO, KC_NO, KC_NO,   KC_NO,    KC_NO,    KC_NO, KC_NO,
                         KC_NO,KC_NO,  KC_NO,    KC_NO,  KC_NO,
       KC_NO, KC_NO,
       KC_NO,
       KC_NO, KC_RCTL, KC_NO
),

[QWER] = LAYOUT_ergodox(
        KC_ESC, KC_1, KC_2, KC_3, KC_4, KC_5, KC_GRV,
        KC_TAB, KC_Q, KC_W, KC_E, KC_R, KC_T, KC_BSLS,
        KC_AMPR, KC_A, KC_S, KC_D, KC_F, KC_G,
        KC_LSFT, KC_Z, KC_X, KC_C, KC_V, KC_B, KC_QUOT,
        KC_BSLS, KC_LCTL, KC_LGUI, KC_RALT, KC_APP,
        KC_LBRC, KC_HOME, KC_PGUP, KC_SPC, KC_LSFT, KC_PGDN,

        OSL(FNLR), KC_6, KC_7, KC_8, KC_9, KC_0, KC_BSPC,
        KC_MINS, KC_Y, KC_U, KC_I, KC_O, KC_P, KC_SLSH,
        KC_H, KC_J, KC_K, KC_L, KC_SCLN, KC_ENT,
        KC_EQL, KC_N, KC_M, KC_COMM, KC_DOT, KC_SLSH, KC_RSFT,
        KC_UP, KC_DOWN, KC_LEFT, KC_RIGHT, TO(BASE),
        KC_END, KC_INS, KC_DEL, KC_RGHT, KC_ENT, KC_SPC
),

};
"#;
        let fallback = BoardId::Ansi104.build();
        let ImportOutcome::Keymap(doc, _) = import_auto("keymap.c", src, &fallback).unwrap() else {
            panic!("expected keymap");
        };
        assert_eq!(doc.board.id, Some(BoardId::Ergodox));
        assert_eq!(doc.board.keys.len(), 76);
        assert_eq!(doc.layers.len(), 3);
        assert_eq!(doc.layers[0].name, "BASE");
        assert_eq!(doc.layers[1].name, "QWER");
        assert_eq!(doc.layers[2].name, "FNLR");

        for (li, layer) in doc.layers.iter().enumerate() {
            for (ki, b) in layer.bindings.iter().enumerate() {
                assert!(
                    !matches!(b, Binding::Raw { .. }),
                    "unexpected Raw binding at layer {li} key {ki}: {b:?}"
                );
            }
        }

        // Canonical LAYOUT_ergodox placement checks on BASE
        assert_eq!(
            doc.layers[0].bindings[20],
            Binding::SpaceCadet(SpaceCadetKind::Lspo)
        );
        assert_eq!(doc.layers[0].bindings[26], Binding::Key("KC_AMPR".into()));
        assert_eq!(doc.layers[0].bindings[27], Binding::Key("KC_WBAK".into()));
        assert_eq!(doc.layers[0].bindings[28], Binding::Key("KC_WFWD".into()));
        assert_eq!(doc.layers[0].bindings[29], Binding::Key("KC_LALT".into()));
        assert_eq!(doc.layers[0].bindings[35], Binding::Key("KC_SPC".into()));
        assert_eq!(doc.layers[0].bindings[36], Binding::Key("KC_LGUI".into()));
        assert_eq!(doc.layers[0].bindings[37], Binding::Key("KC_DEL".into()));
        assert_eq!(doc.layers[0].bindings[38], Binding::StickyLayer(2));
        assert_eq!(doc.layers[0].bindings[40], Binding::Key("KC_7".into()));
        assert_eq!(
            doc.layers[0].bindings[64],
            Binding::SpaceCadet(SpaceCadetKind::Rspc)
        );
        assert_eq!(doc.layers[0].bindings[69], Binding::TapToggleLayer(1));
        assert_eq!(doc.layers[0].bindings[75], Binding::Key("KC_ENT".into()));

        // FNLR layer checks
        assert_eq!(doc.layers[2].bindings[21], Binding::Key("KC_PAUS".into()));
        assert_eq!(doc.layers[2].bindings[23], Binding::Key("KC_SCRL".into()));
        assert_eq!(doc.layers[2].bindings[38], Binding::ToLayer(0));

        // Round-trip QMK C + Vial + SVG exports
        let exported_c = export_qmk_c(&doc);
        let ImportOutcome::Keymap(reparsed, _) =
            import_auto("keymap.c", &exported_c, &fallback).unwrap()
        else {
            panic!("expected re-imported QMK C");
        };
        assert_eq!(reparsed.layers, doc.layers);

        let vil = super::vial::export_vial(&doc).unwrap();
        let ImportOutcome::Keymap(from_vil, _) =
            import_auto("ergodox.vil", &vil, &fallback).unwrap()
        else {
            panic!("expected Vial keymap");
        };
        assert_eq!(from_vil.board.id, Some(BoardId::Ergodox));
        assert_eq!(from_vil.layers[0].bindings, doc.layers[0].bindings);

        let svg = super::super::svg::export_svg_cheatsheet(
            &doc,
            super::super::layouts::LayoutId::QwertyUs,
            true,
        );
        assert!(svg.contains("Layer 2: FNLR"));
        assert!(svg.contains("Layer 1: QWER"));
    }

    #[test]
    fn layout_ergodox_pretty_remaps_to_canonical_order() {
        let pretty = r#"
        const uint16_t PROGMEM keymaps[][MATRIX_ROWS][MATRIX_COLS] = {
            [0] = LAYOUT_ergodox_pretty(
                KC_ESC, KC_1, KC_2, KC_3, KC_4, KC_5, KC_GRV,     OSL(2), KC_6, KC_7, KC_8, KC_9, KC_0, KC_BSPC,
                KC_TAB, KC_QUOT, KC_COMM, KC_DOT, KC_P, KC_Y, KC_BSLS, KC_PGUP, KC_F, KC_G, KC_C, KC_R, KC_L, KC_SLSH,
                KC_EQL, KC_A, KC_O, KC_E, KC_U, KC_I,             KC_D, KC_H, KC_T, KC_N, KC_S, KC_MINS,
                SC_LSPO, KC_SCLN, KC_Q, KC_J, KC_K, KC_X, KC_AMPR, KC_PGDN, KC_B, KC_M, KC_W, KC_V, KC_Z, SC_RSPC,
                KC_WBAK, KC_WFWD, KC_LALT, KC_UP, KC_DOWN,        KC_LEFT, KC_RGHT, KC_RALT, KC_APP, TT(1),
                                        KC_LBRC, KC_HOME, KC_END, KC_RBRC,
                                                 KC_INS,  KC_PSCR,
                               KC_SPC, KC_LGUI, KC_DEL,   KC_RALT, KC_RCTL, KC_ENT
            )
        };
        "#;
        let fallback = BoardId::Ergodox.build();
        let ImportOutcome::Keymap(doc, _) = import_auto("keymap.c", pretty, &fallback).unwrap()
        else {
            panic!("expected keymap");
        };
        assert_eq!(doc.layers[0].bindings[35], Binding::Key("KC_SPC".into()));
        assert_eq!(doc.layers[0].bindings[38], Binding::StickyLayer(2));
        assert_eq!(doc.layers[0].bindings[69], Binding::TapToggleLayer(1));
        assert_eq!(doc.layers[0].bindings[75], Binding::Key("KC_ENT".into()));
    }

    #[test]
    fn ferris_sweep_8layer_34key_qmk_json_imports_with_zero_raw() {
        let json = r#"{
            "version": 1,
            "keyboard": "ferris/0_1",
            "keymap": "default",
            "layout": "LAYOUT_split_3x5_2",
            "layers": [
                ["KC_Q","KC_W","KC_E","KC_R","KC_T","KC_Y","KC_U","KC_I","KC_O","KC_P",
                 "LSFT_T(KC_A)","LT(5,KC_S)","LT(1,KC_D)","LT(3,KC_F)","KC_G","KC_H","LT(4,KC_J)","LT(2,KC_K)","LT(6,KC_L)","LSFT_T(KC_SCLN)",
                 "KC_Z","LCTL_T(KC_X)","LALT_T(KC_C)","KC_V","KC_B","KC_N","KC_M","LALT_T(KC_COMM)","LCTL_T(KC_DOT)","KC_SLSH",
                 "KC_P0","KC_BSPC","LT(7,KC_SPC)","KC_P1"],
                ["KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS","MS_BTN1","MS_WHLU","MS_BTN2","KC_TRNS",
                 "KC_TRNS","MS_BTN2","KC_NO","MS_BTN1","KC_TRNS","KC_TRNS","MS_LEFT","MS_DOWN","MS_UP","MS_RGHT",
                 "KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS","MS_WHLL","MS_WHLD","MS_WHLR","KC_TRNS",
                 "KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS"],
                ["KC_TRNS","KC_TRNS","KC_PGUP","KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS",
                 "KC_LEFT","KC_UP","KC_DOWN","KC_RGHT","KC_TRNS","KC_TRNS","KC_LGUI","KC_NO","LCTL(KC_LALT)","LCA(KC_LSFT)",
                 "KC_TRNS","KC_HOME","KC_PGDN","KC_END","KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS",
                 "KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS"],
                ["KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS","KC_UNDS","KC_PIPE","KC_QUOT","KC_TRNS",
                 "KC_CIRC","KC_ASTR","KC_AMPR","KC_NO","KC_TRNS","KC_HASH","KC_TILD","KC_SLSH","KC_DQUO","KC_DLR",
                 "KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS","KC_MINS","KC_BSLS","KC_GRV","KC_TRNS",
                 "RM_PREV","KC_TRNS","KC_TRNS","RM_NEXT"],
                ["KC_TRNS","KC_COLN","KC_LT","KC_GT","KC_SCLN","KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS",
                 "KC_LCBR","KC_RCBR","KC_LPRN","KC_RPRN","KC_AT","KC_TRNS","KC_NO","KC_EQL","KC_PLUS","KC_PERC",
                 "KC_TRNS","KC_EXLM","KC_LBRC","KC_RBRC","KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS",
                 "KC_VOLD","KC_TRNS","KC_TRNS","KC_VOLU"],
                ["KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS","KC_F7","KC_F8","KC_F9","KC_F10",
                 "KC_TRNS","KC_NO","LCTL(KC_LALT)","KC_TRNS","KC_TRNS","KC_TRNS","KC_F4","KC_F5","KC_F6","KC_F11",
                 "KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS","KC_F1","KC_F2","KC_F3","KC_F12",
                 "KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS"],
                ["KC_PSLS","KC_7","KC_8","KC_9","KC_PPLS","KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS",
                 "KC_0","KC_1","KC_2","KC_3","KC_PMNS","KC_TRNS","KC_TRNS","KC_TRNS","KC_NO","KC_TRNS",
                 "KC_PAST","KC_4","KC_5","KC_6","KC_PEQL","KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS",
                 "KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS"],
                ["KC_TRNS","KC_TRNS","KC_COLN","KC_ESC","KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS","KC_TRNS","KC_DEL",
                 "KC_TRNS","KC_PERC","KC_SLSH","KC_ENT","KC_TRNS","DF(1)","KC_LGUI","KC_TRNS","KC_TRNS","KC_TRNS",
                 "KC_TRNS","KC_TRNS","KC_TRNS","KC_EXLM","KC_TRNS","DF(0)","KC_TRNS","RALT_T(KC_COMM)","RCTL_T(KC_DOT)","QK_BOOT",
                 "KC_TRNS","KC_TAB","KC_NO","KC_TRNS"]
            ]
        }"#;
        let fallback = BoardId::Ansi104.build();
        let ImportOutcome::Keymap(doc, _) = import_auto("keymap.json", json, &fallback).unwrap()
        else {
            panic!("expected QMK JSON keymap");
        };
        assert_eq!(doc.board.id, Some(BoardId::FerrisSweep));
        assert_eq!(doc.board.keys.len(), 34);
        assert_eq!(doc.layers.len(), 8);
        for (li, l) in doc.layers.iter().enumerate() {
            for (ki, b) in l.bindings.iter().enumerate() {
                assert!(
                    !matches!(b, Binding::Raw { .. }),
                    "unexpected Raw binding at layer {li} key {ki}: {b:?}"
                );
            }
        }
        assert_eq!(doc.layers[3].bindings[30], Binding::Key("RGB_RMOD".into()));
        assert_eq!(doc.layers[3].bindings[33], Binding::Key("RGB_MOD".into()));
        assert_eq!(doc.layers[6].bindings[24], Binding::Key("KC_PEQL".into()));
        assert_eq!(doc.layers[7].bindings[15], Binding::DefaultLayer(1));
        assert_eq!(
            doc.layers[2].bindings[18],
            Binding::Modified {
                modifier: "LCTL".into(),
                key: "KC_LALT".into(),
            }
        );
    }

    #[test]
    fn callum_getreuer_34key_qmk_c_parses_chords_overrides_trilayers_and_chained_defines() {
        let src = r#"
        #include QMK_KEYBOARD_H
        enum layers { _BASE, _NAV, _SYM, _NUM };
        #define CS_MOD (MOD_LCTL | MOD_LSFT)
        #define OSM_CS \
            OSM(CS_MOD)
        const key_override_t bspc_del = ko_make_with_layers(MOD_MASK_SHIFT, KC_BSPC, KC_DEL, (1 << _BASE));
        const key_override_t *key_overrides[] = { &bspc_del, NULL };

        layer_state_t layer_state_set_user(layer_state_t state) {
            return update_tri_layer(state);
        }
        // Also support 3-arg update_tri_layer(_NAV, _SYM, _NUM) inside callbacks:
        void housekeeping_task_user(void) {
            update_tri_layer(_NAV, _SYM, _NUM);
        }

        const uint16_t PROGMEM keymaps[][MATRIX_ROWS][MATRIX_COLS] = {
            [_BASE] = LAYOUT_split_3x5_2(
                KC_Q, KC_W, KC_E, KC_R, KC_T,            KC_Y, KC_U, KC_I, KC_O, KC_P,
                KC_A, KC_S, KC_D, KC_F, KC_G,            KC_H, KC_J, KC_K, KC_L, KC_SCLN,
                KC_Z, KC_X, KC_C, KC_V, KC_B,            KC_N, KC_M, KC_COMM, KC_DOT, KC_SLSH,
                                  OSM_CS, MO(_NAV),      QK_REP, OSL(_SYM)
            ),
            [_NAV] = LAYOUT_split_3x5_2(
                KC_ESC, XXXXXXX, QK_LLCK, CW_TOGG, AC_TOGG, KC_CAPS, KC_HOME, KC_UP, KC_END, KC_BSPC,
                OSM(MOD_LGUI), OSM(MOD_LALT), OSM(MOD_LCTL), OSM(MOD_LSFT), _______, _______, KC_LEFT, KC_DOWN, KC_RGHT, KC_ENT,
                KC_UNDO, KC_CUT, KC_COPY, KC_PASTE, _______, QK_AREP, KC_PGUP, _______, KC_PGDN, KC_DEL,
                                              _______, _______, _______, _______
            )
        };
        "#;
        let fallback = BoardId::Ansi104.build();
        let ImportOutcome::Keymap(doc, _) = import_auto("keymap.c", src, &fallback).unwrap() else {
            panic!("expected keymap");
        };
        assert_eq!(doc.board.id, Some(BoardId::FerrisSweep));
        assert_eq!(doc.layers.len(), 2);
        for (li, l) in doc.layers.iter().enumerate() {
            for (ki, b) in l.bindings.iter().enumerate() {
                assert!(
                    !matches!(b, Binding::Raw { .. }),
                    "unexpected Raw binding at layer {li} key {ki}: {b:?}"
                );
            }
        }
        assert_eq!(doc.layers[0].bindings[30], Binding::StickyMod("LCS".into()));
        assert_eq!(doc.layers[0].bindings[31], Binding::MomentaryLayer(1));
        assert_eq!(doc.layers[0].bindings[32], Binding::Key("QK_REP".into()));
        assert_eq!(doc.layers[0].bindings[33], Binding::StickyLayer(2));
        assert_eq!(doc.layers[1].bindings[2], Binding::Key("QK_LLCK".into()));
        assert_eq!(doc.layers[1].bindings[3], Binding::Key("CW_TOGG".into()));
        assert_eq!(doc.layers[1].bindings[4], Binding::Key("AC_TOGG".into()));
        assert_eq!(doc.layers[1].bindings[23], Binding::Key("KC_PSTE".into()));
        assert_eq!(doc.layers[1].bindings[25], Binding::Key("QK_AREP".into()));
        assert_eq!(doc.overrides.len(), 1);
        assert_eq!(doc.overrides[0].layers, vec![0]);
        assert_eq!(doc.conditional_layers.len(), 1);
        assert_eq!(doc.conditional_layers[0].if_layers, vec![1, 2]);
        assert_eq!(doc.conditional_layers[0].then_layer, 3);
    }

    #[test]
    fn miryoku_36key_qmk_c_parses_placeholders_hrms_and_tap_dances() {
        let src = r#"
        enum { U_BASE, U_NAV, U_MOUSE, U_MEDIA };
        enum { U_TD_BOOT };
        tap_dance_action_t tap_dance_actions[] = {
            [U_TD_BOOT] = ACTION_TAP_DANCE_DOUBLE(KC_NO, QK_BOOT),
        };
        const uint16_t PROGMEM keymaps[][MATRIX_ROWS][MATRIX_COLS] = {
            [U_BASE] = LAYOUT_split_3x5_3(
                KC_Q, KC_W, KC_F, KC_P, KC_B,              KC_J, KC_L, KC_U, KC_Y, KC_QUOT,
                LGUI_T(KC_A), LALT_T(KC_R), LCTL_T(KC_S), LSFT_T(KC_T), KC_G,
                KC_M, LSFT_T(KC_N), LCTL_T(KC_E), LALT_T(KC_I), LGUI_T(KC_O),
                LT(U_MEDIA, KC_Z), RALT_T(KC_X), KC_C, KC_D, KC_V,
                KC_K, KC_H, KC_COMM, RALT_T(KC_DOT), LT(U_MOUSE, KC_SLSH),
                LT(U_MEDIA, KC_ESC), LT(U_NAV, KC_SPC), LT(U_MOUSE, KC_TAB),
                KC_ENT, KC_BSPC, KC_DEL
            ),
            [U_MEDIA] = LAYOUT_split_3x5_3(
                U_NP, U_NA, U_NU, TD(U_TD_BOOT), U_NA,     RM_TOGG, RM_NEXT, RM_HUEU, RM_SATU, RM_VALU,
                KC_LGUI, KC_LALT, KC_LCTL, KC_LSFT, U_NA,  U_NU, KC_MPRV, KC_VOLD, KC_VOLU, KC_MNXT,
                U_NA, KC_RALT, U_NU, U_NA, U_NA,           U_NU, U_NU, U_NU, U_NU, U_NU,
                U_NP, U_NP, U_NP,                          KC_MSTP, KC_MPLY, KC_MUTE
            )
        };
        "#;
        let fallback = BoardId::Ansi104.build();
        let ImportOutcome::Keymap(doc, _) = import_auto("miryoku.c", src, &fallback).unwrap()
        else {
            panic!("expected keymap");
        };
        assert_eq!(doc.board.id, Some(BoardId::Corne36));
        assert_eq!(doc.layers.len(), 4);
        assert_eq!(doc.layers[0].name, "U_BASE");
        assert_eq!(doc.layers[3].name, "U_MEDIA");
        for (li, l) in doc.layers.iter().enumerate() {
            for (ki, b) in l.bindings.iter().enumerate() {
                assert!(
                    !matches!(b, Binding::Raw { .. }),
                    "unexpected Raw binding at layer {li} key {ki}: {b:?}"
                );
            }
        }
        assert_eq!(doc.layers[0].bindings[10], Binding::mod_tap("LGUI", "KC_A"));
        assert_eq!(doc.layers[0].bindings[31], Binding::layer_tap(1, "KC_SPC"));
        assert_eq!(doc.layers[0].bindings[30], Binding::layer_tap(3, "KC_ESC"));
        assert_eq!(doc.layers[3].bindings[0], Binding::None);
        assert_eq!(doc.layers[3].bindings[1], Binding::None);
        assert_eq!(doc.layers[3].bindings[2], Binding::None);
        assert_eq!(
            doc.layers[3].bindings[3],
            Binding::TapDance("U_TD_BOOT".into())
        );
        assert_eq!(doc.layers[3].bindings[8], Binding::Key("RGB_SAI".into()));
        assert_eq!(doc.tap_dances.len(), 1);
        assert_eq!(
            doc.tap_dances[0].on_double_tap,
            Binding::Key("QK_BOOT".into())
        );
    }

    #[test]
    fn urob_style_34key_zmk_parses_defines_comma_cells_morphs_macros_sticky_and_roundtrips() {
        let zmk = r#"
        #define BASE 0
        #define NAV  1
        #define NUM  2
        #define ___ &trans
        #define XXX &none
        #define LM1 30
        #define LM2 31

        / {
            behaviors {
                hml: homerow_mods_left {
                    compatible = "zmk,behavior-hold-tap";
                    #binding-cells = <2>;
                    flavor = "balanced";
                    tapping-term-ms = <280>;
                    quick-tap-ms = <175>;
                    require-prior-idle-ms = <150>;
                    bindings = <&kp>, <&kp>;
                };
                comma_morph: comma_morph {
                    compatible = "zmk,behavior-mod-morph";
                    #binding-cells = <0>;
                    bindings = <&kp COMMA>, <&kp SEMI>;
                    mods = <(MOD_LSFT|MOD_RSFT)>;
                };
                skq: sticky_key_quick {
                    compatible = "zmk,behavior-sticky-key";
                    #binding-cells = <1>;
                    bindings = <&kp>;
                    release-after-ms = <1000>;
                    quick-release;
                };
                td_q_esc: tap_dance_q {
                    compatible = "zmk,behavior-tap-dance";
                    #binding-cells = <0>;
                    tapping-term-ms = <200>;
                    bindings = <&kp Q>, <&kp ESC>;
                };
            };

            macros {
                z_m_k: zed_em_kay {
                    compatible = "zmk,behavior-macro";
                    #binding-cells = <0>;
                    bindings = <&macro_press &kp LSHFT>, <&macro_tap &kp Z &kp M &kp K>, <&macro_release &kp LSHFT>;
                };
            };

            conditional_layers {
                compatible = "zmk,conditional-layers";
                num_from_nav {
                    if-layers = <BASE NAV>;
                    then-layer = <NUM>;
                };
            };

            combos {
                compatible = "zmk,combos";
                combo_esc {
                    timeout-ms = <40>;
                    key-positions = <LM1 LM2>;
                    layers = <BASE>;
                    bindings = <&kp ESC>;
                };
            };

            keymap {
                compatible = "zmk,keymap";
                base_layer {
                    display-name = "Base";
                    bindings = <
                        &td_q_esc &kp W &kp E &kp R &kp T     &kp Y &kp U &kp I &kp O &kp P
                        &hml LGUI A &hml LALT S &hml LCTRL D &hml LSHFT F &kp G
                        &kp H &kp J &kp K &kp L &kp SEMI
                        &kp Z &kp X &kp C &kp V &kp B         &kp N &kp M &comma_morph &kp DOT &kp FSLH
                        &skq LSHIFT &mo NAV                   &kp SPACE &z_m_k
                    >;
                };
                nav_layer {
                    display-name = "Nav";
                    bindings = <
                        ___ XXX &kp UP XXX ___                ___ ___ ___ ___ ___
                        ___ &kp LEFT &kp DOWN &kp RIGHT ___   ___ ___ ___ ___ ___
                        ___ ___ ___ ___ ___                   ___ ___ ___ ___ ___
                        ___ ___                               ___ ___
                    >;
                };
            };
        };
        "#;
        let fallback = BoardId::Ansi104.build();
        let ImportOutcome::Keymap(doc, _) = import_auto("corne34.keymap", zmk, &fallback).unwrap()
        else {
            panic!("expected ZMK keymap");
        };
        assert_eq!(doc.board.id, Some(BoardId::FerrisSweep));
        assert_eq!(doc.layers.len(), 2);
        for (li, l) in doc.layers.iter().enumerate() {
            for (ki, b) in l.bindings.iter().enumerate() {
                assert!(
                    !matches!(b, Binding::Raw { .. }),
                    "unexpected Raw binding at layer {li} key {ki}: {b:?}"
                );
            }
        }
        assert_eq!(doc.hold_taps.len(), 1);
        assert_eq!(doc.hold_taps[0].require_prior_idle_ms, Some(150));
        assert_eq!(
            doc.layers[0].bindings[10],
            Binding::ModTap {
                modifier: "LGUI".into(),
                tap: "KC_A".into(),
                behavior: Some("hml".into())
            }
        );
        assert_eq!(doc.layers[0].bindings[0], Binding::TapDance("q_esc".into()));
        assert_eq!(doc.layers[0].bindings[27], Binding::Key("KC_COMM".into()));
        assert_eq!(
            doc.layers[0].bindings[30],
            Binding::StickyMod("LSFT".into())
        );
        assert_eq!(doc.layers[0].bindings[31], Binding::MomentaryLayer(1));
        assert_eq!(doc.layers[0].bindings[33], Binding::Macro("z_m_k".into()));
        assert_eq!(doc.layers[1].bindings[0], Binding::Trans);
        assert_eq!(doc.layers[1].bindings[1], Binding::None);
        assert_eq!(doc.macros[0].steps.len(), 5);
        assert_eq!(
            doc.tap_dances[0].on_double_tap,
            Binding::Key("KC_ESC".into())
        );
        assert_eq!(doc.overrides.len(), 1);
        assert_eq!(doc.overrides[0].trigger_key, "KC_COMM");
        assert_eq!(doc.overrides[0].replacement, Binding::Key("KC_SCLN".into()));
        assert_eq!(doc.conditional_layers[0].if_layers, vec![0, 1]);
        assert_eq!(doc.conditional_layers[0].then_layer, 2);
        assert_eq!(doc.combos[0].keys, vec![30, 31]);

        let legs = doc.three_legends(0, 27, super::super::layouts::LayoutId::QwertyUs);
        assert_eq!(legs.primary, ",");
        assert_eq!(legs.top_right.as_deref(), Some("⇧;"));

        let exported = export_zmk_keymap(&doc);
        assert!(exported.contains("<&kp>, <&kp>"));
        assert!(exported.contains("<&kp COMMA>, <&kp SEMI>"));
        assert!(exported.contains("<&macro_press &kp LSHIFT>, <&macro_tap &kp Z>"));
        let ImportOutcome::Keymap(reparsed, _) =
            import_auto("roundtrip.keymap", &exported, &fallback).unwrap()
        else {
            panic!("expected ZMK reimport");
        };
        assert_eq!(reparsed.macros[0].steps, doc.macros[0].steps);
        assert_eq!(
            reparsed.tap_dances[0].on_double_tap,
            doc.tap_dances[0].on_double_tap
        );
        assert_eq!(
            reparsed.overrides[0].replacement,
            doc.overrides[0].replacement
        );
        assert_eq!(reparsed.layers[0].bindings[10], doc.layers[0].bindings[10]);
    }
}
