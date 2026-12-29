//! Audio, MIDI, PS/2 & Eurorack connectors.

use super::super::model::{
    ConnectorDef, Family, Gender, GenderLabels, OutlineKind, PinGeom, PinProfile, PinRole::*,
    PinShape::*, PinSignal,
};

use super::{p, s};

// --- DIN-3 (180 deg) ---
// Canonical Female Mating Face: notch TOP (y < 0), bottom arc L->R: 1, 2, 3
static DIN3_PINS: &[PinGeom] = &[
    p("1", -0.58, 0.08, Round),
    p("2", 0.0, 0.56, Round),
    p("3", 0.58, 0.08, Round),
];
static DIN3_SIGS: &[PinSignal] = &[
    s(
        "Ch 1 / Hot",
        AudioHot,
        Some("Red"),
        "Left or Hot (+), mono DIN",
    ),
    s(
        "Ground / Shield",
        Ground,
        Some("Black"),
        "Screen / Signal return",
    ),
    s("Ch 2 / Cold", AudioCold, Some("White"), "Right or Cold (−)"),
];
static DIN3_PROFS: &[PinProfile] = &[PinProfile {
    id: "audio",
    name: "Balanced / Stereo DIN-3",
    summary: "3-pin 180° circular DIN (IEC 60130-9)",
    signals: DIN3_SIGS,
}];

// --- DIN-5 (180 deg) ---
// Canonical Female Mating Face: notch TOP, bottom U-arc L->R: 1, 4, 2, 5, 3
static DIN5_180_PINS: &[PinGeom] = &[
    p("1", -0.64, 0.04, Round),
    p("4", -0.45, 0.44, Round),
    p("2", 0.0, 0.60, Round),
    p("5", 0.45, 0.44, Round),
    p("3", 0.64, 0.04, Round),
];
static DIN5_MIDI_SIGS: &[PinSignal] = &[
    s(
        "NC / Reserved",
        NcKey,
        None,
        "Unused in MIDI 1.0 (some phantom power mods use 1/3)",
    ),
    s(
        "Current Loop (+)",
        DiffPos,
        Some("Red"),
        "220 Ω to +5V on Out; opto anode on In",
    ),
    s(
        "Shield / GND",
        Ground,
        Some("Shield"),
        "Connected on MIDI Out/Thru; lifted on MIDI In",
    ),
    s(
        "Current Loop (−)",
        DiffNeg,
        Some("White"),
        "TX UART / 220 Ω on Out; opto cathode on In",
    ),
    s("NC / Reserved", NcKey, None, "Unused in standard MIDI 1.0"),
];
static DIN5_SYNC24_SIGS: &[PinSignal] = &[
    s(
        "Start / Stop",
        Control,
        Some("Yellow"),
        "RUN = +5V, STOP = 0V (Roland DIN Sync24)",
    ),
    s("Ground", Ground, Some("Black"), "Common 0V reference"),
    s(
        "Clock (24 PPQN)",
        Clock,
        Some("Orange"),
        "24 pulses per quarter note, 5V CMOS",
    ),
    s(
        "Reset / Continue",
        Control,
        Some("Blue"),
        "Reset/Fill/Continue on supported gear",
    ),
    s(
        "Continue / Start",
        Control,
        Some("Green"),
        "Continue (optional on Sync24)",
    ),
];
static DIN5_AUDIO_SIGS: &[PinSignal] = &[
    s(
        "Left In / Record",
        AudioHot,
        Some("White"),
        "Line/Tape Record Left",
    ),
    s("Ground", Ground, Some("Black"), "Signal ground / shield"),
    s(
        "Left Out / Play",
        AudioHot,
        Some("Red"),
        "Line/Tape Playback Left (Mono on 3-pin)",
    ),
    s(
        "Right Out / Play",
        AudioCold,
        Some("Yellow"),
        "Line/Tape Playback Right",
    ),
    s(
        "Right In / Record",
        AudioCold,
        Some("Blue"),
        "Line/Tape Record Right",
    ),
];
static DIN5_AT_KBD_SIGS: &[PinSignal] = &[
    s(
        "CLK",
        Clock,
        Some("Yellow"),
        "PC/AT Keyboard Clock (open-collector)",
    ),
    s("DATA", Data, Some("Green"), "PC/AT Keyboard Data"),
    s(
        "NC / Reset",
        NcKey,
        None,
        "Not connected on AT (Reset on XT)",
    ),
    s("GND", Ground, Some("Black"), "Ground return"),
    s(
        "+5V VCC",
        PowerPos,
        Some("Red"),
        "+5V supply from motherboard",
    ),
];
static DIN5_180_PROFS: &[PinProfile] = &[
    PinProfile {
        id: "midi",
        name: "MIDI 1.0 (In / Out / Thru)",
        summary: "Note pin order left-to-right on Female socket: 1, 4, 2, 5, 3",
        signals: DIN5_MIDI_SIGS,
    },
    PinProfile {
        id: "sync24",
        name: "DIN Sync24 (Roland)",
        summary: "24 PPQN analog drum machine clock & start/stop",
        signals: DIN5_SYNC24_SIGS,
    },
    PinProfile {
        id: "audio",
        name: "Stereo Line / Tape I/O",
        summary: "Classic European hi-fi bidirectional stereo record/play",
        signals: DIN5_AUDIO_SIGS,
    },
    PinProfile {
        id: "at_kbd",
        name: "IBM PC/AT Keyboard",
        summary: "5-pin DIN PC/AT bidirectional synchronous keyboard interface",
        signals: DIN5_AT_KBD_SIGS,
    },
];

