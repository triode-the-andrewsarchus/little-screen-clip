//! USB (A/B 2.0 & 3.0, Mini, Micro, USB-C), FireWire (4/6/9-pin), and Ethernet / Modular jacks.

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

// --- USB Type-A 2.0 (4-pin) ---
// Canonical Female Receptacle Mating Face, tongue at TOP -> contacts on bottom of tongue, L->R: 1..4
static USB_A2_PINS: &[PinGeom] = &[
    p("1", -0.60, -0.18, Pad),
    p("2", -0.20, -0.18, Pad),
    p("3", 0.20, -0.18, Pad),
    p("4", 0.60, -0.18, Pad),
];
static USB_A2_SIGS: &[PinSignal] = &[
    s("VBUS (+5V)", PowerPos, Some("Red"), "+5V USB bus power"),
    s(
        "D−",
        DiffNeg,
        Some("White"),
        "USB 2.0 Differential Data (−)",
    ),
    s(
        "D+",
        DiffPos,
        Some("Green"),
        "USB 2.0 Differential Data (+)",
    ),
    s("GND", Ground, Some("Black"), "Ground return"),
];
static USB_A2_PROFS: &[PinProfile] = &[PinProfile {
    id: "usb2",
    name: "USB 2.0 Type-A",
    summary: "Standard 4-contact host port (VBUS, D−, D+, GND)",
    signals: USB_A2_SIGS,
}];

// --- USB Type-A 3.0 (9-pin) ---
static USB_A3_PINS: &[PinGeom] = &[
    p("1", -0.60, -0.34, Pad),
    p("2", -0.20, -0.34, Pad),
    p("3", 0.20, -0.34, Pad),
    p("4", 0.60, -0.34, Pad),
    p("5", -0.64, 0.28, Pad),
    p("6", -0.32, 0.28, Pad),
    p("7", 0.0, 0.28, Pad),
    p("8", 0.32, 0.28, Pad),
    p("9", 0.64, 0.28, Pad),
];
static USB_A3_SIGS: &[PinSignal] = &[
    s("VBUS (+5V)", PowerPos, Some("Red"), "+5V power"),
    s("D−", DiffNeg, Some("White"), "USB 2.0 D−"),
    s("D+", DiffPos, Some("Green"), "USB 2.0 D+"),
    s("GND", Ground, Some("Black"), "USB 2.0 Power GND"),
    s(
        "StdA_SSRX−",
        DiffNeg,
        Some("Blue"),
        "SuperSpeed RX− (front recessed row)",
    ),
    s("StdA_SSRX+", DiffPos, Some("Yellow"), "SuperSpeed RX+"),
    s(
        "GND_DRAIN",
        Ground,
        Some("Shield"),
        "SuperSpeed differential drain ground",
    ),
    s("StdA_SSTX−", DiffNeg, Some("Purple"), "SuperSpeed TX−"),
    s("StdA_SSTX+", DiffPos, Some("Orange"), "SuperSpeed TX+"),
];
static USB_A3_PROFS: &[PinProfile] = &[PinProfile {
    id: "usb3",
    name: "USB 3.x Type-A (9-pin)",
    summary: "Backward-compatible 4 USB 2.0 contacts + 5 front recessed SuperSpeed contacts",
    signals: USB_A3_SIGS,
}];

// --- USB Type-B 2.0 (4-pin) ---
// Canonical Receptacle Mating Face (chamfered top corners): top row 1(+), 2(D-) L->R? No, Type-B Receptacle front view: top-left 2(D-), top-right 1(VBUS); Wait verify!
// Standard USB-B Receptacle front view with beveled top: Pin 1 top-left, Pin 2 top-right, Pin 3 bottom-right, Pin 4 bottom-left.
static USB_B2_PINS: &[PinGeom] = &[
    p("1", -0.34, -0.34, Pad),
    p("2", 0.34, -0.34, Pad),
    p("3", 0.34, 0.34, Pad),
    p("4", -0.34, 0.34, Pad),
];
static USB_B2_SIGS: &[PinSignal] = &[
    s("VBUS (+5V)", PowerPos, Some("Red"), "+5V USB bus power"),
    s("D−", DiffNeg, Some("White"), "USB 2.0 Data −"),
    s("D+", DiffPos, Some("Green"), "USB 2.0 Data +"),
    s("GND", Ground, Some("Black"), "Ground return"),
];
static USB_B2_PROFS: &[PinProfile] = &[PinProfile {
    id: "usb_b2",
    name: "USB 2.0 Type-B",
    summary: "1 (top-left) → 2 (top-right) → 3 (bottom-right) → 4 (bottom-left) on Receptacle face",
    signals: USB_B2_SIGS,
}];

