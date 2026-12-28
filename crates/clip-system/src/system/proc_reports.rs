//! Fixed procfs reports, decoded only by the disposable system helper.
//! No process payloads, sysctls, arbitrary filenames or cross-mount projections.
pub(super) mod block;
pub(super) mod modules;
pub(super) mod processors;
pub(super) mod registrations;
pub(super) mod scheduler;
use super::{
    Document, Relation, attributes, collector,
    identity::ObjectContext,
    model::{Fact, Value},
};
use little_clip_core::kernel_interface::{self, Filesystem, Kind, MountIdentity};
use std::{
    io::{self, Read},
    path::Path,
};

const PROC: Kind = Kind::Kernel {
    filesystem: Filesystem::Proc,
};
const MAX_BYTES: u64 = 16 * 1024;
// Opening the index reads just these five small reports. Additional views are
// linked by identity and loaded individually only when requested.
type Report = (&'static str, &'static str);
const INDEX: &[Report] = &[
    ("/proc/meminfo", "Memory and swap"),
    ("/proc/loadavg", "System load"),
    ("/proc/pressure/cpu", "CPU pressure"),
    ("/proc/pressure/memory", "Memory pressure"),
    ("/proc/pressure/io", "I/O pressure"),
];

const KERNEL: Report = ("/proc/version", "Running kernel");
const KERNEL_FIELDS: &[Report] = &[
    ("/proc/sys/kernel/osrelease", "Kernel release"),
    ("/proc/sys/kernel/ostype", "Kernel name"),
    ("/proc/sys/kernel/version", "Kernel build"),
];

pub(super) const CATALOG: &[(&str, &[Report])] = &[
    (
        "CPU and time",
        &[
            ("/proc/stat", "CPU activity"),
            (processors::PATH, "Processor information"),
            ("/proc/uptime", "System uptime"),
        ],
    ),
    (
        "Storage",
        &[
            (block::IO, "Disk activity"),
            (block::PARTITIONS, "Disk and partition sizes"),
            (registrations::FILESYSTEMS, "Filesystem types"),
        ],
    ),
    (
        "Kernel registrations",
        &[
            (modules::PATH, "Loaded kernel modules"),
            (registrations::DEVICES, "Registered device majors"),
            KERNEL,
        ],
    ),
];

fn reports() -> impl Iterator<Item = Report> {
    INDEX
        .iter()
        .chain(CATALOG.iter().flat_map(|&(_, files)| files))
        .copied()
}

const TABLE_LIMIT: u64 = 64 * 1024;

// Discovery links only. Looking up the destination's identity grants no read
// access to either payload. Only an explicit click requests another inspection.
const EXPLORERS: &[(&[&str], &str, &str)] = &[
    (
        &[
            "cpuinfo",
            "uptime",
            "stat",
            "interrupts",
            "softirqs",
            "loadavg",
            "pressure/cpu",
        ],
        "Explore CPU topology",
        super::cpu::ROOT,
    ),
    (
        &[
            "meminfo",
            "vmstat",
            "buddyinfo",
            "zoneinfo",
            "pressure/memory",
        ],
        "Explore NUMA nodes",
        "/sys/devices/system/node",
    ),
    (
        &["diskstats", "partitions", "mdstat", "swaps", "pressure/io"],
        "Explore block devices",
        "/sys/block",
    ),
    (&["modules"], "Explore kernel modules", "/sys/module"),
    (&["devices"], "Look up device numbers", "/sys/dev"),
    (
        &["filesystems", "fs", "cgroups"],
        "Explore filesystem interfaces",
        "/sys/fs",
    ),
    (&["bus", "driver"], "Explore bus registrations", "/sys/bus"),
];

fn add_explorer(document: &mut Document) {
    let Ok(relative) = document.path.strip_prefix("/proc") else {
        return;
    };
    let Some(name) = relative.to_str() else {
        return;
    };
    let Some(&(_, label, target)) = EXPLORERS.iter().find(|(names, ..)| names.contains(&name))
    else {
        return;
    };
    let Some(source) = document.interface_context else {
        return;
    };
    let Ok(proc_root) = MountIdentity::directory(Path::new("/proc")) else {
        return;
    };
    if source.kind != PROC || !source.object.same_hierarchy_mount(proc_root) {
        return;
    }
    if !document.interface_directory {
        document.title = format!("{name} · procfs report");
    }
    let Ok(sys_root) = MountIdentity::directory(Path::new("/sys")) else {
        return;
    };
    let link = Relation::new(label, target.into());
    if link.directory
        && link.context.is_some_and(|context| {
            context.kind
                == Kind::Kernel {
                    filesystem: Filesystem::Sysfs,
                }
                && context.object.same_hierarchy_mount(sys_root)
        })
    {
        document.relations.push(link);
    }
}

fn report(doc: &Document) -> Option<(&'static str, &'static str)> {
    if doc.kind != PROC || doc.interface_directory {
        return None;
    }
    named_report(&doc.path)
}

fn named_report(path: &Path) -> Option<Report> {
    reports()
        .chain(KERNEL_FIELDS.iter().copied())
        .find(|(name, _)| path == Path::new(name))
}

pub(super) fn kernel_title(path: &Path) -> Option<&'static str> {
    std::iter::once(&KERNEL)
        .chain(KERNEL_FIELDS)
        .find_map(|&(name, label)| (path == Path::new(name)).then_some(label))
}

