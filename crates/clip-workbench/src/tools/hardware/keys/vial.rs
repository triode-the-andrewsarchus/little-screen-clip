//! Vial `.vil` JSON importer and exporter.
//!
//! Supports full matrix-mapped key layers (`layout`), rotary encoders
//! (`encoder_layout`), tap dances (`tap_dance`), key overrides (`key_override`),
//! macros (`macro`), and combos (`combo`).

use super::{
    boards::{BoardDef, BoardId},
    formats::{ImportOutcome, parse_qmk_binding, resolve_board, stem_name},
    keymap::{
        Binding, Combo, Dialect, EncoderBinding, KeyOverride, KeymapDoc, Layer, MacroDef,
        MacroStep, TapDanceDef,
    },
};
use serde_json::{Value, json};
use std::collections::HashMap;

pub(in crate::tools::hardware::keys) fn is_vial_payload(
    filename: &str,
    obj: &serde_json::Map<String, Value>,
) -> bool {
    let ext_vil = filename
        .rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("vil"));
    if ext_vil && obj.contains_key("layout") {
        return true;
    }
    obj.get("layout")
        .and_then(|v| v.as_array())
        .and_then(|layers| layers.first())
        .and_then(|row_list| row_list.as_array())
        .and_then(|rows| rows.first())
        .is_some_and(|r| r.is_array())
        && (obj.contains_key("uid")
            || obj.contains_key("encoder_layout")
            || obj.contains_key("tap_dance")
            || obj.contains_key("key_override")
            || obj.contains_key("macro"))
}

pub(in crate::tools::hardware::keys) fn import_vial(
    filename: &str,
    val: &Value,
    current_board: &BoardDef,
) -> Result<ImportOutcome, String> {
    let obj = val
        .as_object()
        .ok_or_else(|| "Expected Vial JSON object.".to_owned())?;
    let layout_layers = obj
        .get("layout")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "Vial file missing `layout` matrix array.".to_owned())?;
    if layout_layers.is_empty() {
        return Err("Vial `layout` array is empty.".into());
    }

    // Extract matrix coordinates from layer 0 (skip `-1` / null holes) to count physical keys.
    let first_matrix = parse_matrix_layer(&layout_layers[0])?;
    let active_coords: Vec<(u8, u8)> = first_matrix
        .iter()
        .enumerate()
        .flat_map(|(r, row)| {
            row.iter()
                .enumerate()
                .filter_map(move |(c, cell)| cell.as_ref().map(|_| (r as u8, c as u8)))
        })
        .collect();

    let key_count = (!active_coords.is_empty()).then_some(active_coords.len());
    let board = resolve_board(filename, key_count, current_board);
    let aliases = HashMap::new();

    // Use matrix [row, col] alignment when every key in the target board matches non-hole cells.
    let can_use_matrix = !board.keys.is_empty()
        && board.keys.iter().all(|k| {
            k.matrix.is_some_and(|[r, c]| {
                first_matrix
                    .get(r as usize)
                    .and_then(|row| row.get(c as usize))
                    .is_some_and(Option::is_some)
            })
        });

    let enc_layers = obj
        .get("encoder_layout")
        .and_then(|v| v.as_array())
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    let mut layers = Vec::with_capacity(layout_layers.len());
    for (li, raw_layer) in layout_layers.iter().enumerate() {
        let matrix = parse_matrix_layer(raw_layer)?;
        let mut bindings = Vec::with_capacity(board.keys.len());
        if can_use_matrix {
            for k in &board.keys {
                let [r, c] = k.matrix.unwrap_or([0, 0]);
                let tok = matrix
                    .get(r as usize)
                    .and_then(|row| row.get(c as usize))
                    .and_then(|cell| cell.as_deref())
                    .unwrap_or("KC_TRNS");
                bindings.push(parse_vial_token(tok, &aliases));
            }
        } else {
            let flat: Vec<&str> = matrix
                .iter()
                .flat_map(|row| row.iter().filter_map(|cell| cell.as_deref()))
                .collect();
            for ki in 0..board.keys.len() {
                let tok = flat.get(ki).copied().unwrap_or("KC_TRNS");
                bindings.push(parse_vial_token(tok, &aliases));
            }
        }

        let encoders = enc_layers
            .get(li)
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .map(|pair| {
                        let items = pair.as_array();
                        let ccw = items
                            .and_then(|a| a.first())
                            .and_then(|v| v.as_str())
                            .map_or(Binding::Trans, |s| parse_vial_token(s, &aliases));
                        let cw = items
                            .and_then(|a| a.get(1))
                            .and_then(|v| v.as_str())
                            .map_or(Binding::Trans, |s| parse_vial_token(s, &aliases));
                        EncoderBinding { cw, ccw }
                    })
                    .collect()
            })
            .unwrap_or_default();

        layers.push(Layer {
            name: format!("Layer {li}"),
            bindings,
            encoders,
        });
    }

    let tap_dances = parse_vial_tap_dances(obj.get("tap_dance"), &aliases);
    let macros = parse_vial_macros(obj.get("macro"));
    let overrides = parse_vial_overrides(obj.get("key_override"), &aliases);

    let mut doc = KeymapDoc::default_for(board);
    doc.name = stem_name(filename);
    doc.preferred_dialect = Dialect::Qmk;
    doc.layers = layers;
    doc.tap_dances = tap_dances;
    doc.macros = macros;
    doc.overrides = overrides;
    doc.combos = parse_vial_combos(obj.get("combo"), &aliases, &doc);
    doc.resize_layers_to_board();

    let msg = format!(
        "Loaded Vial keymap ({} layers · {} combos · {} overrides · {})",
        doc.layers.len(),
        doc.combos.len(),
        doc.overrides.len(),
        doc.board.name
    );
    Ok(ImportOutcome::Keymap(doc, msg))
}