// --- USB Type-B 3.0 (9-pin) ---
static USB_B3_PINS: &[PinGeom] = &[
    p("1", -0.40, 0.14, Pad),
    p("2", 0.40, 0.14, Pad),
    p("3", 0.40, 0.56, Pad),
    p("4", -0.40, 0.56, Pad),
    p("5", -0.64, -0.48, Pad),
    p("6", -0.32, -0.48, Pad),
    p("7", 0.0, -0.48, Pad),
    p("8", 0.32, -0.48, Pad),
    p("9", 0.64, -0.48, Pad),
];
static USB_B3_SIGS: &[PinSignal] = &[
    s("VBUS (+5V)", PowerPos, Some("Red"), "+5V power"),
    s("D−", DiffNeg, Some("White"), "USB 2.0 D−"),
    s("D+", DiffPos, Some("Green"), "USB 2.0 D+"),
    s("GND", Ground, Some("Black"), "USB 2.0 GND"),
    s(
        "SSTX−",
        DiffNeg,
        Some("Blue"),
        "SuperSpeed TX− (top turret)",
    ),
    s(
        "SSTX+",
        DiffPos,
        Some("Yellow"),
        "SuperSpeed TX+ (top turret)",
    ),
    s("GND_DRAIN", Ground, Some("Shield"), "SuperSpeed Drain GND"),
    s(
        "SSRX−",
        DiffNeg,
        Some("Purple"),
        "SuperSpeed RX− (top turret)",
    ),
    s(
        "SSRX+",
        DiffPos,
        Some("Orange"),
        "SuperSpeed RX+ (top turret)",
    ),
];
static USB_B3_PROFS: &[PinProfile] = &[PinProfile {
    id: "usb_b3",
    name: "USB 3.x Type-B (9-pin)",
    summary: "USB 2.0 B base plus 5-pin SuperSpeed upper turret (printers/docks/audio interfaces)",
    signals: USB_B3_SIGS,
}];

// --- USB Mini-B (5-pin) ---
static USB_MINI_B_PINS: &[PinGeom] = &[
    p("1", -0.60, -0.05, Pad),
    p("2", -0.30, -0.05, Pad),
    p("3", 0.0, -0.05, Pad),
    p("4", 0.30, -0.05, Pad),
    p("5", 0.60, -0.05, Pad),
];
static USB_5_SIGS: &[PinSignal] = &[
    s("VBUS (+5V)", PowerPos, Some("Red"), "+5V supply"),
    s("D−", DiffNeg, Some("White"), "Differential Data (−)"),
    s("D+", DiffPos, Some("Green"), "Differential Data (+)"),
    s(
        "ID (OTG)",
        Control,
        None,
        "GND = Host (A-device); Floating = Peripheral (B-device)",
    ),
    s("GND", Ground, Some("Black"), "Ground return"),
];
static USB_MINI_B_PROFS: &[PinProfile] = &[PinProfile {
    id: "usb_mini",
    name: "USB Mini-B (5-pin)",
    summary: "5-pin trapezoid (wider top); includes Pin 4 OTG ID",
    signals: USB_5_SIGS,
}];

// --- USB Micro-B 2.0 (5-pin) ---
static USB_MICRO_B2_PINS: &[PinGeom] = &[
    p("1", -0.60, 0.04, Pad),
    p("2", -0.30, 0.04, Pad),
    p("3", 0.0, 0.04, Pad),
    p("4", 0.30, 0.04, Pad),
    p("5", 0.60, 0.04, Pad),
];
static USB_MICRO_B2_PROFS: &[PinProfile] = &[PinProfile {
    id: "usb_micro2",
    name: "USB 2.0 Micro-B (5-pin)",
    summary: "Low-profile 5-pin Micro-B with OTG ID pin 4",
    signals: USB_5_SIGS,
}];