/// Read only the fixed identity fields. The hostname and domain never enter a
/// snapshot, and neither the selected procfs file nor a sysctl is opened.
fn kernel_identity(target: &Path) -> Vec<Fact> {
    let kernel = rustix::system::uname();
    [
        ("Kernel name", kernel.sysname()),
        ("Kernel release", kernel.release()),
        ("Kernel build", kernel.version()),
        ("Machine", kernel.machine()),
    ]
    .into_iter()
    .map(|(name, field)| {
        let mut fact = Fact::text(name, field.to_string_lossy(), target.into());
        fact.origin = "uname · running kernel".into();
        fact
    })
    .collect()
}

impl Document {
    #[cfg(any(test, feature = "ui"))]
    pub(super) fn report_summary(&self) -> String {
        if self.path == Path::new(processors::PATH)
            && let Some(model) = self.observed_raw("Processor model")
        {
            let prefix = if self
                .facts
                .iter()
                .any(|f| f.outcome == super::model::Outcome::Truncated)
            {
                "Partial · "
            } else {
                ""
            };
            return format!("{prefix}{model}");
        }
        if let Some(failure) = self.facts.iter().find(|f| !f.interface && f.incomplete()) {
            let status = if failure.retained {
                "Last values"
            } else {
                "Partial"
            };
            return format!("{} · {status} · {}", self.title, failure.outcome);
        }
        if let Some(title) = kernel_title(&self.path) {
            return format!("{title} · uname");
        }
        match self.path.to_str() {
            Some("/proc") => "Available memory, current load and 10-second pressure".into(),
            Some("/proc/pressure") => {
                "Time with at least one stalled task · 10-second average".into()
            }
            Some(modules::PATH) => "Loaded modules · size, references and dependencies".into(),
            Some(registrations::DEVICES) => {
                "Registered major numbers · character and block devices".into()
            }
            Some(registrations::FILESYSTEMS) => {
                "Filesystem types registered with this kernel".into()
            }
            Some(block::IO) => "Disk reads and writes · devices and partitions overlap".into(),
            Some(block::PARTITIONS) => "Disk and partition sizes · capacity, not free space".into(),
            Some("/proc/uptime") => "Time since boot · includes time asleep".into(),
            Some("/proc/stat") => format!(
                "CPU activity · {}",
                if self.observed_fact("CPU busy").is_some() {
                    "last interval"
                } else {
                    "since boot"
                }
            ),
            Some("/proc/meminfo") => "Memory available for new applications · free swap".into(),
            Some("/proc/loadavg") => {
                "Load averages · running, runnable and uninterruptible tasks".into()
            }
            _ => format!("{} · time with at least one task stalled", self.title),
        }
    }
    pub fn report_guide(&self) -> Option<&'static str> {
        if self.kind == PROC && self.interface_directory {
            return match self.path.to_str()? {
                "/proc" => Some(
                    "Numbered folders represent processes. The reports below show available memory, load and 10-second averages for time with a stalled task. Readings are collected in sequence.",
                ),
                "/proc/pressure" => Some(
                    "Share of time at least one task stalled, averaged over 10 seconds. Open a resource to compare longer windows.",
                ),
                _ => None,
            };
        }
        let (path, _) = report(self)?;
        if kernel_title(&self.path).is_some() {
            return Some(
                "The running kernel reports these values through uname. Files leaves the procfs entry unread.",
            );
        }
        Some(match path {
            modules::PATH => {
                "Reported sizes cover the modules shown here. Reference counts can include users outside the named modules. Built-in drivers are absent from this list."
            }
            registrations::DEVICES => {
                "A major number identifies a device group. Character and block devices have separate number spaces. Visible nodes depend on the mounted /dev."
            }
            registrations::FILESYSTEMS => {
                "nodev here means a filesystem type can work without a block device. This list describes kernel support, independent of active mounts."
            }
            processors::PATH => {
                "Package and core IDs come from complete records in this kernel view. The flag list can omit hardware capabilities."
            }
            block::IO => {
                "Rows can overlap. Throughput needs two observations of the same registered device. A dash means no comparable interval."
            }
            block::PARTITIONS => {
                "Sizes use 1,024-byte blocks. Devices, partitions and logical layers can overlap. Open a device for its layout."
            }
            "/proc/stat" => {
                "Busy includes user, kernel and interrupt time. I/O wait is approximate. Reset counters leave a gap."
            }
            "/proc/uptime" => {
                "Time since boot includes suspend. Idle time adds up across all CPUs and can exceed uptime."
            }
            "/proc/meminfo" => {
                "Available RAM estimates how much new applications can use without swapping. It includes reclaimable memory."
            }
            "/proc/loadavg" => {
                "Load counts tasks running, ready to run or in uninterruptible sleep. The three windows overlap."
            }
            "/proc/pressure/cpu" => {
                "Share of time at least one runnable task waited for CPU. System-wide full CPU pressure is undefined."
            }
            _ => {
                "Some means at least one task was stalled. Full means all non-idle tasks were stalled together."
            }
        })
    }
}

/// Derives rates only between accepted readings of a single object lifetime.
pub(super) fn interval(doc: &mut Document, old: &Document) {
    if doc.kind != PROC {
        return;
    }
    if doc.path == Path::new(block::IO) {
        block::interval(doc, old);
        return;
    }
    if doc.path == Path::new("/proc/stat") {
        if doc
            .observed_ms
            .checked_sub(old.observed_ms)
            .is_some_and(|dt| (100..=15000).contains(&dt))
        {
            scheduler::interval(doc, old);
            doc.stamp_fact_generations();
        }
        return;
    }
    if let Some(start) = doc.observed_raw("Process start tick")
        && old.observed_raw("Process start tick") == Some(start)
        && let Some(fact) = super::processes::activity::cpu_usage(doc, old)
    {
        doc.facts.push(fact);
        doc.stamp_fact_generations();
    }
}