fn parse_matrix_layer(val: &Value) -> Result<Vec<Vec<Option<String>>>, String> {
    let rows = val
        .as_array()
        .ok_or_else(|| "Vial layer is not a row matrix array.".to_owned())?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let cols = row
            .as_array()
            .ok_or_else(|| "Vial matrix row is not an array.".to_owned())?;
        let mut r_out = Vec::with_capacity(cols.len());
        for cell in cols {
            if cell.is_null() || cell.as_i64() == Some(-1) {
                r_out.push(None);
            } else if let Some(s) = cell.as_str() {
                if s == "-1" || s.is_empty() {
                    r_out.push(None);
                } else {
                    r_out.push(Some(s.to_owned()));
                }
            } else {
                r_out.push(Some("KC_NO".to_owned()));
            }
        }
        out.push(r_out);
    }
    Ok(out)
}

fn parse_vial_token(tok: &str, aliases: &HashMap<String, String>) -> Binding {
    let t = tok.trim();
    if let Some(rest) = t
        .strip_prefix("M")
        .filter(|r| r.chars().all(|c| c.is_ascii_digit()))
        && !rest.is_empty()
    {
        return Binding::Macro(format!("M{rest}"));
    }
    parse_qmk_binding(t, aliases)
}

fn parse_vial_tap_dances(
    val: Option<&Value>,
    aliases: &HashMap<String, String>,
) -> Vec<TapDanceDef> {
    let Some(arr) = val.and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (i, entry) in arr.iter().enumerate() {
        let Some(items) = entry.as_array() else {
            continue;
        };
        let on_tap = items
            .first()
            .and_then(|v| v.as_str())
            .map_or(Binding::None, |s| parse_vial_token(s, aliases));
        let on_hold = items
            .get(1)
            .and_then(|v| v.as_str())
            .map_or(Binding::None, |s| parse_vial_token(s, aliases));
        let on_double_tap = items
            .get(2)
            .and_then(|v| v.as_str())
            .map_or(Binding::None, |s| parse_vial_token(s, aliases));
        let on_tap_hold = items
            .get(3)
            .and_then(|v| v.as_str())
            .map_or(Binding::None, |s| parse_vial_token(s, aliases));
        let term = items
            .get(4)
            .and_then(|v| v.as_u64())
            .unwrap_or(200)
            .clamp(50, 1000) as u16;
        if on_tap == Binding::None
            && on_hold == Binding::None
            && on_double_tap == Binding::None
            && on_tap_hold == Binding::None
        {
            continue;
        }
        out.push(TapDanceDef {
            name: format!("TD{i}"),
            on_tap,
            on_hold,
            on_double_tap,
            on_tap_hold,
            tapping_term_ms: term,
        });
    }
    out
}

