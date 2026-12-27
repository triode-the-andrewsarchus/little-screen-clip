//! Fixed procfs reports, decoded only by the disposable system helper.
//! No process payloads, sysctls, arbitrary filenames or cross-mount projections.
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
const REPORTS: &[(&str, &str)] = &[
    ("/proc/meminfo", "Memory and swap"),
    ("/proc/loadavg", "System load"),
    ("/proc/pressure/cpu", "CPU pressure"),
    ("/proc/pressure/memory", "Memory pressure"),
    ("/proc/pressure/io", "I/O pressure"),
];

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

fn named_report(path: &Path) -> Option<(&'static str, &'static str)> {
    REPORTS
        .iter()
        .copied()
        .find(|(name, _)| path == Path::new(name))
}

impl Document {
    #[cfg(any(test, feature = "ui"))]
    pub(super) fn report_summary(&self) -> String {
        if let Some(failure) = self.facts.iter().find(|f| !f.interface && f.incomplete()) {
            let status = if failure.retained {
                "Last values"
            } else {
                "Partial"
            };
            return format!("{} · {status} · {}", self.title, failure.outcome);
        }
        match self.path.to_str() {
            Some("/proc") => "Available memory, current load and 10-second pressure".into(),
            Some("/proc/pressure") => {
                "Time with at least one stalled task · 10-second average".into()
            }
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
        Some(match path {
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

pub(super) fn collect(document: &mut Document) -> bool {
    if document.kind != PROC {
        return false;
    }
    add_explorer(document);
    if document.interface_directory {
        return directory(document);
    }
    let Some((path, title)) = report(document) else {
        return false;
    };
    document.title = title.into();
    match read_report(&document.path, document.interface_context) {
        Ok(facts) => document.facts.extend(facts),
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
    for &(path, label) in REPORTS {
        if pressure && !path.starts_with("/proc/pressure/") {
            continue;
        }
        let link = Relation::new(label, path.into());
        let same_mount =
            link.context
                .zip(document.interface_context)
                .is_some_and(|(target, root)| {
                    target.kind == PROC && target.object.same_hierarchy_mount(root.object)
                });
        if !same_mount || link.directory {
            let mut missing = Fact::failure(label, path.into(), io::ErrorKind::NotFound.into());
            missing.error = Some("Report not exposed in this procfs mount".into());
            document.facts.push(missing);
            continue;
        }
        match read_report(&link.target, link.context) {
            Ok(facts) => document.facts.extend(index_fields(path, label, facts)),
            Err(error) => document
                .facts
                .push(Fact::failure(label, path.into(), error)),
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

fn read_report(target: &Path, captured: Option<ObjectContext>) -> io::Result<Vec<Fact>> {
    let (path, _) = named_report(target).ok_or(io::ErrorKind::Unsupported)?;
    let root = MountIdentity::directory(Path::new("/proc"))?;
    let pin = kernel_interface::pin(Path::new(path), false)?;
    let context = ObjectContext::pinned(&pin)?;
    if captured != Some(context) || !root.same_hierarchy_mount(context.object) {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Report mount or identity changed",
        ));
    }
    let mut text = String::new();
    let count = collector::open_kernel_attribute(&pin, Filesystem::Proc)?
        .take(MAX_BYTES)
        .read_to_string(&mut text)?;
    if count as u64 == MAX_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "Report reached the 16 KiB limit",
        ));
    }
    decode(path, &text)
}

fn decode(path: &str, text: &str) -> io::Result<Vec<Fact>> {
    match path {
        "/proc/meminfo" => Ok(memory(text)),
        "/proc/loadavg" => load(text),
        "/proc/pressure/cpu" | "/proc/pressure/memory" | "/proc/pressure/io" => {
            pressure(path, text)
        }
        _ => Err(io::ErrorKind::Unsupported.into()),
    }
}

fn memory(text: &str) -> Vec<Fact> {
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
            let mut values = fields
                .split_whitespace()
                .filter_map(|f| f.strip_prefix(key));
            let read = match (values.next(), values.next()) {
                (Some(raw), None) => Ok(raw.to_string()),
                _ => Err(invalid()),
            };
            facts.push(Fact::attribute(
                &format!("{label} · {window}"),
                path.into(),
                "procfs pressure",
                read,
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
    }
    Ok(facts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::{model::Outcome, worker};

    #[test]
    fn only_named_reports_on_the_proc_mount_can_be_opened() {
        let mut doc = worker::interface(Path::new("/proc/uptime")).unwrap();
        for path in [
            "/proc/uptime",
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
        doc.path = "/proc/modules".into();
        doc.interface_context = None;
        assert!(!collect(&mut doc));
        assert!(doc.relations.is_empty());
    }

    #[test]
    fn directory_summaries_keep_selected_windows_sources_and_failures() {
        let sample = "some avg10=2.10 avg60=3.40 avg300=4.80 total=23\nfull avg10=0 avg60=0 avg300=0 total=0\n";
        let (path, label) = REPORTS[4];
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
        assert_eq!(cpu.len(), 3);
        assert_eq!(cpu[0].value.as_deref(), Some("1.22%"));
        let data = decode("/proc/pressure/io", &sample.replace("1.22", "101.0")).unwrap();
        assert_eq!(data[0].outcome, Outcome::Malformed);
        assert_eq!(data[3].value.as_deref(), Some("0.00%"));
        assert!(decode("/proc/pressure/cpu", &sample.repeat(2)).is_err());
    }
}
