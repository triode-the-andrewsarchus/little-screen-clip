//! Presentation of accepted snapshots. Never resolve paths or query a device here.
mod activity;
mod attributes;
mod catalog;
mod comparison;
mod display;
mod drives;
mod earlier;
mod endpoints;
mod expansion;
mod handles;
mod history;
mod instruments;
mod metadata;
mod network;
pub use history::local_time;
mod peripherals;
mod platform;
pub(in crate::system) mod readouts;
mod registrations;
mod registries;
mod reports;
mod resources;
#[cfg(test)]
pub(super) mod testing;
pub(in crate::system) mod visual;
pub use visual::Focus;

use clip_ui::ui_appearance::WorkbenchColors;
use little_clip_core::palette::AppPalette;

// Keep the same precedence for an object's title, strip and full viewer.
// Some views can also describe individual attributes. They run before this list.
macro_rules! object_views {
    ($render:ident) => {
        [
            catalog::$render,
            endpoints::$render,
            display::$render,
            peripherals::$render,
            platform::$render,
            drives::$render,
            expansion::$render,
            handles::$render,
            registries::$render,
            metadata::$render,
            earlier::$render,
        ]
    };
}

/// Paint the observation, returning whether its detailed fields can start folded.
pub fn inspector(
    ui: &mut egui::Ui,
    doc: &Document,
    palette: &AppPalette,
    focus: &mut Focus,
    comparison: &Comparison,
) -> bool {
    let c = WorkbenchColors::from_palette(palette);
    if dashboard(ui, doc, c, focus, comparison)
        || doc.telemetry.as_ref().is_some_and(|data| {
            super::telemetry::inspector(ui, data, c, palette, doc, focus, comparison)
        })
        || doc
            .cpu
            .as_ref()
            .is_some_and(|cpu| super::cpu::inspector(ui, cpu, c, palette, doc, focus))
    {
        return true;
    }

    if let Some(guide) = doc.report_guide() {
        ui.colored_label(c.text_secondary, guide);
    }
    if let Some(topology) = &doc.topology {
        if topology.retained {
            ui.colored_label(c.warning, "Last observed topology");
        }
        ui.add(
            egui::Label::new(egui::RichText::new(&topology.summary).strong().size(16.0)).truncate(),
        )
        .on_hover_text(&topology.summary);
    }
    readouts::inspector(ui, doc, c, &mut focus.query);
    if let Some(storage) = &doc.storage {
        super::storage::inspector(ui, storage, palette, doc, focus);
    } else if let Some(data) = &doc.numa {
        super::numa::inspector(ui, data, c, palette, doc, focus);
    } else {
        return attributes::inspector(ui, doc, c, focus);
    }
    true
}

fn dashboard(
    ui: &mut egui::Ui,
    doc: &Document,
    c: WorkbenchColors,
    focus: &mut Focus,
    comparison: &Comparison,
) -> bool {
    activity::inspector(ui, doc, c, focus, comparison)
        || reports::inspector(ui, doc, c, focus, comparison)
        || instruments::inspector(ui, doc, c, focus)
        || resources::inspector(ui, doc, c, focus)
        || doc.selected_fact().is_none()
            && (network::inspector(ui, doc, c, focus)
                || object_views!(inspector)
                    .into_iter()
                    .any(|render| render(ui, doc, c, focus)))
}

impl Document {
    /// The primary diagram already labels each of these registered endpoints.
    pub fn summarizes_topology(&self) -> bool {
        self.selected_fact().is_none()
            && self.topology.as_ref().is_some_and(|tree| {
                !tree.retained
                    && ((tree.nodes.len() == 1
                        && (tree.heading == "Network relationships"
                            || self.observed_fact("Passive inspection policy").is_some()))
                        || matches!(
                            tree.heading.as_str(),
                            "ALSA sound card"
                                | "Display connectors"
                                | "Media access interfaces"
                                | "Input access interfaces"
                                | "Firmware/platform relationships"
                                | "Firmware interfaces"
                                | "EFI interfaces"
                                | "Device-tree hierarchy"
                                | "Machine firmware identity"
                        ))
            })
    }

    /// Returns whether the overview itself presents the related objects.
    pub fn panoramic(&self) -> bool {
        self.observed_fact("Process start tick").is_some()
            || catalog::applies(self)
            || registries::applies(self)
            || self.report_guide().is_some()
    }
}

