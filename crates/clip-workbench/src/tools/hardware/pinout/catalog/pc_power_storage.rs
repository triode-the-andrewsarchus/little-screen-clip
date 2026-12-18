//! ATX power cords (24/20-pin, EPS/CPU 8/4-pin, PCIe 6/8/12VHPWR, Molex, Berg, SATA Power)
//! and legacy/modern internal storage interfaces (IDE 40/44-pin, SATA Data).

use super::super::model::{
    ConnectorDef, Family, Gender, GenderLabels, OutlineKind, PinGeom, PinProfile, PinRole::*,
    PinShape::*, PinSignal,
};

const fn p(number: &'static str, x: f32, y: f32, shape: super::super::model::PinShape) -> PinGeom {
    PinGeom {
        number,
        x,
        y,
        shape,
    }
}

const fn s(
    name: &'static str,
    role: super::super::model::PinRole,
    wire_color: Option<&'static str>,
    note: &'static str,
) -> PinSignal {
    PinSignal {
        name,
        role,
        wire_color,
        note,
    }
}

// --- ATX 24-Pin Main Motherboard Power ---
// Canonical Plug (Cable) Mating Face, Latch at TOP:
// Top row (latch side): 13..=24 L->R
// Bottom row: 1..=12 L->R
// Keying (square vs chamfered per Molex Mini-Fit Jr ATX24 spec):
// Top row (13..24): 13=Sq, 14=Ch, 15=Ch, 16=Sq, 17=Ch, 18=Sq, 19=Ch, 20=Sq, 21=Sq, 22=Ch, 23=Ch, 24=Sq
// Bottom row (1..12): 1=Sq, 2=Ch, 3=Ch, 4=Sq, 5=Sq, 6=Ch, 7=Ch, 8=Sq, 9=Sq, 10=Ch, 11=Ch, 12=Sq
static ATX24_PINS: &[PinGeom] = &[
    // Bottom row 1..12
    p("1", -0.85, 0.34, KeyedSquare),
    p("2", -0.70, 0.34, KeyedChamfer),
    p("3", -0.54, 0.34, KeyedChamfer),
    p("4", -0.39, 0.34, KeyedSquare),
    p("5", -0.23, 0.34, KeyedSquare),
    p("6", -0.08, 0.34, KeyedChamfer),
    p("7", 0.08, 0.34, KeyedChamfer),
    p("8", 0.23, 0.34, KeyedSquare),
    p("9", 0.39, 0.34, KeyedSquare),
    p("10", 0.54, 0.34, KeyedChamfer),
    p("11", 0.70, 0.34, KeyedChamfer),
    p("12", 0.85, 0.34, KeyedSquare),
    // Top row 13..24 (latch side)
    p("13", -0.85, -0.24, KeyedSquare),
    p("14", -0.70, -0.24, KeyedChamfer),
    p("15", -0.54, -0.24, KeyedChamfer),
    p("16", -0.39, -0.24, KeyedSquare),
    p("17", -0.23, -0.24, KeyedChamfer),
    p("18", -0.08, -0.24, KeyedSquare),
    p("19", 0.08, -0.24, KeyedChamfer),
    p("20", 0.23, -0.24, KeyedSquare),
    p("21", 0.39, -0.24, KeyedSquare),
    p("22", 0.54, -0.24, KeyedChamfer),
    p("23", 0.70, -0.24, KeyedChamfer),
    p("24", 0.85, -0.24, KeyedSquare),
];
static ATX24_SIGS: &[PinSignal] = &[
    s("+3.3V", PowerPos, Some("Orange"), "+3.3V rail"),
    s("+3.3V", PowerPos, Some("Orange"), "+3.3V rail"),
    s("GND", Ground, Some("Black"), "Common Ground"),
    s("+5V", PowerPos, Some("Red"), "+5V rail"),
    s("GND", Ground, Some("Black"), "Common Ground"),
    s("+5V", PowerPos, Some("Red"), "+5V rail"),
    s("GND", Ground, Some("Black"), "Common Ground"),
    s(
        "PWR_OK",
        Control,
        Some("Gray"),
        "Power Good (+5V when rails stable)",
    ),
    s("+5VSB", PowerPos, Some("Purple"), "+5V Standby (always on)"),
    s("+12V", PowerPos, Some("Yellow"), "+12V main rail"),
    s(
        "+12V",
        PowerPos,
        Some("Yellow"),
        "+12V (on 20+4 extra 4-pin block)",
    ),
    s(
        "+3.3V",
        PowerPos,
        Some("Orange"),
        "+3.3V (on 20+4 extra 4-pin block)",
    ),
    s(
        "+3.3V / Sense",
        PowerPos,
        Some("Orange"),
        "+3.3V + optional Brown 3.3V sense",
    ),
    s("-12V", PowerNeg, Some("Blue"), "-12V rail"),
    s("GND", Ground, Some("Black"), "Common Ground"),
    s(
        "PS_ON#",
        Control,
        Some("Green"),
        "Active-low PSU turn-on (bridge 16↔17 to bench test)",
    ),
    s(
        "GND",
        Ground,
        Some("Black"),
        "Common Ground (next to PS_ON# on latch side)",
    ),
    s("GND", Ground, Some("Black"), "Common Ground"),
    s("GND", Ground, Some("Black"), "Common Ground"),
    s(
        "Reserved (-5V)",
        NcKey,
        Some("White"),
        "Removed in ATX 2.0+; NC on modern PSUs",
    ),
    s("+5V", PowerPos, Some("Red"), "+5V rail"),
    s("+5V", PowerPos, Some("Red"), "+5V rail"),
    s(
        "+5V",
        PowerPos,
        Some("Red"),
        "+5V (on 20+4 extra 4-pin block)",
    ),
    s(
        "GND",
        Ground,
        Some("Black"),
        "Common Ground (on 20+4 extra 4-pin block)",
    ),
];
static ATX24_PROFS: &[PinProfile] = &[PinProfile {
    id: "atx24",
    name: "ATX12V 2.x / ATX 3.x 24-Pin",
    summary: "Latch TOP on Plug mating face: Pins 13–24 top row (16=PS_ON# Green, 17=GND), 1–12 bottom",
    signals: ATX24_SIGS,
}];