// --- USB Micro-B 3.0 (10-pin) ---
static USB_MICRO_B3_PINS: &[PinGeom] = &[
    p("1", -0.78, 0.02, Pad),
    p("2", -0.60, 0.02, Pad),
    p("3", -0.42, 0.02, Pad),
    p("4", -0.24, 0.02, Pad),
    p("5", -0.06, 0.02, Pad),
    p("6", 0.14, 0.02, Pad),
    p("7", 0.32, 0.02, Pad),
    p("8", 0.50, 0.02, Pad),
    p("9", 0.68, 0.02, Pad),
    p("10", 0.86, 0.02, Pad),
];
static USB_MICRO_B3_SIGS: &[PinSignal] = &[
    s("VBUS (+5V)", PowerPos, Some("Red"), "USB 2.0 section: +5V"),
    s("D−", DiffNeg, Some("White"), "USB 2.0 D−"),
    s("D+", DiffPos, Some("Green"), "USB 2.0 D+"),
    s("ID", Control, None, "OTG ID"),
    s("GND", Ground, Some("Black"), "USB 2.0 GND"),
    s("SSTX−", DiffNeg, Some("Blue"), "SuperSpeed section: TX−"),
    s("SSTX+", DiffPos, Some("Yellow"), "SuperSpeed TX+"),
    s("GND_DRAIN", Ground, Some("Shield"), "SuperSpeed Drain GND"),
    s("SSRX−", DiffNeg, Some("Purple"), "SuperSpeed RX−"),
    s("SSRX+", DiffPos, Some("Orange"), "SuperSpeed RX+"),
];
static USB_MICRO_B3_PROFS: &[PinProfile] = &[PinProfile {
    id: "usb_micro3",
    name: "USB 3.0 Micro-B (10-pin)",
    summary: "Split-bay 5-pin USB 2.0 + 5-pin SuperSpeed sidecar (external HDDs/cameras)",
    signals: USB_MICRO_B3_SIGS,
}];

// --- USB Type-C (24-pin Receptacle Mating Face) ---
static USBC_PINS: &[PinGeom] = &[
    p("A1", -0.77, -0.30, Pad),
    p("A2", -0.63, -0.30, Pad),
    p("A3", -0.49, -0.30, Pad),
    p("A4", -0.35, -0.30, Pad),
    p("A5", -0.21, -0.30, Pad),
    p("A6", -0.07, -0.30, Pad),
    p("A7", 0.07, -0.30, Pad),
    p("A8", 0.21, -0.30, Pad),
    p("A9", 0.35, -0.30, Pad),
    p("A10", 0.49, -0.30, Pad),
    p("A11", 0.63, -0.30, Pad),
    p("A12", 0.77, -0.30, Pad),
    p("B12", -0.77, 0.30, Pad),
    p("B11", -0.63, 0.30, Pad),
    p("B10", -0.49, 0.30, Pad),
    p("B9", -0.35, 0.30, Pad),
    p("B8", -0.21, 0.30, Pad),
    p("B7", -0.07, 0.30, Pad),
    p("B6", 0.07, 0.30, Pad),
    p("B5", 0.21, 0.30, Pad),
    p("B4", 0.35, 0.30, Pad),
    p("B3", 0.49, 0.30, Pad),
    p("B2", 0.63, 0.30, Pad),
    p("B1", 0.77, 0.30, Pad),
];
static USBC_SIGS: &[PinSignal] = &[
    s("GND", Ground, Some("Black"), "Ground return (A1)"),
    s("TX1+", DiffPos, None, "SuperSpeed / USB4 TX Lane 1+"),
    s("TX1−", DiffNeg, None, "SuperSpeed / USB4 TX Lane 1−"),
    s("VBUS", PowerPos, Some("Red"), "Bus Power (5V..48V EPR)"),
    s(
        "CC1",
        Control,
        Some("Yellow"),
        "Configuration Channel 1 / USB PD BMC",
    ),
    s("D+", DiffPos, Some("Green"), "USB 2.0 Differential +"),
    s("D−", DiffNeg, Some("White"), "USB 2.0 Differential −"),
    s("SBU1", Control, None, "Sideband Use 1 (DP AUX / Audio mic)"),
    s("VBUS", PowerPos, Some("Red"), "Bus Power (A9)"),
    s("RX2−", DiffNeg, None, "SuperSpeed / USB4 RX Lane 2−"),
    s("RX2+", DiffPos, None, "SuperSpeed / USB4 RX Lane 2+"),
    s("GND", Ground, Some("Black"), "Ground return (A12)"),
    s("GND", Ground, Some("Black"), "Ground return (B12)"),
    s("RX1+", DiffPos, None, "SuperSpeed / USB4 RX Lane 1+"),
    s("RX1−", DiffNeg, None, "SuperSpeed / USB4 RX Lane 1−"),
    s("VBUS", PowerPos, Some("Red"), "Bus Power (B9)"),
    s("SBU2", Control, None, "Sideband Use 2 (DP AUX / Audio)"),
    s("D−", DiffNeg, Some("White"), "USB 2.0 Differential − (B7)"),
    s("D+", DiffPos, Some("Green"), "USB 2.0 Differential + (B6)"),
    s(
        "CC2 / VCONN",
        Control,
        Some("Orange"),
        "Configuration Channel 2 / Active cable VCONN",
    ),
    s("VBUS", PowerPos, Some("Red"), "Bus Power (B4)"),
    s("TX2−", DiffNeg, None, "SuperSpeed / USB4 TX Lane 2−"),
    s("TX2+", DiffPos, None, "SuperSpeed / USB4 TX Lane 2+"),
    s("GND", Ground, Some("Black"), "Ground return (B1)"),
];
static USBC_PROFS: &[PinProfile] = &[PinProfile {
    id: "usbc_full",
    name: "USB-C 24-Pin Full-Featured",
    summary: "Reversible 24-pin (note A6/A7 vs B7/B6, plus CC1/CC2 PD & SBU1/SBU2)",
    signals: USBC_SIGS,
}];

