//! Physical keyboard geometry catalog for standard, Alice/Arisu, split columnar,
//! contoured Dactyl/Kinesis, and IBM Model M / PC-122 keyboards.
use serde::{Deserialize, Serialize};

mod matrix;

use matrix::verified_matrix;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(in crate::tools::hardware::keys) enum BoardId {
    Ansi104,
    Iso105,
    TklAnsi,
    TklIso,
    Compact75,
    Compact65,
    Ansi60,
    Pc122,
    AliceArisu,
    Planck4x12,
    Corne42,
    Corne36,
    FerrisSweep,
    Lily58,
    Sofle,
    Ergodox,
    ZsaVoyager,
    ZsaMoonlander,
    DactylManuform4x5,
    DactylManuform5x6,
    DactylManuform6x6,
    KinesisAdvantage2,
    KinesisAdvantage360,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::tools::hardware::keys) enum BoardCategory {
    Standard,
    OrthoAlice,
    SplitColumnar,
    Contoured,
}

impl BoardCategory {
    pub const ALL: &[Self] = &[
        Self::Standard,
        Self::OrthoAlice,
        Self::SplitColumnar,
        Self::Contoured,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Standard => "Standard & Terminal",
            Self::OrthoAlice => "Alice & Ortho",
            Self::SplitColumnar => "Split Columnar",
            Self::Contoured => "Dactyl & Contoured",
        }
    }
}

pub(in crate::tools::hardware::keys) const ALL_BOARDS: &[BoardId] = &[
    BoardId::Ansi104,
    BoardId::Iso105,
    BoardId::TklAnsi,
    BoardId::TklIso,
    BoardId::Compact75,
    BoardId::Compact65,
    BoardId::Ansi60,
    BoardId::Pc122,
    BoardId::AliceArisu,
    BoardId::Planck4x12,
    BoardId::Corne42,
    BoardId::Corne36,
    BoardId::FerrisSweep,
    BoardId::Lily58,
    BoardId::Sofle,
    BoardId::Ergodox,
    BoardId::ZsaVoyager,
    BoardId::ZsaMoonlander,
    BoardId::DactylManuform4x5,
    BoardId::DactylManuform5x6,
    BoardId::DactylManuform6x6,
    BoardId::KinesisAdvantage2,
    BoardId::KinesisAdvantage360,
];

impl BoardId {
    pub fn category(self) -> BoardCategory {
        match self {
            Self::Ansi104
            | Self::Iso105
            | Self::TklAnsi
            | Self::TklIso
            | Self::Compact75
            | Self::Compact65
            | Self::Ansi60
            | Self::Pc122 => BoardCategory::Standard,
            Self::AliceArisu | Self::Planck4x12 => BoardCategory::OrthoAlice,
            Self::Corne42
            | Self::Corne36
            | Self::FerrisSweep
            | Self::Lily58
            | Self::Sofle
            | Self::Ergodox
            | Self::ZsaVoyager
            | Self::ZsaMoonlander => BoardCategory::SplitColumnar,
            Self::DactylManuform4x5
            | Self::DactylManuform5x6
            | Self::DactylManuform6x6
            | Self::KinesisAdvantage2
            | Self::KinesisAdvantage360 => BoardCategory::Contoured,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Ansi104 => "Generic ANSI (104)",
            Self::Iso105 => "Generic ISO (105)",
            Self::TklAnsi => "TKL ANSI (87)",
            Self::TklIso => "TKL ISO (88)",
            Self::Compact75 => "75% Compact (84)",
            Self::Compact65 => "65% Compact (68)",
            Self::Ansi60 => "60% ANSI (61)",
            Self::Pc122 => "IBM Model M / PC-122 (122)",
            Self::AliceArisu => "Alice / Arisu Split (68)",
            Self::Planck4x12 => "Planck / Ortho 4×12 (48)",
            Self::Corne42 => "Corne 3×6+3 (42)",
            Self::Corne36 => "Corne 3×5+3 (36)",
            Self::FerrisSweep => "Ferris Sweep 3×5+2 (34)",
            Self::Lily58 => "Lily58 Pro (58)",
            Self::Sofle => "Sofle v2 / RGB (60)",
            Self::Ergodox => "ErgoDox / EZ (76)",
            Self::ZsaVoyager => "ZSA Voyager (52)",
            Self::ZsaMoonlander => "ZSA Moonlander (72)",
            Self::DactylManuform4x5 => "Dactyl Manuform 4×5 (46)",
            Self::DactylManuform5x6 => "Dactyl Manuform 5×6 (64)",
            Self::DactylManuform6x6 => "Dactyl Manuform 6×6 (76)",
            Self::KinesisAdvantage2 => "Kinesis Advantage2 (86)",
            Self::KinesisAdvantage360 => "Kinesis Advantage360 (76)",
        }
    }

    pub fn qmk_info(self) -> (&'static str, &'static str) {
        match self {
            Self::Ansi104 => ("generic_ansi_104", "LAYOUT_fullsize_ansi"),
            Self::Iso105 => ("generic_iso_105", "LAYOUT_fullsize_iso"),
            Self::TklAnsi => ("generic_tkl_ansi", "LAYOUT_tkl_ansi"),
            Self::TklIso => ("generic_tkl_iso", "LAYOUT_tkl_iso"),
            Self::Compact75 => ("generic_75_ansi", "LAYOUT_75_ansi"),
            Self::Compact65 => ("generic_65_ansi", "LAYOUT_65_ansi"),
            Self::Ansi60 => ("generic_60_ansi", "LAYOUT_60_ansi"),
            Self::Pc122 => ("ibm/model_m_122", "LAYOUT"),
            Self::AliceArisu => ("fate/arisu", "LAYOUT_alice_split_bs"),
            Self::Planck4x12 => ("planck/rev7", "LAYOUT_ortho_4x12"),
            Self::Corne42 => ("crkbd/rev1", "LAYOUT_split_3x6_3"),
            Self::Corne36 => ("crkbd/rev1", "LAYOUT_split_3x5_3"),
            Self::FerrisSweep => ("ferris/sweep", "LAYOUT_split_3x5_2"),
            Self::Lily58 => ("lily58/rev1", "LAYOUT"),
            Self::Sofle => ("sofle/rev1", "LAYOUT"),
            Self::Ergodox => ("ergodox_ez/base", "LAYOUT_ergodox"),
            Self::ZsaVoyager => ("zsa/voyager", "LAYOUT"),
            Self::ZsaMoonlander => ("zsa/moonlander", "LAYOUT_moonlander"),
            Self::DactylManuform4x5 => ("handwired/dactyl_manuform/4x5", "LAYOUT"),
            Self::DactylManuform5x6 => ("handwired/dactyl_manuform/5x6", "LAYOUT_5x6"),
            Self::DactylManuform6x6 => ("handwired/dactyl_manuform/6x6", "LAYOUT_6x6"),
            Self::KinesisAdvantage2 => ("kinesis/kint36", "LAYOUT"),
            Self::KinesisAdvantage360 => ("kinesis/adv360", "LAYOUT"),
        }
    }

    pub fn guess_from_hint(hint: &str, key_count: Option<usize>) -> Option<Self> {
        use BoardId::*;
        // Match complete words and family names in firmware paths and filenames.
        let normalized = hint
            .to_ascii_lowercase()
            .replace(|c: char| !c.is_ascii_alphanumeric() && c != '%', " ");
        let tokens: Vec<_> = normalized.split_whitespace().collect();
        if tokens
            .iter()
            .any(|word| matches!(*word, "totem" | "cantor"))
        {
            return None;
        }
        let hint = format!(" {} ", tokens.join(" "));
        let aliases: &[(Self, &[&str])] = &[
            (Pc122, &["pc122", "m122", "model m 122"]),
            (ZsaVoyager, &["voyager"]),
            (ZsaMoonlander, &["moonlander"]),
            (Ergodox, &["ergodox"]),
            (Lily58, &["lily58"]),
            (Sofle, &["sofle"]),
            (FerrisSweep, &["ferris sweep", "sweep", "split 3x5 2"]),
            (Corne42, &["corne 42", "corne 3x6", "split 3x6 3"]),
            (
                Corne36,
                &["corne 36", "corne 3x5", "crkbd 3x5", "split 3x5 3"],
            ),
            (DactylManuform4x5, &["dactyl manuform 4x5", "dactyl 4x5"]),
            (DactylManuform5x6, &["dactyl manuform 5x6", "dactyl 5x6"]),
            (DactylManuform6x6, &["dactyl manuform 6x6", "dactyl 6x6"]),
            (
                KinesisAdvantage360,
                &["adv360", "advantage360", "advantage 360"],
            ),
            (KinesisAdvantage2, &["kint36", "advantage2", "advantage 2"]),
            (AliceArisu, &["alice", "arisu"]),
            (Planck4x12, &["planck", "ortho 4x12"]),
            (TklIso, &["tkl iso", "tenkeyless iso"]),
            (Compact75, &["compact75", "75%", "75 ansi"]),
            (Compact65, &["compact65", "65%", "65 ansi"]),
            (Ansi60, &["ansi60", "60%", "60 ansi"]),
            (Iso105, &["iso105", "fullsize iso", "generic iso"]),
            (Ansi104, &["ansi104", "fullsize ansi", "generic ansi"]),
        ];
        let families: &[(&[&str], &[Self])] = &[
            (&["corne", "crkbd"], &[Corne42, Corne36]),
            (
                &["dactyl"],
                &[DactylManuform5x6, DactylManuform4x5, DactylManuform6x6],
            ),
            (&["tkl", "tenkeyless"], &[TklAnsi, TklIso]),
            (&["fullsize"], &[Ansi104, Iso105]),
            (
                &["kinesis", "advantage"],
                &[KinesisAdvantage2, KinesisAdvantage360],
            ),
        ];
        let matches = |words: &[&str]| words.iter().any(|word| hint.contains(&format!(" {word} ")));
        let compatible = |id: Self| key_count.is_none_or(|count| id.build().keys.len() == count);
        if let Some((id, _)) = aliases.iter().find(|(_, words)| matches(words)) {
            return compatible(*id).then_some(*id);
        }
        families
            .iter()
            .find(|(words, _)| matches(words))?
            .1
            .iter()
            .copied()
            .find(|&id| compatible(id))
    }

    pub fn has_verified_matrix(self) -> bool {
        matches!(self, Self::Ergodox | Self::FerrisSweep) || verified_matrix(self).is_some()
    }