/// Only the five index reports are read on entry to /proc. Other destinations
/// share this metadata check whether reached from the index or a related report.
fn report_link(source: Option<ObjectContext>, (path, label): Report) -> Option<Relation> {
    let source = source?;
    let link = Relation::new(label, path.into());
    let target = link.context?;
    (source.kind == PROC
        && target.kind == PROC
        && target.object.same_hierarchy_mount(source.object)
        && target.file_type == libc::S_IFREG
        && link.identity.is_some())
    .then_some(link)
}

/// Let users compare related observations without first returning to the index.
/// Iterating the catalog once keeps labels consistent and prevents duplicate
/// destinations where the topics overlap. No target payload is opened here.
fn related_reports(document: &mut Document) {
    // Entries outside the report catalog can be a starting point only. Their
    // contents remain protected and they never become a report destination.
    const TOPICS: &[&[&str]] = &[
        &[
            "/proc/meminfo",
            "/proc/pressure/memory",
            "/proc/swaps",
            "/proc/vmstat",
            "/proc/zoneinfo",
            "/proc/buddyinfo",
        ],
        &[
            "/proc/interrupts",
            "/proc/softirqs",
            "/proc/stat",
            "/proc/pressure/cpu",
        ],
        &["/proc/cmdline", KERNEL.0, "/proc/uptime"],
        &["/proc/mdstat", block::IO, block::PARTITIONS],
        &["/proc/loadavg", "/proc/stat", "/proc/pressure/cpu"],
        &["/proc/stat", processors::PATH],
        &["/proc/stat", "/proc/uptime"],
        &[block::IO, block::PARTITIONS, "/proc/pressure/io"],
        &[block::PARTITIONS, registrations::FILESYSTEMS],
        &[modules::PATH, registrations::DEVICES],
        &[KERNEL.0, modules::PATH],
    ];
    let path = &document.path;
    let source = if kernel_title(path).is_some() {
        KERNEL.0
    } else if let Some(path) = path.to_str() {
        path
    } else {
        return;
    };
    let context = document.interface_context;
    let groups = || TOPICS.iter().filter(|group| group.contains(&source));
    if groups().next().is_none()
        || (named_report(path).is_none() && verified_pin(path, context).is_err())
    {
        return;
    }
    document.relations.extend(
        reports()
            .filter(|(target, _)| *target != source && groups().any(|group| group.contains(target)))
            .filter_map(|report| report_link(context, report)),
    );
}

pub(super) fn collect(document: &mut Document) -> bool {
    if document.kind != PROC {
        return false;
    }
    add_explorer(document);
    if document.interface_directory {
        return directory(document);
    }
    let Some((path, title)) = report(document) else {
        related_reports(document);
        return false;
    };
    document.title = title.into();
    match read_report(&document.path, document.interface_context) {
        Ok(facts) => {
            document.facts.extend(facts);
            related_reports(document);
            match path {
                block::IO | block::PARTITIONS => block::link(document),
                modules::PATH => modules::link(document),
                _ => {}
            }
        }
        Err(error) => document
            .facts
            .push(Fact::failure(title, path.into(), error)),
    }
    true
}

fn directory(document: &mut Document) -> bool {
    let pressure = match document.path.to_str() {
        Some("/proc") => false,
        Some("/proc/pressure") => true,
        _ => return false,
    };
    document.title = if pressure {
        "Resource pressure"
    } else {
        "Processes and kernel reports"
    }
    .into();
    for (path, label) in reports() {
        if pressure && !path.starts_with("/proc/pressure/") {
            continue;
        }
        let summarize = INDEX.contains(&(path, label));
        let Some(link) = report_link(document.interface_context, (path, label)) else {
            if summarize {
                let mut missing = Fact::failure(label, path.into(), io::ErrorKind::NotFound.into());
                missing.error = Some("Report not exposed in this procfs mount".into());
                document.facts.push(missing);
            }
            continue;
        };
        if summarize {
            match read_report(&link.target, link.context) {
                Ok(facts) => document.facts.extend(index_fields(path, label, facts)),
                Err(error) => document
                    .facts
                    .push(Fact::failure(label, path.into(), error)),
            }
        }
        document.relations.push(link);
    }
    true
}

fn index_fields(path: &str, title: &str, mut facts: Vec<Fact>) -> Vec<Fact> {
    facts.retain_mut(|f| match path {
        "/proc/meminfo" => matches!(f.label.as_str(), "Available RAM" | "Total RAM"),
        "/proc/loadavg" => matches!(f.label.as_str(), "1 minute" | "Runnable tasks"),
        _ if f.label == "Some · 10 s" => {
            f.label = format!("{title} · 10 s");
            true
        }
        _ => false,
    });
    facts
}

/// Pins a fixed report or a numeric PID's typed metadata on the root procfs mount.
pub(super) fn pin_proc(path: &Path) -> io::Result<std::fs::File> {
    let root = MountIdentity::directory(Path::new("/proc"))?;
    let file = kernel_interface::pin(path, false)?;
    let context = ObjectContext::pinned(&file)?;
    if context.kind != PROC || !root.same_hierarchy_mount(context.object) {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Unexpected procfs mount",
        ));
    }
    Ok(file)
}

pub(super) fn elapsed(seconds: u64) -> String {
    let days = seconds / 86400;
    let time = format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600 % 24,
        seconds / 60 % 60,
        seconds % 60
    );
    if days == 0 {
        time
    } else {
        format!("{days}d {time}")
    }
}

