//! Vial `.vil` JSON importer and exporter.
//!
//! Supports full matrix-mapped key layers (`layout`), rotary encoders
//! (`encoder_layout`), tap dances (`tap_dance`), key overrides (`key_override`),
//! macros (`macro`), and combos (`combo`).

use super::{
    boards::{BoardDef, BoardId, KeyGeom},
    formats::{ImportOutcome, parse_qmk_binding, stem_name},
    keymap::{
        Binding, Combo, Dialect, EncoderBinding, KeyOverride, KeymapDoc, Layer, MacroDef,
        MacroStep, TapDanceDef,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};

mod codes;

type Address = [u8; 2];
type Matrix<'a> = BTreeMap<Address, &'a Value>;

/// Retains the device's original backup, including firmware-only features and
/// fixed slot counts. Re-export updates only mapped keys and encoder bindings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(in crate::tools::hardware::keys) struct VialSource {
    backup: Value,
    key_positions: Vec<Option<Address>>,
    encoder_positions: Vec<usize>,
}

struct DeviceLayout<'a> {
    matrices: Vec<Matrix<'a>>,
    encoders: Vec<Vec<&'a [Value]>>,
}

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
    let device = DeviceLayout::parse(val)?;
    let name = stem_name(filename);
    let board = select_geometry(&name, current_board, &device);
    let mut doc = build_doc(board, &device, val);
    doc.name = name;
    doc.vial = Some(VialSource {
        backup: val.clone(),
        key_positions: doc.board.keys.iter().map(|key| key.matrix).collect(),
        encoder_positions: doc.board.encoder_indices(),
    });

    let msg = format!(
        "Loaded Vial keymap ({} layers · {} combos · {} overrides · {})",
        doc.layers.len(),
        doc.combos.len(),
        doc.overrides.len(),
        doc.board.name
    );
    Ok(ImportOutcome::Keymap(Box::new(doc), msg))
}

impl<'a> DeviceLayout<'a> {
    fn parse(backup: &'a Value) -> Result<Self, String> {
        let layers = backup["layout"]
            .as_array()
            .ok_or("Vial file is missing its `layout` matrix.")?;
        if !(1..=super::formats::MAX_IMPORT_LAYERS).contains(&layers.len()) {
            return Err("Vial files must have between 1 and 32 layers.".into());
        }
        let (rows, cols) = dimensions(&layers[0])?;
        let matrices = layers
            .iter()
            .map(|layer| parse_matrix_layer(layer, rows, cols))
            .collect::<Result<Vec<_>, _>>()?;
        let coordinates = matrices[0].keys();
        if !matrices
            .iter()
            .all(|matrix| matrix.keys().eq(coordinates.clone()))
        {
            return Err("Vial layers have different populated matrix addresses.".into());
        }

        let encoders = parse_encoders(backup.get("encoder_layout"), layers.len())?;
        let width = matrices[0].len() + encoders[0].len();
        super::formats::validate_import_binding_budget(layers.len(), width)?;
        Ok(Self { matrices, encoders })
    }

    fn addresses(&self) -> impl Iterator<Item = Address> + '_ {
        self.matrices[0].keys().copied()
    }

    fn encoder_count(&self) -> usize {
        self.encoders[0].len()
    }
}

fn dimensions(layer: &Value) -> Result<(usize, usize), String> {
    let rows = layer.as_array().ok_or("Expected a Vial row matrix.")?;
    let cols = rows.first().and_then(Value::as_array).map_or(0, Vec::len);
    if !(1..=256).contains(&rows.len()) || !(1..=256).contains(&cols) {
        return Err("Invalid Vial matrix dimensions.".into());
    }
    Ok((rows.len(), cols))
}

fn parse_matrix_layer(layer: &Value, rows: usize, cols: usize) -> Result<Matrix<'_>, String> {
    let matrix = layer
        .as_array()
        .filter(|matrix| matrix.len() == rows)
        .ok_or("Vial layers must share the same matrix dimensions.")?;
    let mut addresses = Matrix::new();
    for (r, row) in matrix.iter().enumerate() {
        let row = row
            .as_array()
            .filter(|row| row.len() == cols)
            .ok_or("A Vial matrix row has the wrong width.")?;
        for (c, code) in row.iter().enumerate() {
            match code {
                Value::Null => {}
                _ if is_hole(code) => {}
                _ if is_keycode(code) => {
                    if addresses.len() == 512 {
                        return Err("Vial layers may contain up to 512 populated switches.".into());
                    }
                    addresses.insert([r as u8, c as u8], code);
                }
                _ => return Err(format!("Invalid Vial keycode at row {r}, column {c}.")),
            }
        }
    }
    Ok(addresses)
}