// --- ATX 20-Pin Legacy ---
static ATX20_PINS: &[PinGeom] = &[
    p("1", -0.82, 0.34, KeyedSquare),
    p("2", -0.64, 0.34, KeyedChamfer),
    p("3", -0.46, 0.34, KeyedChamfer),
    p("4", -0.27, 0.34, KeyedSquare),
    p("5", -0.09, 0.34, KeyedSquare),
    p("6", 0.09, 0.34, KeyedChamfer),
    p("7", 0.27, 0.34, KeyedChamfer),
    p("8", 0.46, 0.34, KeyedSquare),
    p("9", 0.64, 0.34, KeyedSquare),
    p("10", 0.82, 0.34, KeyedChamfer),
    p("11", -0.82, -0.24, KeyedSquare),
    p("12", -0.64, -0.24, KeyedChamfer),
    p("13", -0.46, -0.24, KeyedChamfer),
    p("14", -0.27, -0.24, KeyedSquare),
    p("15", -0.09, -0.24, KeyedChamfer),
    p("16", 0.09, -0.24, KeyedSquare),
    p("17", 0.27, -0.24, KeyedChamfer),
    p("18", 0.46, -0.24, KeyedSquare),
    p("19", 0.64, -0.24, KeyedSquare),
    p("20", 0.82, -0.24, KeyedChamfer),
];
static ATX20_SIGS: &[PinSignal] = &[
    s("+3.3V", PowerPos, Some("Orange"), "+3.3V"),
    s("+3.3V", PowerPos, Some("Orange"), "+3.3V"),
    s("GND", Ground, Some("Black"), "Ground"),
    s("+5V", PowerPos, Some("Red"), "+5V"),
    s("GND", Ground, Some("Black"), "Ground"),
    s("+5V", PowerPos, Some("Red"), "+5V"),
    s("GND", Ground, Some("Black"), "Ground"),
    s("PWR_OK", Control, Some("Gray"), "Power Good"),
    s("+5VSB", PowerPos, Some("Purple"), "+5V Standby"),
    s("+12V", PowerPos, Some("Yellow"), "+12V"),
    s("+3.3V", PowerPos, Some("Orange"), "+3.3V"),
    s("-12V", PowerNeg, Some("Blue"), "-12V"),
    s("GND", Ground, Some("Black"), "Ground"),
    s(
        "PS_ON#",
        Control,
        Some("Green"),
        "Power Supply On (Pin 14 on 20-pin!)",
    ),
    s("GND", Ground, Some("Black"), "Ground"),
    s("GND", Ground, Some("Black"), "Ground"),
    s("GND", Ground, Some("Black"), "Ground"),
    s(
        "-5V",
        PowerNeg,
        Some("White"),
        "-5V (ISA slots on legacy boards)",
    ),
    s("+5V", PowerPos, Some("Red"), "+5V"),
    s("+5V", PowerPos, Some("Red"), "+5V"),
];
static ATX20_PROFS: &[PinProfile] = &[PinProfile {
    id: "atx20",
    name: "ATX 20-Pin (ATX 1.x)",
    summary: "Legacy 20-pin motherboard main power (Pin 14 = PS_ON#, Pin 18 = −5V)",
    signals: ATX20_SIGS,
}];

// --- EPS / ATX12V 8-Pin CPU (4+4) ---
// Canonical Plug Mating Face, Latch UP: Top row 5..8 (+12V), Bottom row 1..4 (GND)
static EPS8_PINS: &[PinGeom] = &[
    p("1", -0.60, 0.34, KeyedChamfer),
    p("2", -0.20, 0.34, KeyedSquare),
    p("3", 0.20, 0.34, KeyedSquare),
    p("4", 0.60, 0.34, KeyedChamfer),
    p("5", -0.60, -0.24, KeyedSquare),
    p("6", -0.20, -0.24, KeyedChamfer),
    p("7", 0.20, -0.24, KeyedChamfer),
    p("8", 0.60, -0.24, KeyedSquare),
];
static EPS8_SIGS: &[PinSignal] = &[
    s(
        "GND",
        Ground,
        Some("Black"),
        "Ground (bottom row = all GND)",
    ),
    s("GND", Ground, Some("Black"), "Ground"),
    s("GND", Ground, Some("Black"), "Ground"),
    s("GND", Ground, Some("Black"), "Ground"),
    s(
        "+12V",
        PowerPos,
        Some("Yellow"),
        "+12V CPU rail (latch side row = all +12V!)",
    ),
    s("+12V", PowerPos, Some("Yellow"), "+12V CPU rail"),
    s("+12V", PowerPos, Some("Yellow"), "+12V CPU rail"),
    s("+12V", PowerPos, Some("Yellow"), "+12V CPU rail"),
];
static EPS8_PROFS: &[PinProfile] = &[PinProfile {
    id: "eps8",
    name: "EPS-12V 8-Pin CPU (4+4)",
    summary: "POLARITY OPPOSITE TO PCIe 8-PIN! Latch row (5–8) = +12V, opposite row (1–4) = GND",
    signals: EPS8_SIGS,
}];

