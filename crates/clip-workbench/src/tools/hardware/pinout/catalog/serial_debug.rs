//! D-Sub serial (DE-9, DB-25), RS-422/RS-485 fieldbus, and JTAG/SWD/ICSP debug headers.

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

// --- DE-9 (commonly called DB-9) ---
// Canonical Male Mating Face: top row 1..5 L->R, bottom row 6..9 L->R
static DE9_PINS: &[PinGeom] = &[
    p("1", -0.64, -0.30, Round),
    p("2", -0.32, -0.30, Round),
    p("3", 0.0, -0.30, Round),
    p("4", 0.32, -0.30, Round),
    p("5", 0.64, -0.30, Round),
    p("6", -0.48, 0.30, Round),
    p("7", -0.16, 0.30, Round),
    p("8", 0.16, 0.30, Round),
    p("9", 0.48, 0.30, Round),
];

static DE9_RS232_SIGS: &[PinSignal] = &[
    s(
        "DCD",
        Control,
        Some("Brown"),
        "Data Carrier Detect (In to DTE)",
    ),
    s(
        "RXD",
        Data,
        Some("Green"),
        "Receive Data (In to DTE; Out from DCE)",
    ),
    s(
        "TXD",
        Data,
        Some("Yellow"),
        "Transmit Data (Out from DTE; In to DCE)",
    ),
    s(
        "DTR",
        Control,
        Some("Orange"),
        "Data Terminal Ready (Out from DTE)",
    ),
    s("GND", Ground, Some("Black"), "Signal Ground (Common 0V)"),
    s("DSR", Control, Some("Blue"), "Data Set Ready (In to DTE)"),
    s(
        "RTS",
        Control,
        Some("Red"),
        "Request To Send (Out from DTE)",
    ),
    s("CTS", Control, Some("White"), "Clear To Send (In to DTE)"),
    s("RI", Control, Some("Purple"), "Ring Indicator (In to DTE)"),
];

static DE9_RS485_SIGS: &[PinSignal] = &[
    s(
        "GND / NC",
        Ground,
        None,
        "Signal ground or NC (varies by PLC)",
    ),
    s(
        "TXD− / D− (B)",
        DiffNeg,
        Some("White"),
        "RS-485 half-duplex B / RS-422 TX−",
    ),
    s(
        "TXD+ / D+ (A)",
        DiffPos,
        Some("Green"),
        "RS-485 half-duplex A / RS-422 TX+",
    ),
    s("RTS", Control, Some("Orange"), "Direction enable / NC"),
    s(
        "GND",
        Ground,
        Some("Black"),
        "Common signal ground / reference",
    ),
    s(
        "+5V / NC",
        PowerPos,
        None,
        "Termination pull-up / isolated +5V (check vendor)",
    ),
    s(
        "RXD− (B)",
        DiffNeg,
        Some("Blue"),
        "RS-422 4-wire Receive (−)",
    ),
    s(
        "RXD+ (A)",
        DiffPos,
        Some("Yellow"),
        "RS-422 4-wire Receive (+)",
    ),
    s("SHIELD", Shield, Some("Shield"), "Cable shield / Chassis"),
];

static DE9_CAN_SIGS: &[PinSignal] = &[
    s("NC", NcKey, None, "Reserved"),
    s(
        "CAN_L",
        DiffNeg,
        Some("Blue"),
        "Dominant low CAN differential line",
    ),
    s("CAN_GND", Ground, Some("Black"), "CAN ground reference"),
    s("NC", NcKey, None, "Reserved"),
    s("CAN_SHLD", Shield, Some("Shield"), "Optional cable shield"),
    s("GND (opt)", Ground, None, "Optional CAN ground"),
    s(
        "CAN_H",
        DiffPos,
        Some("White"),
        "Dominant high CAN differential line",
    ),
    s(
        "NC",
        NcKey,
        None,
        "Reserved (single-wire CAN on some nodes)",
    ),
    s(
        "CAN_V+",
        PowerPos,
        Some("Red"),
        "Optional external +7V..+24V bus supply",
    ),
];

