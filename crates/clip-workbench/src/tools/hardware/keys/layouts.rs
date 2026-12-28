use crate::tools::settings::JsonFile;
use little_clip_core::{config::get_user_config_path, process::CommandRequest};
use serde::{Deserialize, Serialize};
use std::{path::Path, time::Duration};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum LayoutId {
    QwertyUs,
    QwertyUk,
    Dvorak,
    Colemak,
    ColemakDh,
    Workman,
    AzertyFr,
    QwertzDe,
    SpanishEs,
    Nordic,
}

pub(super) const ALL_LAYOUTS: &[LayoutId] = &[
    LayoutId::QwertyUs,
    LayoutId::QwertyUk,
    LayoutId::Dvorak,
    LayoutId::Colemak,
    LayoutId::ColemakDh,
    LayoutId::Workman,
    LayoutId::AzertyFr,
    LayoutId::QwertzDe,
    LayoutId::SpanishEs,
    LayoutId::Nordic,
];

impl LayoutId {
    pub fn label(self) -> &'static str {
        match self {
            Self::QwertyUs => "QWERTY (US · ANSI)",
            Self::QwertyUk => "QWERTY (UK · ISO)",
            Self::Dvorak => "Dvorak (US)",
            Self::Colemak => "Colemak",
            Self::ColemakDh => "Colemak-DH",
            Self::Workman => "Workman",
            Self::AzertyFr => "AZERTY (FR · ISO)",
            Self::QwertzDe => "QWERTZ (DE · ISO)",
            Self::SpanishEs => "QWERTY (ES · ISO)",
            Self::Nordic => "QWERTY (Nordic · ISO)",
        }
    }

    pub fn is_iso(self) -> bool {
        matches!(
            self,
            Self::QwertyUk | Self::AzertyFr | Self::QwertzDe | Self::SpanishEs | Self::Nordic
        )
    }

    pub fn caption(self, name: &str) -> &'static str {
        if let Some(ch) = alpha_caption(self, name) {
            return ch;
        }
        common_caption(name)
    }
}

#[cfg(test)]
pub(super) const MAIN_ANSI: &[&str] = &[
    "Escape _:1 F1 F2 F3 F4 _:0.5 F5 F6 F7 F8 _:0.5 F9 F10 F11 F12",
    "Backquote Digit1 Digit2 Digit3 Digit4 Digit5 Digit6 Digit7 Digit8 Digit9 Digit0 Minus Equal Backspace:2",
    "Tab:1.5 KeyQ KeyW KeyE KeyR KeyT KeyY KeyU KeyI KeyO KeyP BracketLeft BracketRight Backslash:1.5",
    "CapsLock:1.75 KeyA KeyS KeyD KeyF KeyG KeyH KeyJ KeyK KeyL Semicolon Quote Enter:2.25",
    "ShiftLeft:2.25 KeyZ KeyX KeyC KeyV KeyB KeyN KeyM Comma Period Slash ShiftRight:2.75",
    "ControlLeft:1.25 SuperLeft:1.25 AltLeft:1.25 Space:6.25 AltRight:1.25 SuperRight:1.25 ContextMenu:1.25 ControlRight:1.25",
];

#[cfg(test)]
pub(super) const MAIN_ISO: &[&str] = &[
    "Escape _:1 F1 F2 F3 F4 _:0.5 F5 F6 F7 F8 _:0.5 F9 F10 F11 F12",
    "Backquote Digit1 Digit2 Digit3 Digit4 Digit5 Digit6 Digit7 Digit8 Digit9 Digit0 Minus Equal Backspace:2",
    "Tab:1.5 KeyQ KeyW KeyE KeyR KeyT KeyY KeyU KeyI KeyO KeyP BracketLeft BracketRight Enter:1.5",
    "CapsLock:1.75 KeyA KeyS KeyD KeyF KeyG KeyH KeyJ KeyK KeyL Semicolon Quote Backslash:1 _:1.25",
    "ShiftLeft:1.25 IntlBackslash:1 KeyZ KeyX KeyC KeyV KeyB KeyN KeyM Comma Period Slash ShiftRight:2.75",
    "ControlLeft:1.25 SuperLeft:1.25 AltLeft:1.25 Space:6.25 AltRight:1.25 SuperRight:1.25 ContextMenu:1.25 ControlRight:1.25",
];