// --- FireWire 400 (4-pin, unpowered) ---
static FW4_PINS: &[PinGeom] = &[
    p("1", -0.45, -0.34, Pad),
    p("2", -0.45, 0.34, Pad),
    p("3", 0.45, 0.34, Pad),
    p("4", 0.45, -0.34, Pad),
];
static FW4_SIGS: &[PinSignal] = &[
    s(
        "TPB−",
        DiffNeg,
        Some("Orange"),
        "Twisted Pair B (−) / Clock-Strobe",
    ),
    s("TPB+", DiffPos, Some("Blue"), "Twisted Pair B (+)"),
    s("TPA−", DiffNeg, Some("Red"), "Twisted Pair A (−) / Data"),
    s("TPA+", DiffPos, Some("Green"), "Twisted Pair A (+)"),
];
static FW4_PROFS: &[PinProfile] = &[PinProfile {
    id: "fw400_4",
    name: "IEEE 1394a 4-Pin (i.LINK / DV)",
    summary: "Compact unpowered FireWire 400 port (miniDV cameras, laptops)",
    signals: FW4_SIGS,
}];

// --- FireWire 400 (6-pin, powered) ---
static FW6_PINS: &[PinGeom] = &[
    p("1", -0.60, -0.28, Pad),
    p("2", -0.60, 0.28, Pad),
    p("3", -0.05, -0.28, Pad),
    p("4", -0.05, 0.28, Pad),
    p("5", 0.50, -0.28, Pad),
    p("6", 0.50, 0.28, Pad),
];
static FW6_SIGS: &[PinSignal] = &[
    s(
        "VP (+8..30V)",
        PowerPos,
        Some("White"),
        "Bus power (+12V..+30V unregulated DC)",
    ),
    s(
        "VG (Power GND)",
        Ground,
        Some("Black"),
        "Power return ground",
    ),
    s("TPB−", DiffNeg, Some("Blue"), "Twisted Pair B (−)"),
    s("TPB+", DiffPos, Some("Orange"), "Twisted Pair B (+)"),
    s("TPA−", DiffNeg, Some("Green"), "Twisted Pair A (−)"),
    s("TPA+", DiffPos, Some("Red"), "Twisted Pair A (+)"),
];
static FW6_PROFS: &[PinProfile] = &[PinProfile {
    id: "fw400_6",
    name: "IEEE 1394a 6-Pin (Powered)",
    summary: "Standard FireWire 400 with VP bus power (keep VP/VG strictly isolated from TPA/TPB!)",
    signals: FW6_SIGS,
}];