static DE9_PROFS: &[PinProfile] = &[
    PinProfile {
        id: "rs232",
        name: "RS-232 (TIA-232 DTE)",
        summary: "Standard PC COM port DTE pinout: 2=RXD, 3=TXD, 5=GND",
        signals: DE9_RS232_SIGS,
    },
    PinProfile {
        id: "rs485",
        name: "RS-422 / RS-485 (Industrial)",
        summary: "Differential TX/RX and GND; check PLC/adapter A vs B labeling",
        signals: DE9_RS485_SIGS,
    },
    PinProfile {
        id: "can",
        name: "CAN Bus (CiA 303-1)",
        summary: "Pin 2=CAN_L, Pin 7=CAN_H, Pin 3=CAN_GND",
        signals: DE9_CAN_SIGS,
    },
];

// --- DB-25 ---
// Canonical Male Mating Face: top row 1..13 L->R, bottom row 14..25 L->R
static DB25_PINS: &[PinGeom] = &[
    p("1", -0.84, -0.28, Round),
    p("2", -0.70, -0.28, Round),
    p("3", -0.56, -0.28, Round),
    p("4", -0.42, -0.28, Round),
    p("5", -0.28, -0.28, Round),
    p("6", -0.14, -0.28, Round),
    p("7", 0.0, -0.28, Round),
    p("8", 0.14, -0.28, Round),
    p("9", 0.28, -0.28, Round),
    p("10", 0.42, -0.28, Round),
    p("11", 0.56, -0.28, Round),
    p("12", 0.70, -0.28, Round),
    p("13", 0.84, -0.28, Round),
    p("14", -0.77, 0.28, Round),
    p("15", -0.63, 0.28, Round),
    p("16", -0.49, 0.28, Round),
    p("17", -0.35, 0.28, Round),
    p("18", -0.21, 0.28, Round),
    p("19", -0.07, 0.28, Round),
    p("20", 0.07, 0.28, Round),
    p("21", 0.21, 0.28, Round),
    p("22", 0.35, 0.28, Round),
    p("23", 0.49, 0.28, Round),
    p("24", 0.63, 0.28, Round),
    p("25", 0.77, 0.28, Round),
];

static DB25_RS232_SIGS: &[PinSignal] = &[
    s(
        "PGND / Shield",
        Shield,
        Some("Shield"),
        "Protective chassis shield",
    ),
    s(
        "TXD",
        Data,
        Some("Yellow"),
        "Transmit Data (note: Pin 2 vs DE-9 Pin 3!)",
    ),
    s(
        "RXD",
        Data,
        Some("Green"),
        "Receive Data (note: Pin 3 vs DE-9 Pin 2!)",
    ),
    s("RTS", Control, Some("Red"), "Request To Send"),
    s("CTS", Control, Some("White"), "Clear To Send"),
    s("DSR", Control, Some("Blue"), "Data Set Ready"),
    s("GND", Ground, Some("Black"), "Signal Ground (common 0V)"),
    s("DCD", Control, Some("Brown"), "Data Carrier Detect"),
    s("+TX Test", NcKey, None, "Reserved"),
    s("-TX Test", NcKey, None, "Reserved"),
    s("QM / NC", NcKey, None, "Unassigned / Equalizer Mode"),
    s("SDCD", NcKey, None, "Secondary DCD"),
    s("SCTS", NcKey, None, "Secondary CTS"),
    s("STXD", NcKey, None, "Secondary TXD"),
    s("TC", Clock, None, "Transmit Signal Element Timing (DCE)"),
    s("SRXD", NcKey, None, "Secondary RXD"),
    s("RC", Clock, None, "Receive Signal Element Timing (DCE)"),
    s("LL", NcKey, None, "Local Loopback"),
    s("SRTS", NcKey, None, "Secondary RTS"),
    s("DTR", Control, Some("Orange"), "Data Terminal Ready"),
    s("RL / SQ", NcKey, None, "Remote Loopback / Signal Quality"),
    s("RI", Control, Some("Purple"), "Ring Indicator"),
    s("CH / CI", NcKey, None, "Data Signal Rate Selector"),
    s("DTE Clk", Clock, None, "Transmit Timing (DTE source)"),
    s("TM", NcKey, None, "Test Mode"),
];