// --- DIN-5 (240 deg Domino) ---
static DIN5_240_PINS: &[PinGeom] = &[
    p("1", -0.58, -0.18, Round),
    p("2", -0.42, 0.42, Round),
    p("3", 0.0, 0.62, Round),
    p("4", 0.42, 0.42, Round),
    p("5", 0.58, -0.18, Round),
];
static DIN5_240_SIGS: &[PinSignal] = &[
    s("Pin 1", AudioHot, Some("Red"), "Audio / Signal A"),
    s("Pin 2", Data, Some("White"), "Signal B"),
    s("Ground", Ground, Some("Black"), "Common ground"),
    s("Pin 4", AudioCold, Some("Yellow"), "Signal C"),
    s("Pin 5", PowerPos, Some("Orange"), "Signal D / Power"),
];
static DIN5_240_PROFS: &[PinProfile] = &[PinProfile {
    id: "general",
    name: "DIN-5 (240° · 60° pitch)",
    summary: "5 pins spread over 240° (IEC 60130-9)",
    signals: DIN5_240_SIGS,
}];

// --- DIN-6 (240 deg) ---
static DIN6_PINS: &[PinGeom] = &[
    p("1", -0.56, -0.22, Round),
    p("2", -0.56, 0.28, Round),
    p("3", 0.0, 0.60, Round),
    p("4", 0.56, 0.28, Round),
    p("5", 0.56, -0.22, Round),
    p("6", 0.0, 0.02, Round),
];
static DIN6_IEC_SIGS: &[PinSignal] = &[
    s("SRQIN", Control, Some("Orange"), "Service Request In"),
    s("GND", Ground, Some("Black"), "Signal ground"),
    s("ATN", Control, Some("Yellow"), "Attention"),
    s("CLK", Clock, Some("Green"), "Serial clock"),
    s("DATA", Data, Some("Blue"), "Serial data"),
    s("RESET#", Control, Some("White"), "Bus reset (center pin)"),
];
static DIN6_PROFS: &[PinProfile] = &[PinProfile {
    id: "cbm_iec",
    name: "Commodore IEC / General 6-pin",
    summary: "240° 5-pin perimeter + center pin 6",
    signals: DIN6_IEC_SIGS,
}];

// --- DIN-7 (270 deg) ---
static DIN7_PINS: &[PinGeom] = &[
    p("6", -0.46, -0.40, Round),
    p("1", -0.62, 0.04, Round),
    p("4", -0.42, 0.48, Round),
    p("2", 0.0, 0.62, Round),
    p("5", 0.42, 0.48, Round),
    p("3", 0.62, 0.04, Round),
    p("7", 0.46, -0.40, Round),
];
static DIN7_SIGS: &[PinSignal] = &[
    s(
        "Pin 6 (Power/Ctrl)",
        PowerPos,
        Some("Orange"),
        "Auxiliary power or control",
    ),
    s(
        "Pin 1 (Audio L In)",
        AudioHot,
        Some("White"),
        "Channel 1 / L In",
    ),
    s(
        "Pin 4 (Audio R Out)",
        AudioCold,
        Some("Yellow"),
        "Channel 4 / R Out",
    ),
    s("Pin 2 (GND)", Ground, Some("Black"), "Common ground"),
    s(
        "Pin 5 (Audio R In)",
        AudioCold,
        Some("Blue"),
        "Channel 5 / R In",
    ),
    s(
        "Pin 3 (Audio L Out)",
        AudioHot,
        Some("Red"),
        "Channel 3 / L Out",
    ),
    s(
        "Pin 7 (Ctrl/Power)",
        PowerPos,
        Some("Brown"),
        "Auxiliary / mute / trigger",
    ),
];
static DIN7_PROFS: &[PinProfile] = &[PinProfile {
    id: "general",
    name: "DIN-7 (270° Audio / Synth)",
    summary: "Standard 180° 5-pin arc plus outer pins 6 & 7 at ±135°",
    signals: DIN7_SIGS,
}];

// --- DIN-8 (262 deg) ---
static DIN8_PINS: &[PinGeom] = &[
    p("6", -0.48, -0.36, Round),
    p("1", -0.64, 0.06, Round),
    p("4", -0.42, 0.48, Round),
    p("2", 0.0, 0.62, Round),
    p("5", 0.42, 0.48, Round),
    p("3", 0.64, 0.06, Round),
    p("7", 0.48, -0.36, Round),
    p("8", 0.0, 0.04, Round),
];
static DIN8_SIGS: &[PinSignal] = &[
    s(
        "Pin 6 (Green / Aux)",
        Data,
        Some("Green"),
        "RGB Green or CV/Gate A",
    ),
    s(
        "Pin 1 (Audio R)",
        AudioHot,
        Some("Red"),
        "Audio or MIDI pin 1",
    ),
    s(
        "Pin 4 (CSYNC / Loop+)",
        DiffPos,
        Some("Yellow"),
        "Composite Sync or Loop +",
    ),
    s("Pin 2 (GND)", Ground, Some("Black"), "Common Ground"),
    s(
        "Pin 5 (Audio L / Loop−)",
        DiffNeg,
        Some("White"),
        "Audio Left or Loop −",
    ),
    s(
        "Pin 3 (Comp Video)",
        Data,
        Some("Orange"),
        "Composite Video or Aux",
    ),
    s("Pin 7 (Red)", Data, Some("Brown"), "RGB Red or +12V/+5V"),
    s(
        "Pin 8 (Blue / Center)",
        Data,
        Some("Blue"),
        "Center pin (RGB Blue or Aux)",
    ),
];
static DIN8_PROFS: &[PinProfile] = &[PinProfile {
    id: "din8_262",
    name: "DIN-8 (262° Horseshoe)",
    summary: "262° perimeter 1–7 plus center pin 8 (Note: 270° variant swaps pin 8 height)",
    signals: DIN8_SIGS,
}];