fn uptime(text: &str) -> io::Result<Vec<Fact>> {
    let mut fields = text.split_whitespace();
    let mut facts = Vec::new();
    for label in ["Uptime", "Cumulative CPU idle time"] {
        let raw = fields.next().ok_or_else(invalid)?;
        let value: f64 = raw.parse().map_err(|_| invalid())?;
        if !(0.0..u64::MAX as f64).contains(&value) {
            return Err(invalid());
        }
        let mut fact = Fact::text(label, elapsed(value as u64), "/proc/uptime".into());
        fact.origin = "procfs uptime · seconds".into();
        fact.raw = Some(raw.into());
        fact.semantic = Some(Value::Measurement {
            value,
            unit: "s".into(),
        });
        facts.push(fact);
    }
    if fields.next().is_some() {
        return Err(invalid());
    }
    Ok(facts)
}

fn verified_pin(target: &Path, captured: Option<ObjectContext>) -> io::Result<std::fs::File> {
    let pin = pin_proc(target)?;
    let context = ObjectContext::pinned(&pin)?;
    if captured != Some(context) {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Report mount or identity changed",
        ));
    }
    Ok(pin)
}

fn read_report(target: &Path, captured: Option<ObjectContext>) -> io::Result<Vec<Fact>> {
    let (path, _) = named_report(target).ok_or(io::ErrorKind::Unsupported)?;
    let pin = verified_pin(Path::new(path), captured)?;
    if kernel_title(target).is_some() {
        return Ok(kernel_identity(target));
    }
    let limit = if matches!(
        path,
        "/proc/stat" | processors::PATH | block::IO | block::PARTITIONS | modules::PATH
    ) {
        TABLE_LIMIT
    } else {
        MAX_BYTES
    };
    let file = collector::open_kernel_attribute(&pin, Filesystem::Proc)?;
    bounded_report(path, file, limit)
}

/// Discard the last record if the bound cuts a table mid-line. Small reports
/// require an exact, complete response, and are never decoded from a prefix.
fn bounded_report(path: &str, file: impl Read, limit: u64) -> io::Result<Vec<Fact>> {
    let mut bytes = Vec::new();
    let count = file.take(limit).read_to_end(&mut bytes)?;
    let capped = count as u64 == limit;
    if capped {
        if limit == MAX_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "Report reached the 16 KiB limit",
            ));
        }
        let delimiter: &[u8] = if path == processors::PATH {
            b"\n\n"
        } else {
            b"\n"
        };
        let end = bytes
            .windows(delimiter.len())
            .rposition(|chunk| chunk == delimiter)
            .ok_or(io::ErrorKind::UnexpectedEof)?;
        bytes.truncate(end + delimiter.len());
    }
    let mut facts = decode(path, std::str::from_utf8(&bytes).map_err(|_| invalid())?)?;
    if capped {
        facts.push(Fact::failure(
            "Report coverage",
            path.into(),
            io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "Only complete records from the first 64 KiB are shown",
            ),
        ));
    }
    Ok(facts)
}

fn decode(path: &str, text: &str) -> io::Result<Vec<Fact>> {
    match path {
        block::IO | block::PARTITIONS => block::decode(path, text),
        "/proc/stat" => scheduler::decode(text),
        processors::PATH => processors::decode(text),
        modules::PATH => modules::decode(text),
        registrations::DEVICES | registrations::FILESYSTEMS => registrations::decode(path, text),
        "/proc/uptime" => uptime(text),
        "/proc/meminfo" => Ok(memory(text)),
        "/proc/loadavg" => load(text),
        "/proc/pressure/cpu" | "/proc/pressure/memory" | "/proc/pressure/io" => {
            pressure(path, text)
        }
        _ => Err(io::ErrorKind::Unsupported.into()),
    }
}

pub(super) fn memory(text: &str) -> Vec<Fact> {
    [
        ("MemAvailable", "Available RAM"),
        ("MemTotal", "Total RAM"),
        ("MemFree", "Free RAM"),
        ("SwapFree", "Free swap"),
        ("SwapTotal", "Total swap"),
        ("Cached", "Page cache"),
        ("Buffers", "Buffers"),
        ("Shmem", "Shared memory"),
        ("AnonPages", "Anonymous pages"),
        ("Active", "Active pages"),
        ("Inactive", "Inactive pages"),
        ("Dirty", "Dirty pages"),
        ("Writeback", "In writeback"),
        ("Slab", "Kernel slab"),
        ("SReclaimable", "Reclaimable slab"),
    ]
    .into_iter()
    .map(|(key, name)| {
        let read = attributes::memory_field(text, key).map(str::to_owned);
        Fact::attribute(
            name,
            "/proc/meminfo".into(),
            format!("procfs meminfo · {key}"),
            read,
            |raw| {
                let bytes = attributes::memory_bytes(raw)?;
                Ok((
                    Value::Integer(bytes.into()),
                    little_clip_core::file_inventory::format_size(bytes),
                ))
            },
        )
    })
    .collect()
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Malformed kernel report field")
}

