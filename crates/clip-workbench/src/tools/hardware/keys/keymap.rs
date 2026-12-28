//! Unified keymap intermediate representation, bidirectional QMK/ZMK/OS keycode
//! mapping, undo/redo history, and legend resolution.
use super::{
    boards::{BoardDef, KeyGeom},
    layouts::LayoutId,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

mod layer_edits;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::tools::hardware::keys) enum Dialect {
    #[default]
    Qmk,
    Zmk,
    Tester,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::tools::hardware::keys) enum KeyCategory {
    Alpha,
    Numbers,
    Symbols,
    Modifiers,
    Navigation,
    Editing,
    Function,
    Numpad,
    Media,
    Mouse,
    System,
}

impl KeyCategory {
    pub const ALL: &[Self] = &[
        Self::Alpha,
        Self::Numbers,
        Self::Symbols,
        Self::Modifiers,
        Self::Navigation,
        Self::Editing,
        Self::Function,
        Self::Numpad,
        Self::Media,
        Self::Mouse,
        Self::System,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Alpha => "Alpha",
            Self::Numbers => "Num",
            Self::Symbols => "Sym",
            Self::Modifiers => "Mod",
            Self::Navigation => "Nav",
            Self::Editing => "Edit",
            Self::Function => "Fn",
            Self::Numpad => "Pad",
            Self::Media => "Media",
            Self::Mouse => "Mouse",
            Self::System => "Sys",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(in crate::tools::hardware::keys) struct KeycodeSpec {
    pub qmk: &'static str,
    pub zmk: &'static str,
    pub os_code: &'static str,
    pub short_label: &'static str,
    pub category: KeyCategory,
}

pub(in crate::tools::hardware::keys) const MODIFIERS: &[(&str, &str, &str, &str)] = &[
    // (qmk_mod_token, qmk_modtap_prefix, zmk_mod, short_label)
    ("LCTL", "MOD_LCTL", "LCTRL", "Ctrl"),
    ("LSFT", "MOD_LSFT", "LSHIFT", "Shift"),
    ("LALT", "MOD_LALT", "LALT", "Alt"),
    ("LGUI", "MOD_LGUI", "LGUI", "Gui"),
    ("RCTL", "MOD_RCTL", "RCTRL", "RCtl"),
    ("RSFT", "MOD_RSFT", "RSHIFT", "RSft"),
    ("RALT", "MOD_RALT", "RALT", "RAlt"),
    ("RGUI", "MOD_RGUI", "RGUI", "RGui"),
    ("LCS", "MOD_LCTL | MOD_LSFT", "LC(LSHIFT)", "C+S"),
    ("LCA", "MOD_LCTL | MOD_LALT", "LC(LALT)", "C+A"),
    ("LSA", "MOD_LSFT | MOD_LALT", "LS(LALT)", "S+A"),
    ("LSG", "MOD_LSFT | MOD_LGUI", "LS(LGUI)", "S+G"),
    ("LCG", "MOD_LCTL | MOD_LGUI", "LC(LGUI)", "C+G"),
    ("LAG", "MOD_LALT | MOD_LGUI", "LA(LGUI)", "A+G"),
    ("MEH", "MOD_MEH", "LC(LS(LALT))", "Meh"),
    ("HYPR", "MOD_HYPR", "LC(LS(LA(LGUI)))", "Hypr"),
];

pub(in crate::tools::hardware::keys) fn mod_os_codes(modifier: &str) -> &'static [&'static str] {
    match modifier.to_ascii_uppercase().as_str() {
        "LCTL" | "LCTRL" => &["ControlLeft"],
        "LSFT" | "LSHIFT" => &["ShiftLeft"],
        "LALT" => &["AltLeft"],
        "LGUI" => &["SuperLeft"],
        "RCTL" | "RCTRL" => &["ControlRight"],
        "RSFT" | "RSHIFT" => &["ShiftRight"],
        "RALT" => &["AltRight"],
        "RGUI" => &["SuperRight"],
        "LCS" => &["ControlLeft", "ShiftLeft"],
        "LCA" => &["ControlLeft", "AltLeft"],
        "LSA" => &["ShiftLeft", "AltLeft"],
        "LSG" => &["ShiftLeft", "SuperLeft"],
        "LCG" => &["ControlLeft", "SuperLeft"],
        "LAG" => &["AltLeft", "SuperLeft"],
        "MEH" => &["ControlLeft", "ShiftLeft", "AltLeft"],
        "HYPR" => &["ControlLeft", "ShiftLeft", "AltLeft", "SuperLeft"],
        _ => &[],
    }
}

pub(in crate::tools::hardware::keys) const KEYCODES: &[KeycodeSpec] = &[
    // Alpha
    KeycodeSpec {
        qmk: "KC_A",
        zmk: "A",
        os_code: "KeyA",
        short_label: "A",
        category: KeyCategory::Alpha,
    },
    KeycodeSpec {
        qmk: "KC_B",
        zmk: "B",
        os_code: "KeyB",
        short_label: "B",
        category: KeyCategory::Alpha,
    },
    KeycodeSpec {
        qmk: "KC_C",
        zmk: "C",
        os_code: "KeyC",
        short_label: "C",
        category: KeyCategory::Alpha,
    },
    KeycodeSpec {
        qmk: "KC_D",
        zmk: "D",
        os_code: "KeyD",
        short_label: "D",
        category: KeyCategory::Alpha,
    },
    KeycodeSpec {
        qmk: "KC_E",
        zmk: "E",
        os_code: "KeyE",
        short_label: "E",
        category: KeyCategory::Alpha,
    },
    KeycodeSpec {
        qmk: "KC_F",
        zmk: "F",
        os_code: "KeyF",
        short_label: "F",
        category: KeyCategory::Alpha,
    },
    KeycodeSpec {
        qmk: "KC_G",
        zmk: "G",
        os_code: "KeyG",
        short_label: "G",
        category: KeyCategory::Alpha,
    },
    KeycodeSpec {
        qmk: "KC_H",
        zmk: "H",
        os_code: "KeyH",
        short_label: "H",
        category: KeyCategory::Alpha,
    },
    KeycodeSpec {
        qmk: "KC_I",
        zmk: "I",
        os_code: "KeyI",
        short_label: "I",
        category: KeyCategory::Alpha,
    },
    KeycodeSpec {
        qmk: "KC_J",
        zmk: "J",
        os_code: "KeyJ",
        short_label: "J",
        category: KeyCategory::Alpha,
    },
    KeycodeSpec {
        qmk: "KC_K",
        zmk: "K",
        os_code: "KeyK",
        short_label: "K",
        category: KeyCategory::Alpha,
    },
    KeycodeSpec {
        qmk: "KC_L",
        zmk: "L",
        os_code: "KeyL",
        short_label: "L",
        category: KeyCategory::Alpha,
    },
    KeycodeSpec {
        qmk: "KC_M",
        zmk: "M",
        os_code: "KeyM",
        short_label: "M",
        category: KeyCategory::Alpha,
    },
    KeycodeSpec {
        qmk: "KC_N",
        zmk: "N",
        os_code: "KeyN",
        short_label: "N",
        category: KeyCategory::Alpha,
    },
    KeycodeSpec {
        qmk: "KC_O",
        zmk: "O",
        os_code: "KeyO",
        short_label: "O",
        category: KeyCategory::Alpha,
    },
    KeycodeSpec {
        qmk: "KC_P",
        zmk: "P",
        os_code: "KeyP",
        short_label: "P",
        category: KeyCategory::Alpha,
    },
    KeycodeSpec {
        qmk: "KC_Q",
        zmk: "Q",
        os_code: "KeyQ",
        short_label: "Q",
        category: KeyCategory::Alpha,
    },
    KeycodeSpec {
        qmk: "KC_R",
        zmk: "R",
        os_code: "KeyR",
        short_label: "R",
        category: KeyCategory::Alpha,
    },
    KeycodeSpec {
        qmk: "KC_S",
        zmk: "S",
        os_code: "KeyS",
        short_label: "S",
        category: KeyCategory::Alpha,
    },
    KeycodeSpec {
        qmk: "KC_T",
        zmk: "T",
        os_code: "KeyT",
        short_label: "T",
        category: KeyCategory::Alpha,
    },
    KeycodeSpec {
        qmk: "KC_U",
        zmk: "U",
        os_code: "KeyU",
        short_label: "U",
        category: KeyCategory::Alpha,
    },
    KeycodeSpec {
        qmk: "KC_V",
        zmk: "V",
        os_code: "KeyV",
        short_label: "V",
        category: KeyCategory::Alpha,
    },
    KeycodeSpec {
        qmk: "KC_W",
        zmk: "W",
        os_code: "KeyW",
        short_label: "W",
        category: KeyCategory::Alpha,
    },
    KeycodeSpec {
        qmk: "KC_X",
        zmk: "X",
        os_code: "KeyX",
        short_label: "X",
        category: KeyCategory::Alpha,
    },
    KeycodeSpec {
        qmk: "KC_Y",
        zmk: "Y",
        os_code: "KeyY",
        short_label: "Y",
        category: KeyCategory::Alpha,
    },
    KeycodeSpec {
        qmk: "KC_Z",
        zmk: "Z",
        os_code: "KeyZ",
        short_label: "Z",
        category: KeyCategory::Alpha,
    },
    // Numbers
    KeycodeSpec {
        qmk: "KC_1",
        zmk: "N1",
        os_code: "Digit1",
        short_label: "1",
        category: KeyCategory::Numbers,
    },
    KeycodeSpec {
        qmk: "KC_2",
        zmk: "N2",
        os_code: "Digit2",
        short_label: "2",
        category: KeyCategory::Numbers,
    },
    KeycodeSpec {
        qmk: "KC_3",
        zmk: "N3",
        os_code: "Digit3",
        short_label: "3",
        category: KeyCategory::Numbers,
    },
    KeycodeSpec {
        qmk: "KC_4",
        zmk: "N4",
        os_code: "Digit4",
        short_label: "4",
        category: KeyCategory::Numbers,
    },
    KeycodeSpec {
        qmk: "KC_5",
        zmk: "N5",
        os_code: "Digit5",
        short_label: "5",
        category: KeyCategory::Numbers,
    },
    KeycodeSpec {
        qmk: "KC_6",
        zmk: "N6",
        os_code: "Digit6",
        short_label: "6",
        category: KeyCategory::Numbers,
    },
    KeycodeSpec {
        qmk: "KC_7",
        zmk: "N7",
        os_code: "Digit7",
        short_label: "7",
        category: KeyCategory::Numbers,
    },
    KeycodeSpec {
        qmk: "KC_8",
        zmk: "N8",
        os_code: "Digit8",
        short_label: "8",
        category: KeyCategory::Numbers,
    },
    KeycodeSpec {
        qmk: "KC_9",
        zmk: "N9",
        os_code: "Digit9",
        short_label: "9",
        category: KeyCategory::Numbers,
    },
    KeycodeSpec {
        qmk: "KC_0",
        zmk: "N0",
        os_code: "Digit0",
        short_label: "0",
        category: KeyCategory::Numbers,
    },
    // Unshifted Symbols
    KeycodeSpec {
        qmk: "KC_GRV",
        zmk: "GRAVE",
        os_code: "Backquote",
        short_label: "`",
        category: KeyCategory::Symbols,
    },
    KeycodeSpec {
        qmk: "KC_MINS",
        zmk: "MINUS",
        os_code: "Minus",
        short_label: "−",
        category: KeyCategory::Symbols,
    },
    KeycodeSpec {
        qmk: "KC_EQL",
        zmk: "EQUAL",
        os_code: "Equal",
        short_label: "=",
        category: KeyCategory::Symbols,
    },
    KeycodeSpec {
        qmk: "KC_LBRC",
        zmk: "LBKT",
        os_code: "BracketLeft",
        short_label: "[",
        category: KeyCategory::Symbols,
    },
    KeycodeSpec {
        qmk: "KC_RBRC",
        zmk: "RBKT",
        os_code: "BracketRight",
        short_label: "]",
        category: KeyCategory::Symbols,
    },
    KeycodeSpec {
        qmk: "KC_BSLS",
        zmk: "BSLH",
        os_code: "Backslash",
        short_label: "\\",
        category: KeyCategory::Symbols,
    },
    KeycodeSpec {
        qmk: "KC_NUBS",
        zmk: "NON_US_BSLH",
        os_code: "IntlBackslash",
        short_label: "\\",
        category: KeyCategory::Symbols,
    },
    KeycodeSpec {
        qmk: "KC_SCLN",
        zmk: "SEMI",
        os_code: "Semicolon",
        short_label: ";",
        category: KeyCategory::Symbols,
    },
    KeycodeSpec {
        qmk: "KC_QUOT",
        zmk: "SQT",
        os_code: "Quote",
        short_label: "'",
        category: KeyCategory::Symbols,
    },
    KeycodeSpec {
        qmk: "KC_COMM",
        zmk: "COMMA",
        os_code: "Comma",
        short_label: ",",
        category: KeyCategory::Symbols,
    },
    KeycodeSpec {
        qmk: "KC_DOT",
        zmk: "DOT",
        os_code: "Period",
        short_label: ".",
        category: KeyCategory::Symbols,
    },
    KeycodeSpec {
        qmk: "KC_SLSH",
        zmk: "FSLH",
        os_code: "Slash",
        short_label: "/",
        category: KeyCategory::Symbols,
    },
    // Shifted Symbols
    KeycodeSpec {
        qmk: "KC_TILD",
        zmk: "TILDE",
        os_code: "Backquote",
        short_label: "~",
        category: KeyCategory::Symbols,
    },
    KeycodeSpec {
        qmk: "KC_EXLM",
        zmk: "EXCL",
        os_code: "Digit1",
        short_label: "!",
        category: KeyCategory::Symbols,
    },
    KeycodeSpec {
        qmk: "KC_AT",
        zmk: "AT",
        os_code: "Digit2",
        short_label: "@",
        category: KeyCategory::Symbols,
    },
    KeycodeSpec {
        qmk: "KC_HASH",
        zmk: "HASH",
        os_code: "Digit3",
        short_label: "#",
        category: KeyCategory::Symbols,
    },
    KeycodeSpec {
        qmk: "KC_DLR",
        zmk: "DLLR",
        os_code: "Digit4",
        short_label: "$",
        category: KeyCategory::Symbols,
    },
    KeycodeSpec {
        qmk: "KC_PERC",
        zmk: "PRCNT",
        os_code: "Digit5",
        short_label: "%",
        category: KeyCategory::Symbols,
    },
    KeycodeSpec {
        qmk: "KC_CIRC",
        zmk: "CARET",
        os_code: "Digit6",
        short_label: "^",
        category: KeyCategory::Symbols,
    },
    KeycodeSpec {
        qmk: "KC_AMPR",
        zmk: "AMPS",
        os_code: "Digit7",
        short_label: "&",
        category: KeyCategory::Symbols,
    },
    KeycodeSpec {
        qmk: "KC_ASTR",
        zmk: "ASTRK",
        os_code: "Digit8",
        short_label: "*",
        category: KeyCategory::Symbols,
    },
    KeycodeSpec {
        qmk: "KC_LPRN",
        zmk: "LPAR",
        os_code: "Digit9",
        short_label: "(",
        category: KeyCategory::Symbols,
    },
    KeycodeSpec {
        qmk: "KC_RPRN",
        zmk: "RPAR",
        os_code: "Digit0",
        short_label: ")",
        category: KeyCategory::Symbols,
    },
    KeycodeSpec {
        qmk: "KC_UNDS",
        zmk: "UNDER",
        os_code: "Minus",
        short_label: "_",
        category: KeyCategory::Symbols,
    },
    KeycodeSpec {
        qmk: "KC_PLUS",
        zmk: "PLUS",
        os_code: "Equal",
        short_label: "+",
        category: KeyCategory::Symbols,
    },
    KeycodeSpec {
        qmk: "KC_LCBR",
        zmk: "LBRC",
        os_code: "BracketLeft",
        short_label: "{",
        category: KeyCategory::Symbols,
    },
    KeycodeSpec {
        qmk: "KC_RCBR",
        zmk: "RBRC",
        os_code: "BracketRight",
        short_label: "}",
        category: KeyCategory::Symbols,
    },
    KeycodeSpec {
        qmk: "KC_PIPE",
        zmk: "PIPE",
        os_code: "Backslash",
        short_label: "|",
        category: KeyCategory::Symbols,
    },
    KeycodeSpec {
        qmk: "KC_COLN",
        zmk: "COLON",
        os_code: "Semicolon",
        short_label: ":",
        category: KeyCategory::Symbols,
    },
    KeycodeSpec {
        qmk: "KC_DQUO",
        zmk: "DQT",
        os_code: "Quote",
        short_label: "\"",
        category: KeyCategory::Symbols,
    },
    KeycodeSpec {
        qmk: "KC_LT",
        zmk: "LT",
        os_code: "Comma",
        short_label: "<",
        category: KeyCategory::Symbols,
    },
    KeycodeSpec {
        qmk: "KC_GT",
        zmk: "GT",
        os_code: "Period",
        short_label: ">",
        category: KeyCategory::Symbols,
    },
    KeycodeSpec {
        qmk: "KC_QUES",
        zmk: "QMARK",
        os_code: "Slash",
        short_label: "?",
        category: KeyCategory::Symbols,
    },
    // Modifiers
    KeycodeSpec {
        qmk: "KC_LSFT",
        zmk: "LSHIFT",
        os_code: "ShiftLeft",
        short_label: "Shift",
        category: KeyCategory::Modifiers,
    },
    KeycodeSpec {
        qmk: "KC_RSFT",
        zmk: "RSHIFT",
        os_code: "ShiftRight",
        short_label: "Shift",
        category: KeyCategory::Modifiers,
    },
    KeycodeSpec {
        qmk: "KC_LCTL",
        zmk: "LCTRL",
        os_code: "ControlLeft",
        short_label: "Ctrl",
        category: KeyCategory::Modifiers,
    },
    KeycodeSpec {
        qmk: "KC_RCTL",
        zmk: "RCTRL",
        os_code: "ControlRight",
        short_label: "Ctrl",
        category: KeyCategory::Modifiers,
    },
    KeycodeSpec {
        qmk: "KC_LALT",
        zmk: "LALT",
        os_code: "AltLeft",
        short_label: "Alt",
        category: KeyCategory::Modifiers,
    },
    KeycodeSpec {
        qmk: "KC_RALT",
        zmk: "RALT",
        os_code: "AltRight",
        short_label: "Alt",
        category: KeyCategory::Modifiers,
    },
    KeycodeSpec {
        qmk: "KC_LGUI",
        zmk: "LGUI",
        os_code: "SuperLeft",
        short_label: "Super",
        category: KeyCategory::Modifiers,
    },
    KeycodeSpec {
        qmk: "KC_RGUI",
        zmk: "RGUI",
        os_code: "SuperRight",
        short_label: "Super",
        category: KeyCategory::Modifiers,
    },
    KeycodeSpec {
        qmk: "KC_APP",
        zmk: "K_APP",
        os_code: "ContextMenu",
        short_label: "Menu",
        category: KeyCategory::Modifiers,
    },
    KeycodeSpec {
        qmk: "KC_CAPS",
        zmk: "CAPS",
        os_code: "CapsLock",
        short_label: "Caps",
        category: KeyCategory::Modifiers,
    },
    // Editing & Basic
    KeycodeSpec {
        qmk: "KC_ESC",
        zmk: "ESC",
        os_code: "Escape",
        short_label: "Esc",
        category: KeyCategory::Editing,
    },
    KeycodeSpec {
        qmk: "KC_TAB",
        zmk: "TAB",
        os_code: "Tab",
        short_label: "Tab",
        category: KeyCategory::Editing,
    },
    KeycodeSpec {
        qmk: "KC_SPC",
        zmk: "SPACE",
        os_code: "Space",
        short_label: "Space",
        category: KeyCategory::Editing,
    },
    KeycodeSpec {
        qmk: "KC_ENT",
        zmk: "RET",
        os_code: "Enter",
        short_label: "Enter",
        category: KeyCategory::Editing,
    },
    KeycodeSpec {
        qmk: "KC_BSPC",
        zmk: "BSPC",
        os_code: "Backspace",
        short_label: "Backspace",
        category: KeyCategory::Editing,
    },
    KeycodeSpec {
        qmk: "KC_DEL",
        zmk: "DEL",
        os_code: "Delete",
        short_label: "Del",
        category: KeyCategory::Editing,
    },
    KeycodeSpec {
        qmk: "KC_INS",
        zmk: "INS",
        os_code: "Insert",
        short_label: "Ins",
        category: KeyCategory::Editing,
    },
    KeycodeSpec {
        qmk: "KC_UNDO",
        zmk: "K_UNDO",
        os_code: "Undo",
        short_label: "Undo",
        category: KeyCategory::Editing,
    },
    KeycodeSpec {
        qmk: "KC_CUT",
        zmk: "K_CUT",
        os_code: "Cut",
        short_label: "Cut",
        category: KeyCategory::Editing,
    },
    KeycodeSpec {
        qmk: "KC_COPY",
        zmk: "K_COPY",
        os_code: "Copy",
        short_label: "Copy",
        category: KeyCategory::Editing,
    },
    KeycodeSpec {
        qmk: "KC_PSTE",
        zmk: "K_PASTE",
        os_code: "Paste",
        short_label: "Paste",
        category: KeyCategory::Editing,
    },
    KeycodeSpec {
        qmk: "KC_AGIN",
        zmk: "K_AGAIN",
        os_code: "Again",
        short_label: "Again",
        category: KeyCategory::Editing,
    },
    KeycodeSpec {
        qmk: "KC_FIND",
        zmk: "K_FIND",
        os_code: "Find",
        short_label: "Find",
        category: KeyCategory::Editing,
    },
    // Navigation
    KeycodeSpec {
        qmk: "KC_LEFT",
        zmk: "LEFT",
        os_code: "ArrowLeft",
        short_label: "←",
        category: KeyCategory::Navigation,
    },
    KeycodeSpec {
        qmk: "KC_DOWN",
        zmk: "DOWN",
        os_code: "ArrowDown",
        short_label: "↓",
        category: KeyCategory::Navigation,
    },
    KeycodeSpec {
        qmk: "KC_UP",
        zmk: "UP",
        os_code: "ArrowUp",
        short_label: "↑",
        category: KeyCategory::Navigation,
    },
    KeycodeSpec {
        qmk: "KC_RGHT",
        zmk: "RIGHT",
        os_code: "ArrowRight",
        short_label: "→",
        category: KeyCategory::Navigation,
    },
    KeycodeSpec {
        qmk: "KC_HOME",
        zmk: "HOME",
        os_code: "Home",
        short_label: "Home",
        category: KeyCategory::Navigation,
    },
    KeycodeSpec {
        qmk: "KC_END",
        zmk: "END",
        os_code: "End",
        short_label: "End",
        category: KeyCategory::Navigation,
    },
    KeycodeSpec {
        qmk: "KC_PGUP",
        zmk: "PG_UP",
        os_code: "PageUp",
        short_label: "PgUp",
        category: KeyCategory::Navigation,
    },
    KeycodeSpec {
        qmk: "KC_PGDN",
        zmk: "PG_DN",
        os_code: "PageDown",
        short_label: "PgDn",
        category: KeyCategory::Navigation,
    },
    KeycodeSpec {
        qmk: "KC_PSCR",
        zmk: "PSCRN",
        os_code: "PrintScreen",
        short_label: "Prt",
        category: KeyCategory::Navigation,
    },
    KeycodeSpec {
        qmk: "KC_SCRL",
        zmk: "SLCK",
        os_code: "ScrollLock",
        short_label: "Scr",
        category: KeyCategory::Navigation,
    },
    KeycodeSpec {
        qmk: "KC_PAUS",
        zmk: "PAUSE_BREAK",
        os_code: "Pause",
        short_label: "Pause",
        category: KeyCategory::Navigation,
    },
    // Function F1..F24
    KeycodeSpec {
        qmk: "KC_F1",
        zmk: "F1",
        os_code: "F1",
        short_label: "F1",
        category: KeyCategory::Function,
    },
    KeycodeSpec {
        qmk: "KC_F2",
        zmk: "F2",
        os_code: "F2",
        short_label: "F2",
        category: KeyCategory::Function,
    },
    KeycodeSpec {
        qmk: "KC_F3",
        zmk: "F3",
        os_code: "F3",
        short_label: "F3",
        category: KeyCategory::Function,
    },
    KeycodeSpec {
        qmk: "KC_F4",
        zmk: "F4",
        os_code: "F4",
        short_label: "F4",
        category: KeyCategory::Function,
    },
    KeycodeSpec {
        qmk: "KC_F5",
        zmk: "F5",
        os_code: "F5",
        short_label: "F5",
        category: KeyCategory::Function,
    },
    KeycodeSpec {
        qmk: "KC_F6",
        zmk: "F6",
        os_code: "F6",
        short_label: "F6",
        category: KeyCategory::Function,
    },
    KeycodeSpec {
        qmk: "KC_F7",
        zmk: "F7",
        os_code: "F7",
        short_label: "F7",
        category: KeyCategory::Function,
    },
    KeycodeSpec {
        qmk: "KC_F8",
        zmk: "F8",
        os_code: "F8",
        short_label: "F8",
        category: KeyCategory::Function,
    },
    KeycodeSpec {
        qmk: "KC_F9",
        zmk: "F9",
        os_code: "F9",
        short_label: "F9",
        category: KeyCategory::Function,
    },
    KeycodeSpec {
        qmk: "KC_F10",
        zmk: "F10",
        os_code: "F10",
        short_label: "F10",
        category: KeyCategory::Function,
    },
    KeycodeSpec {
        qmk: "KC_F11",
        zmk: "F11",
        os_code: "F11",
        short_label: "F11",
        category: KeyCategory::Function,
    },
    KeycodeSpec {
        qmk: "KC_F12",
        zmk: "F12",
        os_code: "F12",
        short_label: "F12",
        category: KeyCategory::Function,
    },
    KeycodeSpec {
        qmk: "KC_F13",
        zmk: "F13",
        os_code: "F13",
        short_label: "F13",
        category: KeyCategory::Function,
    },
    KeycodeSpec {
        qmk: "KC_F14",
        zmk: "F14",
        os_code: "F14",
        short_label: "F14",
        category: KeyCategory::Function,
    },
    KeycodeSpec {
        qmk: "KC_F15",
        zmk: "F15",
        os_code: "F15",
        short_label: "F15",
        category: KeyCategory::Function,
    },
    KeycodeSpec {
        qmk: "KC_F16",
        zmk: "F16",
        os_code: "F16",
        short_label: "F16",
        category: KeyCategory::Function,
    },
    KeycodeSpec {
        qmk: "KC_F17",
        zmk: "F17",
        os_code: "F17",
        short_label: "F17",
        category: KeyCategory::Function,
    },
    KeycodeSpec {
        qmk: "KC_F18",
        zmk: "F18",
        os_code: "F18",
        short_label: "F18",
        category: KeyCategory::Function,
    },
    KeycodeSpec {
        qmk: "KC_F19",
        zmk: "F19",
        os_code: "F19",
        short_label: "F19",
        category: KeyCategory::Function,
    },
    KeycodeSpec {
        qmk: "KC_F20",
        zmk: "F20",
        os_code: "F20",
        short_label: "F20",
        category: KeyCategory::Function,
    },
    KeycodeSpec {
        qmk: "KC_F21",
        zmk: "F21",
        os_code: "F21",
        short_label: "F21",
        category: KeyCategory::Function,
    },
    KeycodeSpec {
        qmk: "KC_F22",
        zmk: "F22",
        os_code: "F22",
        short_label: "F22",
        category: KeyCategory::Function,
    },
    KeycodeSpec {
        qmk: "KC_F23",
        zmk: "F23",
        os_code: "F23",
        short_label: "F23",
        category: KeyCategory::Function,
    },
    KeycodeSpec {
        qmk: "KC_F24",
        zmk: "F24",
        os_code: "F24",
        short_label: "F24",
        category: KeyCategory::Function,
    },
    // Numpad
    KeycodeSpec {
        qmk: "KC_NUM",
        zmk: "KP_NUM",
        os_code: "NumLock",
        short_label: "Num",
        category: KeyCategory::Numpad,
    },
    KeycodeSpec {
        qmk: "KC_PSLS",
        zmk: "KP_DIVIDE",
        os_code: "NumpadDivide",
        short_label: "/",
        category: KeyCategory::Numpad,
    },
    KeycodeSpec {
        qmk: "KC_PAST",
        zmk: "KP_MULTIPLY",
        os_code: "NumpadMultiply",
        short_label: "×",
        category: KeyCategory::Numpad,
    },
    KeycodeSpec {
        qmk: "KC_PMNS",
        zmk: "KP_MINUS",
        os_code: "NumpadSubtract",
        short_label: "−",
        category: KeyCategory::Numpad,
    },
    KeycodeSpec {
        qmk: "KC_PPLS",
        zmk: "KP_PLUS",
        os_code: "NumpadAdd",
        short_label: "+",
        category: KeyCategory::Numpad,
    },
    KeycodeSpec {
        qmk: "KC_PENT",
        zmk: "KP_ENTER",
        os_code: "NumpadEnter",
        short_label: "Enter",
        category: KeyCategory::Numpad,
    },
    KeycodeSpec {
        qmk: "KC_PDOT",
        zmk: "KP_DOT",
        os_code: "NumpadDecimal",
        short_label: ".",
        category: KeyCategory::Numpad,
    },
    KeycodeSpec {
        qmk: "KC_PCMM",
        zmk: "KP_COMMA",
        os_code: "NumpadComma",
        short_label: ",",
        category: KeyCategory::Numpad,
    },
    KeycodeSpec {
        qmk: "KC_PEQL",
        zmk: "KP_EQUAL",
        os_code: "NumpadEqual",
        short_label: "=",
        category: KeyCategory::Numpad,
    },
    KeycodeSpec {
        qmk: "KC_P0",
        zmk: "KP_N0",
        os_code: "Numpad0",
        short_label: "0",
        category: KeyCategory::Numpad,
    },
    KeycodeSpec {
        qmk: "KC_P1",
        zmk: "KP_N1",
        os_code: "Numpad1",
        short_label: "1",
        category: KeyCategory::Numpad,
    },
    KeycodeSpec {
        qmk: "KC_P2",
        zmk: "KP_N2",
        os_code: "Numpad2",
        short_label: "2",
        category: KeyCategory::Numpad,
    },
    KeycodeSpec {
        qmk: "KC_P3",
        zmk: "KP_N3",
        os_code: "Numpad3",
        short_label: "3",
        category: KeyCategory::Numpad,
    },
    KeycodeSpec {
        qmk: "KC_P4",
        zmk: "KP_N4",
        os_code: "Numpad4",
        short_label: "4",
        category: KeyCategory::Numpad,
    },
    KeycodeSpec {
        qmk: "KC_P5",
        zmk: "KP_N5",
        os_code: "Numpad5",
        short_label: "5",
        category: KeyCategory::Numpad,
    },
    KeycodeSpec {
        qmk: "KC_P6",
        zmk: "KP_N6",
        os_code: "Numpad6",
        short_label: "6",
        category: KeyCategory::Numpad,
    },
    KeycodeSpec {
        qmk: "KC_P7",
        zmk: "KP_N7",
        os_code: "Numpad7",
        short_label: "7",
        category: KeyCategory::Numpad,
    },
    KeycodeSpec {
        qmk: "KC_P8",
        zmk: "KP_N8",
        os_code: "Numpad8",
        short_label: "8",
        category: KeyCategory::Numpad,
    },
    KeycodeSpec {
        qmk: "KC_P9",
        zmk: "KP_N9",
        os_code: "Numpad9",
        short_label: "9",
        category: KeyCategory::Numpad,
    },
    // Media
    KeycodeSpec {
        qmk: "KC_MUTE",
        zmk: "C_MUTE",
        os_code: "AudioVolumeMute",
        short_label: "Mute",
        category: KeyCategory::Media,
    },
    KeycodeSpec {
        qmk: "KC_VOLU",
        zmk: "C_VOL_UP",
        os_code: "AudioVolumeUp",
        short_label: "Vol+",
        category: KeyCategory::Media,
    },
    KeycodeSpec {
        qmk: "KC_VOLD",
        zmk: "C_VOL_DN",
        os_code: "AudioVolumeDown",
        short_label: "Vol−",
        category: KeyCategory::Media,
    },
    KeycodeSpec {
        qmk: "KC_MPLY",
        zmk: "C_PP",
        os_code: "MediaPlayPause",
        short_label: "Play",
        category: KeyCategory::Media,
    },
    KeycodeSpec {
        qmk: "KC_MSTP",
        zmk: "C_STOP",
        os_code: "MediaStop",
        short_label: "Stop",
        category: KeyCategory::Media,
    },
    KeycodeSpec {
        qmk: "KC_MNXT",
        zmk: "C_NEXT",
        os_code: "MediaTrackNext",
        short_label: "Next",
        category: KeyCategory::Media,
    },
    KeycodeSpec {
        qmk: "KC_MPRV",
        zmk: "C_PREV",
        os_code: "MediaTrackPrevious",
        short_label: "Prev",
        category: KeyCategory::Media,
    },
    KeycodeSpec {
        qmk: "KC_WBAK",
        zmk: "C_AC_BACK",
        os_code: "BrowserBack",
        short_label: "Back",
        category: KeyCategory::Media,
    },
    KeycodeSpec {
        qmk: "KC_WFWD",
        zmk: "C_AC_FORWARD",
        os_code: "BrowserForward",
        short_label: "Fwd",
        category: KeyCategory::Media,
    },
    KeycodeSpec {
        qmk: "KC_BRIU",
        zmk: "C_BRI_UP",
        os_code: "",
        short_label: "Bri+",
        category: KeyCategory::Media,
    },
    KeycodeSpec {
        qmk: "KC_BRID",
        zmk: "C_BRI_DN",
        os_code: "",
        short_label: "Bri−",
        category: KeyCategory::Media,
    },
    // Mouse keys
    KeycodeSpec {
        qmk: "MS_UP",
        zmk: "MOVE_UP",
        os_code: "",
        short_label: "M↑",
        category: KeyCategory::Mouse,
    },
    KeycodeSpec {
        qmk: "MS_DOWN",
        zmk: "MOVE_DOWN",
        os_code: "",
        short_label: "M↓",
        category: KeyCategory::Mouse,
    },
    KeycodeSpec {
        qmk: "MS_LEFT",
        zmk: "MOVE_LEFT",
        os_code: "",
        short_label: "M←",
        category: KeyCategory::Mouse,
    },
    KeycodeSpec {
        qmk: "MS_RGHT",
        zmk: "MOVE_RIGHT",
        os_code: "",
        short_label: "M→",
        category: KeyCategory::Mouse,
    },
    KeycodeSpec {
        qmk: "MS_BTN1",
        zmk: "LCLK",
        os_code: "",
        short_label: "MB1",
        category: KeyCategory::Mouse,
    },
    KeycodeSpec {
        qmk: "MS_BTN2",
        zmk: "RCLK",
        os_code: "",
        short_label: "MB2",
        category: KeyCategory::Mouse,
    },
    KeycodeSpec {
        qmk: "MS_BTN3",
        zmk: "MCLK",
        os_code: "",
        short_label: "MB3",
        category: KeyCategory::Mouse,
    },
    KeycodeSpec {
        qmk: "MS_WHLU",
        zmk: "SCRL_UP",
        os_code: "",
        short_label: "Wh↑",
        category: KeyCategory::Mouse,
    },
    KeycodeSpec {
        qmk: "MS_WHLD",
        zmk: "SCRL_DOWN",
        os_code: "",
        short_label: "Wh↓",
        category: KeyCategory::Mouse,
    },
    KeycodeSpec {
        qmk: "MS_WHLL",
        zmk: "SCRL_LEFT",
        os_code: "",
        short_label: "Wh←",
        category: KeyCategory::Mouse,
    },
    KeycodeSpec {
        qmk: "MS_WHLR",
        zmk: "SCRL_RIGHT",
        os_code: "",
        short_label: "Wh→",
        category: KeyCategory::Mouse,
    },
    // System (QMK & ZMK control codes)
    KeycodeSpec {
        qmk: "QK_BOOT",
        zmk: "BOOTLOADER",
        os_code: "",
        short_label: "Boot",
        category: KeyCategory::System,
    },
    KeycodeSpec {
        qmk: "QK_RBT",
        zmk: "SYS_RESET",
        os_code: "",
        short_label: "Reset",
        category: KeyCategory::System,
    },
    KeycodeSpec {
        qmk: "CW_TOGG",
        zmk: "CAPS_WORD",
        os_code: "",
        short_label: "CapsW",
        category: KeyCategory::System,
    },
    KeycodeSpec {
        qmk: "QK_REP",
        zmk: "KEY_REPEAT",
        os_code: "",
        short_label: "Rep",
        category: KeyCategory::System,
    },
    KeycodeSpec {
        qmk: "QK_AREP",
        zmk: "NONE",
        os_code: "",
        short_label: "ARep",
        category: KeyCategory::System,
    },
    KeycodeSpec {
        qmk: "QK_LEAD",
        zmk: "NONE",
        os_code: "",
        short_label: "Lead",
        category: KeyCategory::System,
    },
    KeycodeSpec {
        qmk: "QK_LLCK",
        zmk: "NONE",
        os_code: "",
        short_label: "LLck",
        category: KeyCategory::System,
    },
    KeycodeSpec {
        qmk: "SH_TOGG",
        zmk: "NONE",
        os_code: "",
        short_label: "SwapH",
        category: KeyCategory::System,
    },
    KeycodeSpec {
        qmk: "SH_MON",
        zmk: "NONE",
        os_code: "",
        short_label: "SHon",
        category: KeyCategory::System,
    },
    KeycodeSpec {
        qmk: "RGB_TOG",
        zmk: "RGB_TOG",
        os_code: "",
        short_label: "RGB",
        category: KeyCategory::System,
    },
    KeycodeSpec {
        qmk: "RGB_MOD",
        zmk: "RGB_EFF",
        os_code: "",
        short_label: "RGB+",
        category: KeyCategory::System,
    },
    KeycodeSpec {
        qmk: "RGB_HUI",
        zmk: "RGB_HUI",
        os_code: "",
        short_label: "Hue+",
        category: KeyCategory::System,
    },
    KeycodeSpec {
        qmk: "RGB_VAI",
        zmk: "RGB_BRI",
        os_code: "",
        short_label: "Val+",
        category: KeyCategory::System,
    },
    KeycodeSpec {
        qmk: "RGB_VAD",
        zmk: "RGB_BRD",
        os_code: "",
        short_label: "Val−",
        category: KeyCategory::System,
    },
    KeycodeSpec {
        qmk: "BL_TOGG",
        zmk: "BL_TOG",
        os_code: "",
        short_label: "BL",
        category: KeyCategory::System,
    },
    KeycodeSpec {
        qmk: "STUDIO_UNLOCK",
        zmk: "STUDIO_UNLOCK",
        os_code: "",
        short_label: "Studio",
        category: KeyCategory::System,
    },
    KeycodeSpec {
        qmk: "EE_CLR",
        zmk: "BT_CLR",
        os_code: "",
        short_label: "Clr",
        category: KeyCategory::System,
    },
    KeycodeSpec {
        qmk: "RGB_RMOD",
        zmk: "RGB_EFR",
        os_code: "",
        short_label: "RGB-",
        category: KeyCategory::System,
    },
    KeycodeSpec {
        qmk: "RGB_HUD",
        zmk: "RGB_HUD",
        os_code: "",
        short_label: "Hue-",
        category: KeyCategory::System,
    },
    KeycodeSpec {
        qmk: "RGB_SAI",
        zmk: "RGB_SAI",
        os_code: "",
        short_label: "Sat+",
        category: KeyCategory::System,
    },
    KeycodeSpec {
        qmk: "RGB_SAD",
        zmk: "RGB_SAD",
        os_code: "",
        short_label: "Sat-",
        category: KeyCategory::System,
    },
    KeycodeSpec {
        qmk: "AC_TOGG",
        zmk: "NONE",
        os_code: "",
        short_label: "AutoC",
        category: KeyCategory::System,
    },
];

pub(in crate::tools::hardware::keys) fn normalize_qmk_alias(tok: &str) -> &str {
    match tok.trim() {
        "KC_SPACE" => "KC_SPC",
        "KC_ENTER" | "KC_RETURN" => "KC_ENT",
        "KC_BSPACE" | "KC_BACKSPACE" => "KC_BSPC",
        "KC_ESCAPE" => "KC_ESC",
        "KC_DELETE" => "KC_DEL",
        "KC_INSERT" => "KC_INS",
        "KC_LCTRL" | "KC_LEFT_CTRL" => "KC_LCTL",
        "KC_RCTRL" | "KC_RIGHT_CTRL" => "KC_RCTL",
        "KC_LSHIFT" | "KC_LEFT_SHIFT" => "KC_LSFT",
        "KC_RSHIFT" | "KC_RIGHT_SHIFT" => "KC_RSFT",
        "KC_LOPT" | "KC_LEFT_ALT" => "KC_LALT",
        "KC_ROPT" | "KC_RIGHT_ALT" | "KC_ALGR" => "KC_RALT",
        "KC_LCMD" | "KC_LWIN" | "KC_LEFT_GUI" => "KC_LGUI",
        "KC_RCMD" | "KC_RWIN" | "KC_RIGHT_GUI" => "KC_RGUI",
        "KC_GRAVE" => "KC_GRV",
        "KC_MINUS" => "KC_MINS",
        "KC_EQUAL" => "KC_EQL",
        "KC_LBRACKET" | "KC_LEFT_BRACKET" => "KC_LBRC",
        "KC_RBRACKET" | "KC_RIGHT_BRACKET" => "KC_RBRC",
        "KC_BSLASH" | "KC_BACKSLASH" => "KC_BSLS",
        "KC_SCOLON" | "KC_SEMICOLON" => "KC_SCLN",
        "KC_QUOTE" => "KC_QUOT",
        "KC_COMMA" => "KC_COMM",
        "KC_PERIOD" => "KC_DOT",
        "KC_SLASH" => "KC_SLSH",
        "KC_EXCLAIM" => "KC_EXLM",
        "KC_DOLLAR" => "KC_DLR",
        "KC_PERCENT" => "KC_PERC",
        "KC_CIRCUMFLEX" => "KC_CIRC",
        "KC_AMPERSAND" => "KC_AMPR",
        "KC_ASTERISK" => "KC_ASTR",
        "KC_LEFT_PAREN" => "KC_LPRN",
        "KC_RIGHT_PAREN" => "KC_RPRN",
        "KC_UNDERSCORE" => "KC_UNDS",
        "KC_LEFT_CURLY_BRACE" => "KC_LCBR",
        "KC_RIGHT_CURLY_BRACE" => "KC_RCBR",
        "KC_COLON" => "KC_COLN",
        "KC_DOUBLE_QUOTE" => "KC_DQUO",
        "KC_LEFT_ANGLE_BRACKET" => "KC_LT",
        "KC_RIGHT_ANGLE_BRACKET" => "KC_GT",
        "KC_QUESTION" => "KC_QUES",
        "KC_TILDE" => "KC_TILD",
        "KC_PGDOWN" | "KC_PAGEDOWN" | "KC_PAGE_DOWN" => "KC_PGDN",
        "KC_PAGE_UP" => "KC_PGUP",
        "KC_RIGHT" => "KC_RGHT",
        "KC_PSCREEN" | "KC_PRINTSCREEN" | "KC_PRINT_SCREEN" => "KC_PSCR",
        "KC_SLCK" | "KC_SCROLLLOCK" | "KC_SCROLL_LOCK" | "KC_LSCR" | "KC_LOCKING_SCROLL_LOCK" => {
            "KC_SCRL"
        }
        "KC_PAUSE" => "KC_PAUS",
        "KC_NLCK" | "KC_NUMLOCK" | "KC_NUM_LOCK" | "KC_LNUM" | "KC_LOCKING_NUM_LOCK" => "KC_NUM",
        "KC_CAPSLOCK" | "KC_CAPS_LOCK" | "KC_LCAP" | "KC_LOCKING_CAPS_LOCK" => "KC_CAPS",
        "KC_APPLICATION" | "KC_MENU" => "KC_APP",
        "KC_WWW_BACK" => "KC_WBAK",
        "KC_WWW_FORWARD" => "KC_WFWD",
        "KC_KP_0" => "KC_P0",
        "KC_KP_1" => "KC_P1",
        "KC_KP_2" => "KC_P2",
        "KC_KP_3" => "KC_P3",
        "KC_KP_4" => "KC_P4",
        "KC_KP_5" => "KC_P5",
        "KC_KP_6" => "KC_P6",
        "KC_KP_7" => "KC_P7",
        "KC_KP_8" => "KC_P8",
        "KC_KP_9" => "KC_P9",
        "KC_KP_SLASH" => "KC_PSLS",
        "KC_KP_ASTERISK" => "KC_PAST",
        "KC_KP_MINUS" => "KC_PMNS",
        "KC_KP_PLUS" => "KC_PPLS",
        "KC_KP_ENTER" => "KC_PENT",
        "KC_KP_DOT" => "KC_PDOT",
        "KC_KP_COMMA" => "KC_PCMM",
        "KC_AUDIO_MUTE" => "KC_MUTE",
        "KC_AUDIO_VOL_UP" => "KC_VOLU",
        "KC_AUDIO_VOL_DOWN" => "KC_VOLD",
        "KC_MEDIA_PLAY_PAUSE" => "KC_MPLY",
        "KC_MEDIA_STOP" => "KC_MSTP",
        "KC_MEDIA_NEXT_TRACK" => "KC_MNXT",
        "KC_MEDIA_PREV_TRACK" => "KC_MPRV",
        "KC_GESC" | "GRESC" => "QK_GESC",
        "KC_LSPO" => "SC_LSPO",
        "KC_RSPC" => "SC_RSPC",
        "KC_LCPO" => "SC_LCPO",
        "KC_RCPC" => "SC_RCPC",
        "KC_LAPO" => "SC_LAPO",
        "KC_RAPC" => "SC_RAPC",
        "KC_SFTENT" => "SC_SENT",
        "KC_MS_U" | "KC_MS_UP" => "MS_UP",
        "KC_MS_D" | "KC_MS_DOWN" => "MS_DOWN",
        "KC_MS_L" | "KC_MS_LEFT" => "MS_LEFT",
        "KC_MS_R" | "KC_MS_RIGHT" => "MS_RGHT",
        "KC_BTN1" => "MS_BTN1",
        "KC_BTN2" => "MS_BTN2",
        "KC_BTN3" => "MS_BTN3",
        "KC_WH_U" => "MS_WHLU",
        "KC_WH_D" => "MS_WHLD",
        "KC_WH_L" => "MS_WHLL",
        "KC_WH_R" => "MS_WHLR",
        "RM_TOGG" => "RGB_TOG",
        "RM_NEXT" => "RGB_MOD",
        "RM_PREV" => "RGB_RMOD",
        "RM_HUEU" => "RGB_HUI",
        "RM_HUED" => "RGB_HUD",
        "RM_SATU" => "RGB_SAI",
        "RM_SATD" => "RGB_SAD",
        "RM_VALU" => "RGB_VAI",
        "RM_VALD" => "RGB_VAD",
        "KC_PASTE" => "KC_PSTE",
        "KC_AGAIN" => "KC_AGIN",
        "QK_REPEAT_KEY" => "QK_REP",
        "QK_ALT_REPEAT_KEY" => "QK_AREP",
        "QK_LAYER_LOCK" => "QK_LLCK",
        "QK_CAPS_WORD_TOGGLE" => "CW_TOGG",
        "QK_BOOTLOADER" => "QK_BOOT",
        "QK_REBOOT" => "QK_RBT",
        "QK_CLEAR_EEPROM" => "EE_CLR",
        "QK_AUTOCORRECT_TOGGLE" => "AC_TOGG",
        "QK_LEADER" => "QK_LEAD",
        "QK_STUDIO_UNLOCK" => "STUDIO_UNLOCK",
        "RESET" => "QK_BOOT",
        other => other,
    }
}

pub(in crate::tools::hardware::keys) fn normalize_zmk_alias(tok: &str) -> &str {
    match tok.trim() {
        "ENTER" | "RETURN" => "RET",
        "BACKSPACE" => "BSPC",
        "ESCAPE" => "ESC",
        "DELETE" => "DEL",
        "INSERT" => "INS",
        "LCTL" | "LEFT_CONTROL" => "LCTRL",
        "RCTL" | "RIGHT_CONTROL" => "RCTRL",
        "LSFT" | "LSHFT" | "LEFT_SHIFT" => "LSHIFT",
        "RSFT" | "RSHFT" | "RIGHT_SHIFT" => "RSHIFT",
        "LOPT" | "LEFT_ALT" => "LALT",
        "ROPT" | "RIGHT_ALT" => "RALT",
        "LCMD" | "LWIN" | "LEFT_GUI" => "LGUI",
        "RCMD" | "RWIN" | "RIGHT_GUI" => "RGUI",
        "CAPSLOCK" | "CLCK" => "CAPS",
        "APOS" | "SINGLE_QUOTE" => "SQT",
        "SLASH" => "FSLH",
        "BACKSLASH" => "BSLH",
        "SEMICOLON" => "SEMI",
        "LEFT_BRACKET" => "LBKT",
        "RIGHT_BRACKET" => "RBKT",
        "NUBS" => "NON_US_BSLH",
        "EXCLAMATION" => "EXCL",
        "AT_SIGN" => "AT",
        "POUND" => "HASH",
        "DOLLAR" => "DLLR",
        "PERCENT" => "PRCNT",
        "ASTERISK" | "STAR" => "ASTRK",
        "LEFT_PARENTHESIS" => "LPAR",
        "RIGHT_PARENTHESIS" => "RPAR",
        "UNDERSCORE" => "UNDER",
        "LEFT_BRACE" => "LBRC",
        "RIGHT_BRACE" => "RBRC",
        "DOUBLE_QUOTES" => "DQT",
        "LESS_THAN" => "LT",
        "GREATER_THAN" => "GT",
        "QUESTION" => "QMARK",
        "PAGE_UP" => "PG_UP",
        "PAGE_DOWN" => "PG_DN",
        "PRINTSCREEN" => "PSCRN",
        "SCROLLLOCK" => "SLCK",
        "NUMBER_1" => "N1",
        "NUMBER_2" => "N2",
        "NUMBER_3" => "N3",
        "NUMBER_4" => "N4",
        "NUMBER_5" => "N5",
        "NUMBER_6" => "N6",
        "NUMBER_7" => "N7",
        "NUMBER_8" => "N8",
        "NUMBER_9" => "N9",
        "NUMBER_0" => "N0",
        "K_APP" | "K_CONTEXT_MENU" => "K_APP",
        "K_REDO" => "K_AGAIN",
        other => other,
    }
}

pub(in crate::tools::hardware::keys) fn qmk_to_spec(qmk: &str) -> Option<&'static KeycodeSpec> {
    let norm = normalize_qmk_alias(qmk);
    KEYCODES.iter().find(|s| s.qmk.eq_ignore_ascii_case(norm))
}