// --- FireWire 800 / IEEE 1394b (9-pin) ---
static FW9_PINS: &[PinGeom] = &[
    p("1", -0.62, -0.34, Pad),
    p("2", -0.22, -0.34, Pad),
    p("3", 0.18, -0.34, Pad),
    p("4", 0.58, -0.34, Pad),
    p("5", 0.72, 0.26, Pad),
    p("6", 0.36, 0.34, Pad),
    p("7", 0.0, 0.34, Pad),
    p("8", -0.36, 0.34, Pad),
    p("9", -0.72, 0.26, Pad),
];
static FW9_SIGS: &[PinSignal] = &[
    s("TPB−", DiffNeg, None, "Twisted Pair B (−)"),
    s("TPB+", DiffPos, None, "Twisted Pair B (+)"),
    s("TPA−", DiffNeg, None, "Twisted Pair A (−)"),
    s("TPA+", DiffPos, None, "Twisted Pair A (+)"),
    s(
        "TPA (R)",
        Shield,
        Some("Shield"),
        "TPA Shield / Ground reference",
    ),
    s("VG", Ground, Some("Black"), "Power Ground (return for VP)"),
    s("NC / SC", NcKey, None, "Reserved / No connection"),
    s("VP (+8..30V)", PowerPos, Some("Red"), "Bus Power"),
    s(
        "TPB (R)",
        Shield,
        Some("Shield"),
        "TPB Shield / Ground reference",
    ),
];
static FW9_PROFS: &[PinProfile] = &[PinProfile {
    id: "fw800",
    name: "IEEE 1394b 9-Pin (FireWire 800)",
    summary: "Beta-mode 800 Mbps 9-pin bilingual socket",
    signals: FW9_SIGS,
}];

// --- Ethernet RJ45 (8P8C) ---
// Canonical Jack (Receptacle) Mating Face, retention tab at BOTTOM, pins at TOP L->R: 1..8
static RJ45_PINS: &[PinGeom] = &[
    p("1", -0.70, -0.30, Blade),
    p("2", -0.50, -0.30, Blade),
    p("3", -0.30, -0.30, Blade),
    p("4", -0.10, -0.30, Blade),
    p("5", 0.10, -0.30, Blade),
    p("6", 0.30, -0.30, Blade),
    p("7", 0.50, -0.30, Blade),
    p("8", 0.70, -0.30, Blade),
];
static RJ45_T568B_SIGS: &[PinSignal] = &[
    s(
        "TX+ / BI_DA+",
        DiffPos,
        Some("Orange"),
        "White/Orange · Pair 2 (+)",
    ),
    s(
        "TX− / BI_DA−",
        DiffNeg,
        Some("Orange"),
        "Solid Orange · Pair 2 (−)",
    ),
    s(
        "RX+ / BI_DB+",
        DiffPos,
        Some("Green"),
        "White/Green · Pair 3 (+)",
    ),
    s(
        "BI_DC+ (PoE+)",
        DiffPos,
        Some("Blue"),
        "Solid Blue · Pair 1 (+) / PoE Mode B+",
    ),
    s(
        "BI_DC− (PoE+)",
        DiffNeg,
        Some("Blue"),
        "White/Blue · Pair 1 (−) / PoE Mode B+",
    ),
    s(
        "RX− / BI_DB−",
        DiffNeg,
        Some("Green"),
        "Solid Green · Pair 3 (−)",
    ),
    s(
        "BI_DD+ (PoE−)",
        DiffPos,
        Some("Brown"),
        "White/Brown · Pair 4 (+) / PoE Mode B−",
    ),
    s(
        "BI_DD− (PoE−)",
        DiffNeg,
        Some("Brown"),
        "Solid Brown · Pair 4 (−) / PoE Mode B−",
    ),
];
static RJ45_T568A_SIGS: &[PinSignal] = &[
    s(
        "TX+ / BI_DB+",
        DiffPos,
        Some("Green"),
        "White/Green · Pair 3 (+)",
    ),
    s(
        "TX− / BI_DB−",
        DiffNeg,
        Some("Green"),
        "Solid Green · Pair 3 (−)",
    ),
    s(
        "RX+ / BI_DA+",
        DiffPos,
        Some("Orange"),
        "White/Orange · Pair 2 (+)",
    ),
    s("BI_DC+", DiffPos, Some("Blue"), "Solid Blue · Pair 1 (+)"),
    s("BI_DC−", DiffNeg, Some("Blue"), "White/Blue · Pair 1 (−)"),
    s(
        "RX− / BI_DA−",
        DiffNeg,
        Some("Orange"),
        "Solid Orange · Pair 2 (−)",
    ),
    s("BI_DD+", DiffPos, Some("Brown"), "White/Brown · Pair 4 (+)"),
    s("BI_DD−", DiffNeg, Some("Brown"), "Solid Brown · Pair 4 (−)"),
];
static RJ45_CISCO_SIGS: &[PinSignal] = &[
    s(
        "RTS",
        Control,
        Some("Blue"),
        "Request To Send (from Router/Switch)",
    ),
    s("DTR", Control, Some("Orange"), "Data Terminal Ready"),
    s("TXD", Data, Some("Black"), "Transmit Data (from RJ45 out)"),
    s("GND", Ground, Some("Red"), "Signal Ground (pins 4 & 5)"),
    s("GND", Ground, Some("Green"), "Signal Ground (pins 4 & 5)"),
    s("RXD", Data, Some("Yellow"), "Receive Data (into RJ45)"),
    s("DSR", Control, Some("Brown"), "Data Set Ready"),
    s("CTS", Control, Some("White"), "Clear To Send"),
];
static RJ45_DMX_SIGS: &[PinSignal] = &[
    s(
        "Data 1+",
        DiffPos,
        Some("Orange"),
        "DMX Primary Data (+) (ANSI E1.27-2)",
    ),
    s("Data 1−", DiffNeg, Some("Orange"), "DMX Primary Data (−)"),
    s("Data 2+", DiffPos, Some("Green"), "DMX Secondary Data (+)"),
    s("NC", NcKey, None, "Unused (Pair 1)"),
    s("NC", NcKey, None, "Unused (Pair 1)"),
    s("Data 2−", DiffNeg, Some("Green"), "DMX Secondary Data (−)"),
    s("Common 1", Ground, Some("Brown"), "Data 1 Common (0V)"),
    s("Common 2", Ground, Some("Brown"), "Data 2 Common (0V)"),
];
static RJ45_PROFS: &[PinProfile] = &[
    PinProfile {
        id: "t568b",
        name: "TIA-568B (Standard Ethernet)",
        summary: "WO, O, WG, Bl, WBl, G, WBr, Br — pairs 2 & 3 split cleanly across pins 1-2 & 3-6",
        signals: RJ45_T568B_SIGS,
    },
    PinProfile {
        id: "t568a",
        name: "TIA-568A",
        summary: "WG, G, WO, Bl, WBl, O, WBr, Br (crossover end vs 568B for 10/100BASE-TX)",
        signals: RJ45_T568A_SIGS,
    },
    PinProfile {
        id: "cisco",
        name: "Cisco RJ45 RS-232 Console",
        summary: "Rollover console pinout (1-8 reversed at DE-9)",
        signals: RJ45_CISCO_SIGS,
    },
    PinProfile {
        id: "dmx_e127",
        name: "DMX512 over Cat5 (ANSI E1.27)",
        summary: "Standardized theatrical lighting over RJ45",
        signals: RJ45_DMX_SIGS,
    },
];