fn parse_vial_macros(val: Option<&Value>) -> Vec<MacroDef> {
    let Some(arr) = val.and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (i, entry) in arr.iter().enumerate() {
        let Some(steps_arr) = entry.as_array() else {
            continue;
        };
        if steps_arr.is_empty() {
            continue;
        }
        let mut steps = Vec::new();
        for step in steps_arr {
            let Some(pair) = step.as_array() else {
                continue;
            };
            let kind = pair.first().and_then(|v| v.as_str()).unwrap_or("");
            match kind {
                "text" => {
                    if let Some(txt) = pair.get(1).and_then(|v| v.as_str()) {
                        steps.push(MacroStep::Text(txt.to_owned()));
                    }
                }
                "tap" | "down" | "up" => {
                    // Vial can put multiple keycodes in one action item: ["tap", "KC_LCTL", "KC_C"]
                    for kc in pair.iter().skip(1).filter_map(|v| v.as_str()) {
                        let step_item = match kind {
                            "tap" => MacroStep::Tap(kc.to_owned()),
                            "down" => MacroStep::Down(kc.to_owned()),
                            _ => MacroStep::Up(kc.to_owned()),
                        };
                        steps.push(step_item);
                    }
                }
                "delay" => {
                    if let Some(ms) = pair.get(1).and_then(|v| v.as_u64()) {
                        steps.push(MacroStep::DelayMs(ms.min(10_000) as u16));
                    }
                }
                _ => {}
            }
        }
        if !steps.is_empty() {
            out.push(MacroDef {
                name: format!("M{i}"),
                steps,
            });
        }
    }
    out
}

fn parse_vial_overrides(
    val: Option<&Value>,
    aliases: &HashMap<String, String>,
) -> Vec<KeyOverride> {
    let Some(arr) = val.and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (i, entry) in arr.iter().enumerate() {
        let Some(obj) = entry.as_object() else {
            continue;
        };
        let trigger = obj
            .get("trigger")
            .and_then(|v| v.as_str())
            .unwrap_or("KC_NO");
        let replacement_tok = obj
            .get("replacement")
            .and_then(|v| v.as_str())
            .unwrap_or("KC_NO");
        if trigger == "KC_NO" || replacement_tok == "KC_NO" {
            continue;
        }
        let trigger_mods = obj
            .get("trigger_mods")
            .and_then(|v| v.as_u64())
            .unwrap_or(2) as u8;
        let trigger_mod = qmk_mod_mask_to_label(trigger_mods);
        let layer_mask = obj.get("layers").and_then(|v| v.as_u64()).unwrap_or(0xFFFF) as u32;
        let layers = if layer_mask == 0xFFFF || layer_mask == u32::MAX {
            Vec::new()
        } else {
            (0..16_u8)
                .filter(|b| (layer_mask & (1 << b)) != 0)
                .collect()
        };
        out.push(KeyOverride {
            name: format!("ko_{i}"),
            trigger_mod: trigger_mod.to_owned(),
            trigger_key: trigger.to_owned(),
            replacement: parse_vial_token(replacement_tok, aliases),
            layers,
        });
    }
    out
}

fn parse_vial_combos(
    val: Option<&Value>,
    aliases: &HashMap<String, String>,
    doc: &KeymapDoc,
) -> Vec<Combo> {
    let Some(arr) = val.and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let base = doc
        .layers
        .first()
        .map(|l| l.bindings.as_slice())
        .unwrap_or(&[]);
    let mut out = Vec::new();
    for (i, entry) in arr.iter().enumerate() {
        let Some(items) = entry.as_array() else {
            continue;
        };
        if items.len() < 5 {
            continue;
        }
        let output_tok = items[4].as_str().unwrap_or("KC_NO");
        if output_tok == "KC_NO" {
            continue;
        }
        let mut keys = Vec::new();
        for trigger in &items[..4] {
            let tok = trigger.as_str().unwrap_or("KC_NO");
            if tok == "KC_NO" || tok.is_empty() {
                continue;
            }
            let b = parse_vial_token(tok, aliases);
            if let Some(ki) = base.iter().position(|kb| kb == &b) {
                keys.push(ki);
            } else if let Some(os) = b.os_code()
                && let Some(ki) = doc.board.keys.iter().position(|k| k.default_code == os)
            {
                keys.push(ki);
            }
        }
        if keys.len() >= 2 {
            out.push(Combo {
                name: format!("combo_{i}"),
                keys,
                output: parse_vial_token(output_tok, aliases),
                layers: Vec::new(),
                timeout_ms: None,
            });
        }
    }
    out
}