    pub fn build(self) -> BoardDef {
        let mut keys = match self {
            Self::Ansi104 => build_standard(true, false),
            Self::Iso105 => build_standard(true, true),
            Self::TklAnsi => build_standard(false, false),
            Self::TklIso => build_standard(false, true),
            Self::Compact75 => build_75(),
            Self::Compact65 => build_65(),
            Self::Ansi60 => build_60(),
            Self::Pc122 => build_pc122(),
            Self::AliceArisu => build_alice_arisu(),
            Self::Planck4x12 => build_planck(),
            Self::Corne42 => build_corne(true),
            Self::Corne36 => build_corne(false),
            Self::FerrisSweep => build_ferris_sweep(),
            Self::Lily58 => build_lily58(),
            Self::Sofle => build_sofle(),
            Self::Ergodox => build_ergodox(),
            Self::ZsaVoyager => build_voyager(),
            Self::ZsaMoonlander => build_moonlander(),
            Self::DactylManuform4x5 => build_dactyl(3, 5),
            Self::DactylManuform5x6 => build_dactyl(4, 6),
            Self::DactylManuform6x6 => build_dactyl(5, 6),
            Self::KinesisAdvantage2 => build_kinesis_adv2(),
            Self::KinesisAdvantage360 => build_kinesis_360(),
        };
        for (i, k) in keys.iter_mut().enumerate() {
            k.index = i;
            k.matrix = match self {
                Self::Ergodox | Self::FerrisSweep => k.matrix,
                _ => verified_matrix(self)
                    .and_then(|matrix| matrix.get(i))
                    .copied(),
            };
        }
        let (qmk_name, qmk_layout) = self.qmk_info();
        BoardDef::from_keys(
            Some(self),
            self.label().to_owned(),
            qmk_name.to_owned(),
            qmk_layout.to_owned(),
            keys,
        )
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(in crate::tools::hardware::keys) struct KeyGeom {
    pub index: usize,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub r: f32,
    pub rx: f32,
    pub ry: f32,
    pub iso_enter: bool,
    pub encoder: bool,
    pub default_code: String,
    pub default_qmk: String,
    pub matrix: Option<[u8; 2]>,
}

impl KeyGeom {
    fn new(x: f32, y: f32, w: f32, h: f32, code: &str, qmk: &str, matrix: [u8; 2]) -> Self {
        Self {
            index: 0,
            x,
            y,
            w,
            h,
            r: 0.,
            rx: 0.,
            ry: 0.,
            iso_enter: false,
            encoder: false,
            default_code: code.to_owned(),
            default_qmk: qmk.to_owned(),
            matrix: Some(matrix),
        }
    }

    pub fn custom(
        [x, y, w, h]: [f32; 4],
        [r, rx, ry]: [f32; 3],
        default_code: String,
        default_qmk: String,
        matrix: Option<[u8; 2]>,
    ) -> Self {
        Self {
            index: 0,
            x,
            y,
            w,
            h,
            r,
            rx,
            ry,
            iso_enter: false,
            encoder: false,
            default_code,
            default_qmk,
            matrix,
        }
    }

    fn rotated(mut self, r: f32, rx: f32, ry: f32) -> Self {
        self.r = r;
        self.rx = rx;
        self.ry = ry;
        self
    }

    fn transform_pt(&self, px: f32, py: f32) -> [f32; 2] {
        if self.r.abs() < 1e-4 {
            return [px, py];
        }
        let (s, c) = self.r.to_radians().sin_cos();
        let dx = px - self.rx;
        let dy = py - self.ry;
        [self.rx + c * dx - s * dy, self.ry + s * dx + c * dy]
    }

    pub fn center_units(&self) -> [f32; 2] {
        if self.iso_enter {
            self.transform_pt(self.x + self.w * 0.56, self.y + self.h)
        } else {
            self.transform_pt(self.x + self.w * 0.5, self.y + self.h * 0.5)
        }
    }

    /// Chamfered/rounded convex keycap outline in key-unit coordinates.
    pub fn polygon_units(&self, inset: f32) -> Vec<[f32; 2]> {
        if self.iso_enter {
            let x0 = self.x + inset;
            let y0 = self.y + inset;
            let x1 = self.x + self.w - inset;
            let y1 = self.y + 1.0 - inset;
            let stem_x0 = self.x + 0.25 + inset;
            let stem_y1 = self.y + 2.0 - inset;
            return vec![
                self.transform_pt(x0, y0),
                self.transform_pt(x1, y0),
                self.transform_pt(x1, stem_y1),
                self.transform_pt(stem_x0, stem_y1),
                self.transform_pt(stem_x0, y1),
                self.transform_pt(x0, y1),
            ];
        }
        let x0 = self.x + inset;
        let y0 = self.y + inset;
        let x1 = (self.x + self.w - inset).max(x0 + 0.1);
        let y1 = (self.y + self.h - inset).max(y0 + 0.1);
        let rad = 0.11_f32.min((x1 - x0) * 0.25).min((y1 - y0) * 0.25);
        let pts = [
            [x0 + rad, y0],
            [x1 - rad, y0],
            [x1, y0 + rad],
            [x1, y1 - rad],
            [x1 - rad, y1],
            [x0 + rad, y1],
            [x0, y1 - rad],
            [x0, y0 + rad],
        ];
        pts.into_iter()
            .map(|[px, py]| self.transform_pt(px, py))
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(in crate::tools::hardware::keys) struct BoardDef {
    pub id: Option<BoardId>,
    pub name: String,
    pub qmk_name: String,
    pub qmk_layout: String,
    pub keys: Vec<KeyGeom>,
    pub bounds: [f32; 4],
}

impl BoardDef {
    pub fn from_keys(
        id: Option<BoardId>,
        name: String,
        qmk_name: String,
        qmk_layout: String,
        mut keys: Vec<KeyGeom>,
    ) -> Self {
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for (i, k) in keys.iter_mut().enumerate() {
            k.index = i;
            for [px, py] in k.polygon_units(0.0) {
                min_x = min_x.min(px);
                min_y = min_y.min(py);
                max_x = max_x.max(px);
                max_y = max_y.max(py);
            }
        }
        if !min_x.is_finite() {
            min_x = 0.;
            min_y = 0.;
            max_x = 15.;
            max_y = 6.;
        }
        Self {
            id,
            name,
            qmk_name,
            qmk_layout,
            keys,
            bounds: [min_x, min_y, max_x, max_y],
        }
    }

    pub fn width_units(&self) -> f32 {
        (self.bounds[2] - self.bounds[0]).max(1.0)
    }

    pub fn height_units(&self) -> f32 {
        (self.bounds[3] - self.bounds[1]).max(1.0)
    }

    pub fn encoder_indices(&self) -> Vec<usize> {
        self.keys
            .iter()
            .filter(|k| k.encoder)
            .map(|k| k.index)
            .collect()
    }
}

fn spec_to_qmk(code: &str) -> &'static str {
    match code {
        "Escape" => "KC_ESC",
        "Backquote" => "KC_GRV",
        "Digit1" => "KC_1",
        "Digit2" => "KC_2",
        "Digit3" => "KC_3",
        "Digit4" => "KC_4",
        "Digit5" => "KC_5",
        "Digit6" => "KC_6",
        "Digit7" => "KC_7",
        "Digit8" => "KC_8",
        "Digit9" => "KC_9",
        "Digit0" => "KC_0",
        "Minus" => "KC_MINS",
        "Equal" => "KC_EQL",
        "Backspace" => "KC_BSPC",
        "Tab" => "KC_TAB",
        "KeyQ" => "KC_Q",
        "KeyW" => "KC_W",
        "KeyE" => "KC_E",
        "KeyR" => "KC_R",
        "KeyT" => "KC_T",
        "KeyY" => "KC_Y",
        "KeyU" => "KC_U",
        "KeyI" => "KC_I",
        "KeyO" => "KC_O",
        "KeyP" => "KC_P",
        "BracketLeft" => "KC_LBRC",
        "BracketRight" => "KC_RBRC",
        "Backslash" => "KC_BSLS",
        "IntlBackslash" => "KC_NUBS",
        "CapsLock" => "KC_CAPS",
        "KeyA" => "KC_A",
        "KeyS" => "KC_S",
        "KeyD" => "KC_D",
        "KeyF" => "KC_F",
        "KeyG" => "KC_G",
        "KeyH" => "KC_H",
        "KeyJ" => "KC_J",
        "KeyK" => "KC_K",
        "KeyL" => "KC_L",
        "Semicolon" => "KC_SCLN",
        "Quote" => "KC_QUOT",
        "Enter" => "KC_ENT",
        "ShiftLeft" => "KC_LSFT",
        "KeyZ" => "KC_Z",
        "KeyX" => "KC_X",
        "KeyC" => "KC_C",
        "KeyV" => "KC_V",
        "KeyB" => "KC_B",
        "KeyN" => "KC_N",
        "KeyM" => "KC_M",
        "Comma" => "KC_COMM",
        "Period" => "KC_DOT",
        "Slash" => "KC_SLSH",
        "ShiftRight" => "KC_RSFT",
        "ControlLeft" => "KC_LCTL",
        "SuperLeft" => "KC_LGUI",
        "AltLeft" => "KC_LALT",
        "Space" => "KC_SPC",
        "AltRight" => "KC_RALT",
        "SuperRight" => "KC_RGUI",
        "ContextMenu" => "KC_APP",
        "ControlRight" => "KC_RCTL",
        "F1" => "KC_F1",
        "F2" => "KC_F2",
        "F3" => "KC_F3",
        "F4" => "KC_F4",
        "F5" => "KC_F5",
        "F6" => "KC_F6",
        "F7" => "KC_F7",
        "F8" => "KC_F8",
        "F9" => "KC_F9",
        "F10" => "KC_F10",
        "F11" => "KC_F11",
        "F12" => "KC_F12",
        "F13" => "KC_F13",
        "F14" => "KC_F14",
        "F15" => "KC_F15",
        "F16" => "KC_F16",
        "F17" => "KC_F17",
        "F18" => "KC_F18",
        "F19" => "KC_F19",
        "F20" => "KC_F20",
        "F21" => "KC_F21",
        "F22" => "KC_F22",
        "F23" => "KC_F23",
        "F24" => "KC_F24",
        "PrintScreen" => "KC_PSCR",
        "ScrollLock" => "KC_SCRL",
        "Pause" => "KC_PAUS",
        "Insert" => "KC_INS",
        "Home" => "KC_HOME",
        "PageUp" => "KC_PGUP",
        "Delete" => "KC_DEL",
        "End" => "KC_END",
        "PageDown" => "KC_PGDN",
        "ArrowUp" => "KC_UP",
        "ArrowLeft" => "KC_LEFT",
        "ArrowDown" => "KC_DOWN",
        "ArrowRight" => "KC_RGHT",
        "NumLock" => "KC_NUM",
        "NumpadDivide" => "KC_PSLS",
        "NumpadMultiply" => "KC_PAST",
        "NumpadSubtract" => "KC_PMNS",
        "Numpad7" => "KC_P7",
        "Numpad8" => "KC_P8",
        "Numpad9" => "KC_P9",
        "NumpadAdd" => "KC_PPLS",
        "Numpad4" => "KC_P4",
        "Numpad5" => "KC_P5",
        "Numpad6" => "KC_P6",
        "Numpad1" => "KC_P1",
        "Numpad2" => "KC_P2",
        "Numpad3" => "KC_P3",
        "NumpadEnter" => "KC_PENT",
        "Numpad0" => "KC_P0",
        "NumpadDecimal" => "KC_PDOT",
        "NumpadComma" => "KC_PCMM",
        "AudioVolumeMute" => "KC_MUTE",
        _ => "KC_NO",
    }
}

fn push_row(out: &mut Vec<KeyGeom>, y: f32, row: u8, mut x: f32, specs: &[(&str, f32)]) {
    let mut col = 0_u8;
    for &(token, w) in specs {
        if token == "_" {
            x += w;
            continue;
        }
        let h = if matches!(token, "NumpadAdd" | "NumpadEnter") {
            2.0
        } else {
            1.0
        };
        out.push(KeyGeom::new(
            x,
            y,
            w,
            h,
            token,
            spec_to_qmk(token),
            [row, col],
        ));
        x += w;
        col = col.saturating_add(1);
    }
}

fn push_main_60_rows(out: &mut Vec<KeyGeom>, y0: f32, x0: f32, row0: u8, iso: bool) {
    push_row(
        out,
        y0,
        row0,
        x0,
        &[
            ("Backquote", 1.0),
            ("Digit1", 1.0),
            ("Digit2", 1.0),
            ("Digit3", 1.0),
            ("Digit4", 1.0),
            ("Digit5", 1.0),
            ("Digit6", 1.0),
            ("Digit7", 1.0),
            ("Digit8", 1.0),
            ("Digit9", 1.0),
            ("Digit0", 1.0),
            ("Minus", 1.0),
            ("Equal", 1.0),
            ("Backspace", 2.0),
        ],
    );
    if iso {
        push_row(
            out,
            y0 + 1.0,
            row0 + 1,
            x0,
            &[
                ("Tab", 1.5),
                ("KeyQ", 1.0),
                ("KeyW", 1.0),
                ("KeyE", 1.0),
                ("KeyR", 1.0),
                ("KeyT", 1.0),
                ("KeyY", 1.0),
                ("KeyU", 1.0),
                ("KeyI", 1.0),
                ("KeyO", 1.0),
                ("KeyP", 1.0),
                ("BracketLeft", 1.0),
                ("BracketRight", 1.0),
            ],
        );
        let mut enter = KeyGeom::new(
            x0 + 13.5,
            y0 + 1.0,
            1.5,
            1.0,
            "Enter",
            "KC_ENT",
            [row0 + 1, 13],
        );
        enter.iso_enter = true;
        out.push(enter);
        push_row(
            out,
            y0 + 2.0,
            row0 + 2,
            x0,
            &[
                ("CapsLock", 1.75),
                ("KeyA", 1.0),
                ("KeyS", 1.0),
                ("KeyD", 1.0),
                ("KeyF", 1.0),
                ("KeyG", 1.0),
                ("KeyH", 1.0),
                ("KeyJ", 1.0),
                ("KeyK", 1.0),
                ("KeyL", 1.0),
                ("Semicolon", 1.0),
                ("Quote", 1.0),
                ("Backslash", 1.0),
            ],
        );
        push_row(
            out,
            y0 + 3.0,
            row0 + 3,
            x0,
            &[
                ("ShiftLeft", 1.25),
                ("IntlBackslash", 1.0),
                ("KeyZ", 1.0),
                ("KeyX", 1.0),
                ("KeyC", 1.0),
                ("KeyV", 1.0),
                ("KeyB", 1.0),
                ("KeyN", 1.0),
                ("KeyM", 1.0),
                ("Comma", 1.0),
                ("Period", 1.0),
                ("Slash", 1.0),
                ("ShiftRight", 2.75),
            ],
        );
    } else {
        push_row(
            out,
            y0 + 1.0,
            row0 + 1,
            x0,
            &[
                ("Tab", 1.5),
                ("KeyQ", 1.0),
                ("KeyW", 1.0),
                ("KeyE", 1.0),
                ("KeyR", 1.0),
                ("KeyT", 1.0),
                ("KeyY", 1.0),
                ("KeyU", 1.0),
                ("KeyI", 1.0),
                ("KeyO", 1.0),
                ("KeyP", 1.0),
                ("BracketLeft", 1.0),
                ("BracketRight", 1.0),
                ("Backslash", 1.5),
            ],
        );
        push_row(
            out,
            y0 + 2.0,
            row0 + 2,
            x0,
            &[
                ("CapsLock", 1.75),
                ("KeyA", 1.0),
                ("KeyS", 1.0),
                ("KeyD", 1.0),
                ("KeyF", 1.0),
                ("KeyG", 1.0),
                ("KeyH", 1.0),
                ("KeyJ", 1.0),
                ("KeyK", 1.0),
                ("KeyL", 1.0),
                ("Semicolon", 1.0),
                ("Quote", 1.0),
                ("Enter", 2.25),
            ],
        );
        push_row(
            out,
            y0 + 3.0,
            row0 + 3,
            x0,
            &[
                ("ShiftLeft", 2.25),
                ("KeyZ", 1.0),
                ("KeyX", 1.0),
                ("KeyC", 1.0),
                ("KeyV", 1.0),
                ("KeyB", 1.0),
                ("KeyN", 1.0),
                ("KeyM", 1.0),
                ("Comma", 1.0),
                ("Period", 1.0),
                ("Slash", 1.0),
                ("ShiftRight", 2.75),
            ],
        );
    }
    push_row(
        out,
        y0 + 4.0,
        row0 + 4,
        x0,
        &[
            ("ControlLeft", 1.25),
            ("SuperLeft", 1.25),
            ("AltLeft", 1.25),
            ("Space", 6.25),
            ("AltRight", 1.25),
            ("SuperRight", 1.25),
            ("ContextMenu", 1.25),
            ("ControlRight", 1.25),
        ],
    );
}

fn build_standard(numpad: bool, iso: bool) -> Vec<KeyGeom> {
    let mut keys = Vec::new();
    push_row(
        &mut keys,
        0.0,
        0,
        0.0,
        &[
            ("Escape", 1.0),
            ("_", 1.0),
            ("F1", 1.0),
            ("F2", 1.0),
            ("F3", 1.0),
            ("F4", 1.0),
            ("_", 0.5),
            ("F5", 1.0),
            ("F6", 1.0),
            ("F7", 1.0),
            ("F8", 1.0),
            ("_", 0.5),
            ("F9", 1.0),
            ("F10", 1.0),
            ("F11", 1.0),
            ("F12", 1.0),
            ("_", 0.5),
            ("PrintScreen", 1.0),
            ("ScrollLock", 1.0),
            ("Pause", 1.0),
        ],
    );
    push_main_60_rows(&mut keys, 1.5, 0.0, 1, iso);
    push_row(
        &mut keys,
        1.5,
        1,
        15.5,
        &[("Insert", 1.0), ("Home", 1.0), ("PageUp", 1.0)],
    );
    push_row(
        &mut keys,
        2.5,
        2,
        15.5,
        &[("Delete", 1.0), ("End", 1.0), ("PageDown", 1.0)],
    );
    push_row(&mut keys, 4.5, 4, 15.5, &[("_", 1.0), ("ArrowUp", 1.0)]);
    push_row(
        &mut keys,
        5.5,
        5,
        15.5,
        &[("ArrowLeft", 1.0), ("ArrowDown", 1.0), ("ArrowRight", 1.0)],
    );
    if numpad {
        push_row(
            &mut keys,
            1.5,
            1,
            19.0,
            &[
                ("NumLock", 1.0),
                ("NumpadDivide", 1.0),
                ("NumpadMultiply", 1.0),
                ("NumpadSubtract", 1.0),
            ],
        );
        push_row(
            &mut keys,
            2.5,
            2,
            19.0,
            &[
                ("Numpad7", 1.0),
                ("Numpad8", 1.0),
                ("Numpad9", 1.0),
                ("NumpadAdd", 1.0),
            ],
        );
        push_row(
            &mut keys,
            3.5,
            3,
            19.0,
            &[("Numpad4", 1.0), ("Numpad5", 1.0), ("Numpad6", 1.0)],
        );
        push_row(
            &mut keys,
            4.5,
            4,
            19.0,
            &[
                ("Numpad1", 1.0),
                ("Numpad2", 1.0),
                ("Numpad3", 1.0),
                ("NumpadEnter", 1.0),
            ],
        );
        push_row(
            &mut keys,
            5.5,
            5,
            19.0,
            &[("Numpad0", 2.0), ("NumpadDecimal", 1.0)],
        );
    }
    keys
}

fn build_75() -> Vec<KeyGeom> {
    let mut keys = Vec::new();
    push_row(
        &mut keys,
        0.0,
        0,
        0.0,
        &[
            ("Escape", 1.0),
            ("F1", 1.0),
            ("F2", 1.0),
            ("F3", 1.0),
            ("F4", 1.0),
            ("F5", 1.0),
            ("F6", 1.0),
            ("F7", 1.0),
            ("F8", 1.0),
            ("F9", 1.0),
            ("F10", 1.0),
            ("F11", 1.0),
            ("F12", 1.0),
            ("PrintScreen", 1.0),
            ("Pause", 1.0),
            ("Delete", 1.0),
        ],
    );
    push_row(
        &mut keys,
        1.0,
        1,
        0.0,
        &[
            ("Backquote", 1.0),
            ("Digit1", 1.0),
            ("Digit2", 1.0),
            ("Digit3", 1.0),
            ("Digit4", 1.0),
            ("Digit5", 1.0),
            ("Digit6", 1.0),
            ("Digit7", 1.0),
            ("Digit8", 1.0),
            ("Digit9", 1.0),
            ("Digit0", 1.0),
            ("Minus", 1.0),
            ("Equal", 1.0),
            ("Backspace", 2.0),
            ("Home", 1.0),
        ],
    );
    push_row(
        &mut keys,
        2.0,
        2,
        0.0,
        &[
            ("Tab", 1.5),
            ("KeyQ", 1.0),
            ("KeyW", 1.0),
            ("KeyE", 1.0),
            ("KeyR", 1.0),
            ("KeyT", 1.0),
            ("KeyY", 1.0),
            ("KeyU", 1.0),
            ("KeyI", 1.0),
            ("KeyO", 1.0),
            ("KeyP", 1.0),
            ("BracketLeft", 1.0),
            ("BracketRight", 1.0),
            ("Backslash", 1.5),
            ("PageUp", 1.0),
        ],
    );
    push_row(
        &mut keys,
        3.0,
        3,
        0.0,
        &[
            ("CapsLock", 1.75),
            ("KeyA", 1.0),
            ("KeyS", 1.0),
            ("KeyD", 1.0),
            ("KeyF", 1.0),
            ("KeyG", 1.0),
            ("KeyH", 1.0),
            ("KeyJ", 1.0),
            ("KeyK", 1.0),
            ("KeyL", 1.0),
            ("Semicolon", 1.0),
            ("Quote", 1.0),
            ("Enter", 2.25),
            ("PageDown", 1.0),
        ],
    );
    push_row(
        &mut keys,
        4.0,
        4,
        0.0,
        &[
            ("ShiftLeft", 2.25),
            ("KeyZ", 1.0),
            ("KeyX", 1.0),
            ("KeyC", 1.0),
            ("KeyV", 1.0),
            ("KeyB", 1.0),
            ("KeyN", 1.0),
            ("KeyM", 1.0),
            ("Comma", 1.0),
            ("Period", 1.0),
            ("Slash", 1.0),
            ("ShiftRight", 1.75),
            ("ArrowUp", 1.0),
            ("End", 1.0),
        ],
    );
    push_row(
        &mut keys,
        5.0,
        5,
        0.0,
        &[
            ("ControlLeft", 1.25),
            ("SuperLeft", 1.25),
            ("AltLeft", 1.25),
            ("Space", 6.25),
            ("AltRight", 1.0),
            ("ContextMenu", 1.0),
            ("ControlRight", 1.0),
            ("ArrowLeft", 1.0),
            ("ArrowDown", 1.0),
            ("ArrowRight", 1.0),
        ],
    );
    keys
}

fn build_65() -> Vec<KeyGeom> {
    let mut keys = Vec::new();
    push_row(
        &mut keys,
        0.0,
        0,
        0.0,
        &[
            ("Escape", 1.0),
            ("Digit1", 1.0),
            ("Digit2", 1.0),
            ("Digit3", 1.0),
            ("Digit4", 1.0),
            ("Digit5", 1.0),
            ("Digit6", 1.0),
            ("Digit7", 1.0),
            ("Digit8", 1.0),
            ("Digit9", 1.0),
            ("Digit0", 1.0),
            ("Minus", 1.0),
            ("Equal", 1.0),
            ("Backspace", 2.0),
            ("Delete", 1.0),
        ],
    );
    push_row(
        &mut keys,
        1.0,
        1,
        0.0,
        &[
            ("Tab", 1.5),
            ("KeyQ", 1.0),
            ("KeyW", 1.0),
            ("KeyE", 1.0),
            ("KeyR", 1.0),
            ("KeyT", 1.0),
            ("KeyY", 1.0),
            ("KeyU", 1.0),
            ("KeyI", 1.0),
            ("KeyO", 1.0),
            ("KeyP", 1.0),
            ("BracketLeft", 1.0),
            ("BracketRight", 1.0),
            ("Backslash", 1.5),
            ("PageUp", 1.0),
        ],
    );
    push_row(
        &mut keys,
        2.0,
        2,
        0.0,
        &[
            ("CapsLock", 1.75),
            ("KeyA", 1.0),
            ("KeyS", 1.0),
            ("KeyD", 1.0),
            ("KeyF", 1.0),
            ("KeyG", 1.0),
            ("KeyH", 1.0),
            ("KeyJ", 1.0),
            ("KeyK", 1.0),
            ("KeyL", 1.0),
            ("Semicolon", 1.0),
            ("Quote", 1.0),
            ("Enter", 2.25),
            ("PageDown", 1.0),
        ],
    );
    push_row(
        &mut keys,
        3.0,
        3,
        0.0,
        &[
            ("ShiftLeft", 2.25),
            ("KeyZ", 1.0),
            ("KeyX", 1.0),
            ("KeyC", 1.0),
            ("KeyV", 1.0),
            ("KeyB", 1.0),
            ("KeyN", 1.0),
            ("KeyM", 1.0),
            ("Comma", 1.0),
            ("Period", 1.0),
            ("Slash", 1.0),
            ("ShiftRight", 1.75),
            ("ArrowUp", 1.0),
            ("End", 1.0),
        ],
    );
    push_row(
        &mut keys,
        4.0,
        4,
        0.0,
        &[
            ("ControlLeft", 1.25),
            ("SuperLeft", 1.25),
            ("AltLeft", 1.25),
            ("Space", 6.25),
            ("AltRight", 1.0),
            ("ContextMenu", 1.0),
            ("ControlRight", 1.0),
            ("ArrowLeft", 1.0),
            ("ArrowDown", 1.0),
            ("ArrowRight", 1.0),
        ],
    );
    keys
}

fn build_60() -> Vec<KeyGeom> {
    let mut keys = Vec::new();
    push_main_60_rows(&mut keys, 0.0, 0.0, 0, false);
    keys
}

fn build_pc122() -> Vec<KeyGeom> {
    let mut keys = Vec::new();
    // F13..F24 top row, F1..F12 second row over main block (12 keys each, grouped in 4s).
    let f_top = [
        "F13", "F14", "F15", "F16", "_", "F17", "F18", "F19", "F20", "_", "F21", "F22", "F23",
        "F24",
    ];
    let f_mid = [
        "F1", "F2", "F3", "F4", "_", "F5", "F6", "F7", "F8", "_", "F9", "F10", "F11", "F12",
    ];
    for (row_idx, names) in [(0, f_top), (1, f_mid)] {
        let y = row_idx as f32;
        let mut x = 3.5;
        let mut col = 0_u8;
        for name in names {
            if name == "_" {
                x += 0.5;
                continue;
            }
            keys.push(KeyGeom::new(
                x,
                y,
                1.0,
                1.0,
                name,
                spec_to_qmk(name),
                [row_idx as u8, col],
            ));
            x += 1.0;
            col += 1;
        }
    }
    // Left 2x5 macro/terminal function block.
    let left_block = [
        ("F13", "F14"),
        ("F15", "F16"),
        ("F17", "F18"),
        ("F19", "F20"),
        ("F21", "F22"),
    ];
    for (i, (a, b)) in left_block.into_iter().enumerate() {
        let y = 2.5 + i as f32;
        let row = (i + 2) as u8;
        keys.push(KeyGeom::new(0.0, y, 1.0, 1.0, a, spec_to_qmk(a), [row, 0]));
        keys.push(KeyGeom::new(1.0, y, 1.0, 1.0, b, spec_to_qmk(b), [row, 1]));
    }
    // Main 15u block shifted right to x=2.5, y=2.5 (with split LShift + IntlBackslash + 5-key bottom).
    push_row(
        &mut keys,
        2.5,
        2,
        2.5,
        &[
            ("Backquote", 1.0),
            ("Digit1", 1.0),
            ("Digit2", 1.0),
            ("Digit3", 1.0),
            ("Digit4", 1.0),
            ("Digit5", 1.0),
            ("Digit6", 1.0),
            ("Digit7", 1.0),
            ("Digit8", 1.0),
            ("Digit9", 1.0),
            ("Digit0", 1.0),
            ("Minus", 1.0),
            ("Equal", 1.0),
            ("Backspace", 2.0),
        ],
    );
    push_row(
        &mut keys,
        3.5,
        3,
        2.5,
        &[
            ("Tab", 1.5),
            ("KeyQ", 1.0),
            ("KeyW", 1.0),
            ("KeyE", 1.0),
            ("KeyR", 1.0),
            ("KeyT", 1.0),
            ("KeyY", 1.0),
            ("KeyU", 1.0),
            ("KeyI", 1.0),
            ("KeyO", 1.0),
            ("KeyP", 1.0),
            ("BracketLeft", 1.0),
            ("BracketRight", 1.0),
            ("Backslash", 1.5),
        ],
    );
    push_row(
        &mut keys,
        4.5,
        4,
        2.5,
        &[
            ("CapsLock", 1.75),
            ("KeyA", 1.0),
            ("KeyS", 1.0),
            ("KeyD", 1.0),
            ("KeyF", 1.0),
            ("KeyG", 1.0),
            ("KeyH", 1.0),
            ("KeyJ", 1.0),
            ("KeyK", 1.0),
            ("KeyL", 1.0),
            ("Semicolon", 1.0),
            ("Quote", 1.0),
            ("Enter", 2.25),
        ],
    );
    push_row(
        &mut keys,
        5.5,
        5,
        2.5,
        &[
            ("ShiftLeft", 1.25),
            ("IntlBackslash", 1.0),
            ("KeyZ", 1.0),
            ("KeyX", 1.0),
            ("KeyC", 1.0),
            ("KeyV", 1.0),
            ("KeyB", 1.0),
            ("KeyN", 1.0),
            ("KeyM", 1.0),
            ("Comma", 1.0),
            ("Period", 1.0),
            ("Slash", 1.0),
            ("ShiftRight", 2.75),
        ],
    );
    push_row(
        &mut keys,
        6.5,
        6,
        2.5,
        &[
            ("ControlLeft", 1.5),
            ("_", 1.0),
            ("AltLeft", 1.5),
            ("Space", 7.0),
            ("AltRight", 1.5),
            ("_", 1.0),
            ("ControlRight", 1.5),
        ],
    );
    // Nav bank (2x3 top + 5-key cross arrow cluster).
    push_row(
        &mut keys,
        2.5,
        2,
        18.0,
        &[("Insert", 1.0), ("Home", 1.0), ("PageUp", 1.0)],
    );
    push_row(
        &mut keys,
        3.5,
        3,
        18.0,
        &[("Delete", 1.0), ("End", 1.0), ("PageDown", 1.0)],
    );
    push_row(&mut keys, 4.5, 4, 18.0, &[("_", 1.0), ("ArrowUp", 1.0)]);
    push_row(
        &mut keys,
        5.5,
        5,
        18.0,
        &[
            ("ArrowLeft", 1.0),
            ("ContextMenu", 1.0),
            ("ArrowRight", 1.0),
        ],
    );
    push_row(&mut keys, 6.5, 6, 18.0, &[("_", 1.0), ("ArrowDown", 1.0)]);

    // 18-key terminal numpad (1u + and Field+ keys, 2u NumpadEnter, 2u 0).
    push_row(
        &mut keys,
        2.5,
        2,
        21.5,
        &[
            ("Escape", 1.0),
            ("NumLock", 1.0),
            ("NumpadDivide", 1.0),
            ("NumpadMultiply", 1.0),
        ],
    );
    push_row(
        &mut keys,
        3.5,
        3,
        21.5,
        &[
            ("Numpad7", 1.0),
            ("Numpad8", 1.0),
            ("Numpad9", 1.0),
            ("NumpadSubtract", 1.0),
        ],
    );
    keys.push(KeyGeom::new(
        21.5,
        4.5,
        1.0,
        1.0,
        "Numpad4",
        "KC_P4",
        [4, 18],
    ));
    keys.push(KeyGeom::new(
        22.5,
        4.5,
        1.0,
        1.0,
        "Numpad5",
        "KC_P5",
        [4, 19],
    ));
    keys.push(KeyGeom::new(
        23.5,
        4.5,
        1.0,
        1.0,
        "Numpad6",
        "KC_P6",
        [4, 20],
    ));
    keys.push(KeyGeom::new(
        24.5,
        4.5,
        1.0,
        1.0,
        "NumpadAdd",
        "KC_PPLS",
        [4, 21],
    ));
    push_row(
        &mut keys,
        5.5,
        5,
        21.5,
        &[
            ("Numpad1", 1.0),
            ("Numpad2", 1.0),
            ("Numpad3", 1.0),
            ("NumpadEnter", 1.0),
        ],
    );
    push_row(
        &mut keys,
        6.5,
        6,
        21.5,
        &[("Numpad0", 2.0), ("NumpadDecimal", 1.0)],
    );
    keys
}

fn build_alice_arisu() -> Vec<KeyGeom> {
    let mut keys = Vec::new();
    let (rx_l, ry_l, r_l) = (4.0_f32, 2.5_f32, 11.0_f32);
    let (rx_r, ry_r, r_r) = (12.2_f32, 2.5_f32, -11.0_f32);

    let add_half = |out: &mut Vec<KeyGeom>,
                    y: f32,
                    row: u8,
                    mut x: f32,
                    specs: &[(&str, f32)],
                    r: f32,
                    rx: f32,
                    ry: f32| {
        for (i, &(tok, w)) in specs.iter().enumerate() {
            if tok != "_" {
                out.push(
                    KeyGeom::new(x, y, w, 1.0, tok, spec_to_qmk(tok), [row, i as u8])
                        .rotated(r, rx, ry),
                );
            }
            x += w;
        }
    };

    // Row 0 (7 left + 8 right = 15)
    add_half(
        &mut keys,
        0.0,
        0,
        0.0,
        &[
            ("Escape", 1.0),
            ("Digit1", 1.0),
            ("Digit2", 1.0),
            ("Digit3", 1.0),
            ("Digit4", 1.0),
            ("Digit5", 1.0),
            ("Digit6", 1.0),
        ],
        r_l,
        rx_l,
        ry_l,
    );
    add_half(
        &mut keys,
        0.0,
        0,
        8.8,
        &[
            ("Digit7", 1.0),
            ("Digit8", 1.0),
            ("Digit9", 1.0),
            ("Digit0", 1.0),
            ("Minus", 1.0),
            ("Equal", 1.0),
            ("Backspace", 2.0),
            ("Delete", 1.0),
        ],
        r_r,
        rx_r,
        ry_r,
    );

    // Row 1 (7 left + 9 right = 16 -> total 31)
    add_half(
        &mut keys,
        1.0,
        1,
        0.0,
        &[
            ("Home", 1.0),
            ("Tab", 1.5),
            ("KeyQ", 1.0),
            ("KeyW", 1.0),
            ("KeyE", 1.0),
            ("KeyR", 1.0),
            ("KeyT", 1.0),
        ],
        r_l,
        rx_l,
        ry_l,
    );
    add_half(
        &mut keys,
        1.0,
        1,
        8.5,
        &[
            ("KeyY", 1.0),
            ("KeyU", 1.0),
            ("KeyI", 1.0),
            ("KeyO", 1.0),
            ("KeyP", 1.0),
            ("BracketLeft", 1.0),
            ("BracketRight", 1.0),
            ("Backslash", 1.5),
            ("PageUp", 1.0),
        ],
        r_r,
        rx_r,
        ry_r,
    );

    // Row 2 (7 left + 7 right = 14 -> total 45)
    add_half(
        &mut keys,
        2.0,
        2,
        0.0,
        &[
            ("End", 1.0),
            ("CapsLock", 1.75),
            ("KeyA", 1.0),
            ("KeyS", 1.0),
            ("KeyD", 1.0),
            ("KeyF", 1.0),
            ("KeyG", 1.0),
        ],
        r_l,
        rx_l,
        ry_l,
    );
    add_half(
        &mut keys,
        2.0,
        2,
        8.9,
        &[
            ("KeyH", 1.0),
            ("KeyJ", 1.0),
            ("KeyK", 1.0),
            ("KeyL", 1.0),
            ("Semicolon", 1.0),
            ("Quote", 1.0),
            ("Enter", 2.25),
            ("PageDown", 1.0),
        ],
        r_r,
        rx_r,
        ry_r,
    );
    // Keep 68 exact: remove PageDown from Row 2? Wait: 7+8=15 -> check bottom!
    // Wait: 15 (R0) + 16 (R1) + 15 (R2) + 14 (R3) + 8 (R4) = 68! Let's verify R3 & R4!
    // Row 3: 6 left (LShift 2.25 + Z X C V B) + 8 right (B2 N M , . / RShift 1.75 Up) = 14 -> total 60
    add_half(
        &mut keys,
        3.0,
        3,
        0.0,
        &[
            ("ShiftLeft", 2.25),
            ("KeyZ", 1.0),
            ("KeyX", 1.0),
            ("KeyC", 1.0),
            ("KeyV", 1.0),
            ("KeyB", 1.0),
        ],
        r_l,
        rx_l,
        ry_l,
    );
    add_half(
        &mut keys,
        3.0,
        3,
        8.3,
        &[
            ("KeyB", 1.0),
            ("KeyN", 1.0),
            ("KeyM", 1.0),
            ("Comma", 1.0),
            ("Period", 1.0),
            ("Slash", 1.0),
            ("ShiftRight", 1.75),
            ("ArrowUp", 1.0),
        ],
        r_r,
        rx_r,
        ry_r,
    );

    // Row 4: 4 left + 4 right = 8 -> total 68!
    add_half(
        &mut keys,
        4.0,
        4,
        0.0,
        &[
            ("ControlLeft", 1.25),
            ("AltLeft", 1.25),
            ("Space", 2.25),
            ("SuperLeft", 1.25),
        ],
        r_l,
        rx_l,
        ry_l,
    );
    add_half(
        &mut keys,
        4.0,
        4,
        9.1,
        &[
            ("Space", 2.75),
            ("AltRight", 1.25),
            ("ArrowLeft", 1.0),
            ("ArrowDown", 1.0),
            ("ArrowRight", 1.0),
        ],
        r_r,
        rx_r,
        ry_r,
    );
    // Note: Row 4 right has 5 keys -> 15+16+15+14+9 = 69 -> drop Delete from Row 0 to make 68!
    keys.remove(14);
    keys
}

fn build_planck() -> Vec<KeyGeom> {
    let mut keys = Vec::new();
    let rows = [
        [
            "Tab",
            "KeyQ",
            "KeyW",
            "KeyE",
            "KeyR",
            "KeyT",
            "KeyY",
            "KeyU",
            "KeyI",
            "KeyO",
            "KeyP",
            "Backspace",
        ],
        [
            "Escape",
            "KeyA",
            "KeyS",
            "KeyD",
            "KeyF",
            "KeyG",
            "KeyH",
            "KeyJ",
            "KeyK",
            "KeyL",
            "Semicolon",
            "Quote",
        ],
        [
            "ShiftLeft",
            "KeyZ",
            "KeyX",
            "KeyC",
            "KeyV",
            "KeyB",
            "KeyN",
            "KeyM",
            "Comma",
            "Period",
            "Slash",
            "Enter",
        ],
        [
            "ControlLeft",
            "SuperLeft",
            "AltLeft",
            "CapsLock",
            "AltRight",
            "Space",
            "Space",
            "ControlRight",
            "ArrowLeft",
            "ArrowDown",
            "ArrowUp",
            "ArrowRight",
        ],
    ];
    for (r, codes) in rows.iter().enumerate() {
        for (c, &code) in codes.iter().enumerate() {
            keys.push(KeyGeom::new(
                c as f32,
                r as f32,
                1.0,
                1.0,
                code,
                spec_to_qmk(code),
                [r as u8, c as u8],
            ));
        }
    }
    keys
}

fn col_stagger_6(col: usize) -> f32 {
    match col {
        0 | 1 => 0.36,
        2 => 0.14,
        3 => 0.0,
        4 => 0.14,
        _ => 0.28,
    }
}

fn push_split_col_rows(
    out: &mut Vec<KeyGeom>,
    [right_x, y_offset]: [f32; 2],
    stagger: impl Fn(usize) -> f32,
    left_rows: &[&[&str]],
    right_rows: &[&[&str]],
) {
    for (r, (left, right)) in left_rows.iter().zip(right_rows).enumerate() {
        for (c, &code) in left.iter().enumerate() {
            let y = y_offset + r as f32 + stagger(c);
            out.push(KeyGeom::new(
                c as f32,
                y,
                1.0,
                1.0,
                code,
                spec_to_qmk(code),
                [r as u8, c as u8],
            ));
        }
        for (c, &code) in right.iter().enumerate() {
            let mirror = right.len() - 1 - c;
            let y = y_offset + r as f32 + stagger(mirror);
            out.push(KeyGeom::new(
                right_x + c as f32,
                y,
                1.0,
                1.0,
                code,
                spec_to_qmk(code),
                [(r + left_rows.len() + 1) as u8, mirror as u8],
            ));
        }
    }
}

fn build_corne(six_col: bool) -> Vec<KeyGeom> {
    let mut keys = Vec::new();
    let right_x = if six_col { 9.2 } else { 8.2 };

    let l6: &[&[&str]] = &[
        &["Tab", "KeyQ", "KeyW", "KeyE", "KeyR", "KeyT"],
        &["ControlLeft", "KeyA", "KeyS", "KeyD", "KeyF", "KeyG"],
        &["ShiftLeft", "KeyZ", "KeyX", "KeyC", "KeyV", "KeyB"],
    ];
    let r6: &[&[&str]] = &[
        &["KeyY", "KeyU", "KeyI", "KeyO", "KeyP", "Backspace"],
        &["KeyH", "KeyJ", "KeyK", "KeyL", "Semicolon", "Quote"],
        &["KeyN", "KeyM", "Comma", "Period", "Slash", "Escape"],
    ];
    let l5: &[&[&str]] = &[
        &["KeyQ", "KeyW", "KeyE", "KeyR", "KeyT"],
        &["KeyA", "KeyS", "KeyD", "KeyF", "KeyG"],
        &["KeyZ", "KeyX", "KeyC", "KeyV", "KeyB"],
    ];
    let r5: &[&[&str]] = &[
        &["KeyY", "KeyU", "KeyI", "KeyO", "KeyP"],
        &["KeyH", "KeyJ", "KeyK", "KeyL", "Semicolon"],
        &["KeyN", "KeyM", "Comma", "Period", "Slash"],
    ];
    let stag = |c: usize| -> f32 {
        let full = if six_col { c } else { c + 1 };
        col_stagger_6(full)
    };
    push_split_col_rows(
        &mut keys,
        [right_x, 0.0],
        stag,
        if six_col { l6 } else { l5 },
        if six_col { r6 } else { r5 },
    );

    // 3 splayed thumbs per half.
    let lx_base = if six_col { 3.55 } else { 2.55 };
    let rx_base = right_x + 1.45;
    let l_thumbs = [
        (lx_base, 3.35, 1.0, 1.0, 0.0, "SuperLeft", "KC_LGUI"),
        (lx_base + 1.08, 3.50, 1.0, 1.0, 12.0, "AltLeft", "KC_LALT"),
        (lx_base + 2.15, 3.55, 1.0, 1.5, 24.0, "Space", "KC_SPC"),
    ];
    let r_thumbs = [
        (rx_base - 1.15, 3.55, 1.0, 1.5, -24.0, "Enter", "KC_ENT"),
        (rx_base - 0.08, 3.50, 1.0, 1.0, -12.0, "AltRight", "KC_RALT"),
        (rx_base + 1.0, 3.35, 1.0, 1.0, 0.0, "Backspace", "KC_BSPC"),
    ];
    for (i, (x, y, w, h, rot, code, qmk)) in l_thumbs.into_iter().enumerate() {
        keys.push(
            KeyGeom::new(x, y, w, h, code, qmk, [3, (3 + i) as u8]).rotated(
                rot,
                x + w * 0.5,
                y + h * 0.5,
            ),
        );
    }
    for (i, (x, y, w, h, rot, code, qmk)) in r_thumbs.into_iter().enumerate() {
        keys.push(
            KeyGeom::new(x, y, w, h, code, qmk, [7, (5 - i) as u8]).rotated(
                rot,
                x + w * 0.5,
                y + h * 0.5,
            ),
        );
    }
    keys
}

fn build_lily58() -> Vec<KeyGeom> {
    let mut keys = Vec::new();
    let l_rows: &[&[&str]] = &[
        &["Escape", "Digit1", "Digit2", "Digit3", "Digit4", "Digit5"],
        &["Tab", "KeyQ", "KeyW", "KeyE", "KeyR", "KeyT"],
        &["ControlLeft", "KeyA", "KeyS", "KeyD", "KeyF", "KeyG"],
    ];
    let r_rows: &[&[&str]] = &[
        &[
            "Digit6",
            "Digit7",
            "Digit8",
            "Digit9",
            "Digit0",
            "Backquote",
        ],
        &["KeyY", "KeyU", "KeyI", "KeyO", "KeyP", "Minus"],
        &["KeyH", "KeyJ", "KeyK", "KeyL", "Semicolon", "Quote"],
    ];
    let right_x = 9.6;
    push_split_col_rows(&mut keys, [right_x, 0.0], col_stagger_6, l_rows, r_rows);

    // Row 3: 6 left + inner left + inner right + 6 right
    let l3 = ["ShiftLeft", "KeyZ", "KeyX", "KeyC", "KeyV", "KeyB"];
    for (c, &code) in l3.iter().enumerate() {
        keys.push(KeyGeom::new(
            c as f32,
            3.0 + col_stagger_6(c),
            1.0,
            1.0,
            code,
            spec_to_qmk(code),
            [3, c as u8],
        ));
    }
    keys.push(KeyGeom::new(
        6.0,
        3.0,
        1.0,
        1.0,
        "BracketLeft",
        "KC_LBRC",
        [3, 6],
    ));
    keys.push(KeyGeom::new(
        right_x - 1.0,
        3.0,
        1.0,
        1.0,
        "BracketRight",
        "KC_RBRC",
        [8, 6],
    ));
    let r3 = ["KeyN", "KeyM", "Comma", "Period", "Slash", "ShiftRight"];
    for (c, &code) in r3.iter().enumerate() {
        keys.push(KeyGeom::new(
            right_x + c as f32,
            3.0 + col_stagger_6(5 - c),
            1.0,
            1.0,
            code,
            spec_to_qmk(code),
            [8, (5 - c) as u8],
        ));
    }

    // 4 splayed thumbs per half
    let l_thumbs = [
        (2.5, 4.35, 1.0, 1.0, 0.0, "AltLeft", "KC_LALT"),
        (3.55, 4.45, 1.0, 1.0, 8.0, "SuperLeft", "KC_LGUI"),
        (4.65, 4.55, 1.0, 1.0, 16.0, "CapsLock", "KC_CAPS"),
        (5.85, 4.45, 1.0, 1.5, 24.0, "Space", "KC_SPC"),
    ];
    let r_thumbs = [
        (right_x - 0.85, 4.45, 1.0, 1.5, -24.0, "Enter", "KC_ENT"),
        (
            right_x + 0.35,
            4.55,
            1.0,
            1.0,
            -16.0,
            "Backspace",
            "KC_BSPC",
        ),
        (right_x + 1.45, 4.45, 1.0, 1.0, -8.0, "AltRight", "KC_RALT"),
        (
            right_x + 2.5,
            4.35,
            1.0,
            1.0,
            0.0,
            "ControlRight",
            "KC_RCTL",
        ),
    ];
    for (i, (x, y, w, h, rot, code, qmk)) in l_thumbs.into_iter().enumerate() {
        keys.push(
            KeyGeom::new(x, y, w, h, code, qmk, [4, (2 + i) as u8]).rotated(
                rot,
                x + w * 0.5,
                y + h * 0.5,
            ),
        );
    }
    for (i, (x, y, w, h, rot, code, qmk)) in r_thumbs.into_iter().enumerate() {
        keys.push(
            KeyGeom::new(x, y, w, h, code, qmk, [9, (5 - i) as u8]).rotated(
                rot,
                x + w * 0.5,
                y + h * 0.5,
            ),
        );
    }
    keys
}

fn build_sofle() -> Vec<KeyGeom> {
    let mut keys = Vec::new();
    let l_rows: &[&[&str]] = &[
        &[
            "Backquote",
            "Digit1",
            "Digit2",
            "Digit3",
            "Digit4",
            "Digit5",
        ],
        &["Escape", "KeyQ", "KeyW", "KeyE", "KeyR", "KeyT"],
        &["Tab", "KeyA", "KeyS", "KeyD", "KeyF", "KeyG"],
    ];
    let r_rows: &[&[&str]] = &[
        &["Digit6", "Digit7", "Digit8", "Digit9", "Digit0", "Equal"],
        &["KeyY", "KeyU", "KeyI", "KeyO", "KeyP", "Backspace"],
        &["KeyH", "KeyJ", "KeyK", "KeyL", "Semicolon", "Quote"],
    ];
    let right_x = 9.8;
    push_split_col_rows(&mut keys, [right_x, 0.0], col_stagger_6, l_rows, r_rows);

    let l3 = ["ShiftLeft", "KeyZ", "KeyX", "KeyC", "KeyV", "KeyB"];
    for (c, &code) in l3.iter().enumerate() {
        keys.push(KeyGeom::new(
            c as f32,
            3.0 + col_stagger_6(c),
            1.0,
            1.0,
            code,
            spec_to_qmk(code),
            [3, c as u8],
        ));
    }
    let mut enc_l = KeyGeom::new(6.15, 3.1, 1.0, 1.0, "AudioVolumeMute", "KC_MUTE", [4, 0]);
    enc_l.encoder = true;
    keys.push(enc_l);
    let mut enc_r = KeyGeom::new(
        right_x - 1.15,
        3.1,
        1.0,
        1.0,
        "AudioVolumeMute",
        "KC_MUTE",
        [9, 0],
    );
    enc_r.encoder = true;
    keys.push(enc_r);
    let r3 = ["KeyN", "KeyM", "Comma", "Period", "Slash", "ShiftRight"];
    for (c, &code) in r3.iter().enumerate() {
        keys.push(KeyGeom::new(
            right_x + c as f32,
            3.0 + col_stagger_6(5 - c),
            1.0,
            1.0,
            code,
            spec_to_qmk(code),
            [8, (5 - c) as u8],
        ));
    }

    // 5 thumbs per half
    let l_thumbs = [
        (1.5, 4.35, 1.0, 1.0, 0.0, "SuperLeft", "KC_LGUI"),
        (2.55, 4.38, 1.0, 1.0, 6.0, "AltLeft", "KC_LALT"),
        (3.6, 4.44, 1.0, 1.0, 12.0, "ControlLeft", "KC_LCTL"),
        (4.7, 4.52, 1.0, 1.0, 18.0, "CapsLock", "KC_CAPS"),
        (5.85, 4.58, 1.0, 1.0, 24.0, "Space", "KC_SPC"),
    ];
    let r_thumbs = [
        (right_x - 0.85, 4.58, 1.0, 1.0, -24.0, "Enter", "KC_ENT"),
        (right_x + 0.3, 4.52, 1.0, 1.0, -18.0, "Backspace", "KC_BSPC"),
        (
            right_x + 1.4,
            4.44,
            1.0,
            1.0,
            -12.0,
            "ControlRight",
            "KC_RCTL",
        ),
        (right_x + 2.45, 4.38, 1.0, 1.0, -6.0, "AltRight", "KC_RALT"),
        (right_x + 3.5, 4.35, 1.0, 1.0, 0.0, "SuperRight", "KC_RGUI"),
    ];
    for (i, (x, y, w, h, rot, code, qmk)) in l_thumbs.into_iter().enumerate() {
        keys.push(
            KeyGeom::new(x, y, w, h, code, qmk, [4, (1 + i) as u8]).rotated(
                rot,
                x + w * 0.5,
                y + h * 0.5,
            ),
        );
    }
    for (i, (x, y, w, h, rot, code, qmk)) in r_thumbs.into_iter().enumerate() {
        keys.push(
            KeyGeom::new(x, y, w, h, code, qmk, [9, (5 - i) as u8]).rotated(
                rot,
                x + w * 0.5,
                y + h * 0.5,
            ),
        );
    }
    keys
}

fn ergodox_col_y(c: usize) -> f32 {
    match c {
        0 => 0.375,
        1 => 0.375,
        2 => 0.125,
        3 => 0.0,
        4 => 0.125,
        _ => 0.25,
    }
}

fn build_ergodox() -> Vec<KeyGeom> {
    let left_columns = [0.0, 1.5, 2.5, 3.5, 4.5, 5.5, 6.5];
    let l_rows: &[&[&str]] = &[
        &[
            "Equal", "Digit1", "Digit2", "Digit3", "Digit4", "Digit5", "Escape",
        ],
        &["Tab", "KeyQ", "KeyW", "KeyE", "KeyR", "KeyT", "BracketLeft"],
        &["CapsLock", "KeyA", "KeyS", "KeyD", "KeyF", "KeyG"],
        &[
            "ShiftLeft",
            "KeyZ",
            "KeyX",
            "KeyC",
            "KeyV",
            "KeyB",
            "Backslash",
        ],
        &[
            "Backquote",
            "IntlBackslash",
            "AltLeft",
            "ArrowLeft",
            "ArrowRight",
        ],
    ];
    let r_rows: &[&[&str]] = &[
        &[
            "Minus",
            "Digit6",
            "Digit7",
            "Digit8",
            "Digit9",
            "Digit0",
            "Backspace",
        ],
        &[
            "BracketRight",
            "KeyY",
            "KeyU",
            "KeyI",
            "KeyO",
            "KeyP",
            "Backslash",
        ],
        &["KeyH", "KeyJ", "KeyK", "KeyL", "Semicolon", "Quote"],
        &[
            "CapsLock",
            "KeyN",
            "KeyM",
            "Comma",
            "Period",
            "Slash",
            "ShiftRight",
        ],
        &[
            "ArrowUp",
            "ArrowDown",
            "BracketLeft",
            "BracketRight",
            "Enter",
        ],
    ];

    // Thumb positions and matrix rows in canonical QMK LAYOUT_ergodox order.
    // The thumb column is 5 on each half.
    let left_thumbs = [
        (6.5, 4.6, 1.0, "ControlLeft", 5),
        (7.5, 4.6, 1.0, "AltLeft", 6),
        (7.5, 5.6, 1.0, "Home", 4),
        (5.5, 5.6, 2.0, "Space", 3),
        (6.5, 5.6, 2.0, "Backspace", 2),
        (7.5, 6.6, 1.0, "End", 1),
    ];
    let right_thumbs = [
        (10.5, 4.6, 1.0, "AltRight", 7),
        (11.5, 4.6, 1.0, "ControlRight", 8),
        (10.5, 5.6, 1.0, "PageUp", 9),
        (10.5, 6.6, 1.0, "PageDown", 12),
        (11.5, 5.6, 2.0, "Enter", 11),
        (12.5, 5.6, 2.0, "Delete", 10),
    ];

    let mut keys = Vec::new();
    let halves = [
        (l_rows, [0; 5], left_thumbs),
        (r_rows, [0, 0, 1, 0, 2], right_thumbs),
    ];
    // QMK takes the left rows and thumbs before the right rows and thumbs.
    for (half, (rows, first_columns, thumbs)) in halves.into_iter().enumerate() {
        let right = half == 1;
        for (row_index, (row, first_col)) in rows.iter().zip(first_columns).enumerate() {
            for (offset, &code) in row.iter().enumerate() {
                let col = offset + first_col;
                let from_outer_edge = if right { 6 - col } else { col };
                let x = if right {
                    11.5 + col as f32
                } else {
                    left_columns[col]
                };
                let width = if from_outer_edge == 0 { 1.5 } else { 1.0 };
                let baseline = row_index as f32 + ergodox_col_y(from_outer_edge);
                let (y, height) = match (row_index, from_outer_edge) {
                    (1, 6) => (baseline, 1.5),
                    (3, 6) => (2.75, 1.5),
                    _ => (baseline, 1.0),
                };
                let matrix = [(half * 7 + col) as u8, row_index as u8];
                keys.push(KeyGeom::new(
                    x,
                    y,
                    width,
                    height,
                    code,
                    spec_to_qmk(code),
                    matrix,
                ));
            }
        }
        let (rotation, rx) = if right { (-22.0, 12.5) } else { (22.0, 6.5) };
        for (x, y, height, code, matrix_row) in thumbs {
            keys.push(
                KeyGeom::new(x, y, 1.0, height, code, spec_to_qmk(code), [matrix_row, 5])
                    .rotated(rotation, rx, 5.4),
            );
        }
    }
    keys
}

fn build_voyager() -> Vec<KeyGeom> {
    let mut keys = Vec::new();
    let l_rows: &[&[&str]] = &[
        &["Equal", "Digit1", "Digit2", "Digit3", "Digit4", "Digit5"],
        &["Tab", "KeyQ", "KeyW", "KeyE", "KeyR", "KeyT"],
        &["Escape", "KeyA", "KeyS", "KeyD", "KeyF", "KeyG"],
        &["ShiftLeft", "KeyZ", "KeyX", "KeyC", "KeyV", "KeyB"],
    ];
    let r_rows: &[&[&str]] = &[
        &["Digit6", "Digit7", "Digit8", "Digit9", "Digit0", "Minus"],
        &["KeyY", "KeyU", "KeyI", "KeyO", "KeyP", "Backslash"],
        &["KeyH", "KeyJ", "KeyK", "KeyL", "Semicolon", "Quote"],
        &["KeyN", "KeyM", "Comma", "Period", "Slash", "ShiftRight"],
    ];
    let right_x = 9.0;
    push_split_col_rows(&mut keys, [right_x, 0.0], col_stagger_6, l_rows, r_rows);
    let thumbs = [
        (5.05, 4.35, 1.0, 1.25, 10.0, "Space", "KC_SPC", 4, 4),
        (6.18, 4.55, 1.0, 1.25, 20.0, "Tab", "KC_TAB", 4, 5),
        (
            right_x - 1.18,
            4.55,
            1.0,
            1.25,
            -20.0,
            "Enter",
            "KC_ENT",
            9,
            0,
        ),
        (
            right_x - 0.05,
            4.35,
            1.0,
            1.25,
            -10.0,
            "Backspace",
            "KC_BSPC",
            9,
            1,
        ),
    ];
    for (x, y, w, h, rot, code, qmk, r, c) in thumbs {
        keys.push(KeyGeom::new(x, y, w, h, code, qmk, [r, c]).rotated(
            rot,
            x + w * 0.5,
            y + h * 0.5,
        ));
    }
    keys
}

fn build_moonlander() -> Vec<KeyGeom> {
    let mut keys = Vec::new();
    let right_x = 11.2;
    let l_rows: &[&[&str]] = &[
        &[
            "Equal",
            "Digit1",
            "Digit2",
            "Digit3",
            "Digit4",
            "Digit5",
            "ArrowLeft",
        ],
        &["Tab", "KeyQ", "KeyW", "KeyE", "KeyR", "KeyT", "Home"],
        &["CapsLock", "KeyA", "KeyS", "KeyD", "KeyF", "KeyG", "End"],
    ];
    let r_rows: &[&[&str]] = &[
        &[
            "ArrowRight",
            "Digit6",
            "Digit7",
            "Digit8",
            "Digit9",
            "Digit0",
            "Minus",
        ],
        &[
            "PageUp",
            "KeyY",
            "KeyU",
            "KeyI",
            "KeyO",
            "KeyP",
            "Backslash",
        ],
        &[
            "PageDown",
            "KeyH",
            "KeyJ",
            "KeyK",
            "KeyL",
            "Semicolon",
            "Quote",
        ],
    ];
    for (r, (left, right)) in l_rows.iter().zip(r_rows).enumerate() {
        for (c, &lc) in left.iter().enumerate() {
            let y = r as f32 + ergodox_col_y(c);
            keys.push(KeyGeom::new(
                c as f32,
                y,
                1.0,
                1.0,
                lc,
                spec_to_qmk(lc),
                [r as u8, c as u8],
            ));
        }
        for (c, &rc) in right.iter().enumerate() {
            let y = r as f32 + ergodox_col_y(6 - c);
            keys.push(KeyGeom::new(
                right_x + c as f32,
                y,
                1.0,
                1.0,
                rc,
                spec_to_qmk(rc),
                [(r + 6) as u8, c as u8],
            ));
        }
    }
    let l3 = ["ShiftLeft", "KeyZ", "KeyX", "KeyC", "KeyV", "KeyB"];
    let r3 = ["KeyN", "KeyM", "Comma", "Period", "Slash", "ShiftRight"];
    for (c, &code) in l3.iter().enumerate() {
        keys.push(KeyGeom::new(
            c as f32,
            3.0 + ergodox_col_y(c),
            1.0,
            1.0,
            code,
            spec_to_qmk(code),
            [3, c as u8],
        ));
    }
    for (c, &code) in r3.iter().enumerate() {
        keys.push(KeyGeom::new(
            right_x + 1.0 + c as f32,
            3.0 + ergodox_col_y(5 - c),
            1.0,
            1.0,
            code,
            spec_to_qmk(code),
            [9, c as u8],
        ));
    }
    let l4 = [
        "ControlLeft",
        "Backquote",
        "IntlBackslash",
        "ArrowUp",
        "ArrowDown",
    ];
    let r4 = [
        "ArrowUp",
        "ArrowDown",
        "BracketLeft",
        "BracketRight",
        "ControlRight",
    ];
    for (c, &code) in l4.iter().enumerate() {
        keys.push(KeyGeom::new(
            c as f32,
            4.0 + ergodox_col_y(c),
            1.0,
            1.0,
            code,
            spec_to_qmk(code),
            [4, c as u8],
        ));
    }
    for (c, &code) in r4.iter().enumerate() {
        keys.push(KeyGeom::new(
            right_x + 2.0 + c as f32,
            4.0 + ergodox_col_y(4 - c),
            1.0,
            1.0,
            code,
            spec_to_qmk(code),
            [10, c as u8],
        ));
    }
    // 4-key thumb piano per half (3 angled thumb keys + 1 inner red key)
    let lt = [
        (5.5, 4.4, 1.0, 1.5, 18.0, "Space", "KC_SPC"),
        (6.6, 4.7, 1.0, 1.5, 24.0, "Backspace", "KC_BSPC"),
        (7.7, 5.0, 1.0, 1.5, 30.0, "AltLeft", "KC_LALT"),
        (7.2, 3.6, 1.25, 1.0, 20.0, "Escape", "KC_ESC"),
    ];
    let rt = [
        (right_x + 0.5, 4.4, 1.0, 1.5, -18.0, "Enter", "KC_ENT"),
        (right_x - 0.6, 4.7, 1.0, 1.5, -24.0, "Delete", "KC_DEL"),
        (right_x - 1.7, 5.0, 1.0, 1.5, -30.0, "AltRight", "KC_RALT"),
        (
            right_x - 1.45,
            3.6,
            1.25,
            1.0,
            -20.0,
            "SuperRight",
            "KC_RGUI",
        ),
    ];
    for (i, (x, y, w, h, rot, code, qmk)) in lt.into_iter().enumerate() {
        keys.push(KeyGeom::new(x, y, w, h, code, qmk, [5, i as u8]).rotated(
            rot,
            x + w * 0.5,
            y + h * 0.5,
        ));
    }
    for (i, (x, y, w, h, rot, code, qmk)) in rt.into_iter().enumerate() {
        keys.push(KeyGeom::new(x, y, w, h, code, qmk, [11, i as u8]).rotated(
            rot,
            x + w * 0.5,
            y + h * 0.5,
        ));
    }
    keys
}

fn dactyl_stagger(col: usize, cols: usize) -> f32 {
    let idx = if cols == 5 { col + 1 } else { col };
    col_stagger_6(idx)
}

fn add_6_key_thumb_wells(
    out: &mut Vec<KeyGeom>,
    rx_l: f32,
    ry: f32,
    rx_r: f32,
    row_l: u8,
    row_r: u8,
) {
    let lt = [
        (rx_l - 1.35, ry - 0.3, 1.0, 1.0, "ControlLeft", "KC_LCTL"),
        (rx_l - 0.3, ry - 0.3, 1.0, 1.0, "AltLeft", "KC_LALT"),
        (rx_l - 1.35, ry + 0.75, 1.0, 1.0, "Home", "KC_HOME"),
        (rx_l - 0.3, ry + 0.75, 1.0, 1.0, "End", "KC_END"),
        (rx_l + 0.85, ry - 0.1, 1.0, 1.5, "Space", "KC_SPC"),
        (rx_l + 1.9, ry - 0.1, 1.0, 1.5, "Backspace", "KC_BSPC"),
    ];
    let rt = [
        (rx_r + 0.3, ry - 0.3, 1.0, 1.0, "AltRight", "KC_RALT"),
        (rx_r + 1.35, ry - 0.3, 1.0, 1.0, "ControlRight", "KC_RCTL"),
        (rx_r + 0.3, ry + 0.75, 1.0, 1.0, "PageUp", "KC_PGUP"),
        (rx_r + 1.35, ry + 0.75, 1.0, 1.0, "PageDown", "KC_PGDN"),
        (rx_r - 1.9, ry - 0.1, 1.0, 1.5, "Delete", "KC_DEL"),
        (rx_r - 0.85, ry - 0.1, 1.0, 1.5, "Enter", "KC_ENT"),
    ];
    for (i, (x, y, w, h, code, qmk)) in lt.into_iter().enumerate() {
        out.push(
            KeyGeom::new(x, y, w, h, code, qmk, [row_l, i as u8]).rotated(18.0, rx_l, ry + 0.3),
        );
    }
    for (i, (x, y, w, h, code, qmk)) in rt.into_iter().enumerate() {
        out.push(
            KeyGeom::new(x, y, w, h, code, qmk, [row_r, i as u8]).rotated(-18.0, rx_r, ry + 0.3),
        );
    }
}

fn build_ferris_sweep() -> Vec<KeyGeom> {
    let mut keys = Vec::new();
    let stagger = [0.93_f32, 0.31, 0.0, 0.28, 0.42];
    let l_rows: &[&[&str]] = &[
        &["KeyQ", "KeyW", "KeyE", "KeyR", "KeyT"],
        &["KeyA", "KeyS", "KeyD", "KeyF", "KeyG"],
        &["KeyZ", "KeyX", "KeyC", "KeyV", "KeyB"],
    ];
    let r_rows: &[&[&str]] = &[
        &["KeyY", "KeyU", "KeyI", "KeyO", "KeyP"],
        &["KeyH", "KeyJ", "KeyK", "KeyL", "Semicolon"],
        &["KeyN", "KeyM", "Comma", "Period", "Slash"],
    ];
    for r in 0..3 {
        for c in 0..5 {
            let code = l_rows[r][c];
            keys.push(KeyGeom::new(
                c as f32,
                r as f32 + stagger[c],
                1.0,
                1.0,
                code,
                spec_to_qmk(code),
                [r as u8, c as u8],
            ));
        }
        for c in 0..5 {
            let code = r_rows[r][c];
            keys.push(KeyGeom::new(
                7.0 + c as f32,
                r as f32 + stagger[4 - c],
                1.0,
                1.0,
                code,
                spec_to_qmk(code),
                [(r + 4) as u8, c as u8],
            ));
        }
    }
    let thumbs = [
        (3.5, 3.75, "Backspace", "KC_BSPC", 3_u8, 0_u8),
        (4.5, 4.0, "Tab", "KC_TAB", 3, 1),
        (6.5, 4.0, "Space", "KC_SPC", 7, 0),
        (7.5, 3.75, "Enter", "KC_ENT", 7, 1),
    ];
    for (x, y, code, qmk, mr, mc) in thumbs {
        keys.push(KeyGeom::new(x, y, 1.0, 1.0, code, qmk, [mr, mc]));
    }
    keys
}

fn build_dactyl(main_rows: usize, cols: usize) -> Vec<KeyGeom> {
    let mut keys = Vec::new();
    let right_x = if cols == 5 { 11.2 } else { 12.4 };
    let l5: &[&[&str]] = &[
        &["KeyQ", "KeyW", "KeyE", "KeyR", "KeyT"],
        &["KeyA", "KeyS", "KeyD", "KeyF", "KeyG"],
        &["KeyZ", "KeyX", "KeyC", "KeyV", "KeyB"],
    ];
    let r5: &[&[&str]] = &[
        &["KeyY", "KeyU", "KeyI", "KeyO", "KeyP"],
        &["KeyH", "KeyJ", "KeyK", "KeyL", "Semicolon"],
        &["KeyN", "KeyM", "Comma", "Period", "Slash"],
    ];
    let l6_4: &[&[&str]] = &[
        &["Equal", "Digit1", "Digit2", "Digit3", "Digit4", "Digit5"],
        &["Tab", "KeyQ", "KeyW", "KeyE", "KeyR", "KeyT"],
        &["Escape", "KeyA", "KeyS", "KeyD", "KeyF", "KeyG"],
        &["ShiftLeft", "KeyZ", "KeyX", "KeyC", "KeyV", "KeyB"],
    ];
    let r6_4: &[&[&str]] = &[
        &["Digit6", "Digit7", "Digit8", "Digit9", "Digit0", "Minus"],
        &["KeyY", "KeyU", "KeyI", "KeyO", "KeyP", "Backslash"],
        &["KeyH", "KeyJ", "KeyK", "KeyL", "Semicolon", "Quote"],
        &["KeyN", "KeyM", "Comma", "Period", "Slash", "ShiftRight"],
    ];
    let l6_5: &[&[&str]] = &[
        &["F1", "F2", "F3", "F4", "F5", "F6"],
        &["Equal", "Digit1", "Digit2", "Digit3", "Digit4", "Digit5"],
        &["Tab", "KeyQ", "KeyW", "KeyE", "KeyR", "KeyT"],
        &["Escape", "KeyA", "KeyS", "KeyD", "KeyF", "KeyG"],
        &["ShiftLeft", "KeyZ", "KeyX", "KeyC", "KeyV", "KeyB"],
    ];
    let r6_5: &[&[&str]] = &[
        &["F7", "F8", "F9", "F10", "F11", "F12"],
        &["Digit6", "Digit7", "Digit8", "Digit9", "Digit0", "Minus"],
        &["KeyY", "KeyU", "KeyI", "KeyO", "KeyP", "Backslash"],
        &["KeyH", "KeyJ", "KeyK", "KeyL", "Semicolon", "Quote"],
        &["KeyN", "KeyM", "Comma", "Period", "Slash", "ShiftRight"],
    ];
    let (l_src, r_src) = match (main_rows, cols) {
        (3, 5) => (l5, r5),
        (4, 6) => (l6_4, r6_4),
        _ => (l6_5, r6_5),
    };
    for (r, (left, right)) in l_src.iter().zip(r_src).enumerate() {
        for (c, &lc) in left.iter().enumerate() {
            let y = r as f32 + dactyl_stagger(c, cols);
            keys.push(KeyGeom::new(
                c as f32,
                y,
                1.0,
                1.0,
                lc,
                spec_to_qmk(lc),
                [r as u8, c as u8],
            ));
        }
        for (c, &rc) in right.iter().enumerate() {
            let mirror = cols - 1 - c;
            let y = r as f32 + dactyl_stagger(mirror, cols);
            keys.push(KeyGeom::new(
                right_x + c as f32,
                y,
                1.0,
                1.0,
                rc,
                spec_to_qmk(rc),
                [(r + main_rows + 2) as u8, c as u8],
            ));
        }
    }
    // Bottom 2L + 2R well keys
    let by = main_rows as f32 + 0.15;
    let l_bot = [(1.0, "Backquote"), (2.0, "CapsLock")];
    let r_bot = [
        (right_x + cols as f32 - 3.0, "BracketLeft"),
        (right_x + cols as f32 - 2.0, "BracketRight"),
    ];
    for (i, (x, code)) in l_bot.into_iter().enumerate() {
        keys.push(KeyGeom::new(
            x,
            by + dactyl_stagger(1 + i, cols),
            1.0,
            1.0,
            code,
            spec_to_qmk(code),
            [main_rows as u8, (1 + i) as u8],
        ));
    }
    for (i, (x, code)) in r_bot.into_iter().enumerate() {
        keys.push(KeyGeom::new(
            x,
            by + dactyl_stagger(2 - i, cols),
            1.0,
            1.0,
            code,
            spec_to_qmk(code),
            [(main_rows * 2 + 2) as u8, (2 + i) as u8],
        ));
    }
    let rx_l = cols as f32 - 0.2;
    let rx_r = right_x + 0.2;
    add_6_key_thumb_wells(
        &mut keys,
        rx_l,
        main_rows as f32 + 1.45,
        rx_r,
        (main_rows + 1) as u8,
        (main_rows * 2 + 3) as u8,
    );
    keys
}

fn build_kinesis_adv2() -> Vec<KeyGeom> {
    let mut keys = Vec::new();
    // 18 compact F-keys across top (9 left + 9 right)
    let lf = ["Escape", "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8"];
    let rf = [
        "F9",
        "F10",
        "F11",
        "F12",
        "PrintScreen",
        "ScrollLock",
        "Pause",
        "NumLock",
        "Delete",
    ];
    let right_x = 13.6;
    for (i, &c) in lf.iter().enumerate() {
        keys.push(KeyGeom::new(
            i as f32 * 0.68,
            0.0,
            0.65,
            0.75,
            c,
            spec_to_qmk(c),
            [0, i as u8],
        ));
    }
    for (i, &c) in rf.iter().enumerate() {
        keys.push(KeyGeom::new(
            right_x + i as f32 * 0.68,
            0.0,
            0.65,
            0.75,
            c,
            spec_to_qmk(c),
            [6, i as u8],
        ));
    }
    let l_rows: &[&[&str]] = &[
        &["Equal", "Digit1", "Digit2", "Digit3", "Digit4", "Digit5"],
        &["Tab", "KeyQ", "KeyW", "KeyE", "KeyR", "KeyT"],
        &["CapsLock", "KeyA", "KeyS", "KeyD", "KeyF", "KeyG"],
        &["ShiftLeft", "KeyZ", "KeyX", "KeyC", "KeyV", "KeyB"],
    ];
    let r_rows: &[&[&str]] = &[
        &["Digit6", "Digit7", "Digit8", "Digit9", "Digit0", "Minus"],
        &["KeyY", "KeyU", "KeyI", "KeyO", "KeyP", "Backslash"],
        &["KeyH", "KeyJ", "KeyK", "KeyL", "Semicolon", "Quote"],
        &["KeyN", "KeyM", "Comma", "Period", "Slash", "ShiftRight"],
    ];
    push_split_col_rows(&mut keys, [right_x, 1.1], col_stagger_6, l_rows, r_rows);
    let l_bot = ["Backquote", "IntlBackslash", "ArrowLeft", "ArrowRight"];
    let r_bot = ["ArrowUp", "ArrowDown", "BracketLeft", "BracketRight"];
    for (i, &c) in l_bot.iter().enumerate() {
        keys.push(KeyGeom::new(
            1.0 + i as f32,
            5.15 + col_stagger_6(1 + i),
            1.0,
            1.0,
            c,
            spec_to_qmk(c),
            [5, (1 + i) as u8],
        ));
    }
    for (i, &c) in r_bot.iter().enumerate() {
        keys.push(KeyGeom::new(
            right_x + 1.0 + i as f32,
            5.15 + col_stagger_6(4 - i),
            1.0,
            1.0,
            c,
            spec_to_qmk(c),
            [11, (1 + i) as u8],
        ));
    }
    // The thumb clusters have three 1u switches in a column beside two
    // taller switches. Keep the kint36 LAYOUT order here.
    let thumb_switches = [
        (5.25, 6.0, 1.0, "ControlLeft"),
        (6.25, 6.0, 1.0, "AltLeft"),
        (12.6, 6.0, 1.0, "SuperRight"),
        (13.6, 6.0, 1.0, "ControlRight"),
        (6.25, 7.0, 1.0, "Home"),
        (12.6, 7.0, 1.0, "PageUp"),
        (4.25, 7.0, 2.0, "Backspace"),
        (5.25, 7.0, 2.0, "Delete"),
        (6.25, 8.0, 1.0, "End"),
        (12.6, 8.0, 1.0, "PageDown"),
        (13.6, 7.0, 2.0, "Enter"),
        (14.6, 7.0, 2.0, "Space"),
    ];
    for (x, y, h, code) in thumb_switches {
        keys.push(KeyGeom::new(x, y, 1.0, h, code, spec_to_qmk(code), [0, 0]));
    }
    keys
}

fn build_kinesis_360() -> Vec<KeyGeom> {
    let mut keys = Vec::new();
    let right_x = 13.4;
    let l_rows: &[&[&str]] = &[
        &[
            "Equal", "Digit1", "Digit2", "Digit3", "Digit4", "Digit5", "Home",
        ],
        &["Tab", "KeyQ", "KeyW", "KeyE", "KeyR", "KeyT", "End"],
        &["Escape", "KeyA", "KeyS", "KeyD", "KeyF", "KeyG", "CapsLock"],
    ];
    let r_rows: &[&[&str]] = &[
        &[
            "PageUp", "Digit6", "Digit7", "Digit8", "Digit9", "Digit0", "Minus",
        ],
        &[
            "PageDown",
            "KeyY",
            "KeyU",
            "KeyI",
            "KeyO",
            "KeyP",
            "Backslash",
        ],
        &[
            "BracketLeft",
            "KeyH",
            "KeyJ",
            "KeyK",
            "KeyL",
            "Semicolon",
            "Quote",
        ],
    ];
    for (r, (left, right)) in l_rows.iter().zip(r_rows).enumerate() {
        for (c, &lc) in left.iter().enumerate() {
            keys.push(KeyGeom::new(
                c as f32,
                r as f32 + ergodox_col_y(c),
                1.0,
                1.0,
                lc,
                spec_to_qmk(lc),
                [r as u8, c as u8],
            ));
        }
        for (c, &rc) in right.iter().enumerate() {
            keys.push(KeyGeom::new(
                right_x + c as f32,
                r as f32 + ergodox_col_y(6 - c),
                1.0,
                1.0,
                rc,
                spec_to_qmk(rc),
                [(r + 6) as u8, c as u8],
            ));
        }
    }
    let l3 = ["ShiftLeft", "KeyZ", "KeyX", "KeyC", "KeyV", "KeyB"];
    let r3 = ["KeyN", "KeyM", "Comma", "Period", "Slash", "ShiftRight"];
    for (c, &lc) in l3.iter().enumerate() {
        keys.push(KeyGeom::new(
            c as f32,
            3.0 + ergodox_col_y(c),
            1.0,
            1.0,
            lc,
            spec_to_qmk(lc),
            [3, c as u8],
        ));
    }
    for (c, &rc) in r3.iter().enumerate() {
        keys.push(KeyGeom::new(
            right_x + 1.0 + c as f32,
            3.0 + ergodox_col_y(5 - c),
            1.0,
            1.0,
            rc,
            spec_to_qmk(rc),
            [9, (c + 1) as u8],
        ));
    }
    let l4 = [
        "ControlLeft",
        "Backquote",
        "IntlBackslash",
        "ArrowLeft",
        "ArrowRight",
    ];
    let r4 = [
        "ArrowUp",
        "ArrowDown",
        "BracketLeft",
        "BracketRight",
        "ControlRight",
    ];
    for (c, &lc) in l4.iter().enumerate() {
        keys.push(KeyGeom::new(
            c as f32,
            4.0 + ergodox_col_y(c),
            1.0,
            1.0,
            lc,
            spec_to_qmk(lc),
            [4, c as u8],
        ));
    }
    for (c, &rc) in r4.iter().enumerate() {
        keys.push(KeyGeom::new(
            right_x + 2.0 + c as f32,
            4.0 + ergodox_col_y(4 - c),
            1.0,
            1.0,
            rc,
            spec_to_qmk(rc),
            [10, (c + 2) as u8],
        ));
    }
    add_6_key_thumb_wells(&mut keys, 7.4, 5.85, right_x - 0.4, 5, 11);
    keys
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_boards_have_expected_key_counts_and_no_overlaps() {
        let expected = [
            (BoardId::Ansi104, 104),
            (BoardId::Iso105, 105),
            (BoardId::TklAnsi, 87),
            (BoardId::TklIso, 88),
            (BoardId::Compact75, 84),
            (BoardId::Compact65, 68),
            (BoardId::Ansi60, 61),
            (BoardId::Pc122, 122),
            (BoardId::AliceArisu, 68),
            (BoardId::Planck4x12, 48),
            (BoardId::Corne42, 42),
            (BoardId::Corne36, 36),
            (BoardId::FerrisSweep, 34),
            (BoardId::Lily58, 58),
            (BoardId::Sofle, 60),
            (BoardId::Ergodox, 76),
            (BoardId::ZsaVoyager, 52),
            (BoardId::ZsaMoonlander, 72),
            (BoardId::DactylManuform4x5, 46),
            (BoardId::DactylManuform5x6, 64),
            (BoardId::DactylManuform6x6, 76),
            (BoardId::KinesisAdvantage2, 86),
            (BoardId::KinesisAdvantage360, 76),
        ];
        assert_eq!(expected.len(), ALL_BOARDS.len());

        for (id, count) in expected {
            let def = id.build();
            assert_eq!(def.keys.len(), count, "{:?} key count mismatch", id);
            assert!(def.bounds[2] > def.bounds[0] && def.bounds[3] > def.bounds[1]);
            for (i, k) in def.keys.iter().enumerate() {
                assert_eq!(k.index, i);
                assert!(k.w > 0. && k.h > 0.);
            }
            for i in 0..def.keys.len() {
                for j in (i + 1)..def.keys.len() {
                    let a = def.keys[i].center_units();
                    let b = def.keys[j].center_units();
                    let d = (a[0] - b[0]).hypot(a[1] - b[1]);
                    assert!(
                        d >= 0.55,
                        "{:?} keys #{i} ({}) and #{j} ({}) overlap: d={d:.3}",
                        id,
                        def.keys[i].default_code,
                        def.keys[j].default_code
                    );
                }
            }
        }
    }

    #[test]
    fn only_verified_boards_supply_unique_firmware_addresses() {
        use std::collections::BTreeSet;
        for id in ALL_BOARDS {
            let board = id.build();
            let addresses: BTreeSet<_> = board.keys.iter().filter_map(|key| key.matrix).collect();
            let expected = if id.has_verified_matrix() {
                board.keys.len()
            } else {
                0
            };
            assert_eq!(addresses.len(), expected, "{id:?}");
        }
        let lily = BoardId::Lily58.build();
        for (index, address) in [
            (6, [5, 5]),
            (42, [4, 5]),
            (43, [9, 5]),
            (50, [4, 1]),
            (57, [9, 1]),
        ] {
            assert_eq!(lily.keys[index].matrix, Some(address));
        }
        assert_eq!(BoardId::Corne36.build().keys[0].matrix, Some([0, 1]));
        assert_eq!(BoardId::Planck4x12.build().keys[39].matrix, Some([7, 3]));
    }

    #[test]
    fn unrelated_numbers_and_conflicting_key_counts_are_not_board_hints() {
        for hint in [
            "totem",
            "totem-corne",
            "cantor",
            "profile_360_122_75_65_60",
            "sofleish",
        ] {
            assert_eq!(BoardId::guess_from_hint(hint, None), None, "{hint}");
        }
        assert_eq!(BoardId::guess_from_hint("Totem", Some(38)), None);
        assert_eq!(BoardId::guess_from_hint("corne", Some(34)), None);
        assert_eq!(BoardId::guess_from_hint("sofle", Some(58)), None);
    }

    #[test]
    fn board_hint_detection_matches_common_qmk_zmk_names() {
        assert_eq!(
            BoardId::guess_from_hint("crkbd/rev1", Some(42)),
            Some(BoardId::Corne42)
        );
        assert_eq!(
            BoardId::guess_from_hint("crkbd", Some(36)),
            Some(BoardId::Corne36)
        );
        assert_eq!(
            BoardId::guess_from_hint("ferris/sweep", Some(34)),
            Some(BoardId::FerrisSweep)
        );
        assert_eq!(
            BoardId::guess_from_hint("lily58/rev1", None),
            Some(BoardId::Lily58)
        );
        assert_eq!(
            BoardId::guess_from_hint("sofle/rev1", None),
            Some(BoardId::Sofle)
        );
        assert_eq!(
            BoardId::guess_from_hint("zsa/voyager", None),
            Some(BoardId::ZsaVoyager)
        );
        assert_eq!(
            BoardId::guess_from_hint("zsa/moonlander", None),
            Some(BoardId::ZsaMoonlander)
        );
        assert_eq!(
            BoardId::guess_from_hint("ergodox_ez", None),
            Some(BoardId::Ergodox)
        );
        assert_eq!(
            BoardId::guess_from_hint("handwired/dactyl_manuform/5x6", None),
            Some(BoardId::DactylManuform5x6)
        );
        assert_eq!(
            BoardId::guess_from_hint("kinesis/adv360", None),
            Some(BoardId::KinesisAdvantage360)
        );
        assert_eq!(
            BoardId::guess_from_hint("ibm/model_m_122", None),
            Some(BoardId::Pc122)
        );
        assert_eq!(
            BoardId::guess_from_hint("fate/arisu", None),
            Some(BoardId::AliceArisu)
        );
    }
}