// --- Mini-DIN 4 (S-Video) ---
// Canonical Female Mating Face, key notch bottom / center: top 3,4; bottom 1,2
static MINI_DIN4_PINS: &[PinGeom] = &[
    p("3", -0.38, -0.24, Round),
    p("4", 0.38, -0.24, Round),
    p("1", -0.44, 0.24, Round),
    p("2", 0.44, 0.24, Round),
];
static MINI_DIN4_SIGS: &[PinSignal] = &[
    s(
        "Y (Luminance)",
        Data,
        Some("Yellow"),
        "Luminance + Sync (75 Ω)",
    ),
    s(
        "C (Chrominance)",
        Data,
        Some("Red"),
        "Chrominance subcarrier (75 Ω)",
    ),
    s("Y GND", Ground, Some("Black"), "Luminance return"),
    s("C GND", Ground, Some("Brown"), "Chrominance return"),
];
static MINI_DIN4_PROFS: &[PinProfile] = &[PinProfile {
    id: "svideo",
    name: "S-Video (Y/C)",
    summary: "4-pin Mini-DIN S-Video luminance/chrominance interface",
    signals: MINI_DIN4_SIGS,
}];

// --- Mini-DIN 6 (PS/2 Keyboard & Mouse) ---
// Canonical Female Mating Face (rectangular key at bottom)
static MINI_DIN6_PINS: &[PinGeom] = &[
    p("5", -0.40, -0.26, Round),
    p("6", 0.40, -0.26, Round),
    p("3", -0.52, 0.14, Round),
    p("4", 0.52, 0.14, Round),
    p("1", -0.24, 0.48, Round),
    p("2", 0.24, 0.48, Round),
];
static MINI_DIN6_PS2_SIGS: &[PinSignal] = &[
    s(
        "CLK",
        Clock,
        Some("Yellow"),
        "Clock (10–16.7 kHz open-collector)",
    ),
    s("NC", NcKey, None, "Reserved / not connected"),
    s("GND", Ground, Some("Black"), "Ground return"),
    s(
        "+5V VCC",
        PowerPos,
        Some("Red"),
        "+5V DC power (~275 mA max)",
    ),
    s("DATA", Data, Some("Green"), "Bidirectional serial data"),
    s("NC", NcKey, None, "Reserved (mouse aux on some laptops)"),
];
static MINI_DIN6_PROFS: &[PinProfile] = &[PinProfile {
    id: "ps2",
    name: "PS/2 Keyboard & Mouse",
    summary: "Standard IBM PS/2 6-pin Mini-DIN port",
    signals: MINI_DIN6_PS2_SIGS,
}];

// --- Mini-DIN 8 (Mac Serial / VISCA RS-422) ---
static MINI_DIN8_PINS: &[PinGeom] = &[
    p("6", -0.44, -0.34, Round),
    p("7", 0.0, -0.34, Round),
    p("8", 0.44, -0.34, Round),
    p("3", -0.56, 0.06, Round),
    p("4", 0.0, 0.06, Round),
    p("5", 0.56, 0.06, Round),
    p("1", -0.32, 0.44, Round),
    p("2", 0.32, 0.44, Round),
];
static MINI_DIN8_MAC_SIGS: &[PinSignal] = &[
    s("TXD−", DiffNeg, Some("Orange"), "Transmit Data (−) RS-422"),
    s("GPi", Control, Some("Gray"), "General Purpose Input / DCD"),
    s("RXD+", DiffPos, Some("Green"), "Receive Data (+) RS-422"),
    s("TXD+", DiffPos, Some("Blue"), "Transmit Data (+) RS-422"),
    s("GND", Ground, Some("Black"), "Signal ground"),
    s("RXD−", DiffNeg, Some("White"), "Receive Data (−) RS-422"),
    s("HSKo", Control, Some("Yellow"), "Output Handshake (DTR)"),
    s("HSKi", Control, Some("Brown"), "Input Handshake (CTS)"),
];
static MINI_DIN8_PROFS: &[PinProfile] = &[PinProfile {
    id: "rs422",
    name: "RS-422 Serial (Mac / VISCA)",
    summary: "Apple Macintosh / Sony VISCA camera control RS-422 port",
    signals: MINI_DIN8_MAC_SIGS,
}];

