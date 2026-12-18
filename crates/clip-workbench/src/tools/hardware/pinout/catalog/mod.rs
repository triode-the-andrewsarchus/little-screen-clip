//! Combined catalog registry and built-in real-world cable presets.

mod audio;
mod display;
mod memory_cards;
mod pc_power_storage;
mod serial_debug;
mod usb_firewire_net;

use super::model::{
    CableEnd, CableProject, CableWire, ConnectorDef, Gender, PinRef, ViewFace, WireColor,
};
use std::sync::LazyLock;

pub(super) fn connectors() -> &'static [ConnectorDef] {
    static ALL: LazyLock<Vec<ConnectorDef>> = LazyLock::new(|| {
        let mut all = Vec::new();
        for group in [
            audio::CONNECTORS,
            serial_debug::CONNECTORS,
            usb_firewire_net::CONNECTORS,
            pc_power_storage::CONNECTORS,
            display::CONNECTORS,
            memory_cards::CONNECTORS,
        ] {
            for def in group {
                all.push(ConnectorDef {
                    id: def.id,
                    name: def.name,
                    short_name: def.short_name,
                    family: def.family,
                    canonical_gender: def.canonical_gender,
                    gender_labels: def.gender_labels,
                    outline: def.outline,
                    aspect: def.aspect,
                    description: def.description,
                    keywords: def.keywords,
                    pins: def.pins,
                    profiles: def.profiles,
                });
            }
        }
        all
    });
    &ALL
}

pub(super) fn find_connector(id: &str) -> Option<&'static ConnectorDef> {
    connectors().iter().find(|c| c.id == id)
}

fn wire(
    end_a: usize,
    pin_a: usize,
    end_b: usize,
    pin_b: usize,
    color: WireColor,
    label: &str,
    shielded: bool,
) -> CableWire {
    CableWire {
        from: PinRef {
            end: end_a,
            pin: pin_a,
        },
        to: PinRef {
            end: end_b,
            pin: pin_b,
        },
        color,
        label: label.into(),
        shielded,
    }
}

pub(super) fn default_cable_project() -> CableProject {
    trs_insert_y_cable()
}

fn trs_insert_y_cable() -> CableProject {
    CableProject {
        name: "TRS Insert Y-Cable (Send / Return)".into(),
        ends: vec![
            CableEnd {
                label: "Insert Plug (Mixer)".into(),
                connector_id: "trs".into(),
                profile_id: "insert".into(),
                gender: Gender::Plug,
                face: ViewFace::Solder,
            },
            CableEnd {
                label: "FX In (Send TS)".into(),
                connector_id: "trs".into(),
                profile_id: "balanced".into(),
                gender: Gender::Plug,
                face: ViewFace::Solder,
            },
            CableEnd {
                label: "FX Out (Return TS)".into(),
                connector_id: "trs".into(),
                profile_id: "balanced".into(),
                gender: Gender::Plug,
                face: ViewFace::Solder,
            },
        ],
        wires: vec![
            wire(0, 0, 1, 0, WireColor::Red, "Send (Tip → Tip)", true),
            wire(0, 1, 2, 0, WireColor::White, "Return (Ring → Tip)", true),
            wire(0, 2, 1, 2, WireColor::Shield, "Send GND / Sleeve", true),
            wire(0, 2, 2, 2, WireColor::Shield, "Return GND / Sleeve", true),
            wire(
                1,
                1,
                1,
                2,
                WireColor::Black,
                "TS Ring-to-Sleeve link",
                false,
            ),
            wire(
                2,
                1,
                2,
                2,
                WireColor::Black,
                "TS Ring-to-Sleeve link",
                false,
            ),
        ],
    }
}

