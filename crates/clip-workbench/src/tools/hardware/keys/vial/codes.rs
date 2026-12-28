use super::{Binding, KeymapDoc};
use crate::tools::hardware::keys::keymap::normalize_qmk_alias;

/// Vial versions 5 and 6 share these symbolic keycodes. Keep the list
/// limited to codes also exposed by the workbench's keycode picker.
fn keyboard_code(code: &str) -> Option<&str> {
    let code = match normalize_qmk_alias(code) {
        "KC_NUM" => "KC_NUMLOCK",
        "KC_SCRL" => "KC_SCROLLLOCK",
        other => other,
    };
    const KEYCODES: &str = concat!(
        "BL_TOGG KC_0 KC_1 KC_2 KC_3 KC_4 KC_5 KC_6 KC_7 KC_8 KC_9 KC_A KC_AGIN KC_AMPR KC_APP ",
        "KC_ASTR KC_AT KC_B KC_BRID KC_BRIU KC_BSLS KC_BSPC KC_C KC_CAPS KC_CIRC KC_COLN KC_COMM ",
        "KC_COPY KC_CUT KC_D KC_DEL KC_DLR KC_DOT KC_DOWN KC_DQUO KC_E KC_END KC_ENT KC_EQL KC_ESC ",
        "KC_EXLM KC_F KC_F1 KC_F10 KC_F11 KC_F12 KC_F13 KC_F14 KC_F15 KC_F16 KC_F17 KC_F18 KC_F19 ",
        "KC_F2 KC_F20 KC_F21 KC_F22 KC_F23 KC_F24 KC_F3 KC_F4 KC_F5 KC_F6 KC_F7 KC_F8 KC_F9 ",
        "KC_FIND KC_G KC_GRV KC_GT KC_H KC_HASH KC_HOME KC_I KC_INS KC_J KC_K KC_L KC_LALT KC_LBRC ",
        "KC_LCBR KC_LCTL KC_LEFT KC_LGUI KC_LPRN KC_LSFT KC_LT KC_M KC_MINS KC_MNXT KC_MPLY ",
        "KC_MPRV KC_MSTP KC_MUTE KC_N KC_NO KC_NUBS KC_NUMLOCK KC_O KC_P KC_P0 KC_P1 KC_P2 KC_P3 ",
        "KC_P4 KC_P5 KC_P6 KC_P7 KC_P8 KC_P9 KC_PAST KC_PAUS KC_PCMM KC_PDOT KC_PENT KC_PEQL ",
        "KC_PERC KC_PGDN KC_PGUP KC_PIPE KC_PLUS KC_PMNS KC_PPLS KC_PSCR KC_PSLS KC_PSTE KC_Q ",
        "KC_QUES KC_QUOT KC_R KC_RALT KC_RBRC KC_RCBR KC_RCTL KC_RGHT KC_RGUI KC_RPRN KC_RSFT KC_S ",
        "KC_SCLN KC_SCROLLLOCK KC_SLSH KC_SPC KC_T KC_TAB KC_TILD KC_TRNS KC_U KC_UNDO KC_UNDS ",
        "KC_UP KC_V KC_VOLD KC_VOLU KC_W KC_WBAK KC_WFWD KC_X KC_Y KC_Z RGB_HUD RGB_HUI RGB_MOD ",
        "RGB_RMOD RGB_SAD RGB_SAI RGB_TOG RGB_VAD RGB_VAI ",
    );
    KEYCODES
        .split_ascii_whitespace()
        .any(|key| key == code)
        .then_some(code)
}

fn tap_keycode(code: &str) -> Option<&str> {
    let code = keyboard_code(code)?;
    // Layer-tap and mod-tap keep only the low eight bits. Shifted aliases
    // and lighting commands include data outside those bits.
    const SHIFTED: &str = "KC_AMPR KC_ASTR KC_AT KC_CIRC KC_COLN KC_DLR KC_DQUO KC_EXLM KC_GT KC_HASH KC_LCBR KC_LPRN KC_LT KC_PERC KC_PIPE KC_PLUS KC_QUES KC_RCBR KC_RPRN KC_TILD KC_UNDS";
    (code.starts_with("KC_")
        && !SHIFTED
            .split_ascii_whitespace()
            .any(|shifted| shifted == code))
    .then_some(code)
}

