//! Auto-detecting importers and exporters for QMK (`keymap.json`, `keymap.c`, `info.json`),
//! ZMK (`.keymap` devicetree), KLE (Keyboard Layout Editor `.json`), and custom tester JSON.
use super::{
    boards::{ALL_BOARDS, BoardDef, BoardId, KeyGeom},
    keymap::{
        Binding, CustomAssign, Dialect, KEYCODES, KeymapDoc, Layer, normalize_qmk_alias,
        normalize_zmk_alias, os_to_spec, qmk_to_spec, zmk_mod_to_qmk, zmk_to_spec,
    },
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

    if trimmed.starts_with('{') || trimmed.starts_with('[') {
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
    format: Option<String>,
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

    // 2) lsc-keyboard-layout custom schema / tester assignments.
    if obj.get("format").and_then(|v| v.as_str()) == Some("lsc-keyboard-layout")
        || obj.contains_key("keys")
        || obj.contains_key("assignments")
        || obj.keys().all(|k| k.parse::<usize>().is_ok())
    {
        return import_custom_json(&val, current_board);
    }

    // 3) QMK keymap.json (`layers` array of string arrays).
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
            .map(|(li, raw_layer)| Layer {
                name: format!("Layer {li}"),
                bindings: raw_layer
                    .iter()
                    .map(|tok| parse_qmk_binding(tok, &HashMap::new()))
                    .collect(),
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
    for line in clean.lines() {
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

fn import_qmk_c(
    filename: &str,
    text: &str,
    current_board: &BoardDef,
) -> Result<ImportOutcome, String> {
    let clean = strip_c_comments(text);
    let aliases = collect_c_defines_and_enums(&clean);

    let mut parsed_layers: Vec<Layer> = Vec::new();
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
        let layer_name = if let Some(b1) = prefix.find('[')
            && let Some(b2) = prefix[b1 + 1..].find(']')
        {
            prefix[b1 + 1..b1 + 1 + b2]
                .trim()
                .trim_start_matches('_')
                .to_owned()
        } else {
            format!("Layer {}", parsed_layers.len())
        };

        let inner = &clean[paren_start + 1..paren_end];
        let tokens = split_top_level_args(inner);
        if !tokens.is_empty() {
            let bindings = tokens
                .into_iter()
                .map(|t| parse_qmk_binding(&t, &aliases))
                .collect();
            parsed_layers.push(Layer {
                name: layer_name,
                bindings,
            });
        }
        scan = paren_end + 1;
    }

    if parsed_layers.is_empty() {
        return Err("No QMK LAYOUT(...) layer calls found in file.".into());
    }

    let key_count = Some(parsed_layers[0].bindings.len());
    let board = resolve_board(
        &format!("{filename} {layout_macro_name}"),
        key_count,
        current_board,
    );
    let mut doc = KeymapDoc {
        name: stem_name(filename),
        board,
        layers: parsed_layers,
        custom_assigns: BTreeMap::new(),
        preferred_dialect: Dialect::Qmk,
    };
    doc.resize_layers_to_board();
    let msg = format!(
        "Loaded QMK C keymap ({} layers · {})",
        doc.layers.len(),
        doc.board.name
    );
    Ok(ImportOutcome::Keymap(doc, msg))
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
    let resolved = aliases.get(t).map_or(t, String::as_str).trim();
    if resolved == "_______"
        || resolved.eq_ignore_ascii_case("KC_TRNS")
        || resolved.eq_ignore_ascii_case("TRNS")
    {
        return Binding::Trans;
    }
    if resolved == "XXXXXXX" || resolved.eq_ignore_ascii_case("KC_NO") {
        return Binding::None;
    }
    if let Some((op, inner)) = split_call(resolved) {
        let args = split_top_level_args(inner);
        let parse_layer = |s: &str| -> Option<u8> {
            let v = aliases.get(s.trim()).map_or(s.trim(), String::as_str);
            v.parse::<u8>().ok()
        };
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
            "TO" | "DF" => {
                if let Some(l) = args.first().and_then(|s| parse_layer(s)) {
                    return Binding::ToLayer(l);
                }
            }
            "OSL" => {
                if let Some(l) = args.first().and_then(|s| parse_layer(s)) {
                    return Binding::StickyLayer(l);
                }
            }
            "LT" if args.len() == 2 => {
                if let Some(l) = parse_layer(&args[0]) {
                    return Binding::LayerTap {
                        layer: l,
                        tap: normalize_qmk_key(&args[1], aliases),
                    };
                }
            }
            "MT" if args.len() == 2 => {
                if let Some(m) = normalize_qmk_mod(&args[0]) {
                    return Binding::ModTap {
                        modifier: m.to_owned(),
                        tap: normalize_qmk_key(&args[1], aliases),
                    };
                }
            }
            "LCTL_T" | "CTL_T" if args.len() == 1 => {
                return Binding::ModTap {
                    modifier: "LCTL".into(),
                    tap: normalize_qmk_key(&args[0], aliases),
                };
            }
            "RCTL_T" if args.len() == 1 => {
                return Binding::ModTap {
                    modifier: "RCTL".into(),
                    tap: normalize_qmk_key(&args[0], aliases),
                };
            }
            "LSFT_T" | "SFT_T" if args.len() == 1 => {
                return Binding::ModTap {
                    modifier: "LSFT".into(),
                    tap: normalize_qmk_key(&args[0], aliases),
                };
            }
            "RSFT_T" if args.len() == 1 => {
                return Binding::ModTap {
                    modifier: "RSFT".into(),
                    tap: normalize_qmk_key(&args[0], aliases),
                };
            }
            "LALT_T" | "ALT_T" | "LOPT_T" if args.len() == 1 => {
                return Binding::ModTap {
                    modifier: "LALT".into(),
                    tap: normalize_qmk_key(&args[0], aliases),
                };
            }
            "RALT_T" | "ROPT_T" if args.len() == 1 => {
                return Binding::ModTap {
                    modifier: "RALT".into(),
                    tap: normalize_qmk_key(&args[0], aliases),
                };
            }
            "LGUI_T" | "GUI_T" | "LCMD_T" | "LWIN_T" if args.len() == 1 => {
                return Binding::ModTap {
                    modifier: "LGUI".into(),
                    tap: normalize_qmk_key(&args[0], aliases),
                };
            }
            "RGUI_T" | "RCMD_T" | "RWIN_T" if args.len() == 1 => {
                return Binding::ModTap {
                    modifier: "RGUI".into(),
                    tap: normalize_qmk_key(&args[0], aliases),
                };
            }
            "OSM" if args.len() == 1 => {
                if let Some(m) = normalize_qmk_mod(&args[0]) {
                    return Binding::StickyMod(m.to_owned());
                }
            }
            "C" | "LCTL" | "S" | "LSFT" | "A" | "LALT" | "G" | "LGUI" | "RCTL" | "RSFT"
            | "RALT" | "RGUI"
                if args.len() == 1 && !args[0].contains('(') =>
            {
                let modifier = match op.to_ascii_uppercase().as_str() {
                    "C" | "LCTL" => "LCTL",
                    "S" | "LSFT" => "LSFT",
                    "A" | "LALT" => "LALT",
                    "G" | "LGUI" => "LGUI",
                    "RCTL" => "RCTL",
                    "RSFT" => "RSFT",
                    "RALT" => "RALT",
                    _ => "RGUI",
                };
                return Binding::Modified {
                    modifier: modifier.into(),
                    key: normalize_qmk_key(&args[0], aliases),
                };
            }
            _ => {}
        }
        return Binding::Raw {
            qmk: resolved.to_owned(),
            zmk: "&none".into(),
            label: compact_raw_label(resolved),
        };
    }

    let norm = normalize_qmk_alias(resolved);
    if qmk_to_spec(norm).is_some() {
        return Binding::Key(norm.to_owned());
    }
    Binding::Raw {
        qmk: resolved.to_owned(),
        zmk: "&none".into(),
        label: compact_raw_label(resolved),
    }
}

fn split_call(s: &str) -> Option<(&str, &str)> {
    let open = s.find('(')?;
    if !s.ends_with(')') {
        return None;
    }
    Some((s[..open].trim(), &s[open + 1..s.len() - 1]))
}

fn normalize_qmk_key(raw: &str, aliases: &HashMap<String, String>) -> String {
    let resolved = aliases.get(raw.trim()).map_or(raw.trim(), String::as_str);
    normalize_qmk_alias(resolved).to_owned()
}

fn normalize_qmk_mod(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_uppercase().as_str() {
        "MOD_LCTL" | "LCTL" => Some("LCTL"),
        "MOD_LSFT" | "LSFT" => Some("LSFT"),
        "MOD_LALT" | "LALT" => Some("LALT"),
        "MOD_LGUI" | "LGUI" => Some("LGUI"),
        "MOD_RCTL" | "RCTL" => Some("RCTL"),
        "MOD_RSFT" | "RSFT" => Some("RSFT"),
        "MOD_RALT" | "RALT" => Some("RALT"),
        "MOD_RGUI" | "RGUI" => Some("RGUI"),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// ZMK .keymap devicetree parser
// ---------------------------------------------------------------------------

fn import_zmk(
    filename: &str,
    text: &str,
    current_board: &BoardDef,
) -> Result<ImportOutcome, String> {
    let clean = strip_c_comments(text);
    let mut layers = Vec::new();
    let mut scan = 0;

    while let Some(rel) = clean[scan..].find("bindings") {
        let pos = scan + rel;
        let after = clean[pos + "bindings".len()..].trim_start();
        let Some(after_eq) = after.strip_prefix('=') else {
            scan = pos + 8;
            continue;
        };
        let after_eq_trim = after_eq.trim_start();
        if !after_eq_trim.starts_with('<') {
            scan = pos + 8;
            continue;
        }
        let open_abs = clean.len() - after_eq_trim.len();
        let Some(close_rel) = clean[open_abs + 1..].find('>') else {
            return Err("Unclosed `bindings = < ... >` block in ZMK keymap.".into());
        };
        let body = &clean[open_abs + 1..open_abs + 1 + close_rel];

        // Extract enclosing layer node header (`name { display-name = "..."; ... bindings = <`)
        let prefix = &clean[..pos];
        let mut node_name = format!("Layer {}", layers.len());
        let mut display_name = None;
        if let Some(brace) = prefix.rfind('{') {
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

        let bindings = parse_zmk_bindings_stream(body);
        if !bindings.is_empty() {
            layers.push(Layer {
                name: display_name.unwrap_or(node_name),
                bindings,
            });
        }
        scan = open_abs + 1 + close_rel + 1;
    }

    if layers.is_empty() {
        return Err("No ZMK `bindings = < ... >` layers found in file.".into());
    }

    let key_count = Some(layers[0].bindings.len());
    let board = resolve_board(filename, key_count, current_board);
    let mut doc = KeymapDoc {
        name: stem_name(filename),
        board,
        layers,
        custom_assigns: BTreeMap::new(),
        preferred_dialect: Dialect::Zmk,
    };
    doc.resize_layers_to_board();
    let msg = format!(
        "Loaded ZMK keymap ({} layers · {})",
        doc.layers.len(),
        doc.board.name
    );
    Ok(ImportOutcome::Keymap(doc, msg))
}

fn parse_zmk_bindings_stream(body: &str) -> Vec<Binding> {
    let mut chunks = Vec::new();
    let mut current: Vec<String> = Vec::new();
    for tok in body.split_ascii_whitespace() {
        if tok.starts_with('&') && !current.is_empty() {
            chunks.push(std::mem::take(&mut current));
        }
        current.push(tok.to_owned());
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks.into_iter().map(parse_zmk_behavior).collect()
}

fn parse_zmk_behavior(tokens: Vec<String>) -> Binding {
    let raw = tokens.join(" ");
    let op = tokens[0].as_str();
    let args = &tokens[1..];
    let z_to_qmk = |z: &str| -> String {
        zmk_to_spec(z).map_or_else(
            || format!("KC_{}", normalize_zmk_alias(z)),
            |s| s.qmk.to_owned(),
        )
    };
    match op {
        "&trans" => Binding::Trans,
        "&none" => Binding::None,
        "&bootloader" => Binding::Key("QK_BOOT".into()),
        "&sys_reset" => Binding::Key("QK_RBT".into()),
        "&caps_word" => Binding::Key("CW_TOGG".into()),
        "&mo" => args
            .first()
            .and_then(|s| s.parse::<u8>().ok())
            .map_or_else(|| raw_zmk(&raw), Binding::MomentaryLayer),
        "&tog" => args
            .first()
            .and_then(|s| s.parse::<u8>().ok())
            .map_or_else(|| raw_zmk(&raw), Binding::ToggleLayer),
        "&to" => args
            .first()
            .and_then(|s| s.parse::<u8>().ok())
            .map_or_else(|| raw_zmk(&raw), Binding::ToLayer),
        "&sl" => args
            .first()
            .and_then(|s| s.parse::<u8>().ok())
            .map_or_else(|| raw_zmk(&raw), Binding::StickyLayer),
        "&lt" if args.len() >= 2 => {
            if let Ok(layer) = args[0].parse::<u8>() {
                Binding::LayerTap {
                    layer,
                    tap: z_to_qmk(&args[1]),
                }
            } else {
                raw_zmk(&raw)
            }
        }
        "&mt" if args.len() >= 2 => Binding::ModTap {
            modifier: zmk_mod_to_qmk(&args[0]).to_owned(),
            tap: z_to_qmk(&args[1]),
        },
        "&sk" if !args.is_empty() => Binding::StickyMod(zmk_mod_to_qmk(&args[0]).to_owned()),
        "&kp" if !args.is_empty() => {
            let arg = &args[0];
            if let Some((prefix, inner)) = split_call(arg)
                && !inner.contains('(')
            {
                let modifier = match prefix.to_ascii_uppercase().as_str() {
                    "LC" => Some("LCTL"),
                    "LS" => Some("LSFT"),
                    "LA" => Some("LALT"),
                    "LG" => Some("LGUI"),
                    "RC" => Some("RCTL"),
                    "RS" => Some("RSFT"),
                    "RA" => Some("RALT"),
                    "RG" => Some("RGUI"),
                    _ => None,
                };
                if let Some(m) = modifier {
                    return Binding::Modified {
                        modifier: m.into(),
                        key: z_to_qmk(inner),
                    };
                }
            }
            if let Some(spec) = zmk_to_spec(arg) {
                Binding::Key(spec.qmk.to_owned())
            } else {
                raw_zmk(&raw)
            }
        }
        _ => {
            // Treat 2-arg custom hold-tap like `&hm LCTRL A` cleanly if arg 0 is a modifier.
            if args.len() == 2 && zmk_mod_to_qmk(&args[0]) != normalize_zmk_alias(&args[0]) {
                Binding::ModTap {
                    modifier: zmk_mod_to_qmk(&args[0]).to_owned(),
                    tap: z_to_qmk(&args[1]),
                }
            } else {
                raw_zmk(&raw)
            }
        }
    }
}

fn raw_zmk(raw: &str) -> Binding {
    let label = if raw.starts_with("&bt BT_SEL ") {
        format!("BT{}", raw.trim_start_matches("&bt BT_SEL "))
    } else if raw == "&bt BT_CLR" {
        "BT Clr".into()
    } else if raw == "&out OUT_TOG" {
        "USB/BLE".into()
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

fn resolve_board(hint: &str, key_count: Option<usize>, fallback: &BoardDef) -> BoardDef {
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

fn stem_name(filename: &str) -> String {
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
    out
}

pub(in crate::tools::hardware::keys) fn export_zmk_keymap(doc: &KeymapDoc) -> String {
    let mut out = String::new();
    out.push_str("#include <behaviors.dtsi>\n");
    out.push_str("#include <dt-bindings/zmk/keys.h>\n");
    out.push_str("#include <dt-bindings/zmk/bt.h>\n");
    out.push_str("#include <dt-bindings/zmk/outputs.h>\n\n");
    out.push_str("/ {\n    keymap {\n        compatible = \"zmk,keymap\";\n\n");
    for (i, layer) in doc.layers.iter().enumerate() {
        let node = sanitize_dts_ident(&layer.name, i);
        out.push_str(&format!("        {node} {{\n"));
        out.push_str(&format!("            display-name = \"{}\";\n", layer.name));
        out.push_str("            bindings = <\n");
        let keys: Vec<String> = layer.bindings.iter().map(Binding::to_zmk).collect();
        for chunk in keys.chunks(6) {
            out.push_str(&format!("                {}\n", chunk.join(" ")));
        }
        out.push_str("            >;\n        };\n");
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
    };
    serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())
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
        doc.layers[0].bindings[0] = Binding::ModTap {
            modifier: "LCTL".into(),
            tap: "KC_ESC".into(),
        };
        doc.layers[0].bindings[37] = Binding::LayerTap {
            layer: 1,
            tap: "KC_SPC".into(),
        };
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
            Binding::ModTap {
                modifier: "LCTL".into(),
                tap: "KC_ESC".into()
            }
        );
        assert_eq!(
            doc.layers[0].bindings[38],
            Binding::LayerTap {
                layer: 1,
                tap: "KC_SPC".into()
            }
        );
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
        doc.layers[0].bindings[12] = Binding::ModTap {
            modifier: "LGUI".into(),
            tap: "KC_A".into(),
        };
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
}