// --- TRS 6.35mm / 3.5mm ---
static TRS_PINS: &[PinGeom] = &[
    p("T", -0.58, 0.0, Blade),
    p("R", 0.0, 0.0, Blade),
    p("S", 0.58, 0.0, Blade),
];
static TRS_INSERT_SIGS: &[PinSignal] = &[
    s(
        "Send (Out)",
        AudioHot,
        Some("Red"),
        "Tip = Mixer channel Send out to FX input",
    ),
    s(
        "Return (In)",
        AudioCold,
        Some("White"),
        "Ring = Mixer Return in from FX output",
    ),
    s(
        "Ground / Shield",
        Ground,
        Some("Shield"),
        "Shared Sleeve ground across Send & Return",
    ),
];
static TRS_STEREO_SIGS: &[PinSignal] = &[
    s("Left (+)", AudioHot, Some("White"), "Tip = Left channel"),
    s("Right (+)", AudioCold, Some("Red"), "Ring = Right channel"),
    s(
        "Ground / Shield",
        Ground,
        Some("Shield"),
        "Sleeve = Common return",
    ),
];
static TRS_BAL_SIGS: &[PinSignal] = &[
    s(
        "Hot (+)",
        AudioHot,
        Some("Red"),
        "Tip = Non-inverting balanced signal",
    ),
    s(
        "Cold (−)",
        AudioCold,
        Some("White"),
        "Ring = Inverting balanced signal",
    ),
    s(
        "Shield / GND",
        Ground,
        Some("Shield"),
        "Sleeve = Cable screen / 0V",
    ),
];
static TRS_MIDI_A_SIGS: &[PinSignal] = &[
    s(
        "MIDI Pin 5 (Sink)",
        DiffNeg,
        Some("White"),
        "Tip -> DIN-5 Pin 5 (Data / Current Sink)",
    ),
    s(
        "MIDI Pin 4 (Source)",
        DiffPos,
        Some("Red"),
        "Ring -> DIN-5 Pin 4 (+5V Source via 220 Ω)",
    ),
    s(
        "MIDI Pin 2 (Shield)",
        Ground,
        Some("Shield"),
        "Sleeve -> DIN-5 Pin 2 (Shield)",
    ),
];
static TRS_MIDI_B_SIGS: &[PinSignal] = &[
    s(
        "MIDI Pin 4 (Source)",
        DiffPos,
        Some("Red"),
        "Tip -> DIN-5 Pin 4 (Arturia / Novation rev1)",
    ),
    s(
        "MIDI Pin 5 (Sink)",
        DiffNeg,
        Some("White"),
        "Ring -> DIN-5 Pin 5 (Current Sink)",
    ),
    s(
        "MIDI Pin 2 (Shield)",
        Ground,
        Some("Shield"),
        "Sleeve -> DIN-5 Pin 2 (Shield)",
    ),
];
static TRS_PROFS: &[PinProfile] = &[
    PinProfile {
        id: "insert",
        name: "TRS Insert (Mixer Y-cable)",
        summary: "Tip = Send, Ring = Return, Sleeve = shared Ground",
        signals: TRS_INSERT_SIGS,
    },
    PinProfile {
        id: "stereo",
        name: "Stereo Headphone / Line",
        summary: "Tip = Left, Ring = Right, Sleeve = Ground",
        signals: TRS_STEREO_SIGS,
    },
    PinProfile {
        id: "balanced",
        name: "Balanced Mono Line",
        summary: "Tip = Hot (+), Ring = Cold (−), Sleeve = Shield",
        signals: TRS_BAL_SIGS,
    },
    PinProfile {
        id: "midi_a",
        name: "TRS-MIDI Type A (MMA Standard)",
        summary: "Tip=Pin 5, Ring=Pin 4, Sleeve=Pin 2 (Korg, Make Noise, Boss, MMA)",
        signals: TRS_MIDI_A_SIGS,
    },
    PinProfile {
        id: "midi_b",
        name: "TRS-MIDI Type B",
        summary: "Tip=Pin 4, Ring=Pin 5, Sleeve=Pin 2 (older Arturia / Novation)",
        signals: TRS_MIDI_B_SIGS,
    },
];

// --- TRRS 3.5mm ---
static TRRS_PINS: &[PinGeom] = &[
    p("T", -0.66, 0.0, Blade),
    p("R1", -0.22, 0.0, Blade),
    p("R2", 0.22, 0.0, Blade),
    p("S", 0.66, 0.0, Blade),
];
static TRRS_CTIA_SIGS: &[PinSignal] = &[
    s("Left Audio", AudioHot, Some("White"), "Headphone Left"),
    s("Right Audio", AudioCold, Some("Red"), "Headphone Right"),
    s(
        "Ground",
        Ground,
        Some("Black"),
        "Common ground (CTIA / Apple / modern)",
    ),
    s(
        "Mic / Control",
        Data,
        Some("Yellow"),
        "Electret microphone & inline remote",
    ),
];
static TRRS_OMTP_SIGS: &[PinSignal] = &[
    s("Left Audio", AudioHot, Some("White"), "Headphone Left"),
    s("Right Audio", AudioCold, Some("Red"), "Headphone Right"),
    s(
        "Mic / Control",
        Data,
        Some("Yellow"),
        "Electret microphone (older Nokia/Sony/OMTP)",
    ),
    s("Ground", Ground, Some("Black"), "Common ground"),
];
static TRRS_AV_SIGS: &[PinSignal] = &[
    s(
        "Audio Left",
        AudioHot,
        Some("White"),
        "Composite A/V Audio L",
    ),
    s(
        "Audio Right",
        AudioCold,
        Some("Red"),
        "Composite A/V Audio R",
    ),
    s(
        "Ground",
        Ground,
        Some("Black"),
        "Shared Audio/Video Ground (camcorder standard)",
    ),
    s(
        "Video (CVBS)",
        Data,
        Some("Yellow"),
        "Composite Video (75 Ω)",
    ),
];
static TRRS_PROFS: &[PinProfile] = &[
    PinProfile {
        id: "ctia",
        name: "CTIA / AHJ Headset",
        summary: "Tip=L, Ring1=R, Ring2=GND, Sleeve=Mic",
        signals: TRRS_CTIA_SIGS,
    },
    PinProfile {
        id: "omtp",
        name: "OMTP Headset",
        summary: "Tip=L, Ring1=R, Ring2=Mic, Sleeve=GND",
        signals: TRRS_OMTP_SIGS,
    },
    PinProfile {
        id: "av",
        name: "3.5mm Composite A/V",
        summary: "Tip=L, R1=R, R2=GND, Sleeve=Video (check Raspberry Pi/camcorder polarity)",
        signals: TRRS_AV_SIGS,
    },
];