pub(in crate::tools::hardware::keys) fn export_vial(doc: &KeymapDoc) -> Result<String, String> {
    let has_full_matrix =
        !doc.board.keys.is_empty() && doc.board.keys.iter().all(|k| k.matrix.is_some());
    let (rows, cols) = if has_full_matrix {
        let mut max_r = 0_usize;
        let mut max_c = 0_usize;
        for k in &doc.board.keys {
            let [r, c] = k.matrix.unwrap_or([0, 0]);
            max_r = max_r.max(r as usize);
            max_c = max_c.max(c as usize);
        }
        (max_r + 1, max_c + 1)
    } else {
        (1, doc.board.keys.len().max(1))
    };

    let layout: Vec<Value> = doc
        .layers
        .iter()
        .map(|layer| {
            let mut grid: Vec<Vec<Value>> = vec![vec![json!(-1); cols]; rows];
            for (ki, _key) in doc.board.keys.iter().enumerate() {
                let code = layer
                    .bindings
                    .get(ki)
                    .map_or_else(|| "KC_NO".into(), Binding::to_qmk);
                let (r, c) = if has_full_matrix {
                    let [mr, mc] = doc.board.keys[ki].matrix.unwrap_or([0, 0]);
                    (mr as usize, mc as usize)
                } else {
                    (0, ki)
                };
                if r < rows && c < cols {
                    grid[r][c] = json!(code);
                }
            }
            Value::Array(grid.into_iter().map(Value::Array).collect())
        })
        .collect();

    let encoder_layout: Vec<Value> = doc
        .layers
        .iter()
        .map(|layer| {
            Value::Array(
                layer
                    .encoders
                    .iter()
                    .map(|enc| json!([enc.ccw.to_qmk(), enc.cw.to_qmk()]))
                    .collect(),
            )
        })
        .collect();

    let macros: Vec<Value> = doc
        .macros
        .iter()
        .map(|m| {
            Value::Array(
                m.steps
                    .iter()
                    .map(|s| match s {
                        MacroStep::Text(t) => json!(["text", t]),
                        MacroStep::Tap(k) => json!(["tap", k]),
                        MacroStep::Down(k) => json!(["down", k]),
                        MacroStep::Up(k) => json!(["up", k]),
                        MacroStep::DelayMs(ms) => json!(["delay", ms]),
                    })
                    .collect(),
            )
        })
        .collect();

    let tap_dance: Vec<Value> = doc
        .tap_dances
        .iter()
        .map(|td| {
            json!([
                td.on_tap.to_qmk(),
                td.on_hold.to_qmk(),
                td.on_double_tap.to_qmk(),
                td.on_tap_hold.to_qmk(),
                td.tapping_term_ms,
            ])
        })
        .collect();

    let base = doc
        .layers
        .first()
        .map(|l| l.bindings.as_slice())
        .unwrap_or(&[]);
    let combos: Vec<Value> = doc
        .combos
        .iter()
        .filter(|c| c.keys.len() >= 2)
        .map(|c| {
            let k = |slot: usize| -> String {
                c.keys
                    .get(slot)
                    .and_then(|&ki| base.get(ki))
                    .map_or_else(|| "KC_NO".into(), Binding::to_qmk)
            };
            json!([k(0), k(1), k(2), k(3), c.output.to_qmk()])
        })
        .collect();

    let key_override: Vec<Value> = doc
        .overrides
        .iter()
        .map(|ov| {
            let mask = qmk_label_to_mod_mask(&ov.trigger_mod);
            let layers_mask: u32 = if ov.layers.is_empty() {
                0xFFFF
            } else {
                ov.layers
                    .iter()
                    .filter(|&&l| l < 16)
                    .fold(0_u32, |acc, &l| acc | (1 << l))
            };
            json!({
                "trigger": ov.trigger_key,
                "replacement": ov.replacement.to_qmk(),
                "layers": layers_mask,
                "trigger_mods": mask,
                "negative_mod_mask": 0,
                "suppressed_mods": mask,
                "options": 0x8F,
            })
        })
        .collect();

    let uid = board_vial_uid(doc.board.id);
    let payload = json!({
        "version": 1,
        "uid": uid,
        "layout": layout,
        "encoder_layout": encoder_layout,
        "macro": macros,
        "tap_dance": tap_dance,
        "combo": combos,
        "key_override": key_override,
    });
    serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())
}