fn modifier(name: &str) -> Option<u8> {
    Some(match name {
        "LCTL" => 0x01,
        "LSFT" => 0x02,
        "LALT" => 0x04,
        "LGUI" => 0x08,
        "RCTL" => 0x11,
        "RSFT" => 0x12,
        "RALT" => 0x14,
        "RGUI" => 0x18,
        "LCS" => 0x03,
        "LCA" => 0x05,
        "LSA" => 0x06,
        "LSG" => 0x0a,
        "LCG" => 0x09,
        "LAG" => 0x0c,
        "MEH" => 0x07,
        "HYPR" => 0x0f,
        _ => return None,
    })
}

pub(super) fn encode(binding: &Binding, doc: &KeymapDoc) -> Result<String, String> {
    encode_supported(binding, doc).ok_or_else(|| {
        format!(
            "Vial cannot safely encode {} on this device.",
            binding.to_qmk()
        )
    })
}

fn encode_supported(binding: &Binding, doc: &KeymapDoc) -> Option<String> {
    use Binding::*;
    Some(match binding {
        None | Trans => binding.to_qmk(),
        Key(key) => keyboard_code(key)?.into(),
        ModTap {
            modifier: m,
            tap,
            behavior: Option::None,
        } => {
            format!("MT({}, {})", modifier(m)?, tap_keycode(tap)?)
        }
        StickyMod(m) => format!("OSM({})", modifier(m)?),
        Modified { modifier: m, key } => {
            modifier(m)?;
            let op = if m == "LCS" { "C_S" } else { m };
            format!("{op}({})", tap_keycode(key)?)
        }
        Macro(name) => device_slot(name, "M", "macro", doc).map(|slot| format!("M{slot}"))?,
        TapDance(name) => {
            let name = name.strip_prefix("TD").unwrap_or(name);
            let slot = device_slot(name, "", "tap_dance", doc)?;
            format!("TD({slot})")
        }
        Raw { qmk, .. } => {
            u16::from_str_radix(qmk.strip_prefix("0x")?, 16).ok()?;
            qmk.clone()
        }
        _ => encode_layer(binding, doc.layers.len())?,
    })
}

fn encode_layer(binding: &Binding, capacity: usize) -> Option<String> {
    use Binding::*;
    let layer_valid = |layer: u8| usize::from(layer) < capacity;
    Some(match binding {
        MomentaryLayer(layer)
        | ToggleLayer(layer)
        | ToLayer(layer)
        | StickyLayer(layer)
        | TapToggleLayer(layer)
        | DefaultLayer(layer)
            if layer_valid(*layer) =>
        {
            binding.to_qmk()
        }
        LayerTap {
            layer,
            tap,
            behavior: Option::None,
        } if *layer < 16 && layer_valid(*layer) => {
            format!("LT({layer}, {})", tap_keycode(tap)?)
        }
        LayerMod { layer, modifier: m } if *layer < 16 && layer_valid(*layer) => {
            format!("LM({layer}, {})", modifier(m)?)
        }
        _ => return Option::None,
    })
}

fn device_slot(name: &str, prefix: &str, table: &str, doc: &KeymapDoc) -> Option<u8> {
    let slot = name.strip_prefix(prefix)?.parse::<u8>().ok()?;
    let slots = doc.vial.as_ref()?.backup[table].as_array()?;
    slots
        .get(usize::from(slot))
        .and_then(|entry| (!entry.is_null()).then_some(slot))
}

pub(super) fn parse_numeric_modifier(code: &str) -> Option<Binding> {
    let (op, args) = code.strip_suffix(')')?.split_once('(')?;
    let (first, second) = args.split_once(',').unwrap_or((args, ""));
    let mod_mask = match op {
        "LM" => second.trim(),
        "MT" | "OSM" => first.trim(),
        _ => return None,
    }
    .parse::<u8>()
    .ok()?;
    let name = [
        "LCTL", "LSFT", "LALT", "LGUI", "RCTL", "RSFT", "RALT", "RGUI", "LCS", "LCA", "LSA", "LSG",
        "LCG", "LAG", "MEH", "HYPR",
    ]
    .into_iter()
    .find(|name| modifier(name) == Some(mod_mask))?
    .to_owned();
    Some(match op {
        "LM" => Binding::LayerMod {
            layer: first.trim().parse().ok()?,
            modifier: name,
        },
        "MT" => Binding::mod_tap(name, normalize_qmk_alias(second)),
        "OSM" => Binding::StickyMod(name),
        _ => return None,
    })
}