static DB25_LPT_SIGS: &[PinSignal] = &[
    s("nStrobe", Control, None, "Strobe (active low)"),
    s("D0", Data, None, "Data bit 0"),
    s("D1", Data, None, "Data bit 1"),
    s("D2", Data, None, "Data bit 2"),
    s("D3", Data, None, "Data bit 3"),
    s("D4", Data, None, "Data bit 4"),
    s("D5", Data, None, "Data bit 5"),
    s("D6", Data, None, "Data bit 6"),
    s("D7", Data, None, "Data bit 7"),
    s("nAck", Control, None, "Acknowledge"),
    s("Busy", Control, None, "Printer Busy"),
    s("PaperOut", Control, None, "Paper Out"),
    s("Select", Control, None, "Online / Select"),
    s("nAutoFd", Control, None, "Auto Linefeed"),
    s("nError", Control, None, "Fault / Error"),
    s("nInit", Control, None, "Reset / Initialize"),
    s("nSelectIn", Control, None, "Select Printer"),
    s("GND", Ground, None, "Ground"),
    s("GND", Ground, None, "Ground"),
    s("GND", Ground, None, "Ground"),
    s("GND", Ground, None, "Ground"),
    s("GND", Ground, None, "Ground"),
    s("GND", Ground, None, "Ground"),
    s("GND", Ground, None, "Ground"),
    s("GND", Ground, None, "Ground"),
];

static DB25_TASCAM_SIGS: &[PinSignal] = &[
    s("Ch 8 (+)", AudioHot, None, "Channel 8 Hot (+)"),
    s("Ch 8 GND", Ground, None, "Channel 8 Shield"),
    s("Ch 7 (−)", AudioCold, None, "Channel 7 Cold (−)"),
    s("Ch 6 (+)", AudioHot, None, "Channel 6 Hot (+)"),
    s("Ch 6 GND", Ground, None, "Channel 6 Shield"),
    s("Ch 5 (−)", AudioCold, None, "Channel 5 Cold (−)"),
    s("Ch 4 (+)", AudioHot, None, "Channel 4 Hot (+)"),
    s("Ch 4 GND", Ground, None, "Channel 4 Shield"),
    s("Ch 3 (−)", AudioCold, None, "Channel 3 Cold (−)"),
    s("Ch 2 (+)", AudioHot, None, "Channel 2 Hot (+)"),
    s("Ch 2 GND", Ground, None, "Channel 2 Shield"),
    s("Ch 1 (−)", AudioCold, None, "Channel 1 Cold (−)"),
    s("NC", NcKey, None, "Unused (Pin 13)"),
    s("Ch 8 (−)", AudioCold, None, "Channel 8 Cold (−)"),
    s("Ch 7 (+)", AudioHot, None, "Channel 7 Hot (+)"),
    s("Ch 7 GND", Ground, None, "Channel 7 Shield"),
    s("Ch 6 (−)", AudioCold, None, "Channel 6 Cold (−)"),
    s("Ch 5 (+)", AudioHot, None, "Channel 5 Hot (+)"),
    s("Ch 5 GND", Ground, None, "Channel 5 Shield"),
    s("Ch 4 (−)", AudioCold, None, "Channel 4 Cold (−)"),
    s("Ch 3 (+)", AudioHot, None, "Channel 3 Hot (+)"),
    s("Ch 3 GND", Ground, None, "Channel 3 Shield"),
    s("Ch 2 (−)", AudioCold, None, "Channel 2 Cold (−)"),
    s("Ch 1 (+)", AudioHot, None, "Channel 1 Hot (+)"),
    s("Ch 1 GND", Ground, None, "Channel 1 Shield"),
];

