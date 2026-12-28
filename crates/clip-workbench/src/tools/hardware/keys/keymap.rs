//! Unified keymap intermediate representation, bidirectional QMK/ZMK/OS keycode
//! mapping, undo/redo history, and legend resolution.
use super::{
    boards::{BoardDef, KeyGeom},
    layouts::LayoutId,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::tools::hardware::keys) enum Dialect {
    #[default]
    Qmk,
    Zmk,
    Tester,
}

impl Dialect {
    pub fn label(self) -> &'static str {
        match self {
            Self::Qmk => "QMK",
            Self::Zmk => "ZMK",
            Self::Tester => "Tester",
        }
    }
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
];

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
        qmk: "EE_CLR",
        zmk: "BT_CLR",
        os_code: "",
        short_label: "Clr",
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
        "KC_LOPT" => "KC_LALT",
        "KC_ROPT" => "KC_RALT",
        "KC_LCMD" | "KC_LWIN" => "KC_LGUI",
        "KC_RCMD" | "KC_RWIN" => "KC_RGUI",
        "KC_GRAVE" => "KC_GRV",
        "KC_MINUS" => "KC_MINS",
        "KC_EQUAL" => "KC_EQL",
        "KC_LBRACKET" => "KC_LBRC",
        "KC_RBRACKET" => "KC_RBRC",
        "KC_BSLASH" | "KC_BACKSLASH" => "KC_BSLS",
        "KC_SCOLON" | "KC_SEMICOLON" => "KC_SCLN",
        "KC_QUOTE" => "KC_QUOT",
        "KC_COMMA" => "KC_COMM",
        "KC_SLASH" => "KC_SLSH",
        "KC_PGDOWN" | "KC_PAGEDOWN" => "KC_PGDN",
        "KC_RIGHT" => "KC_RGHT",
        "KC_PSCREEN" | "KC_PRINTSCREEN" => "KC_PSCR",
        "KC_SLCK" | "KC_SCROLLLOCK" => "KC_SCRL",
        "KC_PAUSE" => "KC_PAUS",
        "KC_NLCK" | "KC_NUMLOCK" => "KC_NUM",
        "KC_CAPSLOCK" => "KC_CAPS",
        "KC_APPLICATION" | "KC_MENU" => "KC_APP",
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
        _ => "LCTL",
    }
}