pub(super) fn headline(doc: &Document) -> Option<String> {
    instruments::headline(doc)
        .or_else(|| resources::headline(doc))
        .or_else(|| {
            object_views!(headline)
                .into_iter()
                .find_map(|render| render(doc))
        })
}

pub(super) fn strip(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    doc: &Document,
    c: WorkbenchColors,
) -> bool {
    instruments::strip(ui, rect, doc, c)
        || resources::strip(ui, rect, doc, c)
        || doc.selected_fact().is_none()
            && (reports::strip(ui, rect, doc, c)
                || object_views!(strip)
                    .into_iter()
                    .any(|render| render(ui, rect, doc, c)))
        || readouts::strip(ui, rect, doc, c)
}
use super::{
    Document,
    model::{Fact, Outcome, Value},
};
pub use comparison::{Change, Comparison, Trend};
use little_clip_core::kernel_interface::{Filesystem, Kind};
pub use registrations::inventory;

fn proportion(painter: &egui::Painter, bar: egui::Rect, fraction: f64, colors: WorkbenchColors) {
    painter.rect_filled(bar, 2.0, colors.recessed);
    let filled = bar
        .split_left_right_at_fraction(fraction.clamp(0.0, 1.0) as f32)
        .0;
    if filled.is_positive() {
        let color = if fraction > 1.0 {
            colors.warning
        } else {
            colors.accent
        };
        painter.rect_filled(filled, 2.0, color);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Section {
    Selected,
    Registrations,
    Properties,
    Ancestors,
    BusDevices,
    Processes,
    Interface,
    Notes,
    Missing,
}

impl Document {
    /// Keep the selected device ahead of fields gathered while following
    /// its parent chain and enumerating other registrations on the bus.
    pub fn section_for(&self, fact: &Fact) -> Section {
        let section = fact.section();
        // The media and input collectors follow the interface's owner to find
        // its driver. That binding describes the selected interface itself.
        if section != Section::Properties
            || matches!(
                fact.label.as_str(),
                "Media driver" | "Input driver" | "Input name"
            )
            || !fact.source.starts_with("/sys/devices")
        {
            return section;
        }
        let object = self.shared_object().unwrap_or(&self.path);
        let base = if self.interface_directory || !self.path.starts_with("/sys") {
            object
        } else {
            object.parent().unwrap_or(object)
        };
        let Some(parent) = fact.source.parent() else {
            return section;
        };
        if parent == base || fact.source == base {
            return section;
        }
        if base.starts_with(parent) {
            return Section::Ancestors;
        }
        if matches!(
            fact.label.as_str(),
            "Registered device name" | "Module alias"
        ) && self
            .topology
            .as_ref()
            .is_some_and(|t| t.heading == "Registered bus devices")
        {
            return Section::BusDevices;
        }
        section
    }

    pub fn has_retained_values(&self) -> bool {
        self.facts.iter().any(|fact| fact.retained)
            || self.cpu.as_ref().is_some_and(|cpu| cpu.retained)
            || self
                .storage
                .as_ref()
                .is_some_and(|storage| storage.retained)
            || self
                .topology
                .as_ref()
                .is_some_and(|topology| topology.retained)
            || self
                .numa
                .as_ref()
                .is_some_and(|data| data.rows.iter().any(|row| row.retained))
            || self.telemetry.as_ref().is_some_and(|data| {
                data.series.iter().any(|series| {
                    series.current.retained || series.markers.iter().any(|mark| mark.retained)
                })
            })
    }

    /// A focused attribute can fail even when its containing device was observed.
    pub fn selected_fact(&self) -> Option<&Fact> {
        if self.interface_directory
            || self.report_guide().is_some()
            || !matches!(self.kind, Kind::Kernel { .. })
        {
            return None;
        }
        self.facts
            .iter()
            .filter(|f| !f.interface && f.source == self.path && f.outcome != Outcome::NotRequested)
            .min_by_key(|f| f.label.ends_with("policy"))
    }

    /// Context for protected procfs entries, based solely on their canonical location.
    pub fn proc_topic(&self) -> Option<&'static str> {
        if self.kind
            != (Kind::Kernel {
                filesystem: Filesystem::Proc,
            })
        {
            return None;
        }
        let relative = self.path.strip_prefix("/proc").ok()?.to_str()?;
        let (scope, leaf) = relative.split_once('/').unwrap_or((relative, ""));
        if scope == "sys" && !leaf.is_empty() {
            return Some(match leaf.split('/').next()? {
                "vm" => "Virtual memory settings",
                "net" => "Network settings",
                "fs" => "Filesystem settings",
                "kernel" => "Core kernel settings",
                "dev" => "Device settings",
                "user" => "User namespace limits",
                _ => "Runtime kernel settings",
            });
        }
        if scope.parse::<u32>().is_ok() {
            return PROCESS_TOPICS
                .iter()
                .find(|(name, _)| *name == leaf)
                .map(|(_, topic)| *topic);
        }
        PROC_TOPICS
            .iter()
            .find(|(name, _)| *name == relative)
            .map(|(_, topic)| *topic)
    }

    /// Prefer the requested value, then family-specific state and identity. Keep
    /// shared scan notes and interface boilerplate out of the first few fields.
    pub fn highlights(&self) -> Vec<&Fact> {
        self.ranked_fields(
            self.selected_fact(),
            self.facts
                .iter()
                .filter(|f| f.value.is_some() && !f.retained),
        )
    }

    fn ranked_fields<'a>(
        &'a self,
        selected: Option<&'a Fact>,
        fields: impl Iterator<Item = &'a Fact>,
    ) -> Vec<&'a Fact> {
        let mut result = Vec::with_capacity(4);
        if let Some(fact) = selected {
            result.push((0, fact));
        }
        for fact in fields {
            if result.iter().any(|(_, other)| other.label == fact.label) {
                continue;
            }
            let rank = if matches!(
                self.section_for(fact),
                Section::Ancestors | Section::BusDevices
            ) {
                7
            } else {
                priority(fact) + 1
            };
            let index = result.partition_point(|(key, _)| *key <= rank);
            if index < 4 {
                result.truncate(3);
                result.insert(index, (rank, fact));
            }
        }
        result.into_iter().map(|(_, fact)| fact).collect()
    }
}