static DB25_PROFS: &[PinProfile] = &[
    PinProfile {
        id: "rs232",
        name: "RS-232 Serial",
        summary: "Classic 25-pin RS-232 (2=TXD, 3=RXD, 7=GND)",
        signals: DB25_RS232_SIGS,
    },
    PinProfile {
        id: "lpt",
        name: "IEEE 1284 Parallel (LPT)",
        summary: "Centronics / PC IEEE 1284 bidirectional parallel printer port",
        signals: DB25_LPT_SIGS,
    },
    PinProfile {
        id: "tascam",
        name: "Tascam DB-25 (AES59 8-Ch Audio)",
        summary: "8 balanced analog or AES/EBU studio snake channels (Pin 1=Ch8+, Pin 24=Ch1+)",
        signals: DB25_TASCAM_SIGS,
    },
];

// --- RS-485 3-pin Screw Terminal (Half Duplex) ---
static RS485_3_PINS: &[PinGeom] = &[
    p("1", -0.58, 0.0, Round),
    p("2", 0.0, 0.0, Round),
    p("3", 0.58, 0.0, Round),
];
static RS485_3_SIGS: &[PinSignal] = &[
    s(
        "A / D+ (Data+)",
        DiffPos,
        Some("Green"),
        "Non-inverting line (check vendor A/B polarity!)",
    ),
    s("B / D− (Data−)", DiffNeg, Some("White"), "Inverting line"),
    s(
        "GND / Shield",
        Ground,
        Some("Black"),
        "Isolated signal common / shield",
    ),
];
static RS485_3_PROFS: &[PinProfile] = &[PinProfile {
    id: "rs485_half",
    name: "RS-485 / NRS-485 Half-Duplex",
    summary: "2-wire differential + reference common (TIA/EIA-485)",
    signals: RS485_3_SIGS,
}];

// --- RS-422 / Full-Duplex RS-485 5-pin Screw Terminal ---
static RS422_5_PINS: &[PinGeom] = &[
    p("1", -0.72, 0.0, Round),
    p("2", -0.36, 0.0, Round),
    p("3", 0.0, 0.0, Round),
    p("4", 0.36, 0.0, Round),
    p("5", 0.72, 0.0, Round),
];
static RS422_5_SIGS: &[PinSignal] = &[
    s(
        "TX+ (Y)",
        DiffPos,
        Some("Orange"),
        "Differential Transmit (+)",
    ),
    s(
        "TX− (Z)",
        DiffNeg,
        Some("White"),
        "Differential Transmit (−)",
    ),
    s(
        "RX+ (A)",
        DiffPos,
        Some("Green"),
        "Differential Receive (+)",
    ),
    s("RX− (B)", DiffNeg, Some("Blue"), "Differential Receive (−)"),
    s("GND", Ground, Some("Black"), "Common 0V reference"),
];
static RS422_5_PROFS: &[PinProfile] = &[PinProfile {
    id: "rs422",
    name: "RS-422 / 4-Wire RS-485",
    summary: "Full-duplex differential TX±, RX±, and reference Ground",
    signals: RS422_5_SIGS,
}];