fn is_hole(value: &Value) -> bool {
    value.as_i64() == Some(-1) || value.as_str() == Some("-1")
}

fn is_keycode(value: &Value) -> bool {
    value.as_str().is_some_and(is_keycode_token)
        || value
            .as_u64()
            .is_some_and(|code| u16::try_from(code).is_ok())
}

fn is_keycode_token(code: &str) -> bool {
    let code = code.trim();
    if code.is_empty() || code.len() > 256 {
        return false;
    }
    code.split(['(', ')', ',', '|'])
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .all(|part| {
            if let Some(hex) = part.strip_prefix("0x") {
                u16::from_str_radix(hex, 16).is_ok()
            } else if part.starts_with(|c: char| c.is_ascii_digit()) {
                part.parse::<u16>().is_ok()
            } else {
                part.bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
            }
        })
        && code.chars().any(|c| c.is_ascii_alphanumeric())
}

fn parse_encoders(value: Option<&Value>, layers: usize) -> Result<Vec<Vec<&[Value]>>, String> {
    let Some(value) = value else {
        return Ok(vec![Vec::new(); layers]);
    };
    let encoder_layers = value
        .as_array()
        .filter(|v| v.len() == layers)
        .ok_or("Vial encoder layers must match the number of key layers.")?;
    let slots = encoder_layers[0].as_array().map_or(0, Vec::len);
    if slots > 256 {
        return Err("A Vial layout may have up to 256 encoder slots.".into());
    }
    encoder_layers
        .iter()
        .map(|layer| {
            let encoders = layer
                .as_array()
                .filter(|encoders| encoders.len() == slots)
                .ok_or("Vial layers have different encoder counts.")?;
            encoders
                .iter()
                .map(|encoder| {
                    encoder
                        .as_array()
                        .map(Vec::as_slice)
                        .filter(|pair| {
                            pair.len() == 2
                                && pair.iter().all(|code| is_hole(code) || is_keycode(code))
                        })
                        .ok_or_else(|| {
                            "A Vial encoder requires clockwise and counterclockwise keycodes."
                                .into()
                        })
                })
                .collect()
        })
        .collect()
}

fn select_geometry(name: &str, current: &BoardDef, device: &DeviceLayout<'_>) -> BoardDef {
    let addresses: BTreeSet<_> = device.addresses().collect();
    let matches = |board: &BoardDef| {
        board_addresses(board).is_ok_and(|coords| coords == addresses)
            && board.encoder_indices().len() == device.encoder_count()
    };
    if let Some(id) =
        BoardId::guess_from_hint(name, Some(addresses.len())).filter(|id| id.has_verified_matrix())
    {
        let board = id.build();
        if matches(&board) {
            return board;
        }
    }
    if current.id.is_none() && matches(current) {
        return current.clone();
    }

    // A Vial save contains electrical positions, not keycap geometry. Display
    // the actual matrix unless there is a matching, explicitly named definition.
    let mut keys = device
        .addresses()
        .map(|[r, c]| {
            KeyGeom::custom(
                [f32::from(c), f32::from(r), 1., 1.],
                [0.; 3],
                format!("Matrix {r},{c}"),
                "KC_NO".into(),
                Some([r, c]),
            )
        })
        .collect::<Vec<_>>();
    let encoder_y = keys.iter().map(|key| key.y).fold(0., f32::max) + 1.5;
    for e in 0..device.encoder_count() {
        let mut key = KeyGeom::custom(
            [e as f32, encoder_y, 1., 1.],
            [0.; 3],
            format!("Encoder {e}"),
            "KC_NO".into(),
            None,
        );
        key.encoder = true;
        keys.push(key);
    }
    BoardDef::from_keys(
        None,
        "Vial switch matrix".into(),
        String::new(),
        String::new(),
        keys,
    )
}

fn board_addresses(board: &BoardDef) -> Result<BTreeSet<Address>, String> {
    let mut addresses = BTreeSet::new();
    for key in &board.keys {
        match key.matrix {
            Some(address) if addresses.insert(address) => {}
            Some([r, c]) => return Err(format!("Two keys use Vial matrix address {r},{c}.")),
            None if key.encoder => {}
            None => return Err(format!("Key {} has no Vial matrix address.", key.index + 1)),
        }
    }
    Ok(addresses)
}