fn common_caption(name: &str) -> &'static str {
    match name {
        "Escape" => "Esc",
        "Tab" => "Tab",
        "Backspace" => "Backspace",
        "CapsLock" => "Caps",
        "Enter" | "NumpadEnter" => "Enter",
        "Space" => "Space",
        "ControlLeft" | "ControlRight" => "Ctrl",
        "AltLeft" | "AltRight" => "Alt",
        "SuperLeft" | "SuperRight" => "Super",
        "ShiftLeft" | "ShiftRight" => "Shift",
        "ContextMenu" => "Menu",
        "ArrowLeft" => "←",
        "ArrowRight" => "→",
        "ArrowUp" => "↑",
        "ArrowDown" => "↓",
        "PrintScreen" => "Prt",
        "ScrollLock" => "Scr",
        "Pause" => "Pause",
        "NumLock" => "Num",
        "PageUp" => "PgUp",
        "PageDown" => "PgDn",
        "Insert" => "Ins",
        "Delete" => "Del",
        "Home" => "Home",
        "End" => "End",
        "F1" => "F1",
        "F2" => "F2",
        "F3" => "F3",
        "F4" => "F4",
        "F5" => "F5",
        "F6" => "F6",
        "F7" => "F7",
        "F8" => "F8",
        "F9" => "F9",
        "F10" => "F10",
        "F11" => "F11",
        "F12" => "F12",
        "Numpad0" => "0",
        "Numpad1" => "1",
        "Numpad2" => "2",
        "Numpad3" => "3",
        "Numpad4" => "4",
        "Numpad5" => "5",
        "Numpad6" => "6",
        "Numpad7" => "7",
        "Numpad8" => "8",
        "Numpad9" => "9",
        "NumpadDivide" => "/",
        "NumpadMultiply" => "×",
        "NumpadSubtract" => "−",
        "NumpadAdd" => "+",
        "NumpadDecimal" => ".",
        _ => "",
    }
}