fn zmk_mod_fn_prefix(mod_tok: &str) -> &str {
    match mod_tok.to_ascii_uppercase().as_str() {
        "LCTL" | "LCTRL" => "LC",
        "LSFT" | "LSHIFT" => "LS",
        "LALT" => "LA",
        "LGUI" => "LG",
        "RCTL" | "RCTRL" => "RC",
        "RSFT" | "RSHIFT" => "RS",
        "RALT" => "RA",
        "RGUI" => "RG",
        _ => "LC",
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::tools::hardware::keys) enum Binding {
    Key(String),
    Trans,
    None,
    MomentaryLayer(u8),
    ToggleLayer(u8),
    ToLayer(u8),
    StickyLayer(u8),
    LayerTap {
        layer: u8,
        tap: String,
    },
    ModTap {
        modifier: String,
        tap: String,
    },
    Modified {
        modifier: String,
        key: String,
    },
    StickyMod(String),
    Raw {
        qmk: String,
        zmk: String,
        label: String,
    },
}

impl Default for Binding {
    fn default() -> Self {
        Self::Trans
    }
}

impl Binding {
    pub fn kind_name(&self) -> &'static str {
        match self {
            Self::Key(_) => "Key",
            Self::Trans => "Transparent",
            Self::None => "Disabled",
            Self::MomentaryLayer(_)
            | Self::ToggleLayer(_)
            | Self::ToLayer(_)
            | Self::StickyLayer(_) => "Layer",
            Self::LayerTap { .. } => "Layer-Tap",
            Self::ModTap { .. } => "Mod-Tap",
            Self::Modified { .. } => "Modified",
            Self::StickyMod(_) => "Sticky Mod",
            Self::Raw { .. } => "Raw / Custom",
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
            Self::LayerTap { layer, tap } => {
                format!("LT({layer}, {})", normalize_qmk_alias(tap))
            }
            Self::ModTap { modifier, tap } => {
                format!(
                    "MT({}, {})",
                    qmk_mod_to_mod_flag(modifier),
                    normalize_qmk_alias(tap)
                )
            }
            Self::Modified { modifier, key } => {
                format!(
                    "{}({})",
                    qmk_mod_fn_prefix(modifier),
                    normalize_qmk_alias(key)
                )
            }
            Self::StickyMod(m) => format!("OSM({})", qmk_mod_to_mod_flag(m)),
            Self::Raw { qmk, .. } => qmk.clone(),
        }
    }

    pub fn to_zmk(&self) -> String {
        match self {
            Self::Key(k) => {
                let norm = normalize_qmk_alias(k);
                if norm == "QK_BOOT" {
                    "&bootloader".into()
                } else if norm == "QK_RBT" {
                    "&sys_reset".into()
                } else if norm == "CW_TOGG" {
                    "&caps_word".into()
                } else if norm == "EE_CLR" {
                    "&bt BT_CLR".into()
                } else if let Some(spec) = qmk_to_spec(norm) {
                    format!("&kp {}", spec.zmk)
                } else {
                    format!("&kp {}", norm.trim_start_matches("KC_"))
                }
            }
            Self::Trans => "&trans".into(),
            Self::None => "&none".into(),
            Self::MomentaryLayer(l) => format!("&mo {l}"),
            Self::ToggleLayer(l) => format!("&tog {l}"),
            Self::ToLayer(l) => format!("&to {l}"),
            Self::StickyLayer(l) => format!("&sl {l}"),
            Self::LayerTap { layer, tap } => {
                let z = qmk_to_spec(tap).map_or(tap.as_str(), |s| s.zmk);
                format!("&lt {layer} {z}")
            }
            Self::ModTap { modifier, tap } => {
                let z = qmk_to_spec(tap).map_or(tap.as_str(), |s| s.zmk);
                format!("&mt {} {z}", qmk_mod_to_zmk(modifier))
            }
            Self::Modified { modifier, key } => {
                let z = qmk_to_spec(key).map_or(key.as_str(), |s| s.zmk);
                format!("&kp {}({z})", zmk_mod_fn_prefix(modifier))
            }
            Self::StickyMod(m) => format!("&sk {}", qmk_mod_to_zmk(m)),
            Self::Raw { zmk, .. } => zmk.clone(),
        }
    }

    pub fn os_code(&self) -> Option<&'static str> {
        match self {
            Self::Key(k)
            | Self::LayerTap { tap: k, .. }
            | Self::ModTap { tap: k, .. }
            | Self::Modified { key: k, .. } => {
                qmk_to_spec(k).map(|s| s.os_code).filter(|s| !s.is_empty())
            }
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
                            KeyCategory::Numpad | KeyCategory::Media | KeyCategory::System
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
            Self::LayerTap { layer, tap } => {
                let (p, _) = Self::Key(tap.clone()).short_labels(os_layout);
                (p, Some(format!("L{layer}")))
            }
            Self::ModTap { modifier, tap } => {
                let (p, _) = Self::Key(tap.clone()).short_labels(os_layout);
                (p, Some(mod_short_label(modifier).to_owned()))
            }
            Self::Modified { modifier, key } => {
                let (p, _) = Self::Key(key.clone()).short_labels(os_layout);
                (format!("{}+{p}", mod_short_label(modifier)), None)
            }
            Self::StickyMod(m) => (format!("SK {}", mod_short_label(m)), None),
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::tools::hardware::keys) struct Layer {
    pub name: String,
    pub bindings: Vec<Binding>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(in crate::tools::hardware::keys) struct KeymapDoc {
    pub name: String,
    pub board: BoardDef,
    pub layers: Vec<Layer>,
    pub custom_assigns: BTreeMap<usize, CustomAssign>,
    pub preferred_dialect: Dialect,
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
        let mut layers = vec![Layer {
            name: "Base".into(),
            bindings: base_bindings,
        }];
        if board.keys.len() < 70 {
            let fn_bindings = board
                .keys
                .iter()
                .map(|k| default_fn_binding(k))
                .collect::<Vec<_>>();
            layers.push(Layer {
                name: "Lower / Fn".into(),
                bindings: fn_bindings,
            });
        }
        Self {
            name: board.name.clone(),
            board,
            layers,
            custom_assigns: BTreeMap::new(),
            preferred_dialect: Dialect::Qmk,
        }
    }

    pub fn resize_layers_to_board(&mut self) {
        let count = self.board.keys.len();
        for layer in &mut self.layers {
            if layer.bindings.len() < count {
                layer.bindings.resize(count, Binding::Trans);
            } else if layer.bindings.len() > count {
                layer.bindings.truncate(count);
            }
        }
        if self.layers.is_empty() {
            *self = Self::default_for(self.board.clone());
        }
    }

    pub fn binding_at(&self, layer: usize, index: usize) -> &Binding {
        self.layers
            .get(layer)
            .and_then(|l| l.bindings.get(index))
            .unwrap_or(&Binding::Trans)
    }

    /// Resolves the physical OS key code for testing a key at `(layer, index)`.
    /// Explicit custom assignment overrides keymap binding; `KC_TRNS` falls through to Layer 0.
    pub fn effective_os_code(&self, layer: usize, index: usize) -> Option<String> {
        if let Some(code) = self
            .custom_assigns
            .get(&index)
            .and_then(|c| c.code.as_ref())
            && !code.trim().is_empty()
        {
            return Some(code.clone());
        }
        let b = self.binding_at(layer, index);
        if matches!(b, Binding::Trans) && layer > 0 {
            return self.binding_at(0, index).os_code().map(ToOwned::to_owned);
        }
        b.os_code().map(ToOwned::to_owned)
    }

    pub fn legends(
        &self,
        layer: usize,
        index: usize,
        os_layout: LayoutId,
    ) -> (String, Option<String>) {
        let b = self.binding_at(layer, index);
        if matches!(b, Binding::Trans) && layer > 0 {
            let base = self.binding_at(0, index);
            if !matches!(base, Binding::Trans) {
                let (p, sub) = base.short_labels(os_layout);
                if let Some(custom) = self
                    .custom_assigns
                    .get(&index)
                    .and_then(|c| c.label.as_ref())
                    && !custom.is_empty()
                {
                    return (custom.clone(), Some("▽".into()));
                }
                return (p, sub.or_else(|| Some("▽".into())));
            }
        }
        let (primary, sub) = b.short_labels(os_layout);
        if let Some(custom) = self
            .custom_assigns
            .get(&index)
            .and_then(|c| c.label.as_ref())
            && !custom.is_empty()
        {
            return (custom.clone(), sub);
        }
        (primary, sub)
    }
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

type Snapshot = (Vec<Layer>, BTreeMap<usize, CustomAssign>);

#[derive(Default)]
pub(in crate::tools::hardware::keys) struct History {
    past: Vec<Snapshot>,
    future: Vec<Snapshot>,
}

impl History {
    pub fn push(&mut self, doc: &KeymapDoc) {
        let snap = (doc.layers.clone(), doc.custom_assigns.clone());
        if self.past.last() == Some(&snap) {
            return;
        }
        self.past.push(snap);
        if self.past.len() > 64 {
            self.past.remove(0);
        }
        self.future.clear();
    }

    pub fn undo(&mut self, doc: &mut KeymapDoc) -> bool {
        let Some(prev) = self.past.pop() else {
            return false;
        };
        self.future
            .push((doc.layers.clone(), doc.custom_assigns.clone()));
        doc.layers = prev.0;
        doc.custom_assigns = prev.1;
        true
    }

    pub fn redo(&mut self, doc: &mut KeymapDoc) -> bool {
        let Some(next) = self.future.pop() else {
            return false;
        };
        self.past
            .push((doc.layers.clone(), doc.custom_assigns.clone()));
        doc.layers = next.0;
        doc.custom_assigns = next.1;
        true
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    pub fn clear(&mut self) {
        self.past.clear();
        self.future.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::hardware::keys::boards::ALL_BOARDS;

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
        let board = super::super::boards::BoardId::Corne42.build();
        let mut doc = KeymapDoc::default_for(board);
        let mut hist = History::default();
        assert_eq!(doc.effective_os_code(1, 0).as_deref(), Some("Tab"));
        hist.push(&doc);
        doc.layers[0].bindings[0] = Binding::ModTap {
            modifier: "LCTL".into(),
            tap: "KC_ESC".into(),
        };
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
}