// --- ATX12V 4-Pin P4 CPU ---
static ATX4_PINS: &[PinGeom] = &[
    p("1", -0.34, 0.34, KeyedChamfer),
    p("2", 0.34, 0.34, KeyedSquare),
    p("3", -0.34, -0.24, KeyedSquare),
    p("4", 0.34, -0.24, KeyedChamfer),
];
static ATX4_SIGS: &[PinSignal] = &[
    s("GND", Ground, Some("Black"), "Ground (away from latch)"),
    s("GND", Ground, Some("Black"), "Ground (away from latch)"),
    s("+12V", PowerPos, Some("Yellow"), "+12V (latch side)"),
    s("+12V", PowerPos, Some("Yellow"), "+12V (latch side)"),
];
static ATX4_PROFS: &[PinProfile] = &[PinProfile {
    id: "p4",
    name: "ATX 4-Pin CPU (P4)",
    summary: "Latch row (3, 4) = +12V; bottom row (1, 2) = GND",
    signals: ATX4_SIGS,
}];

// --- PCIe 6-Pin GPU ---
static PCIE6_PINS: &[PinGeom] = &[
    p("1", -0.50, 0.34, KeyedSquare),
    p("2", 0.0, 0.34, KeyedChamfer),
    p("3", 0.50, 0.34, KeyedChamfer),
    p("4", -0.50, -0.24, KeyedChamfer),
    p("5", 0.0, -0.24, KeyedSquare),
    p("6", 0.50, -0.24, KeyedChamfer),
];
static PCIE6_SIGS: &[PinSignal] = &[
    s("+12V", PowerPos, Some("Yellow"), "+12V (opposite latch)"),
    s(
        "+12V / NC",
        PowerPos,
        Some("Yellow"),
        "+12V (or NC on minimal 75W)",
    ),
    s("+12V", PowerPos, Some("Yellow"), "+12V"),
    s("GND", Ground, Some("Black"), "Ground (latch side)"),
    s("SENSE0", Ground, Some("Black"), "Ground / Sense"),
    s("GND", Ground, Some("Black"), "Ground (latch side)"),
];
static PCIE6_PROFS: &[PinProfile] = &[PinProfile {
    id: "pcie6",
    name: "PCIe 6-Pin GPU (75W)",
    summary: "Latch row (4–6) = GND/Sense; bottom row (1–3) = +12V",
    signals: PCIE6_SIGS,
}];

// --- PCIe 8-Pin GPU (6+2) ---
static PCIE8_PINS: &[PinGeom] = &[
    p("1", -0.60, 0.34, KeyedSquare),
    p("2", -0.20, 0.34, KeyedSquare),
    p("3", 0.20, 0.34, KeyedChamfer),
    p("4", 0.60, 0.34, KeyedChamfer),
    p("5", -0.60, -0.24, KeyedChamfer),
    p("6", -0.20, -0.24, KeyedSquare),
    p("7", 0.20, -0.24, KeyedChamfer),
    p("8", 0.60, -0.24, KeyedChamfer),
];
static PCIE8_SIGS: &[PinSignal] = &[
    s(
        "+12V",
        PowerPos,
        Some("Yellow"),
        "+12V (pins 1–3 opposite latch)",
    ),
    s("+12V", PowerPos, Some("Yellow"), "+12V"),
    s("+12V", PowerPos, Some("Yellow"), "+12V"),
    s(
        "SENSE1 (GND)",
        Control,
        Some("Black"),
        "150W cable detect (grounded by 8-pin/6+2 plug)",
    ),
    s("GND", Ground, Some("Black"), "Ground (pins 5–8 latch side)"),
    s(
        "SENSE0 (GND)",
        Control,
        Some("Black"),
        "PCIe presence sense (grounded)",
    ),
    s("GND", Ground, Some("Black"), "Ground"),
    s("GND", Ground, Some("Black"), "Ground"),
];
static PCIE8_PROFS: &[PinProfile] = &[PinProfile {
    id: "pcie8",
    name: "PCIe 8-Pin GPU (150W · 6+2)",
    summary: "POLARITY OPPOSITE TO EPS CPU! Pins 1–3 (+12V), Pin 4 (Sense/GND), Pins 5–8 (GND)",
    signals: PCIE8_SIGS,
}];