fn load(text: &str) -> io::Result<Vec<Fact>> {
    let fields: Vec<_> = text.split_whitespace().take(6).collect();
    let [one, five, fifteen, tasks, _] = fields.as_slice() else {
        return Err(invalid());
    };
    let mut facts = Vec::new();
    for (label, raw) in [
        ("1 minute", one),
        ("5 minutes", five),
        ("15 minutes", fifteen),
    ] {
        facts.push(Fact::attribute(
            label,
            "/proc/loadavg".into(),
            "procfs load average",
            Ok(raw.to_string()),
            |raw| {
                let n = raw.parse::<f64>().map_err(|_| invalid())?;
                if !n.is_finite() || n < 0.0 {
                    return Err(invalid());
                }
                Ok((
                    Value::Measurement {
                        value: n,
                        unit: "tasks".into(),
                    },
                    raw.into(),
                ))
            },
        ));
    }
    let (running, total) = tasks.split_once('/').ok_or_else(invalid)?;
    for (label, raw) in [("Runnable tasks", running), ("Total tasks", total)] {
        facts.push(Fact::attribute(
            label,
            "/proc/loadavg".into(),
            "procfs task counts",
            Ok(raw.into()),
            |raw| {
                let n = raw.parse::<u64>().map_err(|_| invalid())?;
                Ok((Value::Integer(n.into()), n.to_string()))
            },
        ));
    }
    Ok(facts)
}

fn pressure_field(fields: &str, key: &str) -> io::Result<String> {
    let mut values = fields
        .split_whitespace()
        .filter_map(|f| f.strip_prefix(key));
    match (values.next(), values.next()) {
        (Some(raw), None) => Ok(raw.to_owned()),
        _ => Err(invalid()),
    }
}

fn stall_time(raw: &str) -> io::Result<(Value, String)> {
    let us = raw.parse::<u64>().map_err(|_| invalid())?;
    let display = match us {
        0..1000 => format!("{us} µs"),
        1000..1_000_000 => format!("{:.2} ms", us as f64 / 1_000.),
        1_000_000..60_000_000 => format!("{:.2} s", us as f64 / 1_000_000.),
        _ => format!("{}.{:03}", elapsed(us / 1_000_000), us / 1_000 % 1_000),
    };
    Ok((Value::Integer(us.into()), display))
}