fn build_doc(board: BoardDef, device: &DeviceLayout<'_>, backup: &Value) -> KeymapDoc {
    let aliases = HashMap::new();
    let layers = device
        .matrices
        .iter()
        .zip(&device.encoders)
        .enumerate()
        .map(|(i, (matrix, encoders))| Layer {
            name: format!("Layer {i}"),
            bindings: board
                .keys
                .iter()
                .map(|key| {
                    key.matrix
                        .and_then(|address| matrix.get(&address))
                        .map_or(Binding::None, |code| binding_from_code(code, &aliases))
                })
                .collect(),
            encoders: encoders
                .iter()
                .map(|pair| EncoderBinding {
                    cw: binding_from_code(&pair[0], &aliases),
                    ccw: binding_from_code(&pair[1], &aliases),
                })
                .collect(),
        })
        .collect();
    let mut doc = KeymapDoc::default_for(board);
    doc.preferred_dialect = Dialect::Qmk;
    doc.layers = layers;
    doc.tap_dances = parse_vial_tap_dances(backup.get("tap_dance"), &aliases);
    doc.macros = parse_vial_macros(backup.get("macro"));
    doc.overrides = parse_vial_overrides(backup.get("key_override"), &aliases);
    doc.combos = parse_vial_combos(backup.get("combo"), &aliases, &doc);
    doc
}