// --- PCIe 12VHPWR / 12V-2x6 (16-pin CEM 5.0/5.1) ---
// Canonical Plug Mating Face, Latch UP:
// Top smaller sense row: S1..S4 L->R
// Middle power row: P1..P6 (+12V)
// Bottom power row: P7..P12 (GND)
static PCIE16_PINS: &[PinGeom] = &[
    p("S1", -0.42, -0.46, Pad),
    p("S2", -0.14, -0.46, Pad),
    p("S3", 0.14, -0.46, Pad),
    p("S4", 0.42, -0.46, Pad),
    p("P1", -0.70, -0.02, KeyedSquare),
    p("P2", -0.42, -0.02, KeyedSquare),
    p("P3", -0.14, -0.02, KeyedSquare),
    p("P4", 0.14, -0.02, KeyedSquare),
    p("P5", 0.42, -0.02, KeyedSquare),
    p("P6", 0.70, -0.02, KeyedSquare),
    p("P7", -0.70, 0.46, KeyedSquare),
    p("P8", -0.42, 0.46, KeyedSquare),
    p("P9", -0.14, 0.46, KeyedSquare),
    p("P10", 0.14, 0.46, KeyedSquare),
    p("P11", 0.42, 0.46, KeyedSquare),
    p("P12", 0.70, 0.46, KeyedSquare),
];
static PCIE16_SIGS: &[PinSignal] = &[
    s(
        "CARD_CBL_PRES#",
        Control,
        None,
        "S4/S1 sideband: Cable presence detect (recessed in 12V-2x6)",
    ),
    s(
        "CARD_PWR_STABLE",
        Control,
        None,
        "Optional GPU power-stable feedback",
    ),
    s(
        "SENSE0 (LS0)",
        Control,
        Some("Black"),
        "GND+GND on S1/S2 = 600W; Open+GND = 450W",
    ),
    s(
        "SENSE1 (LS1)",
        Control,
        Some("Black"),
        "GND+Open = 300W; Open+Open = 150W",
    ),
    s(
        "+12V",
        PowerPos,
        Some("Yellow"),
        "+12V power pin 1 (up to 9.2A/pin)",
    ),
    s("+12V", PowerPos, Some("Yellow"), "+12V power pin 2"),
    s("+12V", PowerPos, Some("Yellow"), "+12V power pin 3"),
    s("+12V", PowerPos, Some("Yellow"), "+12V power pin 4"),
    s("+12V", PowerPos, Some("Yellow"), "+12V power pin 5"),
    s("+12V", PowerPos, Some("Yellow"), "+12V power pin 6"),
    s("GND", Ground, Some("Black"), "Ground return pin 7"),
    s("GND", Ground, Some("Black"), "Ground return pin 8"),
    s("GND", Ground, Some("Black"), "Ground return pin 9"),
    s("GND", Ground, Some("Black"), "Ground return pin 10"),
    s("GND", Ground, Some("Black"), "Ground return pin 11"),
    s("GND", Ground, Some("Black"), "Ground return pin 12"),
];
static PCIE16_PROFS: &[PinProfile] = &[PinProfile {
    id: "12vhpwr",
    name: "PCIe 12VHPWR / 12V-2x6 (600W)",
    summary: "Latch TOP: 4 Sense pins above 6× +12V (middle) and 6× GND (bottom)",
    signals: PCIE16_SIGS,
}];

// --- Molex 4-Pin (Drive Power) ---
static MOLEX4_PINS: &[PinGeom] = &[
    p("1", -0.66, 0.0, Round),
    p("2", -0.22, 0.0, Round),
    p("3", 0.22, 0.0, Round),
    p("4", 0.66, 0.0, Round),
];
static MOLEX4_SIGS: &[PinSignal] = &[
    s("+12V", PowerPos, Some("Yellow"), "+12V DC"),
    s("GND", Ground, Some("Black"), "Ground"),
    s("GND", Ground, Some("Black"), "Ground"),
    s("+5V", PowerPos, Some("Red"), "+5V DC"),
];
static MOLEX4_PROFS: &[PinProfile] = &[PinProfile {
    id: "molex4",
    name: "Molex 8981 4-Pin Peripheral",
    summary: "1=+12V (Yellow), 2=GND (Black), 3=GND (Black), 4=+5V (Red) — chamfered top edges",
    signals: MOLEX4_SIGS,
}];

// --- Berg 4-Pin (Floppy) ---
static BERG4_PINS: &[PinGeom] = &[
    p("1", -0.66, 0.0, Round),
    p("2", -0.22, 0.0, Round),
    p("3", 0.22, 0.0, Round),
    p("4", 0.66, 0.0, Round),
];
static BERG4_SIGS: &[PinSignal] = &[
    s(
        "+5V",
        PowerPos,
        Some("Red"),
        "+5V (note reversed polarity vs Molex!)",
    ),
    s("GND", Ground, Some("Black"), "Ground"),
    s("GND", Ground, Some("Black"), "Ground"),
    s("+12V", PowerPos, Some("Yellow"), "+12V"),
];
static BERG4_PROFS: &[PinProfile] = &[PinProfile {
    id: "berg4",
    name: "Berg 4-Pin Mini-Power (Floppy)",
    summary: "1=+5V (Red), 2=GND, 3=GND, 4=+12V (Yellow)",
    signals: BERG4_SIGS,
}];

// --- SATA Data (7-Pin) ---
static SATA_DATA_PINS: &[PinGeom] = &[
    p("1", -0.72, 0.0, Blade),
    p("2", -0.48, 0.0, Blade),
    p("3", -0.24, 0.0, Blade),
    p("4", 0.0, 0.0, Blade),
    p("5", 0.24, 0.0, Blade),
    p("6", 0.48, 0.0, Blade),
    p("7", 0.72, 0.0, Blade),
];
static SATA_DATA_SIGS: &[PinSignal] = &[
    s("GND", Ground, Some("Black"), "Ground (long contact)"),
    s(
        "TX+ (A+)",
        DiffPos,
        Some("Red"),
        "Transmit + (host -> device; swapped in cable)",
    ),
    s("TX− (A−)", DiffNeg, Some("Orange"), "Transmit −"),
    s("GND", Ground, Some("Black"), "Ground"),
    s("RX− (B−)", DiffNeg, Some("Blue"), "Receive −"),
    s("RX+ (B+)", DiffPos, Some("White"), "Receive +"),
    s("GND", Ground, Some("Black"), "Ground"),
];
static SATA_DATA_PROFS: &[PinProfile] = &[PinProfile {
    id: "sata7",
    name: "SATA Data 7-Pin (L-Keyed)",
    summary: "Differential TX± & RX± separated by 3 longer ground pins",
    signals: SATA_DATA_SIGS,
}];