impl Fact {
    /// A setting can advertise alternatives without selecting one.
    pub fn current_value(&self) -> &str {
        match &self.semantic {
            Some(Value::Selection {
                selected: Some(value),
                ..
            }) => value,
            Some(Value::Selection { selected: None, .. }) => "No selection reported",
            _ => self.display_value(),
        }
    }

    /// Help for known, typed attributes only. A filename alone is never
    /// sufficient to ascribe these semantics to an unrecognized interface.
    pub fn explanation(&self) -> Option<&'static str> {
        if let Some(note) = self.lockdown_explanation() {
            return Some(note);
        }
        let key = self.label.as_str();
        ATTRIBUTE_NOTES
            .iter()
            .find(|(fields, _)| fields.contains(&key))
            .map(|(_, note)| *note)
    }

    /// Unix mode bits describe the inode, not the caller's effective access.
    pub fn mode_bits(&self) -> Option<String> {
        if self.label != "Permissions" || !self.interface {
            return None;
        }
        let mode = u16::from_str_radix(self.value.as_deref()?, 8).ok()?;
        let mut groups = Vec::new();
        for (shift, special, letter) in [(6, 0o4000, 's'), (3, 0o2000, 's'), (0, 0o1000, 't')] {
            let bits = mode >> shift;
            let read = if bits & 4 != 0 { 'r' } else { '-' };
            let write = if bits & 2 != 0 { 'w' } else { '-' };
            let execute = match (bits & 1 != 0, mode & special != 0) {
                (true, true) => letter,
                (false, true) => letter.to_ascii_uppercase(),
                (true, false) => 'x',
                (false, false) => '-',
            };
            groups.push(format!("{read}{write}{execute}"));
        }
        Some(groups.join(" "))
    }

    pub fn section(&self) -> Section {
        if self.outcome == Outcome::Missing && self.value.is_none() {
            return Section::Missing;
        }
        if self.origin == "sysfs registration count" {
            return Section::Registrations;
        }
        if matches!(self.label.as_str(), "Permissions" | "Owner" | "Access") {
            return Section::Interface;
        }
        if self.label.starts_with("Process scan")
            || self.label == "Process associations"
            || self.label.contains("terminal relationships")
        {
            return Section::Processes;
        }
        if [
            " policy",
            " interpretation",
            " scope",
            " inspection",
            " purpose",
        ]
        .iter()
        .any(|suffix| self.label.ends_with(suffix))
        {
            return Section::Notes;
        }
        Section::Properties
    }

    pub fn incomplete(&self) -> bool {
        self.retained
            || !matches!(
                self.outcome,
                Outcome::Observed | Outcome::NotRequested | Outcome::Missing
            )
    }

    pub fn display_value(&self) -> &str {
        match self.value.as_deref() {
            Some("") => "(empty)",
            Some(value) => value,
            None => match &self.outcome {
                Outcome::Observed => "No value",
                _ => "—",
            },
        }
    }
}