// --- XLR-3 ---
// Canonical Male Mating Face, key notch at TOP: Pin 1 top-left, Pin 2 top-right, Pin 3 bottom
static XLR3_PINS: &[PinGeom] = &[
    p("1", -0.38, -0.14, Round),
    p("2", 0.38, -0.14, Round),
    p("3", 0.0, 0.38, Round),
];
static XLR3_AUDIO_SIGS: &[PinSignal] = &[
    s(
        "Shield / GND",
        Ground,
        Some("Shield"),
        "Pin 1 = Chassis / Cable Screen (AES14)",
    ),
    s(
        "Hot (+)",
        AudioHot,
        Some("Red"),
        "Pin 2 = Non-inverting (+) audio",
    ),
    s(
        "Cold (−)",
        AudioCold,
        Some("White"),
        "Pin 3 = Inverting (−) audio",
    ),
];
static XLR3_DMX_SIGS: &[PinSignal] = &[
    s(
        "Common / Shield",
        Ground,
        Some("Shield"),
        "Pin 1 = Signal Common / Shield",
    ),
    s(
        "Data 1− (Cold)",
        DiffNeg,
        Some("White"),
        "Pin 2 = Primary RS-485 Data (−)",
    ),
    s(
        "Data 1+ (Hot)",
        DiffPos,
        Some("Green"),
        "Pin 3 = Primary RS-485 Data (+)",
    ),
];
static XLR3_PROFS: &[PinProfile] = &[
    PinProfile {
        id: "aes14",
        name: "Balanced Audio (AES14)",
        summary: "1=Shield/GND, 2=Hot (+), 3=Cold (−)",
        signals: XLR3_AUDIO_SIGS,
    },
    PinProfile {
        id: "dmx3",
        name: "3-Pin DMX512 Lighting",
        summary: "1=Common, 2=Data1−, 3=Data1+ (inverted polarity vs audio!)",
        signals: XLR3_DMX_SIGS,
    },
];

// --- XLR-5 ---
// Canonical Male Mating Face, key notch TOP: 1 top-left, 5 top-right, 2/3/4 bottom arc
static XLR5_PINS: &[PinGeom] = &[
    p("1", -0.52, -0.20, Round),
    p("2", -0.44, 0.28, Round),
    p("3", 0.0, 0.50, Round),
    p("4", 0.44, 0.28, Round),
    p("5", 0.52, -0.20, Round),
];
static XLR5_DMX_SIGS: &[PinSignal] = &[
    s(
        "Signal Common",
        Ground,
        Some("Shield"),
        "Pin 1 = Common / Shield",
    ),
    s(
        "Data 1−",
        DiffNeg,
        Some("White"),
        "Pin 2 = Primary link (−)",
    ),
    s(
        "Data 1+",
        DiffPos,
        Some("Green"),
        "Pin 3 = Primary link (+)",
    ),
    s(
        "Data 2− (Opt)",
        DiffNeg,
        Some("Black"),
        "Pin 4 = Secondary link (−)",
    ),
    s(
        "Data 2+ (Opt)",
        DiffPos,
        Some("Red"),
        "Pin 5 = Secondary link (+)",
    ),
];
static XLR5_STEREO_SIGS: &[PinSignal] = &[
    s(
        "Common Shield",
        Ground,
        Some("Shield"),
        "Pin 1 = Shared shield",
    ),
    s("Left (+)", AudioHot, Some("Red"), "Pin 2 = Channel 1 / L +"),
    s(
        "Left (−)",
        AudioCold,
        Some("White"),
        "Pin 3 = Channel 1 / L −",
    ),
    s(
        "Right (+)",
        AudioHot,
        Some("Yellow"),
        "Pin 4 = Channel 2 / R +",
    ),
    s(
        "Right (−)",
        AudioCold,
        Some("Blue"),
        "Pin 5 = Channel 2 / R −",
    ),
];
static XLR5_PROFS: &[PinProfile] = &[
    PinProfile {
        id: "dmx512",
        name: "DMX512-A / RDM (ANSI E1.11)",
        summary: "Standard 5-pin DMX lighting & RDM bidirectional link",
        signals: XLR5_DMX_SIGS,
    },
    PinProfile {
        id: "stereo",
        name: "Stereo Balanced Mic / Intercom",
        summary: "Dual balanced channels on 5-pin XLR",
        signals: XLR5_STEREO_SIGS,
    },
];