pub(in crate::tools::hardware::keys) fn zmk_to_spec(zmk: &str) -> Option<&'static KeycodeSpec> {
    let norm = normalize_zmk_alias(zmk);
    KEYCODES.iter().find(|s| s.zmk.eq_ignore_ascii_case(norm))
}

pub(in crate::tools::hardware::keys) fn os_to_spec(os_code: &str) -> Option<&'static KeycodeSpec> {
    KEYCODES
        .iter()
        .find(|s| !s.os_code.is_empty() && s.os_code == os_code)
}

pub(in crate::tools::hardware::keys) fn mod_short_label(mod_tok: &str) -> &str {
    MODIFIERS
        .iter()
        .find(|m| m.0.eq_ignore_ascii_case(mod_tok) || m.2.eq_ignore_ascii_case(mod_tok))
        .map_or(mod_tok, |m| m.3)
}

pub(in crate::tools::hardware::keys) fn qmk_mod_to_zmk(mod_tok: &str) -> &str {
    MODIFIERS
        .iter()
        .find(|m| m.0.eq_ignore_ascii_case(mod_tok))
        .map_or(mod_tok, |m| m.2)
}

pub(in crate::tools::hardware::keys) fn qmk_mod_to_mod_flag(mod_tok: &str) -> &str {
    MODIFIERS
        .iter()
        .find(|m| m.0.eq_ignore_ascii_case(mod_tok))
        .map_or(mod_tok, |m| m.1)
}