fn priority(fact: &Fact) -> u8 {
    let label = fact.label.as_str();
    if [
        "Interface semantics",
        "Reads",
        "Writes",
        "Namespace descriptor",
        "Process state",
        "Radio identity",
        "Connection status",
        "Operational state",
        "Software block",
        "Hardware block",
        "Watchdog kernel active state",
        "Virtual-console activity",
        "Controller state",
        "Remote processor state",
        "Array state",
        "Local CPU bandwidth limit",
        "Memory usage including descendants",
        "Current task count including descendants",
        "Status",
        "Carrier",
        "RTC calendar snapshot",
        "PWM timing summary",
        "Power role",
        "Data role",
        "PCIe authorization",
    ]
    .contains(&label)
    {
        return 0;
    }
    if [
        "Threads",
        "Parent PID",
        "Session",
        "Sound card name",
        "Video device name",
        "Media controller model",
        "MAC address",
        "MTU",
        "Negotiated speed",
        "USB product",
        "Negotiated USB speed",
        "Negotiated link width",
        "Negotiated link speed",
        "Storage model",
        "Model (device database)",
        "Product",
        "Capacity",
        "Filesystem label",
        "Backing file",
        "Driver",
        "Module state",
    ]
    .contains(&label)
        || label.contains("terminal relationships")
    {
        return 1;
    }
    match fact.section() {
        Section::Properties
            if matches!(
                fact.semantic,
                Some(Value::Measurement { .. } | Value::Boolean(_) | Value::Selection { .. })
            ) =>
        {
            2
        }
        Section::Properties => 3,
        Section::Interface => 4,
        _ => 5,
    }
}

const ATTRIBUTE_NOTES: &[(&[&str], &str)] = &[
    (
        &["Operational state"],
        "The kernel reports how usable this interface is. “unknown” means no operational state was set. Check Carrier and Configured on the network interface for more context.",
    ),
    (
        &["Carrier"],
        "The driver reports whether a lower-layer link is present. An up link can still lack an address or a working route.",
    ),
    (
        &["MTU"],
        "Maximum transmission unit in bytes. This sets a packet size, independent of link speed.",
    ),
    (
        &["MAC address"],
        "This is the interface’s current link-layer address. Software can change it.",
    ),
    (
        &[
            "Negotiated speed",
            "Negotiated USB speed",
            "Negotiated link speed",
        ],
        "Link speed describes the connection. Application throughput also depends on the workload and protocol overhead.",
    ),
    (
        &["Negotiated link width", "Maximum link width"],
        "PCIe width counts lanes. Inspect the device to compare negotiated width with the advertised maximum.",
    ),
    (
        &["PCI resource ranges"],
        "These ranges describe kernel resource assignments. The preview reads the range table only.",
    ),
    (
        &[
            "Connection status",
            "Encoder association",
            "Advertised mode names",
        ],
        "A connected display can be disabled. Advertised modes list capabilities and may differ from the active desktop mode.",
    ),
    (
        &["Configured suspend mode"],
        "The selected variant applies to the mem sleep state. The kernel marks it with brackets in the raw value.",
    ),
    (
        &["Runtime active time", "Runtime suspended time"],
        "Accumulated runtime power accounting in milliseconds. It includes earlier intervals and does not measure energy.",
    ),
    (
        &["Runtime PM policy", "Runtime power state"],
        "Power policy controls what the kernel may do. Runtime state describes the last observed activity.",
    ),
    (
        &["Software block", "Hardware block"],
        "Either block can prevent use. An unblocked radio can still be idle or disconnected.",
    ),
    (
        &["LED trigger and choices"],
        "A trigger selects what drives the LED. The brightness reading describes the reported level separately.",
    ),
    (
        &["Watchdog kernel active state", "Watchdog timeout (s)"],
        "The driver reports the kernel state. The preview leaves the watchdog unopened and sends no keepalive.",
    ),
    (
        &[
            "Local hard memory limit",
            "Local CPU bandwidth limit",
            "Local task limit",
        ],
        "This setting applies here. Ancestor groups can impose tighter limits.",
    ),
    (
        &["Logical sector", "Physical sector"],
        "Logical sectors are the device’s addressing units. Physical sectors describe its underlying storage geometry.",
    ),
    (
        &[
            "Online CPUs",
            "Possible CPUs",
            "Present CPUs",
            "Isolated CPUs",
        ],
        "The ranges list logical CPU IDs. Open the CPU topology to compare membership across sets.",
    ),
];