fn alpha_caption(layout: LayoutId, name: &str) -> Option<&'static str> {
    let us = match name {
        "Backquote" => "`",
        "Digit1" => "1",
        "Digit2" => "2",
        "Digit3" => "3",
        "Digit4" => "4",
        "Digit5" => "5",
        "Digit6" => "6",
        "Digit7" => "7",
        "Digit8" => "8",
        "Digit9" => "9",
        "Digit0" => "0",
        "Minus" => "−",
        "Equal" => "=",
        "KeyQ" => "Q",
        "KeyW" => "W",
        "KeyE" => "E",
        "KeyR" => "R",
        "KeyT" => "T",
        "KeyY" => "Y",
        "KeyU" => "U",
        "KeyI" => "I",
        "KeyO" => "O",
        "KeyP" => "P",
        "BracketLeft" => "[",
        "BracketRight" => "]",
        "Backslash" => "\\",
        "IntlBackslash" => "\\",
        "KeyA" => "A",
        "KeyS" => "S",
        "KeyD" => "D",
        "KeyF" => "F",
        "KeyG" => "G",
        "KeyH" => "H",
        "KeyJ" => "J",
        "KeyK" => "K",
        "KeyL" => "L",
        "Semicolon" => ";",
        "Quote" => "'",
        "KeyZ" => "Z",
        "KeyX" => "X",
        "KeyC" => "C",
        "KeyV" => "V",
        "KeyB" => "B",
        "KeyN" => "N",
        "KeyM" => "M",
        "Comma" => ",",
        "Period" => ".",
        "Slash" => "/",
        _ => return None,
    };
    let mapped = match layout {
        LayoutId::QwertyUs => us,
        LayoutId::QwertyUk => match name {
            "Backquote" => "¬",
            "Quote" => "'",
            "Backslash" => "#",
            "IntlBackslash" => "\\",
            _ => us,
        },
        LayoutId::Dvorak => match name {
            "Minus" => "[",
            "Equal" => "]",
            "KeyQ" => "'",
            "KeyW" => ",",
            "KeyE" => ".",
            "KeyR" => "P",
            "KeyT" => "Y",
            "KeyY" => "F",
            "KeyU" => "G",
            "KeyI" => "C",
            "KeyO" => "R",
            "KeyP" => "L",
            "BracketLeft" => "/",
            "BracketRight" => "=",
            "KeyS" => "O",
            "KeyD" => "E",
            "KeyF" => "U",
            "KeyG" => "I",
            "KeyH" => "D",
            "KeyJ" => "H",
            "KeyK" => "T",
            "KeyL" => "N",
            "Semicolon" => "S",
            "Quote" => "−",
            "KeyZ" => ";",
            "KeyX" => "Q",
            "KeyC" => "J",
            "KeyV" => "K",
            "KeyB" => "X",
            "KeyN" => "B",
            "KeyM" => "M",
            "Comma" => "W",
            "Period" => "V",
            "Slash" => "Z",
            _ => us,
        },
        LayoutId::Colemak => match name {
            "KeyE" => "F",
            "KeyR" => "P",
            "KeyT" => "G",
            "KeyY" => "J",
            "KeyU" => "L",
            "KeyI" => "U",
            "KeyO" => "Y",
            "KeyP" => ";",
            "KeyS" => "R",
            "KeyD" => "S",
            "KeyF" => "T",
            "KeyG" => "D",
            "KeyJ" => "N",
            "KeyK" => "E",
            "KeyL" => "I",
            "Semicolon" => "O",
            "KeyN" => "K",
            _ => us,
        },
        LayoutId::ColemakDh => match name {
            "KeyE" => "F",
            "KeyR" => "P",
            "KeyT" => "B",
            "KeyY" => "J",
            "KeyU" => "L",
            "KeyI" => "U",
            "KeyO" => "Y",
            "KeyP" => ";",
            "KeyS" => "R",
            "KeyD" => "S",
            "KeyF" => "T",
            "KeyH" => "M",
            "KeyJ" => "N",
            "KeyK" => "E",
            "KeyL" => "I",
            "Semicolon" => "O",
            "KeyC" => "C",
            "KeyV" => "D",
            "KeyB" => "V",
            "KeyN" => "K",
            "KeyM" => "H",
            _ => us,
        },
        LayoutId::Workman => match name {
            "KeyW" => "D",
            "KeyE" => "R",
            "KeyR" => "W",
            "KeyT" => "B",
            "KeyY" => "J",
            "KeyU" => "F",
            "KeyI" => "U",
            "KeyO" => "P",
            "KeyP" => ";",
            "KeyD" => "H",
            "KeyF" => "T",
            "KeyH" => "Y",
            "KeyJ" => "N",
            "KeyK" => "E",
            "KeyL" => "O",
            "Semicolon" => "I",
            "KeyC" => "M",
            "KeyV" => "C",
            "KeyB" => "V",
            "KeyN" => "K",
            "KeyM" => "L",
            _ => us,
        },
        LayoutId::AzertyFr => match name {
            "Backquote" => "²",
            "Digit1" => "&",
            "Digit2" => "é",
            "Digit3" => "\"",
            "Digit4" => "'",
            "Digit5" => "(",
            "Digit6" => "−",
            "Digit7" => "è",
            "Digit8" => "_",
            "Digit9" => "ç",
            "Digit0" => "à",
            "Minus" => ")",
            "KeyQ" => "A",
            "KeyW" => "Z",
            "BracketLeft" => "^",
            "BracketRight" => "$",
            "KeyA" => "Q",
            "Semicolon" => "M",
            "Quote" => "ù",
            "Backslash" => "*",
            "IntlBackslash" => "<",
            "KeyZ" => "W",
            "KeyM" => ",",
            "Comma" => ";",
            "Period" => ":",
            "Slash" => "!",
            _ => us,
        },
        LayoutId::QwertzDe => match name {
            "Backquote" => "^",
            "Minus" => "ß",
            "Equal" => "´",
            "KeyY" => "Z",
            "BracketLeft" => "Ü",
            "BracketRight" => "+",
            "Semicolon" => "Ö",
            "Quote" => "Ä",
            "Backslash" => "#",
            "IntlBackslash" => "<",
            "KeyZ" => "Y",
            "Slash" => "−",
            _ => us,
        },
        LayoutId::SpanishEs => match name {
            "Backquote" => "º",
            "Minus" => "'",
            "Equal" => "¡",
            "BracketLeft" => "`",
            "BracketRight" => "+",
            "Semicolon" => "Ñ",
            "Quote" => "´",
            "Backslash" => "Ç",
            "IntlBackslash" => "<",
            "Slash" => "−",
            _ => us,
        },
        LayoutId::Nordic => match name {
            "Backquote" => "§",
            "Minus" => "+",
            "Equal" => "´",
            "BracketLeft" => "Å",
            "BracketRight" => "¨",
            "Semicolon" => "Ö",
            "Quote" => "Ä",
            "Backslash" => "'",
            "IntlBackslash" => "<",
            "Slash" => "−",
            _ => us,
        },
    };
    Some(mapped)
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Prefs {
    #[serde(default)]
    pub manual_layout: Option<LayoutId>,
    #[serde(default)]
    pub manual_board: Option<super::boards::BoardId>,
}