pub(in crate::tools::hardware::keys) fn zmk_mod_to_qmk(mod_tok: &str) -> &str {
    let norm = normalize_zmk_alias(mod_tok);
    MODIFIERS
        .iter()
        .find(|m| m.2.eq_ignore_ascii_case(norm) || m.0.eq_ignore_ascii_case(norm))
        .map_or(norm, |m| m.0)
}

fn qmk_mod_fn_prefix(mod_tok: &str) -> &str {
    match mod_tok.to_ascii_uppercase().as_str() {
        "LCTL" => "C",
        "LSFT" => "S",
        "LALT" => "A",
        "LGUI" => "G",
        "RCTL" => "RCTL",
        "RSFT" => "RSFT",
        "RALT" => "RALT",
        "RGUI" => "RGUI",
        "LCS" => "LCS",
        "LCA" => "LCA",
        "LSA" => "LSA",
        "LSG" => "LSG",
        "LCG" => "LCG",
        "LAG" => "LAG",
        "MEH" => "MEH",
        "HYPR" => "HYPR",
        _ => "LCTL",
    }
}

fn wrap_zmk_mods(mod_tok: &str, key: &str) -> String {
    match mod_tok.to_ascii_uppercase().as_str() {
        "LCTL" | "LCTRL" => format!("LC({key})"),
        "LSFT" | "LSHIFT" => format!("LS({key})"),
        "LALT" => format!("LA({key})"),
        "LGUI" => format!("LG({key})"),
        "RCTL" | "RCTRL" => format!("RC({key})"),
        "RSFT" | "RSHIFT" => format!("RS({key})"),
        "RALT" => format!("RA({key})"),
        "RGUI" => format!("RG({key})"),
        "LCS" => format!("LC(LS({key}))"),
        "LCA" => format!("LC(LA({key}))"),
        "LSA" => format!("LS(LA({key}))"),
        "LSG" => format!("LS(LG({key}))"),
        "LCG" => format!("LC(LG({key}))"),
        "LAG" => format!("LA(LG({key}))"),
        "MEH" => format!("LC(LS(LA({key})))"),
        "HYPR" => format!("LC(LS(LA(LG({key}))))"),
        _ => format!("LC({key})"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::tools::hardware::keys) enum SpaceCadetKind {
    Lspo,
    Rspc,
    Lcpo,
    Rcpc,
    Lapo,
    Rapc,
    Sent,
}

impl SpaceCadetKind {
    pub const ALL: &[Self] = &[
        Self::Lspo,
        Self::Rspc,
        Self::Lcpo,
        Self::Rcpc,
        Self::Lapo,
        Self::Rapc,
        Self::Sent,
    ];

    pub fn qmk(self) -> &'static str {
        match self {
            Self::Lspo => "SC_LSPO",
            Self::Rspc => "SC_RSPC",
            Self::Lcpo => "SC_LCPO",
            Self::Rcpc => "SC_RCPC",
            Self::Lapo => "SC_LAPO",
            Self::Rapc => "SC_RAPC",
            Self::Sent => "SC_SENT",
        }
    }

    pub fn zmk(self) -> &'static str {
        match self {
            Self::Lspo => "&mt LSHIFT LPAR",
            Self::Rspc => "&mt RSHIFT RPAR",
            Self::Lcpo => "&mt LCTRL LPAR",
            Self::Rcpc => "&mt RCTRL RPAR",
            Self::Lapo => "&mt LALT LPAR",
            Self::Rapc => "&mt RALT RPAR",
            Self::Sent => "&mt RSHIFT RET",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Lspo => "LSPO  LSft / (",
            Self::Rspc => "RSPC  RSft / )",
            Self::Lcpo => "LCPO  LCtl / (",
            Self::Rcpc => "RCPC  RCtl / )",
            Self::Lapo => "LAPO  LAlt / (",
            Self::Rapc => "RAPC  RAlt / )",
            Self::Sent => "SENT  RSft / Enter",
        }
    }

    pub fn tap_label(self) -> &'static str {
        match self {
            Self::Lspo | Self::Lcpo | Self::Lapo => "(",
            Self::Rspc | Self::Rcpc | Self::Rapc => ")",
            Self::Sent => "Enter",
        }
    }

    pub fn hold_mod(self) -> &'static str {
        match self {
            Self::Lspo => "LSFT",
            Self::Rspc | Self::Sent => "RSFT",
            Self::Lcpo => "LCTL",
            Self::Rcpc => "RCTL",
            Self::Lapo => "LALT",
            Self::Rapc => "RALT",
        }
    }

    pub fn tap_os_code(self) -> &'static str {
        match self {
            Self::Lspo | Self::Lcpo | Self::Lapo => "Digit9",
            Self::Rspc | Self::Rcpc | Self::Rapc => "Digit0",
            Self::Sent => "Enter",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::tools::hardware::keys) enum Binding {
    Key(String),
    #[default]
    Trans,
    None,
    MomentaryLayer(u8),
    ToggleLayer(u8),
    ToLayer(u8),
    StickyLayer(u8),
    LayerMod {
        layer: u8,
        modifier: String,
    },
    TapToggleLayer(u8),
    DefaultLayer(u8),
    LayerTap {
        layer: u8,
        tap: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        behavior: Option<String>,
    },
    ModTap {
        modifier: String,
        tap: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        behavior: Option<String>,
    },
    Modified {
        modifier: String,
        key: String,
    },
    StickyMod(String),
    KeyToggle(String),
    SpaceCadet(SpaceCadetKind),
    GraveEsc,
    TapDance(String),
    Macro(String),
    Raw {
        qmk: String,
        zmk: String,
        label: String,
    },
}