// --- RJ12 (6P6C) ---
static RJ12_PINS: &[PinGeom] = &[
    p("1", -0.62, -0.30, Blade),
    p("2", -0.37, -0.30, Blade),
    p("3", -0.12, -0.30, Blade),
    p("4", 0.12, -0.30, Blade),
    p("5", 0.37, -0.30, Blade),
    p("6", 0.62, -0.30, Blade),
];
static RJ12_ICSP_SIGS: &[PinSignal] = &[
    s(
        "MCLR / VPP",
        Control,
        Some("Yellow"),
        "Microchip PICkit Reset / VPP",
    ),
    s("VDD Target", PowerPos, Some("Red"), "Target +VCC"),
    s("VSS (GND)", Ground, Some("Black"), "Target Ground"),
    s("PGD / ICSPDAT", Data, Some("Green"), "Program Data"),
    s("PGC / ICSPCLK", Clock, Some("Blue"), "Program Clock"),
    s(
        "PGM (LVP)",
        Control,
        Some("White"),
        "Aux / Low-Voltage Program",
    ),
];
static RJ12_LINE_SIGS: &[PinSignal] = &[
    s("Line 3 (Tip)", Data, Some("Blue"), "Pair 3 Tip / Aux"),
    s("Line 2 (Tip)", Data, Some("White"), "Pair 2 Tip"),
    s("Line 1 (Ring)", Data, Some("Red"), "Pair 1 Ring"),
    s("Line 1 (Tip)", Data, Some("Green"), "Pair 1 Tip"),
    s("Line 2 (Ring)", Data, Some("Black"), "Pair 2 Ring"),
    s("Line 3 (Ring)", Data, Some("Yellow"), "Pair 3 Ring / Aux"),
];
static RJ12_PROFS: &[PinProfile] = &[
    PinProfile {
        id: "line",
        name: "6P6C Telephone / RS-232",
        summary: "Three twisted pairs centered outward (Pins 3-4 = Line 1)",
        signals: RJ12_LINE_SIGS,
    },
    PinProfile {
        id: "icsp_rj12",
        name: "Microchip PICkit / ICD RJ12",
        summary: "6-pin modular debug/programming port",
        signals: RJ12_ICSP_SIGS,
    },
];