// --- Eurorack 10-pin IDC ---
// Canonical Board Header (Receptacle) Mating Face: notch TOP, Red Stripe at BOTTOM (pins 1 & 2)
static EURO10_PINS: &[PinGeom] = &[
    p("1", -0.22, 0.56, Square),
    p("2", 0.22, 0.56, Round),
    p("3", -0.22, 0.28, Round),
    p("4", 0.22, 0.28, Round),
    p("5", -0.22, 0.0, Round),
    p("6", 0.22, 0.0, Round),
    p("7", -0.22, -0.28, Round),
    p("8", 0.22, -0.28, Round),
    p("9", -0.22, -0.56, Round),
    p("10", 0.22, -0.56, Round),
];
static EURO10_SIGS: &[PinSignal] = &[
    s(
        "-12V (Red Stripe)",
        PowerNeg,
        Some("Red"),
        "Pin 1 = -12V rail (Red Stripe side)",
    ),
    s("-12V", PowerNeg, None, "Pin 2 = -12V rail"),
    s("GND", Ground, None, "0V Ground"),
    s("GND", Ground, None, "0V Ground"),
    s("GND", Ground, None, "0V Ground"),
    s("GND", Ground, None, "0V Ground"),
    s("GND", Ground, None, "0V Ground"),
    s("GND", Ground, None, "0V Ground"),
    s("+12V", PowerPos, None, "+12V positive rail"),
    s("+12V", PowerPos, None, "+12V positive rail"),
];
static EURO10_PROFS: &[PinProfile] = &[PinProfile {
    id: "eurorack10",
    name: "Doepfer Eurorack 10-pin",
    summary: "Pins 1–2 = −12V (RED STRIPE!), Pins 3–8 = GND, Pins 9–10 = +12V",
    signals: EURO10_SIGS,
}];

// --- Eurorack 16-pin IDC ---
static EURO16_PINS: &[PinGeom] = &[
    p("1", -0.20, 0.70, Square),
    p("2", 0.20, 0.70, Round),
    p("3", -0.20, 0.50, Round),
    p("4", 0.20, 0.50, Round),
    p("5", -0.20, 0.30, Round),
    p("6", 0.20, 0.30, Round),
    p("7", -0.20, 0.10, Round),
    p("8", 0.20, 0.10, Round),
    p("9", -0.20, -0.10, Round),
    p("10", 0.20, -0.10, Round),
    p("11", -0.20, -0.30, Round),
    p("12", 0.20, -0.30, Round),
    p("13", -0.20, -0.50, Round),
    p("14", 0.20, -0.50, Round),
    p("15", -0.20, -0.70, Round),
    p("16", 0.20, -0.70, Round),
];
static EURO16_SIGS: &[PinSignal] = &[
    s(
        "-12V (Red Stripe)",
        PowerNeg,
        Some("Red"),
        "Pin 1 = -12V rail (Red Stripe side)",
    ),
    s("-12V", PowerNeg, None, "Pin 2 = -12V rail"),
    s("GND", Ground, None, "0V Ground"),
    s("GND", Ground, None, "0V Ground"),
    s("GND", Ground, None, "0V Ground"),
    s("GND", Ground, None, "0V Ground"),
    s("GND", Ground, None, "0V Ground"),
    s("GND", Ground, None, "0V Ground"),
    s("+12V", PowerPos, None, "+12V rail"),
    s("+12V", PowerPos, None, "+12V rail"),
    s("+5V", PowerPos, None, "+5V digital rail (only on 16-pin)"),
    s("+5V", PowerPos, None, "+5V digital rail (only on 16-pin)"),
    s("CV Bus", Data, None, "Bus pitch Control Voltage"),
    s("CV Bus", Data, None, "Bus pitch Control Voltage"),
    s("Gate Bus", Control, None, "Bus Gate / Trigger"),
    s("Gate Bus", Control, None, "Bus Gate / Trigger"),
];
static EURO16_PROFS: &[PinProfile] = &[PinProfile {
    id: "eurorack16",
    name: "Doepfer Eurorack 16-pin",
    summary: "10-pin rails plus +5V (11–12), CV (13–14), and Gate (15–16)",
    signals: EURO16_SIGS,
}];

// --- Speakon NL4 ---
static NL4_PINS: &[PinGeom] = &[
    p("1+", -0.44, -0.34, Blade),
    p("1-", -0.44, 0.34, Blade),
    p("2+", 0.44, 0.34, Blade),
    p("2-", 0.44, -0.34, Blade),
];
static NL4_SIGS: &[PinSignal] = &[
    s(
        "Channel 1+",
        AudioHot,
        Some("Red"),
        "Primary speaker / HF+ / Full-range +",
    ),
    s(
        "Channel 1−",
        AudioCold,
        Some("Black"),
        "Primary speaker return −",
    ),
    s(
        "Channel 2+",
        AudioHot,
        Some("Yellow"),
        "Bi-amp Woofer+ / Ch 2+",
    ),
    s(
        "Channel 2−",
        AudioCold,
        Some("Blue"),
        "Bi-amp Woofer− / Ch 2−",
    ),
];
static NL4_PROFS: &[PinProfile] = &[PinProfile {
    id: "nl4",
    name: "Speakon NL4 (4-pole)",
    summary: "High-current locking loudspeaker connector (1+, 1−, 2+, 2−)",
    signals: NL4_SIGS,
}];

