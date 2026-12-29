//! Generic cavity geometry. Product references and contact data live in parts.
use super::{p, s};
use crate::model::{
    ConnectorDef, Family, Gender, GenderLabels, OutlineKind, PinGeom, PinProfile, PinRole,
    PinShape::*,
};
const ROW: &[PinGeom] = &[
    p("1", -0.42, 0., KeyedSquare),
    p("2", 0.42, 0., KeyedSquare),
];
const COL: &[PinGeom] = &[
    p("1", 0., -0.46, KeyedSquare),
    p("2", 0., 0.46, KeyedChamfer),
];
const TWO: &[PinProfile] = &[PinProfile {
    id: "generic",
    name: "Unassigned pair",
    summary: "Check cavity numbers on the actual housing. Geometry is illustrative.",
    signals: &[
        s("1", PinRole::Data, None, ""),
        s("2", PinRole::Data, None, ""),
    ],
}];
const FOUR: &[PinProfile] = &[PinProfile {
    id: "generic",
    name: "Unassigned",
    summary: "Schematic only. Verify keying and cavity order.",
    signals: &[
        s("1", PinRole::Data, None, ""),
        s("2", PinRole::Data, None, ""),
        s("3", PinRole::Data, None, ""),
        s("4", PinRole::Data, None, ""),
    ],
}];
const BASE: ConnectorDef = ConnectorDef {
    id: "jst_ph2",
    name: "JST PH · 2 positions",
    short_name: "JST PH",
    family: Family::Field,
    canonical_gender: Gender::Plug,
    gender_labels: GenderLabels::HEADER,
    outline: OutlineKind::AtxHousing {
        latch_top: true,
        has_sense_row: false,
    },
    aspect: 1.65,
    description: "Crimp housing and mating header. Confirm contact orientation on the assembly drawing.",
    keywords: "jst battery electronics housing crimp",
    pins: ROW,
    profiles: TWO,
};
const ROUND: ConnectorDef = ConnectorDef {
    id: "m12_4",
    name: "M12 · 4 positions",
    short_name: "M12",
    gender_labels: GenderLabels::STANDARD,
    outline: OutlineKind::Circular {
        notch_top: true,
        latch_top: false,
    },
    aspect: 1.,
    description: "Industrial circular sensor connector. Verify coding before use.",
    keywords: "sensor industrial field",
    pins: &[
        p("1", -0.43, -0.43, Round),
        p("2", 0.43, -0.43, Round),
        p("3", 0.43, 0.43, Round),
        p("4", -0.43, 0.43, Round),
    ],
    profiles: FOUR,
    ..BASE
};
const AUTO: ConnectorDef = ConnectorDef {
    id: "dt2",
    name: "DEUTSCH DT · 2 positions",
    short_name: "DT",
    gender_labels: GenderLabels::INLINE,
    pins: &[p("1", -0.42, 0., Round), p("2", 0.42, 0., Round)],
    description: "Sealed automotive pair. Socket contacts in the plug, pin contacts in the receptacle.",
    keywords: "te automotive sealed dt06 dt04 crimp plug",
    ..BASE
};
pub(super) static CONNECTORS: &[ConnectorDef] = &[
    BASE,
    ConnectorDef {
        id: "jst_xh2",
        name: "JST XH · 2 positions",
        short_name: "JST XH",
        ..BASE
    },
    ConnectorDef {
        id: "jst_sh2",
        name: "JST SH · 2 positions",
        short_name: "JST SH",
        ..BASE
    },
    ConnectorDef {
        id: "microfit2",
        name: "Molex Micro-Fit 3.0 · 2 positions",
        short_name: "Micro-Fit",
        gender_labels: GenderLabels::INLINE,
        pins: COL,
        aspect: 0.72,
        keywords: "molex 43025 43020 microfit",
        description: "Dual-row crimp housing pair.",
        ..BASE
    },
    ConnectorDef {
        id: "minifit2",
        name: "Molex Mini-Fit Jr. · 2 positions",
        short_name: "Mini-Fit",
        gender_labels: GenderLabels::INLINE,
        pins: COL,
        aspect: 0.72,
        keywords: "molex minifit",
        description: "Generic dual-row housing.",
        ..BASE
    },
    AUTO,
    ConnectorDef {
        id: "dtm2",
        name: "DEUTSCH DTM · 2 positions",
        short_name: "DTM",
        keywords: "automotive sealed",
        ..AUTO
    },
    ConnectorDef {
        id: "dtp2",
        name: "DEUTSCH DTP · 2 positions",
        short_name: "DTP",
        keywords: "automotive sealed",
        ..AUTO
    },
    ConnectorDef {
        id: "superseal2",
        name: "Superseal · 2 positions",
        short_name: "Superseal",
        keywords: "automotive sealed",
        ..AUTO
    },
    ConnectorDef {
        id: "weatherpack2",
        name: "Weather Pack · 2 positions",
        short_name: "Weather Pack",
        keywords: "automotive sealed",
        ..AUTO
    },
    ROUND,
    ConnectorDef {
        id: "m8_4",
        name: "M8 · 4 positions",
        short_name: "M8",
        ..ROUND
    },
    ConnectorDef {
        id: "header4",
        name: "Single row header · 4 positions",
        short_name: "Header",
        description: "Four unassigned contacts on one row.",
        keywords: "dupont uart i2c gpio",
        aspect: 3.,
        pins: &[
            p("1", -0.75, 0., Square),
            p("2", -0.25, 0., Square),
            p("3", 0.25, 0., Square),
            p("4", 0.75, 0., Square),
        ],
        profiles: FOUR,
        outline: OutlineKind::IdcHeader {
            notch_top: false,
            red_stripe_bottom: false,
        },
        ..BASE
    },
];