pub(super) static CONNECTORS: &[ConnectorDef] = &[
    ConnectorDef {
        id: "usb_a_2",
        name: "USB 2.0 Type-A (4-Pin)",
        short_name: "USB-A 2.0",
        family: Family::UsbFirewireNet,
        canonical_gender: Gender::Receptacle,
        gender_labels: GenderLabels::STANDARD,
        outline: OutlineKind::UsbShell {
            oval: false,
            tongue_top: true,
        },
        aspect: 2.2,
        description: "Standard 4-pin USB 2.0 host receptacle/plug.",
        keywords: "usb usb2 type a host 4pin",
        pins: USB_A2_PINS,
        profiles: USB_A2_PROFS,
    },
    ConnectorDef {
        id: "usb_a_3",
        name: "USB 3.x Type-A (9-Pin SuperSpeed)",
        short_name: "USB-A 3.0",
        family: Family::UsbFirewireNet,
        canonical_gender: Gender::Receptacle,
        gender_labels: GenderLabels::STANDARD,
        outline: OutlineKind::UsbShell {
            oval: false,
            tongue_top: true,
        },
        aspect: 2.1,
        description: "9-pin USB 3.0/3.1/3.2 Type-A with 4 legacy contacts and 5 recessed SuperSpeed contacts.",
        keywords: "usb usb3 type a superspeed 9pin",
        pins: USB_A3_PINS,
        profiles: USB_A3_PROFS,
    },
    ConnectorDef {
        id: "usb_b_2",
        name: "USB 2.0 Type-B (4-Pin)",
        short_name: "USB-B 2.0",
        family: Family::UsbFirewireNet,
        canonical_gender: Gender::Receptacle,
        gender_labels: GenderLabels::STANDARD,
        outline: OutlineKind::UsbShell {
            oval: false,
            tongue_top: false,
        },
        aspect: 1.1,
        description: "Square beveled USB 2.0 Type-B device connector (printers, audio interfaces, test gear).",
        keywords: "usb usb2 type b printer audio",
        pins: USB_B2_PINS,
        profiles: USB_B2_PROFS,
    },
    ConnectorDef {
        id: "usb_b_3",
        name: "USB 3.x Type-B (9-Pin)",
        short_name: "USB-B 3.0",
        family: Family::UsbFirewireNet,
        canonical_gender: Gender::Receptacle,
        gender_labels: GenderLabels::STANDARD,
        outline: OutlineKind::UsbShell {
            oval: false,
            tongue_top: false,
        },
        aspect: 1.05,
        description: "Tall keyed USB 3.0 Type-B device connector with 5-pin SuperSpeed upper turret.",
        keywords: "usb usb3 type b 9pin",
        pins: USB_B3_PINS,
        profiles: USB_B3_PROFS,
    },
    ConnectorDef {
        id: "usb_mini_b",
        name: "USB Mini-B (5-Pin)",
        short_name: "Mini-USB",
        family: Family::UsbFirewireNet,
        canonical_gender: Gender::Receptacle,
        gender_labels: GenderLabels::STANDARD,
        outline: OutlineKind::UsbShell {
            oval: false,
            tongue_top: true,
        },
        aspect: 1.9,
        description: "5-pin trapezoid Mini-USB B port with Pin 4 OTG ID.",
        keywords: "usb mini b minib 5pin otg",
        pins: USB_MINI_B_PINS,
        profiles: USB_MINI_B_PROFS,
    },
    ConnectorDef {
        id: "usb_micro_b_2",
        name: "USB 2.0 Micro-B (5-Pin)",
        short_name: "Micro-USB 2",
        family: Family::UsbFirewireNet,
        canonical_gender: Gender::Receptacle,
        gender_labels: GenderLabels::STANDARD,
        outline: OutlineKind::UsbShell {
            oval: false,
            tongue_top: false,
        },
        aspect: 2.3,
        description: "Slim 5-pin Micro-USB B connector with Pin 4 OTG ID.",
        keywords: "usb micro b microusb 5pin otg",
        pins: USB_MICRO_B2_PINS,
        profiles: USB_MICRO_B2_PROFS,
    },
    ConnectorDef {
        id: "usb_micro_b_3",
        name: "USB 3.0 Micro-B (10-Pin)",
        short_name: "Micro-USB 3",
        family: Family::UsbFirewireNet,
        canonical_gender: Gender::Receptacle,
        gender_labels: GenderLabels::STANDARD,
        outline: OutlineKind::UsbShell {
            oval: false,
            tongue_top: false,
        },
        aspect: 2.8,
        description: "Dual-bay 10-pin USB 3.0 Micro-B connector used on portable HDDs and high-speed cameras.",
        keywords: "usb3 micro b 10pin superspeed hdd",
        pins: USB_MICRO_B3_PINS,
        profiles: USB_MICRO_B3_PROFS,
    },
    ConnectorDef {
        id: "usb_c",
        name: "USB Type-C (24-Pin)",
        short_name: "USB-C",
        family: Family::UsbFirewireNet,
        canonical_gender: Gender::Receptacle,
        gender_labels: GenderLabels::STANDARD,
        outline: OutlineKind::UsbShell {
            oval: true,
            tongue_top: false,
        },
        aspect: 2.7,
        description: "Reversible 24-pin USB Type-C receptacle/plug (USB4, USB PD, DP Alt Mode).",
        keywords: "usbc usb-c type c 24pin pd cc1 cc2",
        pins: USBC_PINS,
        profiles: USBC_PROFS,
    },
    ConnectorDef {
        id: "firewire_4",
        name: "FireWire 400 4-Pin (IEEE 1394a)",
        short_name: "FW400 4p",
        family: Family::UsbFirewireNet,
        canonical_gender: Gender::Receptacle,
        gender_labels: GenderLabels::STANDARD,
        outline: OutlineKind::FirewireKeyed {
            slant_top_right: false,
        },
        aspect: 1.35,
        description: "Unpowered 4-pin i.LINK / DV IEEE 1394a port (TPA±, TPB±).",
        keywords: "firewire 1394 ilink dv 4pin",
        pins: FW4_PINS,
        profiles: FW4_PROFS,
    },
    ConnectorDef {
        id: "firewire_6",
        name: "FireWire 400 6-Pin (IEEE 1394a)",
        short_name: "FW400 6p",
        family: Family::UsbFirewireNet,
        canonical_gender: Gender::Receptacle,
        gender_labels: GenderLabels::STANDARD,
        outline: OutlineKind::FirewireKeyed {
            slant_top_right: true,
        },
        aspect: 1.5,
        description: "Powered 6-pin IEEE 1394a FireWire 400 port (up to 30V bus power + 2 shielded pairs).",
        keywords: "firewire 1394 6pin vp vg audio interface",
        pins: FW6_PINS,
        profiles: FW6_PROFS,
    },
    ConnectorDef {
        id: "firewire_9",
        name: "FireWire 800 9-Pin (IEEE 1394b)",
        short_name: "FW800 9p",
        family: Family::UsbFirewireNet,
        canonical_gender: Gender::Receptacle,
        gender_labels: GenderLabels::STANDARD,
        outline: OutlineKind::FirewireKeyed {
            slant_top_right: false,
        },
        aspect: 1.6,
        description: "9-pin bilingual IEEE 1394b FireWire 800 connector.",
        keywords: "firewire 800 1394b 9pin",
        pins: FW9_PINS,
        profiles: FW9_PROFS,
    },
    ConnectorDef {
        id: "rj45",
        name: "Ethernet RJ45 (8P8C Modular)",
        short_name: "RJ45",
        family: Family::UsbFirewireNet,
        canonical_gender: Gender::Receptacle,
        gender_labels: GenderLabels::MODULAR,
        outline: OutlineKind::ModularJack { tab_bottom: true },
        aspect: 1.3,
        description: "8P8C modular Ethernet jack/plug with T568B, T568A, Cisco Console, and DMX512 pinouts.",
        keywords: "ethernet rj45 8p8c t568b t568a crossover poe cisco console dmx",
        pins: RJ45_PINS,
        profiles: RJ45_PROFS,
    },
    ConnectorDef {
        id: "rj12",
        name: "RJ12 Modular (6P6C)",
        short_name: "RJ12",
        family: Family::UsbFirewireNet,
        canonical_gender: Gender::Receptacle,
        gender_labels: GenderLabels::MODULAR,
        outline: OutlineKind::ModularJack { tab_bottom: true },
        aspect: 1.25,
        description: "6-position 6-conductor modular jack (telecom 3-pair, Microchip PICkit/ICD).",
        keywords: "rj12 rj11 6p6c pic icsp phone",
        pins: RJ12_PINS,
        profiles: RJ12_PROFS,
    },
];