impl Binding {
    pub fn layer_tap(layer: u8, tap: impl Into<String>) -> Self {
        Self::LayerTap {
            layer,
            tap: tap.into(),
            behavior: None,
        }
    }

    pub fn mod_tap(modifier: impl Into<String>, tap: impl Into<String>) -> Self {
        Self::ModTap {
            modifier: modifier.into(),
            tap: tap.into(),
            behavior: None,
        }
    }

    pub fn to_qmk(&self) -> String {
        match self {
            Self::Key(k) => normalize_qmk_alias(k).to_owned(),
            Self::Trans => "KC_TRNS".into(),
            Self::None => "KC_NO".into(),
            Self::MomentaryLayer(l) => format!("MO({l})"),
            Self::ToggleLayer(l) => format!("TG({l})"),
            Self::ToLayer(l) => format!("TO({l})"),
            Self::StickyLayer(l) => format!("OSL({l})"),
            Self::LayerMod { layer, modifier } => {
                format!("LM({layer}, {})", qmk_mod_to_mod_flag(modifier))
            }
            Self::TapToggleLayer(l) => format!("TT({l})"),
            Self::DefaultLayer(l) => format!("DF({l})"),
            Self::LayerTap { layer, tap, .. } => {
                format!("LT({layer}, {})", normalize_qmk_alias(tap))
            }
            Self::ModTap { modifier, tap, .. } => {
                let norm_tap = normalize_qmk_alias(tap);
                match modifier.to_ascii_uppercase().as_str() {
                    "LCS" => format!("C_S_T({norm_tap})"),
                    "LCA" => format!("LCA_T({norm_tap})"),
                    "LSA" => format!("LSA_T({norm_tap})"),
                    "LSG" => format!("LSG_T({norm_tap})"),
                    "LCG" => format!("LCG_T({norm_tap})"),
                    "LAG" => format!("LAG_T({norm_tap})"),
                    "MEH" => format!("MEH_T({norm_tap})"),
                    "HYPR" => format!("HYPR_T({norm_tap})"),
                    _ => format!("MT({}, {norm_tap})", qmk_mod_to_mod_flag(modifier)),
                }
            }
            Self::Modified { modifier, key } => {
                format!(
                    "{}({})",
                    qmk_mod_fn_prefix(modifier),
                    normalize_qmk_alias(key)
                )
            }
            Self::StickyMod(m) => format!("OSM({})", qmk_mod_to_mod_flag(m)),
            Self::KeyToggle(k) => format!("QK_LOCK /* {} */", normalize_qmk_alias(k)),
            Self::SpaceCadet(sc) => sc.qmk().into(),
            Self::GraveEsc => "QK_GESC".into(),
            Self::TapDance(name) => format!("TD({name})"),
            Self::Macro(name) => {
                if name.starts_with('M') && name[1..].chars().all(|c| c.is_ascii_digit()) {
                    name.clone()
                } else {
                    format!("MC_{}", name.to_ascii_uppercase())
                }
            }
            Self::Raw { qmk, .. } => qmk.clone(),
        }
    }