fn pressure(path: &str, text: &str) -> io::Result<Vec<Fact>> {
    let mut facts = Vec::new();
    for (scope, label) in [("some", "Some"), ("full", "Full")] {
        if scope == "full" && path == "/proc/pressure/cpu" {
            continue;
        }
        let mut lines = text
            .lines()
            .filter_map(|line| line.strip_prefix(scope)?.strip_prefix(' '));
        let fields = lines.next().ok_or_else(invalid)?;
        if lines.next().is_some() {
            return Err(invalid());
        }
        for (key, window) in [("avg10=", "10 s"), ("avg60=", "60 s"), ("avg300=", "5 min")] {
            facts.push(Fact::attribute(
                &format!("{label} · {window}"),
                path.into(),
                "procfs pressure",
                pressure_field(fields, key),
                |raw| {
                    let n = raw.parse::<f64>().map_err(|_| invalid())?;
                    if !(0.0..=100.0).contains(&n) {
                        return Err(invalid());
                    }
                    Ok((
                        Value::Measurement {
                            value: n,
                            unit: "%".into(),
                        },
                        format!("{n:.2}%"),
                    ))
                },
            ));
        }
        facts.push(Fact::attribute(
            &format!("{label} · cumulative stall time"),
            path.into(),
            "procfs pressure · total microseconds",
            pressure_field(fields, "total="),
            stall_time,
        ));
    }
    Ok(facts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::{model::Outcome, worker};

    #[test]
    fn running_kernel_uses_only_the_four_public_uname_fields_on_the_pinned_entry() {
        let host = rustix::system::uname();
        let expected = [
            ("Kernel name", host.sysname()),
            ("Kernel release", host.release()),
            ("Kernel build", host.version()),
            ("Machine", host.machine()),
        ];
        let other = worker::interface(Path::new("/proc/uptime")).unwrap();
        for &(path, title) in std::iter::once(&KERNEL).chain(KERNEL_FIELDS) {
            let path = Path::new(path);
            if !path.exists() {
                continue;
            }
            let mut doc = worker::interface(path).unwrap();
            let start = doc.facts.len();
            assert!(collect(&mut doc));
            assert_eq!(doc.title, title);
            let facts = &doc.facts[start..];
            assert_eq!(facts.len(), expected.len());
            for (field, (name, value)) in facts.iter().zip(expected) {
                assert_eq!(field.label, name);
                assert_eq!(field.display_value(), value.to_string_lossy());
                assert_eq!(field.source, path);
                assert_eq!(field.origin, "uname · running kernel");
            }
            assert!(read_report(path, other.interface_context).is_err());
        }
        for path in [
            "/proc/sys/kernel/hostname",
            "/proc/sys/kernel/domainname",
            "/proc/driver/version",
        ] {
            assert!(named_report(Path::new(path)).is_none());
        }
    }

    #[test]
    fn uptime_is_elapsed_time_and_idle_can_exceed_the_wall_clock() {
        let facts = decode("/proc/uptime", "90062.31 375000.0\n").unwrap();
        assert_eq!(facts[0].value.as_deref(), Some("1d 01:01:02"));
        assert_eq!(facts[1].value.as_deref(), Some("4d 08:10:00"));
        assert_eq!(facts[0].raw.as_deref(), Some("90062.31"));
        for invalid in [
            "not a time",
            "12",
            "0 NaN",
            "0 1 extra",
            "12 -42",
            "inf 5",
            "1e+123 1",
        ] {
            assert!(decode("/proc/uptime", invalid).is_err());
        }
    }

    #[test]
    fn bounded_tables_keep_only_complete_rows_and_small_reports_reject_prefixes() {
        let bytes = "cpu 100 0 0 900 0 0 0 0\ncpu12 10 0 0 90 0 0 0 0\ncpu13 42 12".as_bytes();
        let rows = bounded_report("/proc/stat", bytes, bytes.len() as u64).unwrap();
        assert_eq!(rows[0].display_value(), "1");
        assert_eq!(rows.last().unwrap().outcome, Outcome::Truncated);
        let overflow = vec![b'0'; MAX_BYTES as usize];
        assert_eq!(
            bounded_report("/proc/loadavg", overflow.as_slice(), MAX_BYTES)
                .unwrap_err()
                .kind(),
            io::ErrorKind::UnexpectedEof
        );
        assert!(rows.iter().all(|r| !r.label.contains("13")));
    }

    #[test]
    fn only_named_reports_on_the_proc_mount_can_be_opened() {
        let mut doc = worker::interface(Path::new("/proc/uptime")).unwrap();
        for path in [
            "/proc/kcore",
            "/proc/12/meminfo",
            "/proc/12/environ",
            "/proc/driver/loadavg",
            "/proc/sys/vm/drop_caches",
            "/proc/pressure/other",
            "/tmp/meminfo",
        ] {
            doc.path = path.into();
            assert!(report(&doc).is_none());
            assert_eq!(
                read_report(&doc.path, doc.interface_context)
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::Unsupported
            );
            assert!(!collect(&mut doc));
        }
        doc.path = "/proc/meminfo".into();
        // An allowed name with the wrong captured source identity must also fail.
        assert!(collect(&mut doc));
        assert_eq!(doc.facts.last().unwrap().outcome, Outcome::Unsupported);
        doc.kind = Kind::Kernel {
            filesystem: Filesystem::Sysfs,
        };
        assert!(!collect(&mut doc));
        doc.kind = PROC;
        doc.interface_directory = true;
        assert!(!collect(&mut doc));
    }

    #[test]
    fn explorer_names_do_not_enable_a_report_or_match_a_process_subpath() {
        let mut doc = worker::interface(Path::new("/proc/uptime")).unwrap();
        doc.path = "/proc/interrupts".into();
        doc.relations.clear();
        let fields = doc.facts.len();
        assert!(!collect(&mut doc));
        assert_eq!(doc.facts.len(), fields);
        for link in &doc.relations {
            assert_eq!(link.target, Path::new(super::super::cpu::ROOT));
            assert!(link.directory && link.system && link.identity.is_some());
            link.verify_metadata().unwrap();
        }
        doc.relations.clear();
        doc.path = "/proc/234/root/proc/cpuinfo".into();
        assert!(!collect(&mut doc));
        assert!(doc.relations.is_empty());
        doc.path = "/proc/driver".into();
        doc.interface_context = None;
        assert!(!collect(&mut doc));
        assert!(doc.relations.is_empty());
    }

    #[test]
    fn protected_entries_offer_only_verified_destinations_without_becoming_reports() {
        for (name, expected) in [
            ("cmdline", "/proc/uptime"),
            ("vmstat", "/proc/meminfo"),
            ("swaps", "/proc/meminfo"),
            ("softirqs", "/proc/stat"),
        ] {
            let path = Path::new("/proc").join(name);
            if !path.is_file() {
                continue;
            }
            let mut doc = worker::interface(&path).unwrap();
            let original = doc.facts.len();
            assert!(!collect(&mut doc));
            assert_eq!(doc.facts.len(), original);
            assert!(
                doc.relations
                    .iter()
                    .any(|r| r.target == Path::new(expected))
            );
            assert!(read_report(&path, doc.interface_context).is_err());
            doc.interface_context = None;
            doc.relations.clear();
            related_reports(&mut doc);
            assert!(doc.relations.is_empty());
        }
    }

    #[test]
    fn report_links_check_the_mount_and_never_decode_related_targets() {
        let mut doc = worker::interface(Path::new("/proc/uptime")).unwrap();
        doc.relations.clear();
        let before = doc.facts.len();
        related_reports(&mut doc);
        assert_eq!(doc.facts.len(), before);
        let mut labels = Vec::new();
        for link in &doc.relations {
            assert!(link.system && !link.directory);
            assert_ne!(link.target, doc.path);
            link.verify_metadata().unwrap();
            labels.push(link.label.as_str());
        }
        assert!(labels.contains(&"CPU activity"));
        assert!(labels.contains(&"Running kernel"));
        assert_eq!(labels.len(), 2);

        let source = doc.interface_context.unwrap();
        assert!(report_link(Some(source), ("/proc/uptime", "Same file")).is_none());
        assert!(report_link(Some(source), ("/proc", "Directory")).is_none());
        assert!(report_link(None, KERNEL).is_none());
        doc.interface_context.as_mut().unwrap().object.mount += 1;
        doc.relations.clear();
        related_reports(&mut doc);
        assert!(doc.relations.is_empty());
    }

    #[test]
    fn directory_summaries_keep_selected_windows_sources_and_failures() {
        let sample = "some avg10=2.10 avg60=3.40 avg300=4.80 total=23\nfull avg10=0 avg60=0 avg300=0 total=0\n";
        let (path, label) = named_report(Path::new("/proc/pressure/io")).unwrap();
        let fields = index_fields(path, label, decode(path, sample).unwrap());
        assert_eq!(fields.len(), 1);
        assert_eq!(fields[0].label, "I/O pressure · 10 s");
        assert_eq!(fields[0].source, Path::new(path));
        assert_eq!(fields[0].value.as_deref(), Some("2.10%"));
        let invalid = sample.replace("avg10=2.10", "avg10=1 avg10=2");
        let fields = index_fields(path, label, decode(path, &invalid).unwrap());
        assert_eq!(fields[0].outcome, Outcome::Malformed);
        assert!(decode(path, "some avg10=1\n").is_err());
        let memory = index_fields("/proc/meminfo", "Memory", memory("MemTotal: 400 kB\n"));
        assert_eq!(memory.len(), 2);
        assert_eq!(memory[0].outcome, Outcome::Missing);
        assert_eq!(memory[1].label, "Total RAM");
    }

    #[test]
    fn memory_distinguishes_available_free_absent_and_malformed_in_one_snapshot() {
        let readings = memory(
            "MemTotal: 8192 kB\nMemAvailable: 5000 kB\nMemFree: 256 kB\nSwapFree: 120 MB\nDirty: 1 kB\nDirty: 1 kB\n",
        );
        let get = |label: &str| readings.iter().find(|f| f.label == label).unwrap();
        assert_eq!(
            get("Available RAM").semantic,
            Some(Value::Integer(5000 * 1024))
        );
        assert_eq!(get("Free RAM").semantic, Some(Value::Integer(256 * 1024)));
        assert_eq!(get("Free swap").outcome, Outcome::Malformed);
        assert_eq!(get("Free swap").raw.as_deref(), Some("120 MB"));
        assert_eq!(get("Dirty pages").outcome, Outcome::Malformed);
        assert_eq!(get("Total swap").outcome, Outcome::Missing);
    }

    #[test]
    fn load_keeps_whole_task_counts_separate_from_overlapping_averages() {
        let fields = load("2.50 1.00 0.42 3/451 700\n").unwrap();
        assert_eq!(fields[0].value.as_deref(), Some("2.50"));
        assert_eq!(fields[3].semantic, Some(Value::Integer(3)));
        assert_eq!(fields[4].semantic, Some(Value::Integer(451)));
        assert!(load("1 2 3").is_err());
        assert_eq!(
            load("NaN 1 2 1/10 100").unwrap()[0].outcome,
            Outcome::Malformed
        );
    }

    #[test]
    fn pressure_never_presents_the_undefined_full_cpu_value_as_zero() {
        let sample = "some avg10=1.22 avg60=1.00 avg300=0.50 total=300\nfull avg10=0.00 avg60=0.00 avg300=0.00 total=0\n";
        let cpu = decode("/proc/pressure/cpu", sample).unwrap();
        assert_eq!(cpu.len(), 4);
        assert_eq!(cpu[3].display_value(), "300 µs");
        assert!(cpu.iter().all(|f| !f.label.starts_with("Full")));
        assert_eq!(cpu[0].value.as_deref(), Some("1.22%"));
        let data = decode("/proc/pressure/io", &sample.replace("1.22", "101.0")).unwrap();
        assert_eq!(data[0].outcome, Outcome::Malformed);
        assert_eq!(data[4].value.as_deref(), Some("0.00%"));
        let duplicate = decode(
            "/proc/pressure/cpu",
            &sample.replace("total=300", "total=2 total=3"),
        )
        .unwrap();
        assert_eq!(duplicate[3].outcome, Outcome::Malformed);
        assert_eq!(stall_time("3500").unwrap().1, "3.50 ms");
        assert_eq!(stall_time("2000000").unwrap().1, "2.00 s");
        assert_eq!(stall_time("91050000").unwrap().1, "00:01:31.050");
        assert!(decode("/proc/pressure/cpu", &sample.repeat(2)).is_err());
    }
}

#[cfg(all(test, feature = "ui"))]
mod overview_tests {
    use super::*;
    use crate::system::{overview, retained_provenance_fixture};
    use egui_kittest::kittest::{NodeT, Queryable};

    #[test]
    fn kernel_strips_follow_the_selected_field_and_long_builds_wrap() {
        for &(path, title) in std::iter::once(&KERNEL).chain(KERNEL_FIELDS) {
            let mut doc = retained_provenance_fixture();
            doc.path = path.into();
            doc.facts = kernel_identity(&doc.path);
            doc.facts[2].value = Some("build".repeat(12));
            let first = if path == KERNEL.0 {
                "Kernel release"
            } else {
                title
            };
            for frame in overview::testing::full_strips(&doc, [186., 360., 720.]) {
                let at = frame
                    .labels
                    .iter()
                    .position(|label| label == first)
                    .unwrap();
                assert!(
                    frame.labels[..at]
                        .iter()
                        .all(|label| !doc.facts.iter().any(|f| label == &f.label))
                );
            }
            for width in [272., 840.] {
                let mut h = overview::testing::panel(&doc, width);
                h.run();
                h.get_by_label(&"build".repeat(12));
                h.get_by_label_contains("through uname");
            }
        }
    }

    #[test]
    fn unavailable_reports_expose_the_actual_gap_and_no_empty_metric_actions() {
        for (path, directory, reason, status) in [
            ("/proc", true, io::ErrorKind::NotFound, "Not exposed"),
            (
                "/proc/loadavg",
                false,
                io::ErrorKind::Unsupported,
                "Unsupported",
            ),
            (
                "/proc/loadavg",
                false,
                io::ErrorKind::InvalidData,
                "Invalid attribute data",
            ),
        ] {
            let mut doc = retained_provenance_fixture();
            doc.path = path.into();
            doc.interface_directory = directory;
            doc.relations.clear();
            doc.facts = vec![Fact::failure(
                "System load",
                "/proc/loadavg".into(),
                reason.into(),
            )];
            for width in [286., 980.] {
                let mut h = overview::testing::panel(&doc, width);
                h.run();
                h.get_by_label(status);
                assert!(
                    h.query_by_label_contains("Inspect Runnable tasks")
                        .is_none()
                );
                if directory {
                    h.get_by_label("Kernel registrations");
                    h.get_by_label("CPU and time");
                } else {
                    h.get_by_label("System load").click();
                    h.run();
                    assert_eq!(h.state().query, "System load");
                }
            }
        }
    }

    #[test]
    fn pressure_uses_one_labeled_scale_and_keeps_totals_out_of_the_averages() {
        let mut doc = retained_provenance_fixture();
        let path = "/proc/pressure/memory";
        doc.path = path.into();
        doc.facts = pressure(
            path,
            concat!(
                "some avg10=0.03 avg60=0.10 avg300=0.01 total=91050000\n",
                "full avg10=0.01 avg60=0.01 avg300=0.00 total=3000\n"
            ),
        )
        .unwrap();
        let mut h = overview::testing::panel(&doc, 786.);
        h.run();
        h.get_by_label("Bar scale  0–0.1%");
        h.get_by_label("Full scale").click();
        h.run();
        h.get_by_label("Bar scale  0–100%");
        h.get_by_label("00:01:31.050").click();
        h.run();
        assert_eq!(h.state().query, "Some · cumulative stall time");
    }

    #[test]
    fn report_readings_open_only_the_matching_fields_and_fit_a_narrow_inspector() {
        for (path, text, caption, query) in [
            (
                modules::PATH,
                "tiny 512 9 alpha,beta, Live 0x1111\nbig 1048576 2 - Loading 0x2222\n",
                "Inspect Largest module",
                "big · module",
            ),
            (
                registrations::DEVICES,
                "Character devices:\n1 mem\n5 tty\n\nBlock devices:\n1 ramdisk\n8 sd\n",
                "Major 1 · ramdisk",
                "Major 1 · ramdisk",
            ),
            (
                registrations::FILESYSTEMS,
                "nodev\tsysfs\n\text4\n",
                "Filesystem · sysfs",
                "Filesystem · sysfs",
            ),
            (
                processors::PATH,
                "processor: 0\nmodel name: Test 7\nphysical id: 0\ncore id: 5\nflags: aes sse4_2\n\nprocessor: 8\nphysical id: 0\ncore id: 5\nflags: aes\n\n",
                "Core 5",
                "Package 0 · core 5 · CPUs",
            ),
            (
                block::IO,
                "8 0 sda 2 3 10 1 5 2 30 4 3 12 17\n8 1 sda1 2 3 50 1 5 2 10 4 2 12 17\n",
                "Inspect Most read",
                "sda1 · 8:1",
            ),
            (
                block::PARTITIONS,
                "major minor #blocks name\n8 0 512 vol\n8 1 16 vol1\n",
                "Inspect Largest row",
                "vol · 8:0",
            ),
            (
                "/proc/meminfo",
                "MemAvailable: 1000 kB\nMemTotal: 2048 kB\nSwapFree: 0 kB\nSwapTotal: 0 kB\nDirty: 16 kB\n",
                "Inspect Dirty pages",
                "Dirty pages",
            ),
            (
                "/proc/loadavg",
                "3.01 2.52 0.24 7/500 312\n",
                "Inspect Runnable tasks",
                "Runnable tasks",
            ),
            (
                "/proc/pressure/io",
                "some avg10=1.22 avg60=1.00 avg300=0.50 total=300\nfull avg10=0.00 avg60=0.00 avg300=0.00 total=0\n",
                "Show fields",
                "procfs pressure",
            ),
            (
                "/proc/uptime",
                "11020.2 58471.21\n",
                "Inspect Idle time",
                "idle time",
            ),
        ] {
            let mut doc = retained_provenance_fixture();
            doc.path = path.into();
            doc.facts = decode(path, text).unwrap();
            doc.stamp_fact_generations();
            let history = overview::Comparison::start(&doc);
            assert!(doc.panoramic());
            for width in [286., 705., 745., 1100.] {
                let mut h = overview::testing::dashboard(
                    &doc,
                    egui::vec2(width, 1400.),
                    Some(&history),
                    Default::default(),
                );
                h.run();
                if path == modules::PATH {
                    let small_first = |h: &egui_kittest::Harness<'_, overview::Focus>| {
                        h.get_by_label("tiny").rect().top() < h.get_by_label("big").rect().top()
                    };
                    assert!(!small_first(&h));
                    h.get_by_label("Most references").click();
                    h.run();
                    assert!(small_first(&h));
                    if width >= 745. {
                        h.get_by_label("Users · 2").click();
                        h.run();
                        h.get_by_label("Used by");
                        h.get_by_label("beta");
                    }
                }
                if path == block::IO {
                    use egui::accesskit::Toggled;
                    let throughput = h.get_by_label("Throughput");
                    assert!(throughput.accesskit_node().is_disabled());
                    assert_eq!(throughput.accesskit_node().toggled(), Some(Toggled::False));
                    assert_eq!(
                        h.get_by_label("Counter totals").accesskit_node().toggled(),
                        Some(Toggled::True)
                    );
                    assert!(
                        h.get_by_label("sda1 · 8:1").rect().top()
                            < h.get_by_label("sda · 8:0").rect().top()
                    );
                    h.get_by_label("Busiest first").click();
                    h.run();
                    let a = h.get_by_label("sda · 8:0").rect();
                    let b = h.get_by_label("sda1 · 8:1").rect();
                    assert!(a.top() < b.top());
                    if width >= 745. {
                        assert!(b.top() - a.top() < 45., "wrapped disk row at {width}");
                    }
                }
                h.get_by_label_contains(caption).click();
                h.run();
                assert_eq!(h.state().query, query);
            }
        }
    }
}