// --- ARM Cortex 10-Pin JTAG/SWD (1.27mm) ---
static ARM10_PINS: &[PinGeom] = &[
    p("1", -0.22, -0.56, Square),
    p("2", 0.22, -0.56, Round),
    p("3", -0.22, -0.28, Round),
    p("4", 0.22, -0.28, Round),
    p("5", -0.22, 0.0, Round),
    p("6", 0.22, 0.0, Round),
    p("7", -0.22, 0.28, MissingKey),
    p("8", 0.22, 0.28, Round),
    p("9", -0.22, 0.56, Round),
    p("10", 0.22, 0.56, Round),
];
static ARM10_SIGS: &[PinSignal] = &[
    s(
        "VTref",
        PowerPos,
        Some("Red"),
        "Target I/O voltage reference (1.8V–3.3V)",
    ),
    s(
        "SWDIO / TMS",
        Data,
        Some("Green"),
        "SWD bidirectional data / JTAG TMS",
    ),
    s("GND", Ground, Some("Black"), "Ground"),
    s("SWCLK / TCK", Clock, Some("Yellow"), "SWD / JTAG Clock"),
    s("GND", Ground, Some("Black"), "Ground"),
    s(
        "SWO / TDO",
        Data,
        Some("Blue"),
        "Trace output SWO / JTAG TDO",
    ),
    s(
        "KEY (Missing)",
        NcKey,
        None,
        "Key pin / plug cavity (Pin 7)",
    ),
    s("TDI", Data, Some("White"), "JTAG TDI (NC in SWD)"),
    s(
        "GNDDetect",
        Ground,
        None,
        "Pulled to GND on cable to detect plug",
    ),
    s("nRESET", Control, Some("Orange"), "Active-low target reset"),
];
static ARM10_PROFS: &[PinProfile] = &[PinProfile {
    id: "cortex_10",
    name: "ARM Cortex 10-pin (SWD + JTAG)",
    summary: "1.27mm dual-row SWD/JTAG debug header",
    signals: ARM10_SIGS,
}];

// --- ARM 20-Pin JTAG (2.54mm) ---
static ARM20_PINS: &[PinGeom] = &[
    p("1", -0.20, -0.78, Square),
    p("2", 0.20, -0.78, Round),
    p("3", -0.20, -0.60, Round),
    p("4", 0.20, -0.60, Round),
    p("5", -0.20, -0.43, Round),
    p("6", 0.20, -0.43, Round),
    p("7", -0.20, -0.26, Round),
    p("8", 0.20, -0.26, Round),
    p("9", -0.20, -0.09, Round),
    p("10", 0.20, -0.09, Round),
    p("11", -0.20, 0.09, Round),
    p("12", 0.20, 0.09, Round),
    p("13", -0.20, 0.26, Round),
    p("14", 0.20, 0.26, Round),
    p("15", -0.20, 0.43, Round),
    p("16", 0.20, 0.43, Round),
    p("17", -0.20, 0.60, Round),
    p("18", 0.20, 0.60, Round),
    p("19", -0.20, 0.78, Round),
    p("20", 0.20, 0.78, Round),
];
static ARM20_SIGS: &[PinSignal] = &[
    s(
        "VTref",
        PowerPos,
        Some("Red"),
        "Target I/O voltage reference",
    ),
    s(
        "NC / Vsupply",
        PowerPos,
        None,
        "NC or Target supply (do not cross-tie casually)",
    ),
    s("nTRST", Control, Some("Purple"), "TAP Reset"),
    s("GND", Ground, Some("Black"), "Ground"),
    s("TDI", Data, Some("White"), "Test Data In"),
    s("GND", Ground, Some("Black"), "Ground"),
    s(
        "TMS / SWDIO",
        Data,
        Some("Green"),
        "Test Mode Select / SWDIO",
    ),
    s("GND", Ground, Some("Black"), "Ground"),
    s("TCK / SWCLK", Clock, Some("Yellow"), "Test Clock / SWCLK"),
    s("GND", Ground, Some("Black"), "Ground"),
    s("RTCK", Clock, None, "Return Test Clock"),
    s("GND", Ground, Some("Black"), "Ground"),
    s("TDO / SWO", Data, Some("Blue"), "Test Data Out / SWO"),
    s("GND", Ground, Some("Black"), "Ground"),
    s("nSRST", Control, Some("Orange"), "System Reset"),
    s("GND", Ground, Some("Black"), "Ground"),
    s("DBGRQ", Control, None, "Debug Request (usually NC)"),
    s("GND", Ground, Some("Black"), "Ground"),
    s("DBGACK / 5V", PowerPos, None, "Debug Ack or +5V on J-Link"),
    s("GND", Ground, Some("Black"), "Ground"),
];
static ARM20_PROFS: &[PinProfile] = &[PinProfile {
    id: "arm20",
    name: "ARM 20-Pin Standard JTAG",
    summary: "Classic 2.54mm 20-pin JTAG/SWD IDC header (J-Link, ULINK, ST-Link)",
    signals: ARM20_SIGS,
}];