pub(super) static CONNECTORS: &[ConnectorDef] = &[
    ConnectorDef {
        id: "din_3",
        name: "DIN 3-Pin (180°)",
        short_name: "DIN-3",
        family: Family::AudioMidi,
        canonical_gender: Gender::Receptacle,
        gender_labels: GenderLabels::STANDARD,
        outline: OutlineKind::Circular {
            notch_top: true,
            latch_top: false,
        },
        aspect: 1.0,
        description: "3-pin 180° circular DIN connector for mono audio and balanced links.",
        keywords: "din3 3pin audio circular",
        pins: DIN3_PINS,
        profiles: DIN3_PROFS,
    },
    ConnectorDef {
        id: "din_5_180",
        name: "DIN 5-Pin (180° · MIDI / Sync)",
        short_name: "DIN-5 180°",
        family: Family::AudioMidi,
        canonical_gender: Gender::Receptacle,
        gender_labels: GenderLabels::STANDARD,
        outline: OutlineKind::Circular {
            notch_top: true,
            latch_top: false,
        },
        aspect: 1.0,
        description: "Standard 180° 5-pin DIN socket used by MIDI 1.0, DIN Sync24, PC/AT keyboards, and hi-fi audio.",
        keywords: "din5 midi sync24 synth roland audio keyboard at",
        pins: DIN5_180_PINS,
        profiles: DIN5_180_PROFS,
    },
    ConnectorDef {
        id: "din_5_240",
        name: "DIN 5-Pin (240° Domino)",
        short_name: "DIN-5 240°",
        family: Family::AudioMidi,
        canonical_gender: Gender::Receptacle,
        gender_labels: GenderLabels::STANDARD,
        outline: OutlineKind::Circular {
            notch_top: true,
            latch_top: false,
        },
        aspect: 1.0,
        description: "240° 5-pin DIN circular variant with 60° pin spacing (non-interchangeable with MIDI 180°).",
        keywords: "din5 240 domino audio",
        pins: DIN5_240_PINS,
        profiles: DIN5_240_PROFS,
    },
    ConnectorDef {
        id: "din_6",
        name: "DIN 6-Pin (240°)",
        short_name: "DIN-6",
        family: Family::AudioMidi,
        canonical_gender: Gender::Receptacle,
        gender_labels: GenderLabels::STANDARD,
        outline: OutlineKind::Circular {
            notch_top: true,
            latch_top: false,
        },
        aspect: 1.0,
        description: "6-pin 240° DIN connector (Commodore IEC serial bus, vintage audio/control).",
        keywords: "din6 commodore iec circular",
        pins: DIN6_PINS,
        profiles: DIN6_PROFS,
    },
    ConnectorDef {
        id: "din_7",
        name: "DIN 7-Pin (270°)",
        short_name: "DIN-7",
        family: Family::AudioMidi,
        canonical_gender: Gender::Receptacle,
        gender_labels: GenderLabels::STANDARD,
        outline: OutlineKind::Circular {
            notch_top: true,
            latch_top: false,
        },
        aspect: 1.0,
        description: "7-pin 270° DIN connector accepting 180° 5-pin plugs plus two outer power/control pins.",
        keywords: "din7 phantom audio bang olufsen",
        pins: DIN7_PINS,
        profiles: DIN7_PROFS,
    },
    ConnectorDef {
        id: "din_8",
        name: "DIN 8-Pin (262° Horseshoe)",
        short_name: "DIN-8",
        family: Family::AudioMidi,
        canonical_gender: Gender::Receptacle,
        gender_labels: GenderLabels::STANDARD,
        outline: OutlineKind::Circular {
            notch_top: true,
            latch_top: false,
        },
        aspect: 1.0,
        description: "8-pin 262° DIN connector used for RGB video, multi-channel audio, and vintage synth interfaces.",
        keywords: "din8 rgb video roland sega",
        pins: DIN8_PINS,
        profiles: DIN8_PROFS,
    },
    ConnectorDef {
        id: "mini_din_4",
        name: "Mini-DIN 4-Pin (S-Video)",
        short_name: "Mini-DIN 4",
        family: Family::AudioMidi,
        canonical_gender: Gender::Receptacle,
        gender_labels: GenderLabels::STANDARD,
        outline: OutlineKind::Circular {
            notch_top: false,
            latch_top: false,
        },
        aspect: 1.0,
        description: "4-pin Mini-DIN connector carrying separated Y (luma) and C (chroma) S-Video.",
        keywords: "minidin svideo yc video",
        pins: MINI_DIN4_PINS,
        profiles: MINI_DIN4_PROFS,
    },
    ConnectorDef {
        id: "mini_din_6",
        name: "Mini-DIN 6-Pin (PS/2)",
        short_name: "PS/2",
        family: Family::AudioMidi,
        canonical_gender: Gender::Receptacle,
        gender_labels: GenderLabels::STANDARD,
        outline: OutlineKind::Circular {
            notch_top: false,
            latch_top: false,
        },
        aspect: 1.0,
        description: "6-pin Mini-DIN PS/2 connector for legacy keyboards and mice (purple / green).",
        keywords: "ps2 ps/2 minidin keyboard mouse",
        pins: MINI_DIN6_PINS,
        profiles: MINI_DIN6_PROFS,
    },
    ConnectorDef {
        id: "mini_din_8",
        name: "Mini-DIN 8-Pin (Serial / VISCA)",
        short_name: "Mini-DIN 8",
        family: Family::AudioMidi,
        canonical_gender: Gender::Receptacle,
        gender_labels: GenderLabels::STANDARD,
        outline: OutlineKind::Circular {
            notch_top: false,
            latch_top: false,
        },
        aspect: 1.0,
        description: "8-pin Mini-DIN RS-422 serial port (Macintosh serial, Sony VISCA PTZ cameras).",
        keywords: "minidin8 mac serial visca rs422",
        pins: MINI_DIN8_PINS,
        profiles: MINI_DIN8_PROFS,
    },
    ConnectorDef {
        id: "ts",
        name: "TS Phone Plug / Jack (2-pole)",
        short_name: "TS",
        family: Family::AudioMidi,
        canonical_gender: Gender::Plug,
        gender_labels: GenderLabels::STANDARD,
        outline: OutlineKind::TrsDiagram { rings: 0 },
        aspect: 2.5,
        description: "Two contacts for an unbalanced mono signal.",
        keywords: "ts insert jack mono guitar unbalanced",
        pins: &[p("T", -0.58, 0.0, Blade), p("S", 0.58, 0.0, Blade)],
        profiles: &[PinProfile {
            id: "mono",
            name: "Unbalanced mono",
            summary: "Tip carries the signal and sleeve is the return.",
            signals: &[
                s("Signal", AudioHot, None, "Tip"),
                s("Ground", Ground, None, "Sleeve"),
            ],
        }],
    },
    ConnectorDef {
        id: "trs",
        name: "TRS Phone Plug / Jack (3-pole)",
        short_name: "TRS",
        family: Family::AudioMidi,
        canonical_gender: Gender::Plug,
        gender_labels: GenderLabels::STANDARD,
        outline: OutlineKind::TrsDiagram { rings: 1 },
        aspect: 2.0,
        description: "Tip-Ring-Sleeve 3.5mm or 6.35mm connector for mixer insert Y-cables, stereo, balanced mono, and TRS-MIDI.",
        keywords: "trs insert jack stereo balanced midi type a b y cable",
        pins: TRS_PINS,
        profiles: TRS_PROFS,
    },
    ConnectorDef {
        id: "trrs",
        name: "TRRS 3.5mm Plug / Jack (4-pole)",
        short_name: "TRRS",
        family: Family::AudioMidi,
        canonical_gender: Gender::Plug,
        gender_labels: GenderLabels::STANDARD,
        outline: OutlineKind::TrsDiagram { rings: 2 },
        aspect: 2.1,
        description: "Tip-Ring1-Ring2-Sleeve 4-conductor plug for headsets (CTIA/OMTP) and 3.5mm composite A/V.",
        keywords: "trrs ctia omtp headset mic av",
        pins: TRRS_PINS,
        profiles: TRRS_PROFS,
    },
    ConnectorDef {
        id: "xlr_3",
        name: "XLR 3-Pin (AES14 / DMX)",
        short_name: "XLR-3",
        family: Family::AudioMidi,
        canonical_gender: Gender::Plug,
        gender_labels: GenderLabels::STANDARD,
        outline: OutlineKind::Circular {
            notch_top: true,
            latch_top: true,
        },
        aspect: 1.0,
        description: "3-pin XLR latching connector for balanced audio microphones/line and 3-pin DMX512.",
        keywords: "xlr xlr3 mic balanced audio dmx",
        pins: XLR3_PINS,
        profiles: XLR3_PROFS,
    },
    ConnectorDef {
        id: "xlr_5",
        name: "XLR 5-Pin (DMX512-A / Stereo)",
        short_name: "XLR-5",
        family: Family::AudioMidi,
        canonical_gender: Gender::Plug,
        gender_labels: GenderLabels::STANDARD,
        outline: OutlineKind::Circular {
            notch_top: true,
            latch_top: true,
        },
        aspect: 1.0,
        description: "5-pin XLR connector mandated for standard DMX512-A lighting and used in stereo balanced mics.",
        keywords: "xlr xlr5 dmx512 rdm lighting",
        pins: XLR5_PINS,
        profiles: XLR5_PROFS,
    },
    ConnectorDef {
        id: "eurorack_10",
        name: "Eurorack Power 10-Pin IDC",
        short_name: "Euro-10",
        family: Family::AudioMidi,
        canonical_gender: Gender::Receptacle,
        gender_labels: GenderLabels::HEADER,
        outline: OutlineKind::IdcHeader {
            notch_top: true,
            red_stripe_bottom: true,
        },
        aspect: 0.72,
        description: "2×5 2.54mm IDC Eurorack module power header (±12V + GND; Red Stripe = -12V!).",
        keywords: "eurorack modular synth power 10pin red stripe -12v doepfer",
        pins: EURO10_PINS,
        profiles: EURO10_PROFS,
    },
    ConnectorDef {
        id: "eurorack_16",
        name: "Eurorack Power 16-Pin IDC",
        short_name: "Euro-16",
        family: Family::AudioMidi,
        canonical_gender: Gender::Receptacle,
        gender_labels: GenderLabels::HEADER,
        outline: OutlineKind::IdcHeader {
            notch_top: true,
            red_stripe_bottom: true,
        },
        aspect: 0.56,
        description: "2×8 2.54mm IDC Eurorack bus board header (±12V, +5V, CV, Gate; Red Stripe = -12V!).",
        keywords: "eurorack modular synth power 16pin red stripe +5v cv gate",
        pins: EURO16_PINS,
        profiles: EURO16_PROFS,
    },
    ConnectorDef {
        id: "speakon_nl4",
        name: "Neutrik Speakon NL4",
        short_name: "Speakon NL4",
        family: Family::AudioMidi,
        canonical_gender: Gender::Plug,
        gender_labels: GenderLabels::STANDARD,
        outline: OutlineKind::Circular {
            notch_top: false,
            latch_top: true,
        },
        aspect: 1.0,
        description: "Locking 4-pole loudspeaker connector for full-range and bi-amp PA cabinets.",
        keywords: "speakon nl4 speaker audio pa",
        pins: NL4_PINS,
        profiles: NL4_PROFS,
    },
];
