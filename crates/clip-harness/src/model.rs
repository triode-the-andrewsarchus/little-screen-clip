//! Core data structures, physical mirroring math, wire colors, and DRC validation
//! for the Connector & Cable Pinout Bench.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Family {
    AudioMidi,
    SerialDebug,
    UsbFirewireNet,
    PcPowerStorage,
    Display,
    MemoryCards,
    Field,
}

pub const ALL_FAMILIES: &[Family] = &[
    Family::AudioMidi,
    Family::SerialDebug,
    Family::UsbFirewireNet,
    Family::PcPowerStorage,
    Family::Display,
    Family::MemoryCards,
    Family::Field,
];

impl Family {
    pub const fn label(self) -> &'static str {
        match self {
            Self::AudioMidi => "Audio & Synth",
            Self::SerialDebug => "Serial & Debug",
            Self::UsbFirewireNet => "USB, FireWire & Net",
            Self::PcPowerStorage => "PC Power & Storage",
            Self::Display => "Display & Panel",
            Self::MemoryCards => "Memory Cards",
            Self::Field => "Field & crimp",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Gender {
    Plug,
    Receptacle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GenderLabels {
    pub plug: &'static str,
    pub receptacle: &'static str,
}

impl GenderLabels {
    pub const STANDARD: Self = Self {
        plug: "Male (Plug)",
        receptacle: "Female (Receptacle)",
    };
    pub const INLINE: Self = Self {
        plug: "Socket housing",
        receptacle: "Pin housing",
    };
    pub const HEADER: Self = Self {
        plug: "Cable Plug",
        receptacle: "Board Header",
    };
    pub const CARD: Self = Self {
        plug: "Card (Contacts)",
        receptacle: "Host Slot",
    };
    pub const MODULAR: Self = Self {
        plug: "Cable plug",
        receptacle: "Jack (Port)",
    };

    pub const fn label(self, gender: Gender) -> &'static str {
        match gender {
            Gender::Plug => self.plug,
            Gender::Receptacle => self.receptacle,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ViewFace {
    Mating,
    Solder,
}

impl ViewFace {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Mating => "Mating face",
            Self::Solder => "Solder / rear side",
        }
    }
}

/// Physical horizontal mirroring rule:
/// A connector's canonical geometry is defined looking straight into its
/// `canonical_gender`'s `Mating` face (`mirror_x = false`).
/// Flipping either the gender (Plug <-> Receptacle) or the viewing face
/// (Mating <-> Solder) mirrors horizontally; flipping both restores the original orientation.
pub const fn mirror_x(shown_gender: Gender, canonical_gender: Gender, face: ViewFace) -> bool {
    let gender_flipped = !matches!(
        (shown_gender, canonical_gender),
        (Gender::Plug, Gender::Plug) | (Gender::Receptacle, Gender::Receptacle)
    );
    let face_flipped = matches!(face, ViewFace::Solder);
    gender_flipped ^ face_flipped
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PinRole {
    PowerPos,
    PowerNeg,
    Ground,
    Data,
    DiffPos,
    DiffNeg,
    Clock,
    AudioHot,
    AudioCold,
    Control,
    Shield,
    NcKey,
}

impl PinRole {
    pub const fn label(self) -> &'static str {
        match self {
            Self::PowerPos => "Power (+)",
            Self::PowerNeg => "Power (−)",
            Self::Ground => "Ground",
            Self::Data => "Data / Signal",
            Self::DiffPos => "Diff (+)",
            Self::DiffNeg => "Diff (−)",
            Self::Clock => "Clock",
            Self::AudioHot => "Audio (+)",
            Self::AudioCold => "Audio (−)",
            Self::Control => "Control / Sense",
            Self::Shield => "Shield",
            Self::NcKey => "NC / Key",
        }
    }

    pub const fn color(self, dark: bool) -> ecolor::Color32 {
        use ecolor::Color32;
        if dark {
            match self {
                Self::PowerPos => Color32::from_rgb(244, 96, 86),
                Self::PowerNeg => Color32::from_rgb(100, 165, 255),
                Self::Ground => Color32::from_rgb(160, 168, 178),
                Self::Data => Color32::from_rgb(90, 208, 140),
                Self::DiffPos => Color32::from_rgb(80, 210, 205),
                Self::DiffNeg => Color32::from_rgb(76, 175, 240),
                Self::Clock => Color32::from_rgb(242, 188, 66),
                Self::AudioHot => Color32::from_rgb(255, 138, 86),
                Self::AudioCold => Color32::from_rgb(198, 134, 248),
                Self::Control => Color32::from_rgb(225, 198, 92),
                Self::Shield => Color32::from_rgb(138, 152, 168),
                Self::NcKey => Color32::from_rgb(112, 118, 128),
            }
        } else {
            match self {
                Self::PowerPos => Color32::from_rgb(188, 34, 30),
                Self::PowerNeg => Color32::from_rgb(26, 92, 196),
                Self::Ground => Color32::from_rgb(78, 84, 94),
                Self::Data => Color32::from_rgb(20, 134, 72),
                Self::DiffPos => Color32::from_rgb(12, 130, 132),
                Self::DiffNeg => Color32::from_rgb(22, 102, 174),
                Self::Clock => Color32::from_rgb(164, 104, 8),
                Self::AudioHot => Color32::from_rgb(186, 74, 20),
                Self::AudioCold => Color32::from_rgb(124, 54, 178),
                Self::Control => Color32::from_rgb(142, 110, 14),
                Self::Shield => Color32::from_rgb(86, 98, 112),
                Self::NcKey => Color32::from_rgb(126, 132, 142),
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinShape {
    Round,
    Square,
    Pad,
    Blade,
    KeyedSquare,
    KeyedChamfer,
    MissingKey,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayOutline {
    Hdmi,
    DisplayPort,
    MiniDisplayPort,
    Dvi,
    FpcRibbon,
    Scart,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutlineKind {
    DSub,
    Circular {
        notch_top: bool,
        latch_top: bool,
    },
    IdcHeader {
        notch_top: bool,
        red_stripe_bottom: bool,
    },
    UsbShell {
        oval: bool,
        tongue_top: bool,
    },
    AtxHousing {
        latch_top: bool,
        has_sense_row: bool,
    },
    CardEdge {
        notch_top_left: bool,
    },
    ModularJack {
        tab_bottom: bool,
    },
    TrsDiagram {
        rings: u8,
    },
    DisplayShell(DisplayOutline),
    SataLKey,
    FirewireKeyed {
        slant_top_right: bool,
    },
    TerminalBlock,
}

#[derive(Clone, Copy, Debug)]
pub struct PinGeom {
    pub number: &'static str,
    /// Canonical mating-face normalized position in `[-1.0, 1.0]`.
    pub x: f32,
    pub y: f32,
    pub shape: PinShape,
}

#[derive(Clone, Copy, Debug)]
pub struct PinSignal {
    pub name: &'static str,
    pub role: PinRole,
    pub wire_color: Option<&'static str>,
    pub note: &'static str,
}

#[derive(Clone, Copy, Debug)]
pub struct PinProfile {
    pub id: &'static str,
    pub name: &'static str,
    pub summary: &'static str,
    pub signals: &'static [PinSignal],
}

#[derive(Clone, Copy)]
pub struct ConnectorDef {
    pub id: &'static str,
    pub name: &'static str,
    pub short_name: &'static str,
    pub family: Family,
    pub canonical_gender: Gender,
    pub gender_labels: GenderLabels,
    pub outline: OutlineKind,
    /// Width / height aspect ratio hint (`> 1.0` for wide connectors, `1.0` for round).
    pub aspect: f32,
    pub description: &'static str,
    pub keywords: &'static str,
    pub pins: &'static [PinGeom],
    pub profiles: &'static [PinProfile],
}

impl ConnectorDef {
    pub fn profile(&self, id: &str) -> &'static PinProfile {
        self.profiles
            .iter()
            .find(|p| p.id == id)
            .unwrap_or(&self.profiles[0])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WireColor {
    Black,
    Red,
    White,
    Green,
    Blue,
    Yellow,
    Orange,
    Brown,
    Purple,
    Gray,
    Cyan,
    Shield,
}

pub const ALL_WIRE_COLORS: &[WireColor] = &[
    WireColor::Black,
    WireColor::Red,
    WireColor::White,
    WireColor::Green,
    WireColor::Blue,
    WireColor::Yellow,
    WireColor::Orange,
    WireColor::Brown,
    WireColor::Purple,
    WireColor::Gray,
    WireColor::Cyan,
    WireColor::Shield,
];

impl WireColor {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Black => "Black",
            Self::Red => "Red",
            Self::White => "White",
            Self::Green => "Green",
            Self::Blue => "Blue",
            Self::Yellow => "Yellow",
            Self::Orange => "Orange",
            Self::Brown => "Brown",
            Self::Purple => "Purple",
            Self::Gray => "Gray",
            Self::Cyan => "Cyan",
            Self::Shield => "Shield / Drain",
        }
    }

    pub const fn rgb(self) -> ecolor::Color32 {
        use ecolor::Color32;
        match self {
            Self::Black => Color32::from_rgb(38, 42, 48),
            Self::Red => Color32::from_rgb(225, 68, 60),
            Self::White => Color32::from_rgb(238, 240, 244),
            Self::Green => Color32::from_rgb(56, 188, 98),
            Self::Blue => Color32::from_rgb(66, 146, 244),
            Self::Yellow => Color32::from_rgb(240, 198, 52),
            Self::Orange => Color32::from_rgb(242, 136, 48),
            Self::Brown => Color32::from_rgb(154, 102, 66),
            Self::Purple => Color32::from_rgb(174, 96, 224),
            Self::Gray => Color32::from_rgb(144, 150, 160),
            Self::Cyan => Color32::from_rgb(58, 206, 214),
            Self::Shield => Color32::from_rgb(172, 182, 194),
        }
    }

    pub fn from_hint(hint: Option<&str>, role: PinRole) -> Self {
        if let Some(h) = hint {
            let lower = h.to_ascii_lowercase();
            if lower.contains("red") {
                return Self::Red;
            }
            if lower.contains("black") {
                return Self::Black;
            }
            if lower.contains("white") {
                return Self::White;
            }
            if lower.contains("green") {
                return Self::Green;
            }
            if lower.contains("blue") {
                return Self::Blue;
            }
            if lower.contains("yellow") {
                return Self::Yellow;
            }
            if lower.contains("orange") {
                return Self::Orange;
            }
            if lower.contains("brown") {
                return Self::Brown;
            }
            if lower.contains("purple") || lower.contains("violet") {
                return Self::Purple;
            }
            if lower.contains("gray") || lower.contains("grey") {
                return Self::Gray;
            }
            if lower.contains("cyan") {
                return Self::Cyan;
            }
            if lower.contains("shield") || lower.contains("drain") {
                return Self::Shield;
            }
        }
        match role {
            PinRole::PowerPos => Self::Red,
            PinRole::PowerNeg => Self::Blue,
            PinRole::Ground => Self::Black,
            PinRole::Shield => Self::Shield,
            PinRole::Clock => Self::Yellow,
            PinRole::AudioHot => Self::Red,
            PinRole::AudioCold => Self::White,
            PinRole::DiffPos => Self::Green,
            PinRole::DiffNeg => Self::White,
            PinRole::Control => Self::Orange,
            PinRole::Data | PinRole::NcKey => Self::Cyan,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
pub struct PinRef {
    pub end: usize,
    pub pin: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CableEnd {
    pub label: String,
    pub connector_id: String,
    pub profile_id: String,
    pub gender: Gender,
    pub face: ViewFace,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CableWire {
    pub from: PinRef,
    pub to: PinRef,
    pub color: WireColor,
    pub label: String,
    pub shielded: bool,
}

impl CableWire {
    pub fn normalized_pair(&self) -> (PinRef, PinRef) {
        if self.from <= self.to {
            (self.from, self.to)
        } else {
            (self.to, self.from)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CableProject {
    pub name: String,
    pub ends: Vec<CableEnd>,
    pub wires: Vec<CableWire>,
}

impl CableProject {
    pub fn contact(&self, pin: PinRef) -> Option<&'static PinGeom> {
        let end = self.ends.get(pin.end)?;
        super::catalog::find_connector(&end.connector_id)?
            .pins
            .get(pin.pin)
            .filter(|p| p.shape != PinShape::MissingKey)
    }

    pub fn valid(&self) -> bool {
        (2..=3).contains(&self.ends.len())
            && self.ends.iter().all(|end| {
                super::catalog::find_connector(&end.connector_id)
                    .is_some_and(|def| def.profiles.iter().any(|p| p.id == end.profile_id))
            })
            && self.wires.iter().all(|w| {
                w.from != w.to && self.contact(w.from).is_some() && self.contact(w.to).is_some()
            })
    }

    pub fn describe_pin(&self, pr: PinRef) -> String {
        let Some(pin) = self.contact(pr) else {
            return "Unknown contact".into();
        };
        let end = &self.ends[pr.end];
        let Some(def) = super::catalog::find_connector(&end.connector_id) else {
            return end.label.clone();
        };
        let sig = &def.profile(&end.profile_id).signals[pr.pin];
        format!("{} Pin {} ({})", end.label, pin.number, sig.name)
    }
}

impl Default for CableProject {
    fn default() -> Self {
        super::catalog::default_cable_project()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CheckStatus {
    #[default]
    Pending,
    Pass,
    Open,
    Short,
}

impl CheckStatus {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Pending => "Pending",
            Self::Pass => "Pass",
            Self::Open => "Open",
            Self::Short => "Short",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckEntry {
    pub status: CheckStatus,
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WiringWarning {
    pub is_error: bool,
    pub message: String,
}

pub(crate) fn voltage_rail_tag(sig_name: &str, role: PinRole) -> Option<&'static str> {
    if !matches!(role, PinRole::PowerPos | PinRole::PowerNeg) {
        return None;
    }
    let s = sig_name.to_ascii_uppercase();
    if s.contains("-12V") {
        Some("-12V")
    } else if s.contains("-5V") {
        Some("-5V")
    } else if s.contains("+12V") || s == "12V" {
        Some("+12V")
    } else if s.contains("+5VSB") || s.contains("5VSB") {
        Some("+5VSB")
    } else if s.contains("+5V") || s == "5V" || s == "VBUS" || s == "VCC" {
        Some("+5V")
    } else if s.contains("+3.3V") || s.contains("3.3V") || s.contains("3V3") {
        Some("+3.3V")
    } else {
        None
    }
}

/// Profile roles are shared by quick cables and WireViz projects.
#[derive(Default)]
pub(crate) struct NetSignals {
    pub roles: std::collections::HashSet<PinRole>,
    pub rails: BTreeSet<&'static str>,
}
impl NetSignals {
    pub fn add(&mut self, role: PinRole, name: &str) {
        self.roles.insert(role);
        if let Some(rail) = voltage_rail_tag(name, role) {
            self.rails.insert(rail);
        }
    }
    pub fn power_conflicts(&self) -> impl Iterator<Item = &'static str> {
        use PinRole::*;
        let has = |r| self.roles.contains(&r);
        [
            (has(PowerPos) && has(Ground), "Power (+) shorted to Ground"),
            (has(PowerNeg) && has(Ground), "Power (−) shorted to Ground"),
            (
                has(PowerPos) && has(PowerNeg),
                "Positive & negative rails shorted",
            ),
        ]
        .into_iter()
        .filter_map(|(found, text)| found.then_some(text))
    }
}

/// Inspect connected nets of a `CableProject` for dangerous shorts, duplicate wires, or missing ground.
pub fn validate_cable(project: &CableProject) -> Vec<WiringWarning> {
    let mut warnings = Vec::new();
    let mut seen_pairs = BTreeSet::new();
    let mut dup_count = 0usize;

    let mut has_signal_wire = false;
    let mut has_ground_or_shield_wire = false;
    for w in &project.wires {
        if w.from == w.to {
            warnings.push(WiringWarning {
                is_error: true,
                message: format!("Self-loop wire on {}", project.describe_pin(w.from)),
            });
        }
        if !seen_pairs.insert(w.normalized_pair()) {
            dup_count += 1;
        }
    }

    if dup_count > 0 {
        warnings.push(WiringWarning {
            is_error: false,
            message: format!("{dup_count} duplicate parallel wire(s) defined"),
        });
    }

    let mut graph = connections(project);
    while let Some(&start) = graph.keys().next() {
        let net = take_net(&mut graph, start);
        let mut signals = NetSignals::default();
        let mut desc = Vec::new();

        for pr in &net {
            let end = &project.ends[pr.end];
            if let Some(def) = super::catalog::find_connector(&end.connector_id) {
                let sig = &def.profile(&end.profile_id).signals[pr.pin];
                if sig.role == PinRole::NcKey {
                    continue;
                }
                signals.add(sig.role, sig.name);
                has_signal_wire = true;
                desc.push(format!(
                    "{} pin {} ({})",
                    end.label, def.pins[pr.pin].number, sig.name
                ));
            }
        }

        has_ground_or_shield_wire |=
            signals.roles.contains(&PinRole::Ground) || signals.roles.contains(&PinRole::Shield);
        for problem in signals.power_conflicts() {
            warnings.push(WiringWarning {
                is_error: true,
                message: format!("{problem}: {}", desc.join(" ↔ ")),
            });
        }
        if signals.rails.len() > 1 {
            let list: Vec<_> = signals.rails.into_iter().collect();
            warnings.push(WiringWarning {
                is_error: true,
                message: format!("Mixed voltage rails connected ({})", list.join(" / ")),
            });
        }
    }

    if has_signal_wire && !has_ground_or_shield_wire {
        warnings.push(WiringWarning {
            is_error: false,
            message: "No ground or shield contacts connected".into(),
        });
    }

    warnings
}

fn connections(project: &CableProject) -> BTreeMap<PinRef, Vec<PinRef>> {
    let mut graph: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for w in &project.wires {
        if project.contact(w.from).is_some() && project.contact(w.to).is_some() {
            graph.entry(w.from).or_default().push(w.to);
            graph.entry(w.to).or_default().push(w.from);
        }
    }
    graph
}

// Remove each visited contact once so validation can inspect disjoint nets
// without rescanning the entire wiring list for every pin.
fn take_net(graph: &mut BTreeMap<PinRef, Vec<PinRef>>, pin: PinRef) -> Vec<PinRef> {
    let mut visited = BTreeSet::from([pin]);
    let mut queue = VecDeque::from([pin]);
    while let Some(cur) = queue.pop_front() {
        for next in graph.remove(&cur).unwrap_or_default() {
            if visited.insert(next) {
                queue.push_back(next);
            }
        }
    }
    visited.into_iter().collect()
}

/// All pins belonging to the same connected net as `pin` (sorted, including `pin`).
pub fn net_members(project: &CableProject, pin: PinRef) -> Vec<PinRef> {
    take_net(&mut connections(project), pin)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shielding_a_signal_does_not_connect_a_ground_contact() {
        let mut cable = CableProject::default();
        cable.wires.retain(|w| w.from.pin == 1);
        assert_eq!(cable.wires.len(), 1);
        cable.wires[0].shielded = true;
        assert!(
            validate_cable(&cable)
                .iter()
                .any(|w| w.message.contains("No ground"))
        );
    }

    #[test]
    fn mirror_x_matches_physical_viewing_laws() {
        // Canonical = Male Mating Face (DE-9, XLR):
        assert!(!mirror_x(Gender::Plug, Gender::Plug, ViewFace::Mating));
        assert!(mirror_x(Gender::Plug, Gender::Plug, ViewFace::Solder));
        assert!(mirror_x(Gender::Receptacle, Gender::Plug, ViewFace::Mating));
        assert!(!mirror_x(
            Gender::Receptacle,
            Gender::Plug,
            ViewFace::Solder
        ));
        // Canonical = Female Mating Face (DIN-5, DisplayPort, USB-C):
        assert!(!mirror_x(
            Gender::Receptacle,
            Gender::Receptacle,
            ViewFace::Mating
        ));
        assert!(mirror_x(
            Gender::Receptacle,
            Gender::Receptacle,
            ViewFace::Solder
        ));
        assert!(mirror_x(Gender::Plug, Gender::Receptacle, ViewFace::Mating));
        assert!(!mirror_x(
            Gender::Plug,
            Gender::Receptacle,
            ViewFace::Solder
        ));
    }
}