const PROC_TOPICS: &[(&str, &str)] = &[
    (
        "",
        "Process directories by PID and system-wide kernel reports",
    ),
    (
        "uptime",
        "Time since boot and cumulative idle time across CPUs",
    ),
    (
        "cpuinfo",
        "Logical processors, CPU models and feature flags",
    ),
    (
        "stat",
        "CPU time counters, context switches and process totals",
    ),
    ("interrupts", "Interrupt counts by CPU and interrupt source"),
    ("softirqs", "Software interrupt counts by CPU"),
    (
        "diskstats",
        "Block device I/O counters by major and minor number",
    ),
    ("partitions", "Block device numbers and partition sizes"),
    ("devices", "Registered character and block device majors"),
    (
        "filesystems",
        "Filesystem types supported by the running kernel",
    ),
    ("modules", "Loaded kernel modules, sizes and dependencies"),
    ("version", "Kernel release and build information"),
    ("cmdline", "Kernel boot parameters"),
    ("swaps", "Swap devices, files, usage and priorities"),
    ("vmstat", "Virtual memory counters and paging activity"),
    ("pressure", "CPU, memory and I/O stall reports"),
    ("sys", "Runtime kernel settings organized by subsystem"),
    ("bus", "Bus and device registration information"),
    ("fs", "Filesystem-specific kernel information"),
    ("driver", "Driver-specific kernel reports"),
    ("kmsg", "Kernel message stream"),
    ("kcore", "Kernel memory image"),
    ("kallsyms", "Kernel symbol table"),
    ("locks", "File locks known to the kernel"),
    ("mdstat", "Software RAID arrays and synchronization status"),
    ("consoles", "Registered system consoles"),
    ("iomem", "Physical memory address ranges and owners"),
    ("ioports", "Registered I/O port ranges"),
    (
        "cgroups",
        "Control group controllers and hierarchy information",
    ),
    ("asound", "ALSA sound cards and registered audio devices"),
    (
        "buddyinfo",
        "Free memory blocks by NUMA node, zone and order",
    ),
    ("zoneinfo", "Memory zone watermarks and page accounting"),
    (
        "sysvipc",
        "System V message queues, semaphores and shared memory",
    ),
];