    pub fn to_zmk(&self) -> String {
        match self {
            Self::Key(k) => {
                let norm = normalize_qmk_alias(k);
                match norm {
                    "QK_BOOT" => "&bootloader".into(),
                    "QK_RBT" => "&sys_reset".into(),
                    "CW_TOGG" => "&caps_word".into(),
                    "QK_REP" => "&key_repeat".into(),
                    "STUDIO_UNLOCK" => "&studio_unlock".into(),
                    "RGB_TOG" | "RGB_MOD" | "RGB_RMOD" | "RGB_HUI" | "RGB_HUD" | "RGB_SAI"
                    | "RGB_SAD" | "RGB_VAI" | "RGB_VAD" => {
                        let z = qmk_to_spec(norm).map_or("RGB_TOG", |s| s.zmk);
                        format!("&rgb_ug {z}")
                    }
                    "BL_TOGG" => "&bl BL_TOG".into(),
                    "EE_CLR" => "&bt BT_CLR".into(),
                    "MS_BTN1" | "MS_BTN2" | "MS_BTN3" => {
                        let z = qmk_to_spec(norm).map_or("LCLK", |s| s.zmk);
                        format!("&mkp {z}")
                    }
                    "MS_UP" | "MS_DOWN" | "MS_LEFT" | "MS_RGHT" => {
                        let z = qmk_to_spec(norm).map_or("MOVE_UP", |s| s.zmk);
                        format!("&mmv {z}")
                    }
                    "MS_WHLU" | "MS_WHLD" | "MS_WHLL" | "MS_WHLR" => {
                        let z = qmk_to_spec(norm).map_or("SCRL_UP", |s| s.zmk);
                        format!("&msc {z}")
                    }
                    _ => {
                        if let Some(spec) = qmk_to_spec(norm) {
                            format!("&kp {}", spec.zmk)
                        } else {
                            format!("&kp {}", norm.trim_start_matches("KC_"))
                        }
                    }
                }
            }
            Self::Trans => "&trans".into(),
            Self::None => "&none".into(),
            Self::MomentaryLayer(l) | Self::LayerMod { layer: l, .. } | Self::TapToggleLayer(l) => {
                format!("&mo {l}")
            }
            Self::ToggleLayer(l) => format!("&tog {l}"),
            Self::ToLayer(l) | Self::DefaultLayer(l) => format!("&to {l}"),
            Self::StickyLayer(l) => format!("&sl {l}"),
            Self::LayerTap {
                layer,
                tap,
                behavior,
            } => {
                let z = qmk_to_spec(tap).map_or(tap.as_str(), |s| s.zmk);
                let op = behavior.as_deref().unwrap_or("lt");
                format!("&{op} {layer} {z}")
            }
            Self::ModTap {
                modifier,
                tap,
                behavior,
            } => {
                let z = qmk_to_spec(tap).map_or(tap.as_str(), |s| s.zmk);
                let op = behavior.as_deref().unwrap_or("mt");
                format!("&{op} {} {z}", qmk_mod_to_zmk(modifier))
            }
            Self::Modified { modifier, key } => {
                let z = qmk_to_spec(key).map_or(key.as_str(), |s| s.zmk);
                format!("&kp {}", wrap_zmk_mods(modifier, z))
            }
            Self::StickyMod(m) => format!("&sk {}", qmk_mod_to_zmk(m)),
            Self::KeyToggle(k) => {
                let z = qmk_to_spec(k).map_or(k.as_str(), |s| s.zmk);
                format!("&kt {z}")
            }
            Self::SpaceCadet(sc) => sc.zmk().into(),
            Self::GraveEsc => "&gresc".into(),
            Self::TapDance(name) => format!("&td_{}", name.to_ascii_lowercase()),
            Self::Macro(name) => format!("&{}", name.to_ascii_lowercase()),
            Self::Raw { zmk, .. } => zmk.clone(),
        }
    }