// --- SATA Power (15-Pin) ---
static SATA_PWR_PINS: &[PinGeom] = &[
    p("1", -0.84, 0.0, Blade),
    p("2", -0.72, 0.0, Blade),
    p("3", -0.60, 0.0, Blade),
    p("4", -0.48, 0.0, Blade),
    p("5", -0.36, 0.0, Blade),
    p("6", -0.24, 0.0, Blade),
    p("7", -0.12, 0.0, Blade),
    p("8", 0.0, 0.0, Blade),
    p("9", 0.12, 0.0, Blade),
    p("10", 0.24, 0.0, Blade),
    p("11", 0.36, 0.0, Blade),
    p("12", 0.48, 0.0, Blade),
    p("13", 0.60, 0.0, Blade),
    p("14", 0.72, 0.0, Blade),
    p("15", 0.84, 0.0, Blade),
];
static SATA_PWR_SIGS: &[PinSignal] = &[
    s("V33 (+3.3V)", PowerPos, Some("Orange"), "+3.3V"),
    s("V33 (+3.3V)", PowerPos, Some("Orange"), "+3.3V"),
    s(
        "PWDIS / V33",
        Control,
        Some("Orange"),
        "SATA 3.3 Power Disable (PWDIS) or +3.3V precharge",
    ),
    s("GND", Ground, Some("Black"), "Ground (long stagger)"),
    s("GND", Ground, Some("Black"), "Ground"),
    s("GND", Ground, Some("Black"), "Ground"),
    s("V5 (+5V)", PowerPos, Some("Red"), "+5V precharge"),
    s("V5 (+5V)", PowerPos, Some("Red"), "+5V"),
    s("V5 (+5V)", PowerPos, Some("Red"), "+5V"),
    s("GND", Ground, Some("Black"), "Ground"),
    s(
        "DAS / DSS",
        Control,
        None,
        "Device Activity Signal / Staggered Spinup Disable",
    ),
    s("GND", Ground, Some("Black"), "Ground (long stagger)"),
    s("V12 (+12V)", PowerPos, Some("Yellow"), "+12V precharge"),
    s("V12 (+12V)", PowerPos, Some("Yellow"), "+12V"),
    s("V12 (+12V)", PowerPos, Some("Yellow"), "+12V"),
];
static SATA_PWR_PROFS: &[PinProfile] = &[PinProfile {
    id: "sata15",
    name: "SATA Power 15-Pin",
    summary: "Three groups of 3 pins per rail (+3.3V, +5V, +12V); Pin 3 = PWDIS on SATA 3.3 drives",
    signals: SATA_PWR_SIGS,
}];

// --- IDE / PATA 40-Pin IDC ---
static IDE40_PINS: &[PinGeom] = &[
    p("1", -0.88, -0.26, Square),
    p("3", -0.78, -0.26, Round),
    p("5", -0.69, -0.26, Round),
    p("7", -0.60, -0.26, Round),
    p("9", -0.51, -0.26, Round),
    p("11", -0.41, -0.26, Round),
    p("13", -0.32, -0.26, Round),
    p("15", -0.23, -0.26, Round),
    p("17", -0.14, -0.26, Round),
    p("19", -0.04, -0.26, Round),
    p("21", 0.04, -0.26, Round),
    p("23", 0.14, -0.26, Round),
    p("25", 0.23, -0.26, Round),
    p("27", 0.32, -0.26, Round),
    p("29", 0.41, -0.26, Round),
    p("31", 0.51, -0.26, Round),
    p("33", 0.60, -0.26, Round),
    p("35", 0.69, -0.26, Round),
    p("37", 0.78, -0.26, Round),
    p("39", 0.88, -0.26, Round),
    p("2", -0.88, 0.26, Round),
    p("4", -0.78, 0.26, Round),
    p("6", -0.69, 0.26, Round),
    p("8", -0.60, 0.26, Round),
    p("10", -0.51, 0.26, Round),
    p("12", -0.41, 0.26, Round),
    p("14", -0.32, 0.26, Round),
    p("16", -0.23, 0.26, Round),
    p("18", -0.14, 0.26, Round),
    p("20", -0.04, 0.26, MissingKey),
    p("22", 0.04, 0.26, Round),
    p("24", 0.14, 0.26, Round),
    p("26", 0.23, 0.26, Round),
    p("28", 0.32, 0.26, Round),
    p("30", 0.41, 0.26, Round),
    p("32", 0.51, 0.26, Round),
    p("34", 0.60, 0.26, Round),
    p("36", 0.69, 0.26, Round),
    p("38", 0.78, 0.26, Round),
    p("40", 0.88, 0.26, Round),
];
static IDE40_SIGS: &[PinSignal] = &[
    // Top row odds: 1,3,5,7,9,11,13,15,17,19,21,23,25,27,29,31,33,35,37,39
    s(
        "RESET#",
        Control,
        Some("Red"),
        "Pin 1 = Host Reset (Red Stripe)",
    ),
    s("DD7", Data, None, "Data 7"),
    s("DD6", Data, None, "Data 6"),
    s("DD5", Data, None, "Data 5"),
    s("DD4", Data, None, "Data 4"),
    s("DD3", Data, None, "Data 3"),
    s("DD2", Data, None, "Data 2"),
    s("DD1", Data, None, "Data 1"),
    s("DD0", Data, None, "Data 0"),
    s("GND", Ground, Some("Black"), "Ground"),
    s("DMARQ", Control, None, "DMA Request"),
    s("DIOW#", Control, None, "I/O Write"),
    s("DIOR#", Control, None, "I/O Read"),
    s("IORDY", Control, None, "I/O Channel Ready"),
    s("DMACK#", Control, None, "DMA Acknowledge"),
    s("INTRQ", Control, None, "Interrupt Request"),
    s("DA1", Data, None, "Device Address 1"),
    s("DA0", Data, None, "Device Address 0"),
    s("CS0# / CS1FX#", Control, None, "Chip Select 0"),
    s("DASP#", Control, None, "Drive Active / Slave Present (LED)"),
    // Bottom row evens: 2..40
    s("GND", Ground, Some("Black"), "Ground"),
    s("DD8", Data, None, "Data 8"),
    s("DD9", Data, None, "Data 9"),
    s("DD10", Data, None, "Data 10"),
    s("DD11", Data, None, "Data 11"),
    s("DD12", Data, None, "Data 12"),
    s("DD13", Data, None, "Data 13"),
    s("DD14", Data, None, "Data 14"),
    s("DD15", Data, None, "Data 15"),
    s("KEY (Missing)", NcKey, None, "Pin 20 keyed / blocked"),
    s("GND", Ground, Some("Black"), "Ground"),
    s("GND", Ground, Some("Black"), "Ground"),
    s("GND", Ground, Some("Black"), "Ground"),
    s("CSEL", Control, None, "Cable Select (Master/Slave)"),
    s("GND", Ground, Some("Black"), "Ground"),
    s("IOCS16# / NC", NcKey, None, "Legacy 16-bit / Reserved"),
    s(
        "PDIAG# / CBLID#",
        Control,
        None,
        "80-conductor cable detect (CBLID#)",
    ),
    s("DA2", Data, None, "Device Address 2"),
    s("CS1# / CS3FX#", Control, None, "Chip Select 1"),
    s("GND", Ground, Some("Black"), "Ground"),
];
static IDE40_PROFS: &[PinProfile] = &[PinProfile {
    id: "pata40",
    name: "Parallel ATA / IDE (40-pin)",
    summary: "2×20 2.54mm IDC (Pin 1 Red Stripe, Pin 20 Keyed, Pin 28 Cable Select)",
    signals: IDE40_SIGS,
}];