fn prefs_path() -> Result<std::path::PathBuf, String> {
    Ok(get_user_config_path()
        .ok_or("No keyboard settings directory")?
        .with_file_name("keyboard_tester.json"))
}

pub(super) fn load_prefs() -> Result<Prefs, String> {
    let path = prefs_path()?;
    load_prefs_at(&path)
}

pub(super) fn save_prefs(prefs: Prefs) -> Result<(), String> {
    let path = prefs_path()?;
    save_prefs_at(&path, prefs)
}

fn load_prefs_at(path: &Path) -> Result<Prefs, String> {
    let (_, prefs) = JsonFile::read::<Prefs>(path)?;
    Ok(prefs)
}

fn save_prefs_at(path: &Path, prefs: Prefs) -> Result<(), String> {
    let (mut file, _) = JsonFile::snapshot(path)?;
    file.write(&prefs)
}

pub(super) fn parse_layout_hint(layout: &str, variant: &str) -> Option<LayoutId> {
    let l = layout.trim().to_ascii_lowercase();
    let v = variant.trim().to_ascii_lowercase();
    if l.is_empty() {
        return None;
    }
    let combined = format!("{l} {v}");
    if combined.contains("colemak_dh")
        || combined.contains("colemak-dh")
        || combined.contains("colemak dh")
    {
        return Some(LayoutId::ColemakDh);
    }
    if combined.contains("colemak") {
        return Some(LayoutId::Colemak);
    }
    if combined.contains("dvorak") {
        return Some(LayoutId::Dvorak);
    }
    if combined.contains("workman") {
        return Some(LayoutId::Workman);
    }
    if l == "fr" || l.contains("french") || combined.contains("azerty") {
        return Some(LayoutId::AzertyFr);
    }
    if l == "de" || l == "ch" || l == "at" || l.contains("german") || combined.contains("qwertz") {
        return Some(LayoutId::QwertzDe);
    }
    if l == "es" || l.contains("spanish") {
        return Some(LayoutId::SpanishEs);
    }
    if matches!(l.as_str(), "se" | "no" | "dk" | "fi")
        || l.contains("swedish")
        || l.contains("norwegian")
        || l.contains("danish")
        || l.contains("finnish")
    {
        return Some(LayoutId::Nordic);
    }
    if l == "gb" || l == "uk" || l.contains("(uk") || l.contains("british") {
        return Some(LayoutId::QwertyUk);
    }
    if l == "us" || l.contains("english") {
        return Some(LayoutId::QwertyUs);
    }
    None
}

pub(super) fn parse_sway_inputs(json: &str) -> Option<(LayoutId, String)> {
    let val: serde_json::Value = serde_json::from_str(json).ok()?;
    for item in val.as_array()? {
        if item.get("type").and_then(|v| v.as_str()) != Some("keyboard") {
            continue;
        }
        if let Some(name) = item.get("xkb_active_layout_name").and_then(|v| v.as_str())
            && let Some(id) = parse_layout_hint(name, "")
        {
            return Some((id, name.to_owned()));
        }
    }
    None
}