const PROCESS_TOPICS: &[(&str, &str)] = &[
    (
        "status",
        "Process state, credentials, memory and thread counts",
    ),
    (
        "stat",
        "Process identity, scheduling state and time counters",
    ),
    ("statm", "Process memory sizes in pages"),
    ("comm", "Task name"),
    ("cmdline", "Arguments supplied to the process"),
    ("environ", "Initial process environment"),
    ("fd", "Open file descriptors by number"),
    ("fdinfo", "Descriptor flags, file positions and mount IDs"),
    ("io", "Process I/O accounting"),
    ("cgroup", "Process membership in control groups"),
    (
        "maps",
        "Virtual address ranges, permissions and mapped files",
    ),
    ("smaps", "Memory accounting for each mapped region"),
    (
        "smaps_rollup",
        "Combined memory accounting for all mapped regions",
    ),
    ("mem", "Process address space"),
    ("limits", "Soft and hard resource limits"),
    ("ns", "Namespace handles for this process"),
    ("net", "Network reports in this process’s network namespace"),
    (
        "mountinfo",
        "Mount IDs, parent mounts and filesystem options",
    ),
    ("mounts", "Mounts visible in this process’s namespace"),
    ("task", "Threads belonging to this process, by thread ID"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io, path::Path};

    #[test]
    fn network_overview_omits_only_the_standalone_address_summary() {
        let mut doc = testing::sysfs_fixture(
            Path::new("/fixture/net/lan0"),
            "Network interface",
            "Network relationships",
        );
        doc.topology.as_mut().unwrap().nodes[0].label = "None reported".into();
        assert!(doc.summarizes_topology());
        doc.topology.as_mut().unwrap().retained = true;
        assert!(!doc.summarizes_topology());

        let tree = doc.topology.as_mut().unwrap();
        tree.retained = false;
        tree.nodes.push(crate::system::buses::Node {
            path: "/fixture/net/br0".into(),
            label: "Bridge master".into(),
            parent: Some(0),
        });
        assert!(!doc.summarizes_topology());
    }

    #[test]
    fn report_guidance_is_limited_to_the_correct_filesystem_and_position() {
        let mut doc = crate::system::worker::interface(Path::new("/proc/uptime")).unwrap();
        assert!(doc.proc_topic().unwrap().contains("idle time"));
        doc.path = "/proc/123/status".into();
        assert!(doc.proc_topic().unwrap().contains("thread counts"));
        for path in [
            "/proc/driver/status",
            "/proc/123/root/proc/uptime",
            "/tmp/uptime",
        ] {
            doc.path = path.into();
            assert_eq!(doc.proc_topic(), None);
        }
        doc.path = "/proc/uptime".into();
        doc.kind = Kind::Kernel {
            filesystem: Filesystem::Sysfs,
        };
        assert_eq!(doc.proc_topic(), None);
    }

    #[test]
    fn bus_inventory_keeps_the_selected_name_separate_from_other_devices() {
        let mut doc = crate::system::retained_provenance_fixture();
        doc.interface_directory = true;
        doc.path = "/sys/devices/controller/i2c-0".into();
        doc.topology = Some(crate::system::buses::Topology::new(
            "Registered bus devices",
            "Fixture bus".into(),
        ));
        let name = |path| Fact::text("Registered device name", "Example", path);
        let own = name(doc.path.join("name"));
        let chip = name(doc.path.join("0-0036/name"));
        let sibling = name(doc.path.join("0-0037/name"));
        assert_eq!(doc.section_for(&own), Section::Properties);
        assert_eq!(doc.section_for(&chip), Section::BusDevices);
        doc.path.push("0-0036");
        assert_eq!(doc.section_for(&own), Section::Ancestors);
        assert_eq!(doc.section_for(&chip), Section::Properties);
        assert_eq!(doc.section_for(&sibling), Section::BusDevices);
    }

    #[test]
    fn focused_failure_precedes_healthy_context_and_interface_metadata() {
        let mut doc = crate::system::worker::interface(Path::new("/proc/uptime")).unwrap();
        doc.path = "/sys/object/sensor".into();
        let mut policy = Fact::text("Attribute policy", "Not requested", doc.path.clone());
        policy.outcome = Outcome::NotRequested;
        doc.facts.push(policy);
        assert!(doc.selected_fact().is_none());
        doc.facts
            .push(Fact::text("Carrier", "Up", "/unrelated".into()));
        let mut failed = Fact::failure(
            "Requested sensor",
            doc.path.clone(),
            io::ErrorKind::PermissionDenied.into(),
        );
        doc.facts.push(failed.clone());
        let highlights = doc.highlights();
        assert_eq!(highlights[0].outcome, Outcome::PermissionDenied);
        assert_eq!(highlights[1].label, "Carrier");
        assert!(highlights[0].incomplete());
        failed.value = Some("34 °C".into());
        failed.retained = true;
        *doc.facts.last_mut().unwrap() = failed;
        assert!(doc.has_retained_values());
        assert!(doc.selected_fact().unwrap().retained);
        doc.interface_directory = true;
        assert!(doc.selected_fact().is_none());
        assert!(doc.highlights().iter().all(|f| !f.retained));
    }

    #[test]
    fn permissions_show_special_bits_without_changing_raw_octal_data() {
        for (mode, expected) in [
            ("0666", "rw- rw- rw-"),
            ("6755", "rws r-s r-x"),
            ("1700", "rwx --- --T"),
            ("2000", "--- --S ---"),
        ] {
            let mut fact = Fact::text("Permissions", mode, "/dev/example".into());
            assert!(fact.mode_bits().is_none());
            fact.interface = true;
            assert_eq!(fact.mode_bits().as_deref(), Some(expected));
            assert_eq!(fact.raw.as_deref(), Some(mode));
        }
    }
}