// --- AVR / Arduino ICSP 6-pin ---
static ICSP6_PINS: &[PinGeom] = &[
    p("1", -0.26, -0.46, Square),
    p("2", 0.26, -0.46, Round),
    p("3", -0.26, 0.0, Round),
    p("4", 0.26, 0.0, Round),
    p("5", -0.26, 0.46, Round),
    p("6", 0.26, 0.46, Round),
];
static ICSP6_SIGS: &[PinSignal] = &[
    s(
        "MISO",
        Data,
        Some("Blue"),
        "SPI Controller In / Peripheral Out",
    ),
    s("+5V / VTG", PowerPos, Some("Red"), "Target VCC supply"),
    s("SCK", Clock, Some("Yellow"), "SPI Clock"),
    s(
        "MOSI",
        Data,
        Some("Green"),
        "SPI Controller Out / Peripheral In",
    ),
    s("RESET", Control, Some("Orange"), "Active-low Reset"),
    s("GND", Ground, Some("Black"), "Ground"),
];
static ICSP6_PROFS: &[PinProfile] = &[PinProfile {
    id: "avr_isp",
    name: "AVR / Arduino 6-Pin ICSP",
    summary: "Standard 2×3 2.54mm SPI in-circuit programming header",
    signals: ICSP6_SIGS,
}];

// --- TI / Xilinx 14-pin JTAG ---
static JTAG14_PINS: &[PinGeom] = &[
    p("1", -0.20, -0.66, Square),
    p("2", 0.20, -0.66, Round),
    p("3", -0.20, -0.44, Round),
    p("4", 0.20, -0.44, Round),
    p("5", -0.20, -0.22, Round),
    p("6", 0.20, -0.22, MissingKey),
    p("7", -0.20, 0.0, Round),
    p("8", 0.20, 0.0, Round),
    p("9", -0.20, 0.22, Round),
    p("10", 0.20, 0.22, Round),
    p("11", -0.20, 0.44, Round),
    p("12", 0.20, 0.44, Round),
    p("13", -0.20, 0.66, Round),
    p("14", 0.20, 0.66, Round),
];
static JTAG14_TI_SIGS: &[PinSignal] = &[
    s("TMS", Data, Some("Green"), "Test Mode Select"),
    s("nTRST", Control, Some("Purple"), "TAP Reset"),
    s("TDI", Data, Some("White"), "Test Data In"),
    s("GND", Ground, Some("Black"), "Ground"),
    s(
        "PD (Vref)",
        PowerPos,
        Some("Red"),
        "Presence Detect / Target Vref",
    ),
    s("KEY", NcKey, None, "Key pin (often absent)"),
    s("TDO", Data, Some("Blue"), "Test Data Out"),
    s("GND", Ground, Some("Black"), "Ground"),
    s("TCK_RET", Clock, None, "Return Clock"),
    s("GND", Ground, Some("Black"), "Ground"),
    s("TCK", Clock, Some("Yellow"), "Test Clock"),
    s("GND", Ground, Some("Black"), "Ground"),
    s("EMU0", Control, None, "Emulator 0 / Halt"),
    s("EMU1", Control, None, "Emulator 1"),
];
static JTAG14_PROFS: &[PinProfile] = &[PinProfile {
    id: "ti_jtag14",
    name: "TI 14-Pin JTAG (XDS)",
    summary: "Texas Instruments 2×7 DSP/MCU JTAG header",
    signals: JTAG14_TI_SIGS,
}];