// --- IDE / PATA 44-Pin (2.5" Laptop) ---
static IDE44_PINS: &[PinGeom] = &[
    p("1", -0.90, -0.26, Square),
    p("3", -0.81, -0.26, Round),
    p("5", -0.73, -0.26, Round),
    p("7", -0.64, -0.26, Round),
    p("9", -0.56, -0.26, Round),
    p("11", -0.47, -0.26, Round),
    p("13", -0.39, -0.26, Round),
    p("15", -0.30, -0.26, Round),
    p("17", -0.21, -0.26, Round),
    p("19", -0.13, -0.26, Round),
    p("21", -0.04, -0.26, Round),
    p("23", 0.04, -0.26, Round),
    p("25", 0.13, -0.26, Round),
    p("27", 0.21, -0.26, Round),
    p("29", 0.30, -0.26, Round),
    p("31", 0.39, -0.26, Round),
    p("33", 0.47, -0.26, Round),
    p("35", 0.56, -0.26, Round),
    p("37", 0.64, -0.26, Round),
    p("39", 0.73, -0.26, Round),
    p("41", 0.81, -0.26, Round),
    p("43", 0.90, -0.26, Round),
    p("2", -0.90, 0.26, Round),
    p("4", -0.81, 0.26, Round),
    p("6", -0.73, 0.26, Round),
    p("8", -0.64, 0.26, Round),
    p("10", -0.56, 0.26, Round),
    p("12", -0.47, 0.26, Round),
    p("14", -0.39, 0.26, Round),
    p("16", -0.30, 0.26, Round),
    p("18", -0.21, 0.26, Round),
    p("20", -0.13, 0.26, MissingKey),
    p("22", -0.04, 0.26, Round),
    p("24", 0.04, 0.26, Round),
    p("26", 0.13, 0.26, Round),
    p("28", 0.21, 0.26, Round),
    p("30", 0.30, 0.26, Round),
    p("32", 0.39, 0.26, Round),
    p("34", 0.47, 0.26, Round),
    p("36", 0.56, 0.26, Round),
    p("38", 0.64, 0.26, Round),
    p("40", 0.73, 0.26, Round),
    p("42", 0.81, 0.26, Round),
    p("44", 0.90, 0.26, Round),
];
static IDE44_SIGS: &[PinSignal] = &[
    // Odds 1..43
    s("RESET#", Control, Some("Red"), "Pin 1 = Reset (Red Stripe)"),
    s("DD7", Data, None, "Data 7"),
    s("DD6", Data, None, "Data 6"),
    s("DD5", Data, None, "Data 5"),
    s("DD4", Data, None, "Data 4"),
    s("DD3", Data, None, "Data 3"),
    s("DD2", Data, None, "Data 2"),
    s("DD1", Data, None, "Data 1"),
    s("DD0", Data, None, "Data 0"),
    s("GND", Ground, Some("Black"), "Ground"),
    s("DMARQ", Control, None, "DMA Request"),
    s("DIOW#", Control, None, "I/O Write"),
    s("DIOR#", Control, None, "I/O Read"),
    s("IORDY", Control, None, "I/O Ready"),
    s("DMACK#", Control, None, "DMA Ack"),
    s("INTRQ", Control, None, "Interrupt"),
    s("DA1", Data, None, "Address 1"),
    s("DA0", Data, None, "Address 0"),
    s("CS0#", Control, None, "Chip Select 0"),
    s("DASP#", Control, None, "Activity LED"),
    s(
        "+5V (Logic)",
        PowerPos,
        Some("Red"),
        "+5V Logic Power (2.5\" IDE)",
    ),
    s("GND (Return)", Ground, Some("Black"), "Power Ground Return"),
    // Evens 2..44
    s("GND", Ground, Some("Black"), "Ground"),
    s("DD8", Data, None, "Data 8"),
    s("DD9", Data, None, "Data 9"),
    s("DD10", Data, None, "Data 10"),
    s("DD11", Data, None, "Data 11"),
    s("DD12", Data, None, "Data 12"),
    s("DD13", Data, None, "Data 13"),
    s("DD14", Data, None, "Data 14"),
    s("DD15", Data, None, "Data 15"),
    s("KEY (Missing)", NcKey, None, "Pin 20 keyed"),
    s("GND", Ground, Some("Black"), "Ground"),
    s("GND", Ground, Some("Black"), "Ground"),
    s("GND", Ground, Some("Black"), "Ground"),
    s("CSEL", Control, None, "Cable Select"),
    s("GND", Ground, Some("Black"), "Ground"),
    s("NC", NcKey, None, "Reserved"),
    s("PDIAG#", Control, None, "Diagnostic / Cable ID"),
    s("DA2", Data, None, "Address 2"),
    s("CS1#", Control, None, "Chip Select 1"),
    s("GND", Ground, Some("Black"), "Ground"),
    s(
        "+5V (Motor)",
        PowerPos,
        Some("Red"),
        "+5V Motor Power (2.5\" IDE)",
    ),
    s("TYPE / NC", NcKey, None, "Reserved / ATA Type"),
];
static IDE44_PROFS: &[PinProfile] = &[PinProfile {
    id: "pata44",
    name: "Parallel ATA / IDE 44-Pin (2.5\" Laptop)",
    summary: "2.0mm pitch 40-pin signals + Pins 41–44 carry +5V power and GND directly",
    signals: IDE44_SIGS,
}];