pub(super) fn parse_niri_layouts(json: &str) -> Option<(LayoutId, String)> {
    let val: serde_json::Value = serde_json::from_str(json).ok()?;
    let idx = val.get("current_idx").and_then(|v| v.as_u64())? as usize;
    let names = val.get("names").and_then(|v| v.as_array())?;
    let name = names.get(idx).and_then(|v| v.as_str())?;
    parse_layout_hint(name, "").map(|id| (id, name.to_owned()))
}

pub(super) fn parse_hyprctl_devices(json: &str) -> Option<(LayoutId, String)> {
    let val: serde_json::Value = serde_json::from_str(json).ok()?;
    let keyboards = val.get("keyboards")?.as_array()?;
    let main = |kb: &&serde_json::Value| kb.get("main").and_then(|v| v.as_bool()) == Some(true);
    for kb in keyboards
        .iter()
        .filter(main)
        .chain(keyboards.iter().filter(|kb| !main(kb)))
    {
        if let Some(name) = kb.get("active_keymap").and_then(|v| v.as_str())
            && let Some(id) = parse_layout_hint(name, "")
        {
            return Some((id, name.to_owned()));
        }
    }
    None
}

pub(super) fn parse_setxkbmap(text: &str) -> Option<(LayoutId, String)> {
    let mut layout = "";
    let mut variant = "";
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("layout:") {
            layout = rest.split(',').next().unwrap_or("").trim();
        } else if let Some(rest) = line.strip_prefix("variant:") {
            variant = rest.split(',').next().unwrap_or("").trim();
        }
    }
    let id = parse_layout_hint(layout, variant)?;
    let desc = if variant.is_empty() {
        layout.to_owned()
    } else {
        format!("{layout} ({variant})")
    };
    Some((id, desc))
}

pub(super) fn parse_localectl(text: &str) -> Option<(LayoutId, String)> {
    let mut layout = "";
    let mut variant = "";
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("X11 Layout:") {
            layout = rest.split(',').next().unwrap_or("").trim();
        } else if let Some(rest) = trimmed.strip_prefix("X11 Variant:") {
            variant = rest.split(',').next().unwrap_or("").trim();
        } else if layout.is_empty()
            && let Some(rest) = trimmed.strip_prefix("VC Keymap:")
        {
            layout = rest.trim();
        }
    }
    let id = parse_layout_hint(layout, variant)?;
    let desc = if variant.is_empty() {
        layout.to_owned()
    } else {
        format!("{layout} ({variant})")
    };
    Some((id, desc))
}