// --- Tag-Connect TC2030 6-pin ---
static TC2030_PINS: &[PinGeom] = &[
    p("1", -0.50, -0.30, Pad),
    p("3", 0.0, -0.30, Pad),
    p("5", 0.50, -0.30, Pad),
    p("2", -0.50, 0.30, Pad),
    p("4", 0.0, 0.30, Pad),
    p("6", 0.50, 0.30, Pad),
];
static TC2030_SWD_SIGS: &[PinSignal] = &[
    s("VCC", PowerPos, Some("Red"), "Target Voltage Reference"),
    s("nRESET", Control, Some("Orange"), "Reset"),
    s("GND", Ground, Some("Black"), "Ground"),
    s("SWDIO / TMS", Data, Some("Green"), "SWD Data / JTAG TMS"),
    s("SWCLK / TCK", Clock, Some("Yellow"), "SWD Clock / JTAG TCK"),
    s("SWO / TDO", Data, Some("Blue"), "Trace SWO / TDO"),
];
static TC2030_PROFS: &[PinProfile] = &[PinProfile {
    id: "swd",
    name: "TC2030 ARM SWD Footprint",
    summary: "No-cost pogo-pin PCB footprint (3 alignment holes + 6 pads)",
    signals: TC2030_SWD_SIGS,
}];