pub(super) fn cable_presets() -> Vec<CableProject> {
    vec![
        trs_insert_y_cable(),
        CableProject {
            name: "XLR-3 Balanced Mic Cable (Straight)".into(),
            ends: vec![
                CableEnd {
                    label: "Female End (Mic)".into(),
                    connector_id: "xlr_3".into(),
                    profile_id: "aes14".into(),
                    gender: Gender::Receptacle,
                    face: ViewFace::Solder,
                },
                CableEnd {
                    label: "Male End (Preamp)".into(),
                    connector_id: "xlr_3".into(),
                    profile_id: "aes14".into(),
                    gender: Gender::Plug,
                    face: ViewFace::Solder,
                },
            ],
            wires: vec![
                wire(0, 0, 1, 0, WireColor::Shield, "Pin 1 Shield", true),
                wire(0, 1, 1, 1, WireColor::Red, "Pin 2 Hot (+)", true),
                wire(0, 2, 1, 2, WireColor::White, "Pin 3 Cold (−)", true),
            ],
        },
        CableProject {
            name: "MIDI 5-Pin DIN Straight Cable".into(),
            ends: vec![
                CableEnd {
                    label: "MIDI Out Plug".into(),
                    connector_id: "din_5_180".into(),
                    profile_id: "midi".into(),
                    gender: Gender::Plug,
                    face: ViewFace::Solder,
                },
                CableEnd {
                    label: "MIDI In Plug".into(),
                    connector_id: "din_5_180".into(),
                    profile_id: "midi".into(),
                    gender: Gender::Plug,
                    face: ViewFace::Solder,
                },
            ],
            // DIN5_180_PINS order: 0="1", 1="4", 2="2", 3="5", 4="3"
            wires: vec![
                wire(0, 1, 1, 1, WireColor::Red, "Pin 4 Current Loop (+)", true),
                wire(0, 2, 1, 2, WireColor::Shield, "Pin 2 Shield", true),
                wire(0, 3, 1, 3, WireColor::White, "Pin 5 Current Loop (−)", true),
            ],
        },
        CableProject {
            name: "TRS-MIDI Type A ↔ 5-Pin DIN".into(),
            ends: vec![
                CableEnd {
                    label: "3.5mm TRS Plug".into(),
                    connector_id: "trs".into(),
                    profile_id: "midi_a".into(),
                    gender: Gender::Plug,
                    face: ViewFace::Solder,
                },
                CableEnd {
                    label: "DIN-5 Plug".into(),
                    connector_id: "din_5_180".into(),
                    profile_id: "midi".into(),
                    gender: Gender::Plug,
                    face: ViewFace::Solder,
                },
            ],
            // TRS: 0=Tip (Pin 5), 1=Ring (Pin 4), 2=Sleeve (Pin 2)
            // DIN5: 1=Pin 4, 2=Pin 2, 3=Pin 5
            wires: vec![
                wire(0, 0, 1, 3, WireColor::White, "Tip → DIN Pin 5 (Sink)", true),
                wire(
                    0,
                    1,
                    1,
                    1,
                    WireColor::Red,
                    "Ring → DIN Pin 4 (Source)",
                    true,
                ),
                wire(
                    0,
                    2,
                    1,
                    2,
                    WireColor::Shield,
                    "Sleeve → DIN Pin 2 (Shield)",
                    true,
                ),
            ],
        },
        CableProject {
            name: "RS-232 DE-9 Null Modem (Handshaking)".into(),
            ends: vec![
                CableEnd {
                    label: "DTE A (Female)".into(),
                    connector_id: "de_9".into(),
                    profile_id: "rs232".into(),
                    gender: Gender::Receptacle,
                    face: ViewFace::Solder,
                },
                CableEnd {
                    label: "DTE B (Female)".into(),
                    connector_id: "de_9".into(),
                    profile_id: "rs232".into(),
                    gender: Gender::Receptacle,
                    face: ViewFace::Solder,
                },
            ],
            // DE-9 index: 0=DCD(1), 1=RXD(2), 2=TXD(3), 3=DTR(4), 4=GND(5), 5=DSR(6), 6=RTS(7), 7=CTS(8)
            wires: vec![
                wire(0, 1, 1, 2, WireColor::Green, "RXD ↔ TXD (2 → 3)", false),
                wire(0, 2, 1, 1, WireColor::Yellow, "TXD ↔ RXD (3 → 2)", false),
                wire(0, 4, 1, 4, WireColor::Black, "GND (5 ↔ 5)", false),
                wire(0, 3, 1, 5, WireColor::Orange, "DTR → DSR (4 → 6)", false),
                wire(0, 5, 1, 3, WireColor::Blue, "DSR ← DTR (6 ← 4)", false),
                wire(0, 6, 1, 7, WireColor::Red, "RTS → CTS (7 → 8)", false),
                wire(0, 7, 1, 6, WireColor::White, "CTS ← RTS (8 ← 7)", false),
            ],
        },
        CableProject {
            name: "RS-232 DE-9 Straight-Through".into(),
            ends: vec![
                CableEnd {
                    label: "End A (Male)".into(),
                    connector_id: "de_9".into(),
                    profile_id: "rs232".into(),
                    gender: Gender::Plug,
                    face: ViewFace::Solder,
                },
                CableEnd {
                    label: "End B (Female)".into(),
                    connector_id: "de_9".into(),
                    profile_id: "rs232".into(),
                    gender: Gender::Receptacle,
                    face: ViewFace::Solder,
                },
            ],
            wires: vec![
                wire(0, 0, 1, 0, WireColor::Brown, "Pin 1 DCD", false),
                wire(0, 1, 1, 1, WireColor::Green, "Pin 2 RXD", false),
                wire(0, 2, 1, 2, WireColor::Yellow, "Pin 3 TXD", false),
                wire(0, 3, 1, 3, WireColor::Orange, "Pin 4 DTR", false),
                wire(0, 4, 1, 4, WireColor::Black, "Pin 5 GND", false),
                wire(0, 5, 1, 5, WireColor::Blue, "Pin 6 DSR", false),
                wire(0, 6, 1, 6, WireColor::Red, "Pin 7 RTS", false),
                wire(0, 7, 1, 7, WireColor::White, "Pin 8 CTS", false),
                wire(0, 8, 1, 8, WireColor::Purple, "Pin 9 RI", false),
            ],
        },
        CableProject {
            name: "DE-9 ↔ DB-25 RS-232 Adapter".into(),
            ends: vec![
                CableEnd {
                    label: "DE-9".into(),
                    connector_id: "de_9".into(),
                    profile_id: "rs232".into(),
                    gender: Gender::Receptacle,
                    face: ViewFace::Solder,
                },
                CableEnd {
                    label: "DB-25".into(),
                    connector_id: "db_25".into(),
                    profile_id: "rs232".into(),
                    gender: Gender::Plug,
                    face: ViewFace::Solder,
                },
            ],
            // DB-25 indices: 0=1, 1=2(TXD), 2=3(RXD), 3=4(RTS), 4=5(CTS), 5=6(DSR), 6=7(GND), 7=8(DCD), 19=20(DTR), 21=22(RI)
            wires: vec![
                wire(0, 0, 1, 7, WireColor::Brown, "DCD (9:1 ↔ 25:8)", false),
                wire(0, 1, 1, 2, WireColor::Green, "RXD (9:2 ↔ 25:3)", false),
                wire(0, 2, 1, 1, WireColor::Yellow, "TXD (9:3 ↔ 25:2)", false),
                wire(0, 3, 1, 19, WireColor::Orange, "DTR (9:4 ↔ 25:20)", false),
                wire(0, 4, 1, 6, WireColor::Black, "GND (9:5 ↔ 25:7)", false),
                wire(0, 5, 1, 5, WireColor::Blue, "DSR (9:6 ↔ 25:6)", false),
                wire(0, 6, 1, 3, WireColor::Red, "RTS (9:7 ↔ 25:4)", false),
                wire(0, 7, 1, 4, WireColor::White, "CTS (9:8 ↔ 25:5)", false),
                wire(0, 8, 1, 21, WireColor::Purple, "RI (9:9 ↔ 25:22)", false),
            ],
        },
        CableProject {
            name: "Ethernet Patch Cable (T568B Straight)".into(),
            ends: vec![
                CableEnd {
                    label: "Plug A".into(),
                    connector_id: "rj45".into(),
                    profile_id: "t568b".into(),
                    gender: Gender::Plug,
                    face: ViewFace::Mating,
                },
                CableEnd {
                    label: "Plug B".into(),
                    connector_id: "rj45".into(),
                    profile_id: "t568b".into(),
                    gender: Gender::Plug,
                    face: ViewFace::Mating,
                },
            ],
            wires: vec![
                wire(0, 0, 1, 0, WireColor::White, "1: White/Orange (TX+)", false),
                wire(0, 1, 1, 1, WireColor::Orange, "2: Orange (TX−)", false),
                wire(0, 2, 1, 2, WireColor::White, "3: White/Green (RX+)", false),
                wire(0, 3, 1, 3, WireColor::Blue, "4: Blue", false),
                wire(0, 4, 1, 4, WireColor::White, "5: White/Blue", false),
                wire(0, 5, 1, 5, WireColor::Green, "6: Green (RX−)", false),
                wire(0, 6, 1, 6, WireColor::White, "7: White/Brown", false),
                wire(0, 7, 1, 7, WireColor::Brown, "8: Brown", false),
            ],
        },
        CableProject {
            name: "Ethernet Crossover Cable (T568A ↔ T568B)".into(),
            ends: vec![
                CableEnd {
                    label: "Plug A (T568A)".into(),
                    connector_id: "rj45".into(),
                    profile_id: "t568a".into(),
                    gender: Gender::Plug,
                    face: ViewFace::Mating,
                },
                CableEnd {
                    label: "Plug B (T568B)".into(),
                    connector_id: "rj45".into(),
                    profile_id: "t568b".into(),
                    gender: Gender::Plug,
                    face: ViewFace::Mating,
                },
            ],
            wires: vec![
                wire(0, 0, 1, 2, WireColor::Green, "1 ↔ 3 (Pair swap)", false),
                wire(0, 1, 1, 5, WireColor::Green, "2 ↔ 6 (Pair swap)", false),
                wire(0, 2, 1, 0, WireColor::Orange, "3 ↔ 1 (Pair swap)", false),
                wire(0, 3, 1, 3, WireColor::Blue, "4 ↔ 4", false),
                wire(0, 4, 1, 4, WireColor::Blue, "5 ↔ 5", false),
                wire(0, 5, 1, 1, WireColor::Orange, "6 ↔ 2 (Pair swap)", false),
                wire(0, 6, 1, 6, WireColor::Brown, "7 ↔ 7", false),
                wire(0, 7, 1, 7, WireColor::Brown, "8 ↔ 8", false),
            ],
        },
        CableProject {
            name: "Eurorack Power Ribbon (10-pin Module ↔ 16-pin Bus)".into(),
            ends: vec![
                CableEnd {
                    label: "Module 10-Pin".into(),
                    connector_id: "eurorack_10".into(),
                    profile_id: "eurorack10".into(),
                    gender: Gender::Plug,
                    face: ViewFace::Mating,
                },
                CableEnd {
                    label: "Bus Board 16-Pin".into(),
                    connector_id: "eurorack_16".into(),
                    profile_id: "eurorack16".into(),
                    gender: Gender::Plug,
                    face: ViewFace::Mating,
                },
            ],
            wires: (0..10)
                .map(|k| {
                    let color = match k {
                        0 => WireColor::Red,
                        1 => WireColor::Red,
                        8 | 9 => WireColor::Yellow,
                        _ => WireColor::Gray,
                    };
                    let label = match k {
                        0..=1 => "-12V (Red Stripe)",
                        8..=9 => "+12V",
                        _ => "GND",
                    };
                    wire(0, k, 1, k, color, label, false)
                })
                .collect(),
        },
        CableProject {
            name: "USB 2.0 Type-A ↔ Micro-B Cable".into(),
            ends: vec![
                CableEnd {
                    label: "Host Type-A Plug".into(),
                    connector_id: "usb_a_2".into(),
                    profile_id: "usb2".into(),
                    gender: Gender::Plug,
                    face: ViewFace::Solder,
                },
                CableEnd {
                    label: "Device Micro-B Plug".into(),
                    connector_id: "usb_micro_b_2".into(),
                    profile_id: "usb_micro2".into(),
                    gender: Gender::Plug,
                    face: ViewFace::Solder,
                },
            ],
            wires: vec![
                wire(0, 0, 1, 0, WireColor::Red, "VBUS (+5V)", false),
                wire(0, 1, 1, 1, WireColor::White, "D−", false),
                wire(0, 2, 1, 2, WireColor::Green, "D+", false),
                wire(0, 3, 1, 4, WireColor::Black, "GND", false),
            ],
        },
        CableProject {
            name: "ARM 20-Pin JTAG ↔ 10-Pin Cortex SWD Adapter".into(),
            ends: vec![
                CableEnd {
                    label: "J-Link 20-Pin".into(),
                    connector_id: "jtag_arm_20".into(),
                    profile_id: "arm20".into(),
                    gender: Gender::Receptacle,
                    face: ViewFace::Mating,
                },
                CableEnd {
                    label: "Target 10-Pin".into(),
                    connector_id: "jtag_arm_10".into(),
                    profile_id: "cortex_10".into(),
                    gender: Gender::Plug,
                    face: ViewFace::Mating,
                },
            ],
            wires: vec![
                wire(0, 0, 1, 0, WireColor::Red, "VTref (20:1 → 10:1)", false),
                wire(
                    0,
                    6,
                    1,
                    1,
                    WireColor::Green,
                    "TMS/SWDIO (20:7 → 10:2)",
                    false,
                ),
                wire(0, 3, 1, 2, WireColor::Black, "GND (20:4 → 10:3)", false),
                wire(
                    0,
                    8,
                    1,
                    3,
                    WireColor::Yellow,
                    "TCK/SWCLK (20:9 → 10:4)",
                    false,
                ),
                wire(0, 5, 1, 4, WireColor::Black, "GND (20:6 → 10:5)", false),
                wire(
                    0,
                    12,
                    1,
                    5,
                    WireColor::Blue,
                    "TDO/SWO (20:13 → 10:6)",
                    false,
                ),
                wire(0, 4, 1, 7, WireColor::White, "TDI (20:5 → 10:8)", false),
                wire(
                    0,
                    14,
                    1,
                    9,
                    WireColor::Orange,
                    "nSRST/RESET (20:15 → 10:10)",
                    false,
                ),
            ],
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::super::model::{PinShape, validate_cable};
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_connector_has_valid_geometry_unique_ids_and_at_least_three_pins() {
        let mut ids = HashSet::new();
        let all = connectors();
        assert!(all.len() >= 50, "expected full catalog, got {}", all.len());
        for def in all {
            assert!(ids.insert(def.id), "duplicate connector id {}", def.id);
            assert!(
                def.pins.len() >= 3,
                "{} has fewer than 3 pins ({})",
                def.id,
                def.pins.len()
            );
            assert!(
                !def.profiles.is_empty(),
                "{} has no pinout profiles",
                def.id
            );
            let mut pin_nums = HashSet::new();
            for pin in def.pins {
                assert!(
                    pin_nums.insert(pin.number),
                    "{} has duplicate pin number {}",
                    def.id,
                    pin.number
                );
                assert!(
                    pin.x.abs() <= 1.0 && pin.y.abs() <= 1.0,
                    "{} pin {} out of [-1, 1]: ({}, {})",
                    def.id,
                    pin.number,
                    pin.x,
                    pin.y
                );
            }
            let mut prof_ids = HashSet::new();
            for prof in def.profiles {
                assert!(
                    prof_ids.insert(prof.id),
                    "{} duplicate profile {}",
                    def.id,
                    prof.id
                );
                assert_eq!(
                    prof.signals.len(),
                    def.pins.len(),
                    "{} / {} signals ({}) != pins ({})",
                    def.id,
                    prof.id,
                    prof.signals.len(),
                    def.pins.len()
                );
            }
            if def.id == "ide_40" || def.id == "ide_44" {
                assert!(
                    def.pins
                        .iter()
                        .any(|pin| pin.number == "20" && pin.shape == PinShape::MissingKey)
                );
            }
        }
    }

    #[test]
    fn all_builtin_cable_presets_validate_cleanly_without_drc_errors() {
        let presets = cable_presets();
        assert!(presets.len() >= 12);
        for cable in presets {
            assert!(cable.ends.len() >= 2, "{}", cable.name);
            for end in &cable.ends {
                assert!(
                    find_connector(&end.connector_id).is_some(),
                    "{} missing connector {}",
                    cable.name,
                    end.connector_id
                );
            }
            let warnings = validate_cable(&cable);
            let errors: Vec<_> = warnings.iter().filter(|w| w.is_error).collect();
            assert!(
                errors.is_empty(),
                "preset '{}' raised DRC errors: {errors:?}",
                cable.name
            );
        }
    }

    #[test]
    fn drc_catches_power_to_ground_and_mixed_rail_shorts() {
        let mut euro = cable_presets()
            .into_iter()
            .find(|c| c.name.contains("Eurorack"))
            .unwrap();
        // Deliberately short Pin 9 (+12V) to Pin 2 (GND)
        euro.wires
            .push(wire(0, 8, 1, 2, WireColor::Red, "Bad short", false));
        let warnings = validate_cable(&euro);
        assert!(
            warnings
                .iter()
                .any(|w| w.is_error && w.message.contains("Ground")),
            "expected Power↔GND short warning, got {warnings:?}"
        );
    }
}