fn board_vial_uid(id: Option<BoardId>) -> u64 {
    match id {
        Some(BoardId::Corne42) => 0x5649_414C_4352_3432,
        Some(BoardId::Sofle) => 0x5649_414C_534F_464C,
        Some(BoardId::Lily58) => 0x5649_414C_4C49_4C59,
        _ => 0x5649_414C_0000_0001,
    }
}

fn qmk_mod_mask_to_label(mask: u8) -> &'static str {
    // QMK mod bitfield: bit0=LCTL, bit1=LSFT, bit2=LALT, bit3=LGUI (+ bits 4..7 right hand)
    match mask & 0x0F {
        0x01 => "LCTL",
        0x02 => "LSFT",
        0x04 => "LALT",
        0x08 => "LGUI",
        0x03 => "LCS",
        0x05 => "LCA",
        0x06 => "LSA",
        0x07 => "MEH",
        0x0F => "HYPR",
        _ => match mask {
            0x10 => "RCTL",
            0x20 => "RSFT",
            0x40 => "RALT",
            0x80 => "RGUI",
            _ => "LSFT",
        },
    }
}

fn qmk_label_to_mod_mask(label: &str) -> u8 {
    match label {
        "LCTL" => 0x01,
        "LSFT" => 0x02,
        "LALT" => 0x04,
        "LGUI" => 0x08,
        "RCTL" => 0x10,
        "RSFT" => 0x20,
        "RALT" => 0x40,
        "RGUI" => 0x80,
        "LCS" => 0x03,
        "LCA" => 0x05,
        "LSA" => 0x06,
        "MEH" => 0x07,
        "HYPR" => 0x0F,
        _ => 0x02,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::hardware::keys::formats::import_auto;

    #[test]
    fn vial_vil_roundtrips_matrix_encoders_dances_macros_combos_overrides() {
        let board = BoardId::Sofle.build();
        let mut doc = KeymapDoc::default_for(board.clone());
        doc.layers[0].encoders[0] = EncoderBinding {
            cw: Binding::Key("KC_VOLU".into()),
            ccw: Binding::Key("KC_VOLD".into()),
        };
        doc.layers[0].bindings[0] = Binding::Macro("M0".into());
        doc.macros.push(MacroDef {
            name: "M0".into(),
            steps: vec![
                MacroStep::Text("hello".into()),
                MacroStep::Tap("KC_ENT".into()),
            ],
        });
        doc.tap_dances.push(TapDanceDef {
            name: "TD0".into(),
            on_tap: Binding::Key("KC_Q".into()),
            on_hold: Binding::Key("KC_ESC".into()),
            on_double_tap: Binding::Key("KC_TAB".into()),
            on_tap_hold: Binding::None,
            tapping_term_ms: 185,
        });
        doc.overrides.push(KeyOverride {
            name: "shift_bspc".into(),
            trigger_mod: "LSFT".into(),
            trigger_key: "KC_BSPC".into(),
            replacement: Binding::Key("KC_DEL".into()),
            layers: vec![],
        });
        doc.combos.push(Combo {
            name: "jk_esc".into(),
            keys: vec![20, 21],
            output: Binding::Key("KC_ESC".into()),
            layers: vec![],
            timeout_ms: None,
        });

        let vil = export_vial(&doc).unwrap();
        let ImportOutcome::Keymap(reloaded, _) = import_auto("sofle.vil", &vil, &board).unwrap()
        else {
            panic!("expected Vial keymap");
        };
        assert_eq!(reloaded.board.id, Some(BoardId::Sofle));
        assert_eq!(reloaded.layers[0].bindings[0], Binding::Macro("M0".into()));
        assert_eq!(reloaded.layers[0].encoders[0], doc.layers[0].encoders[0]);
        assert_eq!(reloaded.macros.len(), 1);
        assert_eq!(reloaded.macros[0].steps, doc.macros[0].steps);
        assert_eq!(reloaded.tap_dances.len(), 1);
        assert_eq!(reloaded.tap_dances[0].tapping_term_ms, 185);
        assert_eq!(
            reloaded.tap_dances[0].on_hold,
            Binding::Key("KC_ESC".into())
        );
        assert_eq!(reloaded.overrides.len(), 1);
        assert_eq!(
            reloaded.overrides[0].replacement,
            Binding::Key("KC_DEL".into())
        );
        assert_eq!(reloaded.combos.len(), 1);
        assert_eq!(reloaded.combos[0].keys, vec![20, 21]);
    }
}