    pub fn os_code(&self) -> Option<&'static str> {
        match self {
            Self::Key(k)
            | Self::LayerTap { tap: k, .. }
            | Self::ModTap { tap: k, .. }
            | Self::Modified { key: k, .. }
            | Self::KeyToggle(k) => qmk_to_spec(k).map(|s| s.os_code).filter(|s| !s.is_empty()),
            Self::SpaceCadet(sc) => Some(sc.tap_os_code()),
            Self::GraveEsc => Some("Escape"),
            Self::StickyMod(m) => mod_os_codes(m).first().copied(),
            _ => None,
        }
    }

    pub fn short_labels(&self, os_layout: LayoutId) -> (String, Option<String>) {
        match self {
            Self::Key(k) => {
                if let Some(spec) = qmk_to_spec(k) {
                    if !spec.os_code.is_empty()
                        && !matches!(
                            spec.category,
                            KeyCategory::Numpad
                                | KeyCategory::Media
                                | KeyCategory::Mouse
                                | KeyCategory::System
                        )
                    {
                        let mapped = os_layout.caption(spec.os_code);
                        if !mapped.is_empty()
                            && matches!(spec.category, KeyCategory::Alpha | KeyCategory::Numbers)
                        {
                            return (mapped.to_owned(), None);
                        }
                        if matches!(
                            spec.qmk,
                            "KC_GRV"
                                | "KC_MINS"
                                | "KC_EQL"
                                | "KC_LBRC"
                                | "KC_RBRC"
                                | "KC_BSLS"
                                | "KC_NUBS"
                                | "KC_SCLN"
                                | "KC_QUOT"
                                | "KC_COMM"
                                | "KC_DOT"
                                | "KC_SLSH"
                        ) && !mapped.is_empty()
                        {
                            return (mapped.to_owned(), None);
                        }
                    }
                    (spec.short_label.to_owned(), None)
                } else {
                    (k.trim_start_matches("KC_").to_owned(), None)
                }
            }
            Self::Trans => ("▽".into(), None),
            Self::None => ("✕".into(), None),
            Self::MomentaryLayer(l) => (format!("MO {l}"), None),
            Self::ToggleLayer(l) => (format!("TG {l}"), None),
            Self::ToLayer(l) => (format!("TO {l}"), None),
            Self::StickyLayer(l) => (format!("SL {l}"), None),
            Self::LayerMod { layer, modifier } => (
                format!("LM {layer}"),
                Some(mod_short_label(modifier).to_owned()),
            ),
            Self::TapToggleLayer(l) => (format!("TT {l}"), None),
            Self::DefaultLayer(l) => (format!("DF {l}"), None),
            Self::LayerTap { layer, tap, .. } => {
                let (p, _) = Self::Key(tap.clone()).short_labels(os_layout);
                (p, Some(format!("L{layer}")))
            }
            Self::ModTap { modifier, tap, .. } => {
                let (p, _) = Self::Key(tap.clone()).short_labels(os_layout);
                (p, Some(mod_short_label(modifier).to_owned()))
            }
            Self::Modified { modifier, key } => {
                let (p, _) = Self::Key(key.clone()).short_labels(os_layout);
                (p, Some(mod_short_label(modifier).to_owned()))
            }
            Self::StickyMod(m) => (format!("SK {}", mod_short_label(m)), None),
            Self::KeyToggle(k) => {
                let (p, _) = Self::Key(k.clone()).short_labels(os_layout);
                (p, Some("Tog".into()))
            }
            Self::SpaceCadet(sc) => (
                sc.tap_label().into(),
                Some(mod_short_label(sc.hold_mod()).to_owned()),
            ),
            Self::GraveEsc => ("Esc".into(), None),
            Self::TapDance(name) => (name.clone(), Some("TD".into())),
            Self::Macro(name) => (name.clone(), Some("Mac".into())),
            Self::Raw { label, qmk, zmk } => {
                let s = if !label.is_empty() {
                    label.clone()
                } else if !qmk.is_empty() {
                    qmk.clone()
                } else {
                    zmk.clone()
                };
                (s, None)
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::tools::hardware::keys) struct CustomAssign {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::tools::hardware::keys) struct EncoderBinding {
    pub cw: Binding,
    pub ccw: Binding,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::tools::hardware::keys) enum HoldTapFlavor {
    #[default]
    Balanced,
    TapPreferred,
    HoldPreferred,
    TapUnlessInterrupted,
}

impl HoldTapFlavor {
    pub const ALL: &[Self] = &[
        Self::Balanced,
        Self::TapPreferred,
        Self::HoldPreferred,
        Self::TapUnlessInterrupted,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Balanced => "balanced",
            Self::TapPreferred => "tap-preferred",
            Self::HoldPreferred => "hold-preferred",
            Self::TapUnlessInterrupted => "tap-unless-interrupted",
        }
    }

    pub fn from_zmk(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "tap-preferred" => Self::TapPreferred,
            "hold-preferred" => Self::HoldPreferred,
            "tap-unless-interrupted" => Self::TapUnlessInterrupted,
            _ => Self::Balanced,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::tools::hardware::keys) struct HoldTapBehavior {
    pub name: String,
    #[serde(default)]
    pub flavor: HoldTapFlavor,
    #[serde(default = "default_tap_term")]
    pub tapping_term_ms: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quick_tap_ms: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub require_prior_idle_ms: Option<u16>,
}

fn default_tap_term() -> u16 {
    200
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::tools::hardware::keys) struct KeyOverride {
    pub name: String,
    pub trigger_mod: String,
    pub trigger_key: String,
    pub replacement: Binding,
    #[serde(default)]
    pub layers: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::tools::hardware::keys) struct ConditionalLayer {
    pub name: String,
    pub if_layers: Vec<u8>,
    pub then_layer: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::tools::hardware::keys) struct TapDanceDef {
    pub name: String,
    pub on_tap: Binding,
    #[serde(default)]
    pub on_hold: Binding,
    #[serde(default)]
    pub on_double_tap: Binding,
    #[serde(default)]
    pub on_tap_hold: Binding,
    #[serde(default = "default_tap_term")]
    pub tapping_term_ms: u16,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::tools::hardware::keys) enum MacroStep {
    Text(String),
    Tap(String),
    Down(String),
    Up(String),
    DelayMs(u16),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::tools::hardware::keys) struct MacroDef {
    pub name: String,
    pub steps: Vec<MacroStep>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::tools::hardware::keys) struct KeyLegends {
    pub primary: String,
    pub hold: Option<String>,
    pub top_right: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::tools::hardware::keys) struct Layer {
    pub name: String,
    pub bindings: Vec<Binding>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub encoders: Vec<EncoderBinding>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::tools::hardware::keys) struct Combo {
    pub name: String,
    pub keys: Vec<usize>,
    pub output: Binding,
    #[serde(default)]
    pub layers: Vec<u8>,
    #[serde(default)]
    pub timeout_ms: Option<u16>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::tools::hardware::keys) struct KeyMatch {
    pub tap_held: bool,
    pub hold_held: bool,
    pub hit_count: usize,
}

impl KeyMatch {
    fn from_code(
        code: Option<&str>,
        down: &BTreeSet<String>,
        hits: &BTreeMap<String, usize>,
    ) -> Self {
        Self {
            tap_held: code.is_some_and(|c| down.contains(c)),
            hold_held: false,
            hit_count: code.and_then(|c| hits.get(c).copied()).unwrap_or(0),
        }
    }

    /// Combo outputs and physical bindings require the same modifiers for a match.
    fn from_output(
        binding: &Binding,
        down: &BTreeSet<String>,
        hits: &BTreeMap<String, usize>,
    ) -> Self {
        let mut state = Self::from_code(binding.os_code(), down, hits);
        let needs_shift = match binding {
            Binding::Key(k) => is_shifted_qmk_key(k),
            Binding::SpaceCadet(sc) => !matches!(sc, SpaceCadetKind::Sent),
            Binding::Modified { modifier, .. } => {
                let mods = mod_os_codes(modifier);
                let active = mods.iter().all(|m| down.contains(*m));
                state.hold_held = active && !mods.is_empty() && !state.tap_held;
                state.tap_held &= active;
                false
            }
            _ => false,
        };
        if needs_shift {
            state.tap_held &= down.contains("ShiftLeft") || down.contains("ShiftRight");
        }
        state
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(in crate::tools::hardware::keys) struct KeymapDoc {
    pub name: String,
    pub board: BoardDef,
    pub layers: Vec<Layer>,
    pub custom_assigns: BTreeMap<usize, CustomAssign>,
    #[serde(default)]
    pub combos: Vec<Combo>,
    #[serde(default)]
    pub hold_taps: Vec<HoldTapBehavior>,
    #[serde(default)]
    pub overrides: Vec<KeyOverride>,
    #[serde(default)]
    pub conditional_layers: Vec<ConditionalLayer>,
    #[serde(default)]
    pub tap_dances: Vec<TapDanceDef>,
    #[serde(default)]
    pub macros: Vec<MacroDef>,
    pub preferred_dialect: Dialect,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vial: Option<super::vial::VialSource>,
}

impl Combo {
    pub fn visible_on(&self, layer: usize) -> bool {
        self.keys.len() >= 2 && (self.layers.is_empty() || self.layers.contains(&(layer as u8)))
    }

    pub fn caption(&self, layout: LayoutId) -> String {
        let (label, modifier) = self.output.short_labels(layout);
        match modifier {
            Some(prefix) => format!("{prefix}·{label}"),
            None => label,
        }
    }
}

impl KeymapDoc {
    pub fn default_for(board: BoardDef) -> Self {
        let base_bindings = board
            .keys
            .iter()
            .map(|k| {
                if k.default_qmk == "KC_NO" {
                    Binding::None
                } else {
                    Binding::Key(k.default_qmk.clone())
                }
            })
            .collect::<Vec<_>>();
        let enc_count = board.encoder_indices().len();
        let mut base_encoders = vec![EncoderBinding::default(); enc_count];
        if let Some(first) = base_encoders.get_mut(0) {
            first.cw = Binding::Key("KC_VOLU".into());
            first.ccw = Binding::Key("KC_VOLD".into());
        }
        if let Some(second) = base_encoders.get_mut(1) {
            second.cw = Binding::Key("KC_PGDN".into());
            second.ccw = Binding::Key("KC_PGUP".into());
        }
        let mut layers = vec![Layer {
            name: "Base".into(),
            bindings: base_bindings,
            encoders: base_encoders,
        }];
        if board.keys.len() < 70 {
            let fn_bindings = board
                .keys
                .iter()
                .map(default_fn_binding)
                .collect::<Vec<_>>();
            layers.push(Layer {
                name: "Lower / Fn".into(),
                bindings: fn_bindings,
                encoders: vec![EncoderBinding::default(); enc_count],
            });
        }
        Self {
            name: board.name.clone(),
            board,
            layers,
            custom_assigns: BTreeMap::new(),
            combos: Vec::new(),
            hold_taps: Vec::new(),
            overrides: Vec::new(),
            conditional_layers: Vec::new(),
            tap_dances: Vec::new(),
            macros: Vec::new(),
            preferred_dialect: Dialect::Qmk,
            vial: None,
        }
    }

    /// Returns active layers in lookup order, with highest-priority layers first.
    pub fn resolve_active_layers(
        &self,
        base_layer: usize,
        held_layers: &BTreeSet<u8>,
        toggled_layers: &BTreeSet<u8>,
    ) -> (Vec<usize>, Option<String>) {
        let valid = |layer: &u8| usize::from(*layer) < self.layers.len();
        let mut active = held_layers
            .union(toggled_layers)
            .copied()
            .chain(u8::try_from(base_layer))
            .filter(valid)
            .collect::<BTreeSet<_>>();
        let mut rule = None::<&ConditionalLayer>;
        while let Some(cond) = self.conditional_layers.iter().find(|cond| {
            valid(&cond.then_layer)
                && !active.contains(&cond.then_layer)
                && !cond.if_layers.is_empty()
                && cond.if_layers.iter().all(|l| active.contains(l))
        }) {
            active.insert(cond.then_layer);
            if rule.is_none_or(|previous| cond.then_layer > previous.then_layer) {
                rule = Some(cond);
            }
        }
        // The default layer remains available as the final transparent fallback.
        active.insert(0);
        let via = rule.map(|cond| {
            let parts = cond
                .if_layers
                .iter()
                .map(|l| format!("L{l}"))
                .collect::<Vec<_>>()
                .join("+");
            format!("{parts} → L{}", cond.then_layer)
        });
        (active.into_iter().rev().map(usize::from).collect(), via)
    }

    pub fn binding_at(&self, layer: usize, index: usize) -> &Binding {
        self.layers
            .get(layer)
            .and_then(|l| l.bindings.get(index))
            .unwrap_or(&Binding::Trans)
    }

    pub fn effective_binding_on_layers(&self, layers: &[usize], index: usize) -> &Binding {
        layers
            .iter()
            .map(|&layer| self.binding_at(layer, index))
            .find(|binding| !matches!(binding, Binding::Trans))
            .unwrap_or(&Binding::Trans)
    }

    /// Resolves the physical OS key code for testing a key at `(layer, index)`.
    /// Explicit custom assignment overrides keymap binding; `KC_TRNS` falls through to Layer 0.
    #[cfg(test)]
    pub fn effective_os_code(&self, layer: usize, index: usize) -> Option<String> {
        self.effective_os_code_on_layers(&[layer, 0], index)
            .map(str::to_owned)
    }

    pub fn effective_os_code_on_layers(&self, layers: &[usize], index: usize) -> Option<&str> {
        self.custom_os_code(index)
            .or_else(|| self.effective_binding_on_layers(layers, index).os_code())
    }

    fn custom_os_code(&self, index: usize) -> Option<&str> {
        self.custom_assigns
            .get(&index)
            .and_then(|assignment| assignment.code.as_deref())
            .filter(|code| !code.trim().is_empty())
    }

    /// Evaluates tap, hold, and chord highlights for key `index` given held/hit OS keys.
    #[cfg(test)]
    pub fn match_state(
        &self,
        layer: usize,
        index: usize,
        down: &BTreeSet<String>,
        hits: &BTreeMap<String, usize>,
    ) -> KeyMatch {
        self.match_state_on_layers(&[layer, 0], index, down, hits)
    }

    pub fn match_state_on_layers(
        &self,
        layers: &[usize],
        index: usize,
        down: &BTreeSet<String>,
        hits: &BTreeMap<String, usize>,
    ) -> KeyMatch {
        if let Some(code) = self.custom_os_code(index) {
            return KeyMatch::from_code(Some(code), down, hits);
        }
        let binding = self.effective_binding_on_layers(layers, index);
        let mut state = KeyMatch::from_output(binding, down, hits);
        let hold = match binding {
            Binding::SpaceCadet(sc) => sc.hold_mod(),
            Binding::ModTap { modifier, .. } => modifier,
            _ => return state,
        };
        let modifiers = mod_os_codes(hold);
        state.hold_held = !modifiers.is_empty() && modifiers.iter().all(|m| down.contains(*m));
        state.hit_count += modifiers.iter().filter_map(|m| hits.get(*m)).sum::<usize>();
        state
    }

    #[cfg(test)]
    pub fn combo_active(
        &self,
        combo: &Combo,
        active_layer: usize,
        down: &BTreeSet<String>,
        hits: &BTreeMap<String, usize>,
    ) -> (bool, usize) {
        self.combo_active_on_layers(combo, &[active_layer, 0], down, hits)
    }

    pub fn combo_active_on_layers(
        &self,
        combo: &Combo,
        layers: &[usize],
        down: &BTreeSet<String>,
        hits: &BTreeMap<String, usize>,
    ) -> (bool, usize) {
        let active_layer = layers.first().copied().unwrap_or(0);
        if !combo.layers.is_empty() && !combo.layers.contains(&(active_layer as u8)) {
            return (false, 0);
        }
        let all_keys_held = !combo.keys.is_empty()
            && combo.keys.iter().all(|&ki| {
                self.effective_os_code_on_layers(layers, ki)
                    .is_some_and(|c| down.contains(c))
            });
        let output = KeyMatch::from_output(&combo.output, down, hits);
        (all_keys_held || output.tap_held, output.hit_count)
    }

    pub fn layer_heading(&self, index: usize) -> String {
        let title = format!("Layer {index}: {}", self.layers[index].name);
        if let Some(rule) = self
            .conditional_layers
            .iter()
            .find(|rule| rule.then_layer as usize == index)
        {
            let inputs = rule.if_layers.iter().map(u8::to_string).collect::<Vec<_>>();
            format!("{title}  [tri: {}]", inputs.join("+"))
        } else {
            title
        }
    }

    pub fn three_legends(&self, layer: usize, index: usize, os_layout: LayoutId) -> KeyLegends {
        self.three_legends_on_layers(&[layer, 0], index, os_layout)
    }

    pub fn three_legends_on_layers(
        &self,
        layers: &[usize],
        index: usize,
        os_layout: LayoutId,
    ) -> KeyLegends {
        let layer = layers.first().copied().unwrap_or(0);
        let eff = self.effective_binding_on_layers(layers, index);
        let top_right = match eff {
            Binding::GraveEsc => Some("`~".into()),
            Binding::TapDance(td_name) => self
                .tap_dances
                .iter()
                .find(|d| d.name.eq_ignore_ascii_case(td_name))
                .filter(|d| !matches!(d.on_double_tap, Binding::None | Binding::Trans))
                .map(|d| format!("2×{}", d.on_double_tap.short_labels(os_layout).0)),
            Binding::Key(k) => {
                let norm = normalize_qmk_alias(k);
                self.overrides
                    .iter()
                    .find(|ov| {
                        normalize_qmk_alias(&ov.trigger_key).eq_ignore_ascii_case(norm)
                            && (ov.layers.is_empty() || ov.layers.contains(&(layer as u8)))
                    })
                    .map(|ov| {
                        let sym = if ov.trigger_mod.contains("SFT") {
                            "⇧"
                        } else {
                            mod_short_label(&ov.trigger_mod)
                        };
                        format!("{sym}{}", ov.replacement.short_labels(os_layout).0)
                    })
            }
            _ => None,
        };

        let falls_through = matches!(self.binding_at(layer, index), Binding::Trans)
            && !matches!(eff, Binding::Trans);
        let (mut primary, mut hold) = eff.short_labels(os_layout);
        if let Binding::TapDance(td_name) = eff
            && let Some(def) = self
                .tap_dances
                .iter()
                .find(|d| d.name.eq_ignore_ascii_case(td_name))
            && !matches!(def.on_hold, Binding::None | Binding::Trans)
        {
            hold = Some(def.on_hold.short_labels(os_layout).0);
        }
        if let Some(custom) = self
            .custom_assigns
            .get(&index)
            .and_then(|c| c.label.as_ref())
            && !custom.is_empty()
        {
            primary.clone_from(custom);
            if falls_through {
                hold = None;
            }
        }
        if falls_through && hold.is_none() {
            hold = Some("▽".into());
        }
        KeyLegends {
            primary,
            hold,
            top_right,
        }
    }

    pub fn legends(
        &self,
        layer: usize,
        index: usize,
        os_layout: LayoutId,
    ) -> (String, Option<String>) {
        let kl = self.three_legends(layer, index, os_layout);
        (kl.primary, kl.hold)
    }
}

fn is_shifted_qmk_key(qmk: &str) -> bool {
    matches!(
        normalize_qmk_alias(qmk),
        "KC_TILD"
            | "KC_EXLM"
            | "KC_AT"
            | "KC_HASH"
            | "KC_DLR"
            | "KC_PERC"
            | "KC_CIRC"
            | "KC_AMPR"
            | "KC_ASTR"
            | "KC_LPRN"
            | "KC_RPRN"
            | "KC_UNDS"
            | "KC_PLUS"
            | "KC_LCBR"
            | "KC_RCBR"
            | "KC_PIPE"
            | "KC_COLN"
            | "KC_DQUO"
            | "KC_LT"
            | "KC_GT"
            | "KC_QUES"
    )
}

fn default_fn_binding(k: &KeyGeom) -> Binding {
    match k.default_qmk.as_str() {
        "KC_1" => Binding::Key("KC_F1".into()),
        "KC_2" => Binding::Key("KC_F2".into()),
        "KC_3" => Binding::Key("KC_F3".into()),
        "KC_4" => Binding::Key("KC_F4".into()),
        "KC_5" => Binding::Key("KC_F5".into()),
        "KC_6" => Binding::Key("KC_F6".into()),
        "KC_7" => Binding::Key("KC_F7".into()),
        "KC_8" => Binding::Key("KC_F8".into()),
        "KC_9" => Binding::Key("KC_F9".into()),
        "KC_0" => Binding::Key("KC_F10".into()),
        "KC_H" => Binding::Key("KC_LEFT".into()),
        "KC_J" => Binding::Key("KC_DOWN".into()),
        "KC_K" => Binding::Key("KC_UP".into()),
        "KC_L" => Binding::Key("KC_RGHT".into()),
        "KC_Q" => Binding::Key("KC_EXLM".into()),
        "KC_W" => Binding::Key("KC_AT".into()),
        "KC_E" => Binding::Key("KC_HASH".into()),
        "KC_R" => Binding::Key("KC_DLR".into()),
        "KC_T" => Binding::Key("KC_PERC".into()),
        "KC_Y" => Binding::Key("KC_CIRC".into()),
        "KC_U" => Binding::Key("KC_AMPR".into()),
        "KC_I" => Binding::Key("KC_ASTR".into()),
        "KC_O" => Binding::Key("KC_LPRN".into()),
        "KC_P" => Binding::Key("KC_RPRN".into()),
        _ => Binding::Trans,
    }
}

struct Snapshot {
    name: String,
    layers: Vec<Layer>,
    custom_assigns: BTreeMap<usize, CustomAssign>,
    combos: Vec<Combo>,
    hold_taps: Vec<HoldTapBehavior>,
    overrides: Vec<KeyOverride>,
    conditional_layers: Vec<ConditionalLayer>,
    tap_dances: Vec<TapDanceDef>,
    macros: Vec<MacroDef>,
}

impl Snapshot {
    fn capture(doc: &KeymapDoc) -> Self {
        Self {
            name: doc.name.clone(),
            layers: doc.layers.clone(),
            custom_assigns: doc.custom_assigns.clone(),
            combos: doc.combos.clone(),
            hold_taps: doc.hold_taps.clone(),
            overrides: doc.overrides.clone(),
            conditional_layers: doc.conditional_layers.clone(),
            tap_dances: doc.tap_dances.clone(),
            macros: doc.macros.clone(),
        }
    }

    fn swap_with(&mut self, doc: &mut KeymapDoc) {
        use std::mem::swap;

        swap(&mut doc.name, &mut self.name);
        swap(&mut doc.layers, &mut self.layers);
        swap(&mut doc.custom_assigns, &mut self.custom_assigns);
        swap(&mut doc.combos, &mut self.combos);
        swap(&mut doc.hold_taps, &mut self.hold_taps);
        swap(&mut doc.overrides, &mut self.overrides);
        swap(&mut doc.conditional_layers, &mut self.conditional_layers);
        swap(&mut doc.tap_dances, &mut self.tap_dances);
        swap(&mut doc.macros, &mut self.macros);
    }
}

#[derive(Default)]
pub(in crate::tools::hardware::keys) struct History {
    board: Option<BoardDef>,
    past: Vec<(u64, Snapshot)>,
    future: Vec<(u64, Snapshot)>,
    revision: u64,
    state_revision: u64,
}

impl History {
    pub fn push(&mut self, doc: &KeymapDoc) {
        self.push_snapshot(&doc.board, Snapshot::capture(doc));
    }

    fn push_snapshot(&mut self, board: &BoardDef, snapshot: Snapshot) {
        if self.board.as_ref() != Some(board) {
            self.past.clear();
            self.board = Some(board.clone());
        }
        self.past.push((self.state_revision, snapshot));
        if self.past.len() > 64 {
            self.past.remove(0);
        }
        self.future.clear();
        self.revision += 1;
        self.state_revision = self.revision;
    }

    pub fn undo(&mut self, doc: &mut KeymapDoc) -> bool {
        if self.board.as_ref() != Some(&doc.board) {
            return false;
        }
        let Some((revision, mut prev)) = self.past.pop() else {
            return false;
        };
        prev.swap_with(doc);
        self.future.push((self.state_revision, prev));
        self.revision += 1;
        self.state_revision = revision;
        true
    }

    pub fn redo(&mut self, doc: &mut KeymapDoc) -> bool {
        if self.board.as_ref() != Some(&doc.board) {
            return false;
        }
        let Some((revision, mut next)) = self.future.pop() else {
            return false;
        };
        next.swap_with(doc);
        self.past.push((self.state_revision, next));
        self.revision += 1;
        self.state_revision = revision;
        true
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    pub fn clear(&mut self) {
        self.board = None;
        self.past.clear();
        self.future.clear();
        self.revision += 1;
        self.state_revision = self.revision;
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn state_revision(&self) -> u64 {
        self.state_revision
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::hardware::keys::boards::{ALL_BOARDS, BoardId};

    #[test]
    fn every_board_default_key_resolves_in_catalog() {
        for &board_id in ALL_BOARDS {
            let board = board_id.build();
            let doc = KeymapDoc::default_for(board.clone());
            for (i, k) in board.keys.iter().enumerate() {
                assert_ne!(
                    k.default_qmk, "KC_NO",
                    "missing default QMK on {:?}",
                    board_id
                );
                assert!(
                    qmk_to_spec(&k.default_qmk).is_some(),
                    "unknown default QMK {} on {:?} key #{i}",
                    k.default_qmk,
                    board_id
                );
                assert_eq!(
                    doc.effective_os_code(0, i).as_deref(),
                    Some(k.default_code.as_str()),
                    "OS code mismatch on {:?} key #{i}",
                    board_id
                );
            }
        }
    }

    #[test]
    fn history_undo_redo_and_layer_fallthrough_work() {
        let board = BoardId::Corne42.build();
        let mut doc = KeymapDoc::default_for(board);
        let mut hist = History::default();
        assert_eq!(doc.effective_os_code(1, 0).as_deref(), Some("Tab"));
        hist.push(&doc);
        doc.layers[0].bindings[0] = Binding::mod_tap("LCTL", "KC_ESC");
        assert_eq!(doc.effective_os_code(0, 0).as_deref(), Some("Escape"));
        assert_eq!(
            doc.legends(0, 0, LayoutId::QwertyUs),
            ("Esc".into(), Some("Ctrl".into()))
        );
        doc.custom_assigns.insert(
            0,
            CustomAssign {
                code: Some("F13".into()),
                label: Some("Custom".into()),
            },
        );
        assert_eq!(doc.effective_os_code(0, 0).as_deref(), Some("F13"));
        assert!(hist.undo(&mut doc));
        assert!(doc.custom_assigns.is_empty());
        assert_eq!(doc.effective_os_code(0, 0).as_deref(), Some("Tab"));
        assert!(hist.redo(&mut doc));
        assert_eq!(doc.effective_os_code(0, 0).as_deref(), Some("F13"));
    }

    #[test]
    fn history_tracks_state_identity_and_refuses_snapshots_from_another_board() {
        let mut doc = KeymapDoc::default_for(BoardId::FerrisSweep.build());
        let mut history = History::default();
        let initial = history.state_revision();
        let initial_name = doc.name.clone();
        history.push(&doc);
        doc.name = "Renamed".into();
        let edited = history.state_revision();
        assert_ne!(initial, edited);
        assert!(history.undo(&mut doc));
        assert_eq!(doc.name, initial_name);
        assert_eq!(history.state_revision(), initial);
        assert!(history.revision() > edited);
        assert!(history.redo(&mut doc));
        assert_eq!(history.state_revision(), edited);
        assert_eq!(doc.name, "Renamed");

        let mut larger = KeymapDoc::default_for(BoardId::Ansi104.build());
        let revision = history.revision();
        assert!(!history.undo(&mut larger));
        assert_eq!(history.revision(), revision);
        assert_eq!(larger.layers[0].bindings.len(), larger.board.keys.len());
        assert!(history.undo(&mut doc));
        assert!(!history.redo(&mut larger));
    }

    #[test]
    fn simulated_transparency_keeps_intermediate_bindings_and_conditional_layers() {
        let mut doc = KeymapDoc::default_for(BoardId::FerrisSweep.build());
        let key_count = doc.board.keys.len();
        doc.layers.resize_with(5, || Layer {
            bindings: vec![Binding::Trans; key_count],
            ..Default::default()
        });
        doc.layers[1].bindings[0] = Binding::mod_tap("LCTL", "KC_ESC");
        doc.conditional_layers = vec![
            ConditionalLayer {
                name: "last".into(),
                if_layers: vec![3],
                then_layer: 4,
            },
            ConditionalLayer {
                name: "first".into(),
                if_layers: vec![1, 2],
                then_layer: 3,
            },
        ];
        let (active, rule) =
            doc.resolve_active_layers(0, &BTreeSet::from([1]), &BTreeSet::from([2]));
        assert_eq!(active, [4, 3, 2, 1, 0]);
        assert_eq!(rule.as_deref(), Some("L3 → L4"));
        assert_eq!(doc.effective_os_code_on_layers(&active, 0), Some("Escape"));
        let legends = doc.three_legends_on_layers(&active, 0, LayoutId::QwertyUs);
        assert_eq!(legends.primary, "Esc");
        assert_eq!(legends.hold.as_deref(), Some("Ctrl"));
        let down = BTreeSet::from(["ControlLeft".into(), "Escape".into()]);
        let hits = BTreeMap::from([("Escape".into(), 1)]);
        let pressed = doc.match_state_on_layers(&active, 0, &down, &hits);
        assert_eq!(
            pressed,
            KeyMatch {
                tap_held: true,
                hold_held: true,
                hit_count: 1
            }
        );
        let combo = Combo {
            name: "test".into(),
            keys: vec![0],
            output: Binding::None,
            layers: vec![4],
            timeout_ms: None,
        };
        assert!(doc.combo_active_on_layers(&combo, &active, &down, &hits).0);

        doc.layers[3].bindings[0] = Binding::None;
        assert_eq!(doc.effective_binding_on_layers(&active, 0), &Binding::None);
        assert_eq!(
            doc.match_state_on_layers(&active, 0, &down, &hits),
            KeyMatch::default()
        );
        assert!(!doc.combo_active_on_layers(&combo, &active, &down, &hits).0);
    }
}