pub(super) static CONNECTORS: &[ConnectorDef] = &[
    ConnectorDef {
        id: "de_9",
        name: "DE-9 (DB-9 Serial / CAN / RS-485)",
        short_name: "DE-9",
        family: Family::SerialDebug,
        canonical_gender: Gender::Plug,
        gender_labels: GenderLabels::STANDARD,
        outline: OutlineKind::DSub,
        aspect: 1.85,
        description: "9-pin D-subminiature connector (EIA/TIA-232 RS-232, industrial RS-422/485, CAN bus).",
        keywords: "de9 db9 rs232 serial com null modem rs422 rs485 can",
        pins: DE9_PINS,
        profiles: DE9_PROFS,
    },
    ConnectorDef {
        id: "db_25",
        name: "DB-25 (RS-232 / LPT / Tascam Audio)",
        short_name: "DB-25",
        family: Family::SerialDebug,
        canonical_gender: Gender::Plug,
        gender_labels: GenderLabels::STANDARD,
        outline: OutlineKind::DSub,
        aspect: 2.95,
        description: "25-pin D-subminiature connector used for RS-232, IEEE 1284 parallel ports, and Tascam 8-channel audio snakes.",
        keywords: "db25 rs232 serial lpt parallel tascam aes59",
        pins: DB25_PINS,
        profiles: DB25_PROFS,
    },
    ConnectorDef {
        id: "rs485_3",
        name: "RS-485 / NRS-485 3-Pin Terminal",
        short_name: "RS-485 3p",
        family: Family::SerialDebug,
        canonical_gender: Gender::Receptacle,
        gender_labels: GenderLabels::STANDARD,
        outline: OutlineKind::TerminalBlock,
        aspect: 1.8,
        description: "3-pin Phoenix pluggable terminal block for half-duplex differential RS-485 / NRS-485.",
        keywords: "rs485 nrs485 nrs-485 rs-485 modbus phoenix terminal",
        pins: RS485_3_PINS,
        profiles: RS485_3_PROFS,
    },
    ConnectorDef {
        id: "rs422_5",
        name: "RS-422 / 4-Wire RS-485 5-Pin Terminal",
        short_name: "RS-422 5p",
        family: Family::SerialDebug,
        canonical_gender: Gender::Receptacle,
        gender_labels: GenderLabels::STANDARD,
        outline: OutlineKind::TerminalBlock,
        aspect: 2.35,
        description: "5-pin Phoenix terminal block for full-duplex RS-422 / 4-wire RS-485 (TX±, RX±, GND).",
        keywords: "rs422 rs-422 rs485 full duplex phoenix terminal",
        pins: RS422_5_PINS,
        profiles: RS422_5_PROFS,
    },
    ConnectorDef {
        id: "jtag_arm_10",
        name: "ARM 10-Pin Cortex Debug (1.27mm)",
        short_name: "SWD-10",
        family: Family::SerialDebug,
        canonical_gender: Gender::Receptacle,
        gender_labels: GenderLabels::HEADER,
        outline: OutlineKind::IdcHeader {
            notch_top: true,
            red_stripe_bottom: false,
        },
        aspect: 0.72,
        description: "Standard 2×5 1.27mm pitch ARM Cortex-M JTAG/SWD debug header (pin 7 keyed).",
        keywords: "jtag swd arm cortex 10pin debug",
        pins: ARM10_PINS,
        profiles: ARM10_PROFS,
    },
    ConnectorDef {
        id: "jtag_arm_20",
        name: "ARM 20-Pin Standard JTAG (2.54mm)",
        short_name: "JTAG-20",
        family: Family::SerialDebug,
        canonical_gender: Gender::Receptacle,
        gender_labels: GenderLabels::HEADER,
        outline: OutlineKind::IdcHeader {
            notch_top: true,
            red_stripe_bottom: false,
        },
        aspect: 0.50,
        description: "Full-size 2×10 2.54mm ARM JTAG / SWD IDC header used by J-Link and classic probes.",
        keywords: "jtag arm 20pin jlink ulink debug",
        pins: ARM20_PINS,
        profiles: ARM20_PROFS,
    },
    ConnectorDef {
        id: "avr_isp_6",
        name: "AVR / ICSP 6-Pin Header",
        short_name: "ICSP-6",
        family: Family::SerialDebug,
        canonical_gender: Gender::Receptacle,
        gender_labels: GenderLabels::HEADER,
        outline: OutlineKind::IdcHeader {
            notch_top: true,
            red_stripe_bottom: false,
        },
        aspect: 0.90,
        description: "Standard 2×3 2.54mm AVR/Arduino SPI in-circuit programming header.",
        keywords: "avr icsp isp spi arduino 6pin",
        pins: ICSP6_PINS,
        profiles: ICSP6_PROFS,
    },
    ConnectorDef {
        id: "jtag_14",
        name: "TI 14-Pin JTAG Header",
        short_name: "JTAG-14",
        family: Family::SerialDebug,
        canonical_gender: Gender::Receptacle,
        gender_labels: GenderLabels::HEADER,
        outline: OutlineKind::IdcHeader {
            notch_top: true,
            red_stripe_bottom: false,
        },
        aspect: 0.60,
        description: "14-pin 2×7 JTAG debug header used on TI DSP/C2000/MSP targets (pin 6 keyed).",
        keywords: "jtag ti 14pin xds dsp",
        pins: JTAG14_PINS,
        profiles: JTAG14_PROFS,
    },
    ConnectorDef {
        id: "tag_connect_6",
        name: "Tag-Connect TC2030 (6-Pin SWD)",
        short_name: "TC2030",
        family: Family::SerialDebug,
        canonical_gender: Gender::Receptacle,
        gender_labels: GenderLabels::HEADER,
        outline: OutlineKind::TerminalBlock,
        aspect: 1.9,
        description: "Spring-pin pogo PCB debug footprint without a soldered header.",
        keywords: "tag connect tc2030 swd pogo",
        pins: TC2030_PINS,
        profiles: TC2030_PROFS,
    },
];