pub(super) static CONNECTORS: &[ConnectorDef] = &[
    ConnectorDef {
        id: "atx_24",
        name: "ATX 24-Pin Main Power",
        short_name: "ATX-24",
        family: Family::PcPowerStorage,
        canonical_gender: Gender::Plug,
        gender_labels: GenderLabels::HEADER,
        outline: OutlineKind::AtxHousing {
            latch_top: true,
            has_sense_row: false,
        },
        aspect: 3.1,
        description: "24-pin ATX motherboard main power connector (+3.3V, +5V, +12V, -12V, +5VSB, PS_ON#).",
        keywords: "atx 24pin psu motherboard power ps_on paperclip",
        pins: ATX24_PINS,
        profiles: ATX24_PROFS,
    },
    ConnectorDef {
        id: "atx_20",
        name: "ATX 20-Pin Legacy Main Power",
        short_name: "ATX-20",
        family: Family::PcPowerStorage,
        canonical_gender: Gender::Plug,
        gender_labels: GenderLabels::HEADER,
        outline: OutlineKind::AtxHousing {
            latch_top: true,
            has_sense_row: false,
        },
        aspect: 2.75,
        description: "Legacy 20-pin ATX main power connector (Pin 14 = PS_ON#, Pin 18 = -5V).",
        keywords: "atx 20pin psu legacy power -5v",
        pins: ATX20_PINS,
        profiles: ATX20_PROFS,
    },
    ConnectorDef {
        id: "eps_8",
        name: "EPS / ATX12V 8-Pin CPU (4+4)",
        short_name: "EPS-8 CPU",
        family: Family::PcPowerStorage,
        canonical_gender: Gender::Plug,
        gender_labels: GenderLabels::HEADER,
        outline: OutlineKind::AtxHousing {
            latch_top: true,
            has_sense_row: false,
        },
        aspect: 1.55,
        description: "8-pin +12V CPU power connector (Latch row = +12V; NEVER force into a PCIe GPU slot!).",
        keywords: "eps 8pin 4+4 cpu atx12v psu power",
        pins: EPS8_PINS,
        profiles: EPS8_PROFS,
    },
    ConnectorDef {
        id: "atx_4_cpu",
        name: "ATX12V 4-Pin P4 CPU",
        short_name: "P4 4-pin",
        family: Family::PcPowerStorage,
        canonical_gender: Gender::Plug,
        gender_labels: GenderLabels::HEADER,
        outline: OutlineKind::AtxHousing {
            latch_top: true,
            has_sense_row: false,
        },
        aspect: 1.15,
        description: "Classic 4-pin +12V P4 CPU connector (Latch row = +12V, opposite row = GND).",
        keywords: "p4 4pin cpu atx12v power",
        pins: ATX4_PINS,
        profiles: ATX4_PROFS,
    },
    ConnectorDef {
        id: "pcie_6",
        name: "PCIe 6-Pin GPU Power",
        short_name: "PCIe 6-pin",
        family: Family::PcPowerStorage,
        canonical_gender: Gender::Plug,
        gender_labels: GenderLabels::HEADER,
        outline: OutlineKind::AtxHousing {
            latch_top: true,
            has_sense_row: false,
        },
        aspect: 1.35,
        description: "6-pin 75W PCIe graphics card power (Latch row = GND/Sense, opposite row = +12V).",
        keywords: "pcie 6pin gpu graphics psu power",
        pins: PCIE6_PINS,
        profiles: PCIE6_PROFS,
    },
    ConnectorDef {
        id: "pcie_8",
        name: "PCIe 8-Pin GPU Power (6+2)",
        short_name: "PCIe 8-pin",
        family: Family::PcPowerStorage,
        canonical_gender: Gender::Plug,
        gender_labels: GenderLabels::HEADER,
        outline: OutlineKind::AtxHousing {
            latch_top: true,
            has_sense_row: false,
        },
        aspect: 1.55,
        description: "8-pin 150W PCIe GPU power connector (opposite polarity to EPS CPU 8-pin!).",
        keywords: "pcie 8pin 6+2 gpu graphics psu power",
        pins: PCIE8_PINS,
        profiles: PCIE8_PROFS,
    },
    ConnectorDef {
        id: "pcie_12vhpwr",
        name: "PCIe 12VHPWR / 12V-2x6 (16-Pin)",
        short_name: "12V-2x6",
        family: Family::PcPowerStorage,
        canonical_gender: Gender::Plug,
        gender_labels: GenderLabels::HEADER,
        outline: OutlineKind::AtxHousing {
            latch_top: true,
            has_sense_row: true,
        },
        aspect: 1.75,
        description: "ATX 3.0 / 3.1 16-pin GPU power (12 power contacts + 4 sense pins S1–S4 under latch).",
        keywords: "12vhpwr 12v-2x6 pcie5 gpu atx3 sense 600w",
        pins: PCIE16_PINS,
        profiles: PCIE16_PROFS,
    },
    ConnectorDef {
        id: "molex_4",
        name: "Molex 4-Pin Peripheral (LP4)",
        short_name: "Molex 4p",
        family: Family::PcPowerStorage,
        canonical_gender: Gender::Receptacle,
        gender_labels: GenderLabels::STANDARD,
        outline: OutlineKind::UsbShell {
            oval: false,
            tongue_top: false,
        },
        aspect: 2.35,
        description: "Classic 4-pin +12V / GND / GND / +5V PC drive & fan power connector.",
        keywords: "molex lp4 4pin psu peripheral power ide drive",
        pins: MOLEX4_PINS,
        profiles: MOLEX4_PROFS,
    },
    ConnectorDef {
        id: "berg_4",
        name: "Berg 4-Pin Mini-Power (Floppy)",
        short_name: "Berg 4p",
        family: Family::PcPowerStorage,
        canonical_gender: Gender::Plug,
        gender_labels: GenderLabels::HEADER,
        outline: OutlineKind::TerminalBlock,
        aspect: 2.2,
        description: "4-pin floppy/card-reader power connector (+5V / GND / GND / +12V — note Pin 1 vs Molex!).",
        keywords: "berg floppy 4pin power psu",
        pins: BERG4_PINS,
        profiles: BERG4_PROFS,
    },
    ConnectorDef {
        id: "sata_data",
        name: "SATA Data (7-Pin L-Keyed)",
        short_name: "SATA Data",
        family: Family::PcPowerStorage,
        canonical_gender: Gender::Receptacle,
        gender_labels: GenderLabels::STANDARD,
        outline: OutlineKind::SataLKey,
        aspect: 2.4,
        description: "7-pin Serial ATA data interface (differential TX±, RX±, 3 ground pins).",
        keywords: "sata data 7pin storage hdd ssd",
        pins: SATA_DATA_PINS,
        profiles: SATA_DATA_PROFS,
    },
    ConnectorDef {
        id: "sata_power",
        name: "SATA Power (15-Pin L-Keyed)",
        short_name: "SATA Power",
        family: Family::PcPowerStorage,
        canonical_gender: Gender::Receptacle,
        gender_labels: GenderLabels::STANDARD,
        outline: OutlineKind::SataLKey,
        aspect: 3.1,
        description: "15-pin Serial ATA power connector (+3.3V / PWDIS, +5V, +12V with staggered ground precharge).",
        keywords: "sata power 15pin pwdis psu hdd ssd",
        pins: SATA_PWR_PINS,
        profiles: SATA_PWR_PROFS,
    },
    ConnectorDef {
        id: "ide_40",
        name: "IDE / PATA 40-Pin IDC",
        short_name: "IDE 40p",
        family: Family::PcPowerStorage,
        canonical_gender: Gender::Receptacle,
        gender_labels: GenderLabels::HEADER,
        outline: OutlineKind::IdcHeader {
            notch_top: true,
            red_stripe_bottom: false,
        },
        aspect: 3.2,
        description: "Standard 3.5\" PATA/IDE 40-pin ribbon header (Pin 1 = Red Stripe, Pin 20 = Missing Key).",
        keywords: "ide pata ata 40pin ribbon disk",
        pins: IDE40_PINS,
        profiles: IDE40_PROFS,
    },
    ConnectorDef {
        id: "ide_44",
        name: "IDE / PATA 44-Pin (2.5\" Laptop)",
        short_name: "IDE 44p",
        family: Family::PcPowerStorage,
        canonical_gender: Gender::Receptacle,
        gender_labels: GenderLabels::HEADER,
        outline: OutlineKind::IdcHeader {
            notch_top: true,
            red_stripe_bottom: false,
        },
        aspect: 3.3,
        description: "2.0mm 2.5\" laptop IDE connector adding +5V logic/motor power on pins 41–44.",
        keywords: "ide pata 44pin laptop 2.5 disk",
        pins: IDE44_PINS,
        profiles: IDE44_PROFS,
    },
];