fn run_cmd(program: &str, args: &[&str]) -> Option<String> {
    let out = CommandRequest::new(program)
        .args(args)
        .timeout(Duration::from_millis(1200))
        .max_output_bytes(128 * 1024)
        .discard_stderr()
        .run()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

pub(super) fn detect_system_layout() -> Option<(LayoutId, String)> {
    type Parse = fn(&str) -> Option<(LayoutId, String)>;
    let sources: &[(&str, &str, &[&str], Parse)] = &[
        (
            "SCROLLSOCK",
            "scrollmsg",
            &["-t", "get_inputs"],
            parse_sway_inputs,
        ),
        (
            "SWAYSOCK",
            "swaymsg",
            &["-t", "get_inputs"],
            parse_sway_inputs,
        ),
        (
            "NIRI_SOCKET",
            "niri",
            &["msg", "--json", "keyboard-layouts"],
            parse_niri_layouts,
        ),
        (
            "HYPRLAND_INSTANCE_SIGNATURE",
            "hyprctl",
            &["devices", "-j"],
            parse_hyprctl_devices,
        ),
        ("DISPLAY", "setxkbmap", &["-query"], parse_setxkbmap),
    ];
    for &(env, program, args, parse) in sources {
        if std::env::var_os(env).is_some()
            && let Some(hit) = run_cmd(program, args).as_deref().and_then(parse)
        {
            return Some(hit);
        }
    }
    if let Ok(layout) = std::env::var("XKB_DEFAULT_LAYOUT") {
        let variant = std::env::var("XKB_DEFAULT_VARIANT").unwrap_or_default();
        if let Some(id) = parse_layout_hint(layout.split(',').next()?, variant.split(',').next()?) {
            return Some((id, id.label().to_owned()));
        }
    }
    run_cmd("localectl", &["status"])
        .as_deref()
        .and_then(parse_localectl)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row_width(row: &str) -> f32 {
        row.split_ascii_whitespace()
            .map(|c| {
                c.split_once(':')
                    .map_or(1., |(_, n)| n.parse::<f32>().unwrap())
            })
            .sum()
    }

    #[test]
    fn ansi_and_iso_rows_match_15u_width() {
        for rows in [MAIN_ANSI, MAIN_ISO] {
            assert_eq!(rows.len(), 6);
            for row in rows {
                assert!(
                    (row_width(row) - 15.0).abs() < 1e-4,
                    "row width mismatch in `{row}`"
                );
            }
        }
        assert!(MAIN_ISO[4].contains("IntlBackslash"));
    }

    #[test]
    fn parses_compositor_outputs_and_variants() {
        assert_eq!(
            parse_layout_hint("English (Dvorak)", ""),
            Some(LayoutId::Dvorak)
        );
        assert_eq!(
            parse_layout_hint("us", "colemak_dh"),
            Some(LayoutId::ColemakDh)
        );
        assert_eq!(parse_layout_hint("German", ""), Some(LayoutId::QwertzDe));
        assert_eq!(parse_hyprctl_devices(r#"{"keyboards":[{"active_keymap":"English (US)"},{"active_keymap":"German","main":true}]}"#).unwrap().0,LayoutId::QwertzDe);
        assert_eq!(
            parse_sway_inputs(r#"[{"type":"keyboard","xkb_active_layout_name":"French"}]"#),
            Some((LayoutId::AzertyFr, "French".to_owned()))
        );
        assert_eq!(
            parse_niri_layouts(r#"{"names":["English (US)","English (Colemak)"],"current_idx":1}"#),
            Some((LayoutId::Colemak, "English (Colemak)".to_owned()))
        );
        assert_eq!(
            parse_setxkbmap("rules: evdev\nmodel: pc105\nlayout: us,de\nvariant: workman,\n"),
            Some((LayoutId::Workman, "us (workman)".to_owned()))
        );
        assert_eq!(
            parse_localectl("System Locale: LANG=en_US.UTF-8\nX11 Layout: es\nX11 Model: pc105\n"),
            Some((LayoutId::SpanishEs, "es".to_owned()))
        );
    }

    #[test]
    fn layout_captions_remap_physical_keys() {
        let home = ["KeyH", "KeyJ", "KeyK", "KeyL", "Semicolon", "Quote"]
            .map(|key| LayoutId::ColemakDh.caption(key));
        assert_eq!(home, ["M", "N", "E", "I", "O", "'"]);
        assert_eq!(LayoutId::Dvorak.caption("KeyS"), "O");
        assert_eq!(LayoutId::Colemak.caption("Semicolon"), "O");
        assert_eq!(LayoutId::QwertzDe.caption("KeyY"), "Z");
        assert_eq!(LayoutId::AzertyFr.caption("KeyQ"), "A");
        assert_eq!(LayoutId::QwertyUs.caption("KeyQ"), "Q");
    }

    #[test]
    fn prefs_roundtrip_via_json_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("keyboard_tester.json");
        assert_eq!(load_prefs_at(&path).unwrap().manual_layout, None);
        std::fs::write(&path, b"broken").unwrap();
        assert!(load_prefs_at(&path).is_err());
        save_prefs_at(
            &path,
            Prefs {
                manual_layout: Some(LayoutId::ColemakDh),
                manual_board: Some(super::super::boards::BoardId::Corne42),
            },
        )
        .unwrap();
        let loaded = load_prefs_at(&path).unwrap();
        assert_eq!(loaded.manual_layout, Some(LayoutId::ColemakDh));
        assert_eq!(
            loaded.manual_board,
            Some(super::super::boards::BoardId::Corne42)
        );
        save_prefs_at(
            &path,
            Prefs {
                manual_layout: None,
                manual_board: None,
            },
        )
        .unwrap();
        assert_eq!(load_prefs_at(&path).unwrap().manual_layout, None);
        assert_eq!(load_prefs_at(&path).unwrap().manual_board, None);
    }
}