fn binding_from_code(code: &Value, aliases: &HashMap<String, String>) -> Binding {
    match code {
        _ if is_hole(code) => Binding::None,
        Value::String(token) => parse_vial_token(token, aliases),
        _ => {
            let qmk = format!("0x{:04x}", code.as_u64().unwrap_or(0));
            Binding::Raw {
                label: qmk.clone(),
                qmk,
                zmk: "&none".into(),
            }
        }
    }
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
    if let Some(rest) = t
        .strip_prefix("TD(")
        .and_then(|rest| rest.strip_suffix(')'))
        && let Ok(slot) = rest.parse::<u8>()
    {
        return Binding::TapDance(format!("TD{slot}"));
    }
    if let Some(binding) = codes::parse_numeric_modifier(t) {
        return binding;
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
            .min(u16::MAX.into()) as u16;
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
                        steps.push(MacroStep::DelayMs(ms.min(u16::MAX.into()) as u16));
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
            let mut matches = base
                .iter()
                .enumerate()
                .filter(|(_, binding)| *binding == &b);
            if let Some((key, _)) = matches.next()
                && matches.next().is_none()
            {
                keys.push(key);
            } else {
                keys.clear();
                break;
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
    let source = doc
        .vial
        .as_ref()
        .ok_or("Open a device backup saved by Vial before exporting a Vial keymap.")?;
    let backup = &source.backup;
    validate_backup_metadata(backup)?;
    let device = DeviceLayout::parse(backup)?;
    if device
        .encoders
        .iter()
        .flatten()
        .flat_map(|pair| pair.iter())
        .any(is_hole)
    {
        return Err("Vial cannot restore an encoder map with missing slots. Use a backup with continuous encoder indexes.".into());
    }
    let addresses = board_addresses(&doc.board)?;
    if addresses.into_iter().ne(device.addresses())
        || doc.board.encoder_indices().len() != device.encoder_count()
        || source.encoder_positions != doc.board.encoder_indices()
        || doc
            .board
            .keys
            .iter()
            .map(|key| key.matrix)
            .ne(source.key_positions.iter().copied())
    {
        return Err(
            "The board no longer matches the Vial backup's matrix or encoder positions.".into(),
        );
    }
    if doc.layers.len() != device.matrices.len() {
        return Err("Keep the Vial backup's layer count. Edit the existing layer slots.".into());
    }

    let original = build_doc(doc.board.clone(), &device, backup);
    validate_unsupported_edits(doc, &original)?;
    let mut output = backup.clone();
    for (i, ((layer, matrix), encoders)) in doc
        .layers
        .iter()
        .zip(&device.matrices)
        .zip(&device.encoders)
        .enumerate()
    {
        write_layer(doc, i, layer, matrix, encoders, &mut output)?;
    }
    serde_json::to_string_pretty(&output).map_err(|e| e.to_string())
}

fn validate_unsupported_edits(doc: &KeymapDoc, original: &KeymapDoc) -> Result<(), String> {
    if doc.macros != original.macros
        || doc.tap_dances != original.tap_dances
        || doc.overrides != original.overrides
        || doc.combos != original.combos
        || !doc.custom_assigns.is_empty()
        || !doc.hold_taps.is_empty()
        || !doc.conditional_layers.is_empty()
    {
        return Err("The Vial export supports editing keys and encoders. Edit macros, dances, overrides, combos and other features in Vial.".into());
    }
    Ok(())
}

fn write_layer(
    doc: &KeymapDoc,
    i: usize,
    layer: &Layer,
    matrix: &Matrix<'_>,
    encoders: &[&[Value]],
    output: &mut Value,
) -> Result<(), String> {
    if layer.bindings.len() != doc.board.keys.len() || layer.encoders.len() != encoders.len() {
        return Err(format!("Layer {i} no longer matches the Vial backup."));
    }
    for (key, binding) in doc.board.keys.iter().zip(&layer.bindings) {
        if let Some([r, c]) = key.matrix {
            let code = matrix[&[r, c]];
            output["layout"][i][usize::from(r)][usize::from(c)] =
                edited_code(binding, code, doc)
                    .map_err(|e| format!("Layer {i}, matrix {r},{c}: {e}"))?;
        } else if binding != &Binding::None {
            return Err(format!(
                "Layer {i}, encoder {} has no press switch in the Vial backup.",
                key.default_code
            ));
        }
    }
    for (e, (binding, pair)) in layer.encoders.iter().zip(encoders).enumerate() {
        for (d, (binding, code)) in [&binding.cw, &binding.ccw]
            .into_iter()
            .zip(*pair)
            .enumerate()
        {
            output["encoder_layout"][i][e][d] = edited_code(binding, code, doc)
                .map_err(|error| format!("Layer {i}, encoder {e}: {error}"))?;
        }
    }
    Ok(())
}

fn edited_code(binding: &Binding, original: &Value, doc: &KeymapDoc) -> Result<Value, String> {
    if binding == &binding_from_code(original, &HashMap::new()) {
        return Ok(original.clone());
    }
    codes::encode(binding, doc).map(|code| json!(code))
}

fn validate_backup_metadata(backup: &Value) -> Result<(), String> {
    if backup["version"].as_u64() != Some(1)
        || backup["uid"].as_u64().is_none()
        || !backup.get("encoder_layout").is_some_and(Value::is_array)
        || !backup["layout_options"]
            .as_i64()
            .is_some_and(|n| n == -1 || u32::try_from(n).is_ok())
    {
        return Err("This backup lacks Vial's original device UID or layout settings. Save a new backup in Vial.".into());
    }
    validate_auxiliary_data(backup)
}

fn validate_auxiliary_data(backup: &Value) -> Result<(), String> {
    for (field, valid) in [
        ("tap_dance", valid_tap_dance as fn(&Value) -> bool),
        ("combo", |v| {
            v.as_array()
                .is_some_and(|a| a.len() == 5 && a.iter().all(is_keycode))
        }),
        ("key_override", valid_override),
        ("alt_repeat_key", |v| {
            valid_key_action(v, &["keycode", "alt_keycode"], &["allowed_mods", "options"])
        }),
        ("macro", valid_macro),
    ] {
        let Some(data) = backup.get(field) else {
            continue;
        };
        let entries = data
            .as_array()
            .ok_or_else(|| format!("Invalid Vial {field} data."))?;
        if entries.len() > 256 || !entries.iter().all(valid) {
            let name = field.replace('_', " ");
            return Err(format!(
                "Invalid Vial {name} slots. Save a new backup in Vial."
            ));
        }
    }
    if !backup.get("settings").is_none_or(|settings| {
        settings.as_object().is_some_and(|map| {
            map.iter().all(|(key, value)| {
                key.parse::<u16>().is_ok()
                    && value.as_u64().is_some_and(|n| u32::try_from(n).is_ok())
            })
        })
    }) {
        return Err("Invalid Vial firmware settings. Save a new backup in Vial.".into());
    }
    Ok(())
}

fn valid_key_action(value: &Value, keycodes: &[&str], flags: &[&str]) -> bool {
    keycodes
        .iter()
        .all(|key| value.get(*key).is_some_and(is_keycode))
        && flags.iter().all(|key| {
            value[*key]
                .as_u64()
                .is_some_and(|n| u8::try_from(n).is_ok())
        })
}

fn valid_override(value: &Value) -> bool {
    value["layers"]
        .as_u64()
        .is_some_and(|n| u16::try_from(n).is_ok())
        && valid_key_action(
            value,
            &["trigger", "replacement"],
            &[
                "trigger_mods",
                "negative_mod_mask",
                "suppressed_mods",
                "options",
            ],
        )
}

fn valid_tap_dance(v: &Value) -> bool {
    v.as_array().is_some_and(|a| {
        a.len() == 5
            && a[..4].iter().all(is_keycode)
            && a[4].as_u64().is_some_and(|n| u16::try_from(n).is_ok())
    })
}

fn valid_macro(v: &Value) -> bool {
    v.as_array().is_some_and(|actions| {
        actions.iter().all(|action| {
            let Some(items) = action.as_array() else {
                return false;
            };
            match items.first().and_then(Value::as_str) {
                Some("text") => items.len() == 2 && items[1].is_string(),
                Some("tap" | "down" | "up") => items.len() > 1 && items[1..].iter().all(is_keycode),
                Some("delay") => items.len() == 2 && items[1].as_u64().is_some_and(|n| n <= 65_024),
                _ => false,
            }
        })
    })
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

#[cfg(test)]
mod tests;
