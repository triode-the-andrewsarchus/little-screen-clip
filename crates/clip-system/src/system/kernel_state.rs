//! Passive tracing configuration and limited security state, never trace/policy data.
use super::{
    Document,
    attributes::{self, Format, Rule},
    buses::{self, Topology},
    collector::Reads,
    model::Fact,
};
use little_clip_core::kernel_interface::{Filesystem, Kind};
use std::path::Path;

const TRACE: &[(&str, &str, Format)] = &[
    ("current_tracer", "Configured tracer", Format::Text),
    ("available_tracers", "Available tracers", Format::Text),
    (
        "tracing_on",
        "Ring-buffer recording",
        Format::Boolean("Enabled", "Disabled"),
    ),
    ("trace_clock", "Selected trace clock", Format::Selection),
    (
        "buffer_size_kb",
        "Per-CPU buffer size (kernel kB)",
        Format::Text,
    ),
    (
        "buffer_total_size_kb",
        "Total buffer size (kernel kB)",
        Format::Text,
    ),
];
const SECURITY: &[(&str, &str, Format)] = &[
    ("lsm", "Kernel-reported security modules", Format::Text),
    ("lockdown", "Kernel lockdown selection", Format::Selection),
];

const FUSE: &[(&str, &str, Format)] = &[
    (
        "waiting",
        "Outstanding userspace requests",
        Format::Unsigned,
    ),
    (
        "max_background",
        "Background request limit",
        Format::Unsigned,
    ),
    (
        "congestion_threshold",
        "Congestion threshold",
        Format::Unsigned,
    ),
];
fn fuse_connection(root: &Path, reference: &Path) -> Option<u64> {
    let id = root
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.parse::<u64>().ok());
    if id.is_some()
        && root.parent().is_some_and(|parent| {
            little_clip_core::kernel_interface::classify(parent).ok()
                == Some(Kind::Kernel {
                    filesystem: Filesystem::FuseControl,
                })
        })
    {
        return id;
    }
    // A bind-mounted connection can have an arbitrary name. Resolve by metadata,
    // never by consuming a connection file or probing its filesystem daemon.
    std::fs::read_dir(reference)
        .ok()?
        .take(128)
        .filter_map(Result::ok)
        .find_map(|entry| {
            let id = entry.file_name().to_str()?.parse::<u64>().ok()?;
            super::boot_firmware::same_object(root, &entry.path()).then_some(id)
        })
}

pub(super) fn approved(path: &Path, filesystem: Filesystem) -> bool {
    let fields = match filesystem {
        Filesystem::Trace => TRACE,
        Filesystem::Security => SECURITY,
        Filesystem::FuseControl => FUSE,
        _ => return false,
    };
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| fields.iter().any(|(field, _, _)| *field == name))
}
fn trace_configuration(root: &Path) -> bool {
    ["/sys/kernel/tracing", "/sys/kernel/debug/tracing"]
        .iter()
        .any(|reference| super::boot_firmware::same_object(root, Path::new(reference)))
        || ["current_tracer", "tracing_on"].iter().all(|name| {
            std::fs::symlink_metadata(root.join(name)).is_ok_and(|metadata| metadata.is_file())
        })
}
pub(super) fn collect(
    document: &mut Document,
    root: &Path,
    checkpoint: &mut dyn FnMut(&Document),
) -> bool {
    collect_at(
        document,
        root,
        Path::new("/sys/kernel/security"),
        Path::new("/sys/fs/fuse/connections"),
        &mut Reads::new(),
        checkpoint,
    )
}
fn collect_at(
    document: &mut Document,
    root: &Path,
    security_root: &Path,
    fuse_root: &Path,
    reads: &mut Reads,
    checkpoint: &mut dyn FnMut(&Document),
) -> bool {
    let Kind::Kernel { filesystem } = document.kind else {
        return false;
    };
    let (title, description, fields) = match filesystem {
        Filesystem::Trace => (
            "Tracing facilities",
            "Tracing can still have overhead with recording disabled. Live traces, snapshots and raw buffers stay unread.",
            if trace_configuration(root) {
                TRACE
            } else {
                &[][..]
            },
        ),
        Filesystem::Security => (
            "Security subsystem state",
            "These kernel settings cannot establish the complete security posture. Policies, keys, labels, measurements and logs stay unread.",
            if super::boot_firmware::same_object(root, security_root) {
                SECURITY
            } else {
                &[][..]
            },
        ),
        Filesystem::FuseControl => (
            "FUSE control connections",
            "Connection IDs can change. A single request count cannot establish that a daemon has stalled. Settings are read-only here and the abort control stays unopened.",
            if let Some(id) = fuse_connection(root, fuse_root) {
                document.facts.push(Fact::text(
                    "Connection identifier",
                    id.to_string(),
                    root.into(),
                ));
                FUSE
            } else {
                &[][..]
            },
        ),
        Filesystem::Debug => (
            "Debug interfaces",
            "Reading a driver callback can have side effects. The preview checks names and metadata only. Debug payloads and controls stay unopened.",
            &[][..],
        ),
        Filesystem::Config => (
            "Kernel configuration objects",
            "Writes and directory changes can configure live kernel objects. This preview reads no attribute payloads and creates no objects.",
            &[][..],
        ),
        Filesystem::Bpf => (
            "Pinned BPF objects",
            "Names refer to pinned kernel objects. This preview does not acquire object handles, query maps or programs, or unpin objects.",
            &[][..],
        ),
        Filesystem::Pstore => (
            "Persistent kernel records",
            "Crash records can contain sensitive data. This preview reads no record payloads and removes nothing.",
            &[][..],
        ),
        Filesystem::ResourceControl => (
            "Resource-control interfaces",
            "Resctrl exposes resource-allocation and monitoring groups. This preview does not read monitoring counters, assign tasks, change allocations, or create/remove groups.",
            &[][..],
        ),
        Filesystem::Binder => (
            "Binder device interfaces",
            "Binderfs exposes binder devices and control interfaces. This preview opens no binder endpoint for I/O and creates/removes no devices.",
            &[][..],
        ),
        _ => return false,
    };
    document.title = title.into();
    document.facts.push(Fact::text(
        "Passive inspection policy",
        description,
        root.into(),
    ));
    checkpoint(document);
    let requested = document.requested_attribute();
    for (name, label, format) in fields.iter().filter(|(name, _, _)| {
        requested
            .as_deref()
            .is_none_or(|requested| requested == *name)
    }) {
        let rule = Rule::new(name, label, *format);
        document.facts.push(observe(reads, root, filesystem, &rule));
        checkpoint(document);
    }
    if requested
        .as_deref()
        .is_some_and(|requested| !fields.iter().any(|(name, _, _)| requested == *name))
    {
        document.facts.push(Fact::text(
            "Content policy",
            "Unsupported kernel interface; payload not read",
            document.path.clone(),
        ));
    }
    if document.interface_directory {
        inventory(document, root, title);
    }
    document
        .facts
        .sort_by_key(|fact| (fact.interface, fact.label == "Passive inspection policy"));
    checkpoint(document);
    true
}
fn observe(reads: &mut Reads, root: &Path, filesystem: Filesystem, rule: &Rule) -> Fact {
    let source = root.join(&rule.name);
    Fact::attribute(
        &rule.label,
        source.clone(),
        format!("documented {filesystem} attribute"),
        reads.kernel_state(&source, filesystem),
        |raw| attributes::parse(rule, raw),
    )
}

/// Only entry types are counted. Non-directory names and targets are not
/// retained, and the sample shares the existing 128-entry traversal.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct EntryTypes {
    pub directories: u16,
    pub files: u16,
    pub links: u16,
    pub other: u16,
    pub unknown: u16,
}

impl EntryTypes {
    fn record(&mut self, entry: &std::fs::DirEntry) -> bool {
        let count = match entry.file_type() {
            Ok(kind) if kind.is_dir() => {
                self.directories += 1;
                return true;
            }
            Ok(kind) if kind.is_file() => &mut self.files,
            Ok(kind) if kind.is_symlink() => &mut self.links,
            Ok(_) => &mut self.other,
            Err(_) => &mut self.unknown,
        };
        *count += 1;
        false
    }
}

fn inventory(document: &mut Document, root: &Path, title: &str) {
    let mut topology = Topology::new(title, buses::attribute_summary(document, root));
    buses::add(&mut topology, document, root.into(), title.into(), None);
    match std::fs::read_dir(root) {
        Ok(entries) => {
            let mut counts = EntryTypes::default();
            let (children, coverage) = buses::select_children(entries, |e| counts.record(e), 16);
            topology.coverage = coverage;
            topology.entry_types = Some(counts);
            for child in children {
                buses::add_descendant(&mut topology, document, child, 0);
            }
        }
        Err(error) => {
            topology.inventory_failure(document, "Interface directory inventory", root, error)
        }
    }
    if let Some(counts) = &topology.entry_types {
        document.facts.push(Fact::text(
            "Inventory coverage",
            format!(
                "One level, up to 128 entries · {} directories, {} regular files, {} symbolic links, {} other, {} unknown types. {} of up to 16 directory links shown.",
                counts.directories, counts.files, counts.links, counts.other, counts.unknown,
                topology.nodes.len().saturating_sub(1)
            ),
            root.into(),
        ));
    }
    document.topology = Some(topology);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::model::Outcome;
    use std::{io, path::PathBuf};
    fn fixture(
        filesystem: Filesystem,
        values: &[(&str, &str)],
    ) -> (tempfile::TempDir, PathBuf, Reads, Document) {
        let (temp, root, reads, mut document) =
            super::super::collector::registered_fixture("fixture", "interfaces", values);
        document.kind = Kind::Kernel { filesystem };
        document.path = root.clone();
        document.interface_directory = true;
        (temp, root, reads, document)
    }
    fn assert_metadata_only(
        document: &mut Document,
        root: &Path,
        security: &Path,
        reads: &mut Reads,
    ) {
        let attempts = reads.attempts().count();
        collect_at(
            document,
            root,
            security,
            Path::new("/sys/fs/fuse/connections"),
            reads,
            &mut |_| {},
        );
        assert_eq!(reads.attempts().count(), attempts);
    }

    #[test]
    fn fuse_limits_and_waiting_are_snapshots_and_abort_is_never_read() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("91");
        std::fs::create_dir(&root).unwrap();
        let values = [
            ("waiting", "3"),
            ("max_background", "12"),
            ("congestion_threshold", "9"),
            ("abort", "secret"),
        ];
        let mut reads = Reads::fixture(
            values
                .into_iter()
                .map(|(name, value)| (root.join(name), value.as_bytes().to_vec()))
                .collect(),
        );
        let mut document = super::super::worker::interface(Path::new("/proc/uptime")).unwrap();
        document.kind = Kind::Kernel {
            filesystem: Filesystem::FuseControl,
        };
        document.path = root.clone();
        document.interface_directory = true;
        assert!(collect_at(
            &mut document,
            &root,
            temp.path(),
            temp.path(),
            &mut reads,
            &mut |_| {}
        ));
        assert_eq!(document.observed_raw("Connection identifier"), Some("91"));
        assert_eq!(
            document.observed_raw("Outstanding userspace requests"),
            Some("3")
        );
        assert_eq!(
            document.observed_raw("Background request limit"),
            Some("12")
        );
        assert_eq!(reads.attempts().count(), 3);
        assert!(!reads.attempts().any(|path| path.ends_with("abort")));
        document.path = root.join("abort");
        document.interface_directory = false;
        collect_at(
            &mut document,
            &root,
            temp.path(),
            temp.path(),
            &mut reads,
            &mut |_| {},
        );
        assert_eq!(reads.attempts().count(), 3);
        assert!(
            document
                .facts
                .iter()
                .any(|fact| fact.label == "Content policy")
        );
    }

    #[test]
    fn fuse_connection_aliases_resolve_by_object_and_unverified_names_do_not_authorize_callbacks() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("17");
        std::fs::create_dir(&root).unwrap();
        let alias = temp.path().join("connection-alias");
        std::os::unix::fs::symlink(&root, &alias).unwrap();
        assert_eq!(fuse_connection(&alias, temp.path()), Some(17));
        let unrelated = temp.path().join("unrelated");
        std::fs::create_dir(&unrelated).unwrap();
        assert_eq!(fuse_connection(&unrelated, temp.path()), None);
        assert!(!approved(&root.join("abort"), Filesystem::FuseControl));
        assert!(!approved(&root.join("unknown"), Filesystem::FuseControl));
    }

    #[test]
    fn tracing_configuration_never_opens_streams_or_snapshots() {
        let (_temp, root, mut reads, mut document) = fixture(
            Filesystem::Trace,
            &[
                ("current_tracer", "nop"),
                ("tracing_on", "0"),
                ("trace_clock", "local [global] counter"),
                ("buffer_size_kb", "0 (expanded: 1408)"),
                ("trace_pipe", "secret"),
                ("trace", "secret"),
                ("snapshot", "secret"),
            ],
        );
        assert!(collect_at(
            &mut document,
            &root,
            Path::new("/unused"),
            Path::new("/sys/fs/fuse/connections"),
            &mut reads,
            &mut |_| {}
        ));
        assert!(
            document
                .facts
                .iter()
                .any(|fact| fact.label == "Ring-buffer recording"
                    && fact.value.as_deref() == Some("Disabled"))
        );
        assert!(
            reads
                .attempts()
                .all(|path| approved(path, Filesystem::Trace))
        );
        for name in [
            "trace",
            "trace_pipe",
            "trace_pipe_raw",
            "snapshot",
            "set_ftrace_filter",
            "kprobe_events",
        ] {
            assert!(!approved(&root.join(name), Filesystem::Trace));
        }
    }
    #[test]
    fn trace_stream_selection_and_unknown_nested_configuration_stay_payload_free() {
        let (_temp, root, mut reads, mut document) =
            fixture(Filesystem::Trace, &[("trace_pipe", "secret")]);
        document.interface_directory = false;
        document.path = root.join("trace_pipe");
        assert_metadata_only(&mut document, &root, Path::new("/unused"), &mut reads);
        assert!(
            document.facts.iter().any(|fact| fact.value.as_deref()
                == Some("Unsupported kernel interface; payload not read"))
        );
    }
    #[test]
    fn security_state_requires_the_verified_root_and_does_not_describe_overall_posture() {
        let (temp, root, mut reads, mut document) = fixture(
            Filesystem::Security,
            &[
                ("lsm", "capability,landlock,lockdown"),
                ("lockdown", "[none] integrity confidentiality"),
                ("policy", "secret"),
            ],
        );
        collect_at(
            &mut document,
            &root,
            &root,
            Path::new("/sys/fs/fuse/connections"),
            &mut reads,
            &mut |_| {},
        );
        assert_eq!(reads.attempts().count(), 2);
        assert_eq!(document.facts[0].label, "Kernel-reported security modules");
        assert!(
            document
                .topology
                .as_ref()
                .unwrap()
                .summary
                .contains("Kernel-reported security modules")
        );
        assert!(
            !document
                .topology
                .as_ref()
                .unwrap()
                .summary
                .contains("complete security posture")
        );
        assert!(document.facts.iter().any(|fact| {
            fact.label == "Kernel lockdown selection"
                && fact
                    .value
                    .as_deref()
                    .is_some_and(|value| value.starts_with("none ·"))
        }));
        let nested = root.join("vendor");
        std::fs::create_dir(&nested).unwrap();
        std::fs::write(nested.join("lsm"), "secret").unwrap();
        let mut other = Reads::fixture(std::collections::BTreeMap::from([(
            nested.join("lsm"),
            b"secret".to_vec(),
        )]));
        document.path = nested.clone();
        document.facts.clear();
        collect_at(
            &mut document,
            &nested,
            &root,
            Path::new("/sys/fs/fuse/connections"),
            &mut other,
            &mut |_| {},
        );
        assert_eq!(other.attempts().count(), 0);
        drop(temp);
    }
    #[test]
    fn debug_payloads_are_not_read_and_directory_inventory_is_bounded() {
        let (_temp, root, mut reads, mut document) = fixture(
            Filesystem::Debug,
            &[("current_tracer", "secret"), ("tracing_on", "1")],
        );
        for index in 0..20 {
            std::fs::create_dir(root.join(format!("interface{index}"))).unwrap();
        }
        assert_metadata_only(&mut document, &root, Path::new("/unused"), &mut reads);
        assert_eq!(
            document.topology.as_ref().unwrap().coverage,
            Outcome::Truncated
        );
        let tree = document.topology.as_ref().unwrap();
        assert_eq!(tree.nodes.len(), 17);
        let counts = tree.entry_types.as_ref().unwrap();
        assert_eq!((counts.directories, counts.files, counts.links), (20, 2, 1));
        assert!(tree.nodes.iter().skip(1).all(|node| node.parent == Some(0)));
    }

    #[test]
    fn a_missing_listing_has_no_counts_and_a_large_one_is_a_bounded_sample() {
        let (_temp, root, _, mut doc) = fixture(Filesystem::Debug, &[]);
        let missing = root.join("missing");
        inventory(&mut doc, &missing, "Missing");
        assert!(doc.topology.as_ref().unwrap().entry_types.is_none());
        assert!(doc.observed_fact("Inventory coverage").is_none());
        for index in 0..155 {
            std::fs::write(root.join(format!("private{index}")), "not opened").unwrap();
        }
        inventory(&mut doc, &root, "Sample");
        let tree = doc.topology.as_ref().unwrap();
        let sample = tree.entry_types.as_ref().unwrap();
        assert_eq!(sample.files + sample.links, 128);
        assert_eq!(tree.coverage, Outcome::Truncated);
        assert_eq!(tree.nodes.len(), 1);
        assert!(!serde_json::to_string(&doc).unwrap().contains("private0"));
    }
    #[test]
    fn object_control_and_persistent_record_previews_are_payload_free() {
        for filesystem in [
            Filesystem::Config,
            Filesystem::Bpf,
            Filesystem::Pstore,
            Filesystem::ResourceControl,
            Filesystem::Binder,
        ] {
            let (_temp, root, mut reads, mut document) = fixture(
                filesystem,
                &[
                    ("lsm", "secret"),
                    ("current_tracer", "secret"),
                    ("tracing_on", "1"),
                ],
            );
            assert!(collect_at(
                &mut document,
                &root,
                &root,
                Path::new("/sys/fs/fuse/connections"),
                &mut reads,
                &mut |_| {}
            ));
            assert_eq!(reads.attempts().count(), 0);
            document.interface_directory = false;
            document.path = root.join("lsm");
            document.facts.clear();
            assert_metadata_only(&mut document, &root, &root, &mut reads);
            assert!(document.facts.iter().any(|fact| fact.value.as_deref()
                == Some("Unsupported kernel interface; payload not read")));
        }
    }
    #[test]
    fn configuration_reader_rejects_ordinary_files_even_with_matching_names() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("current_tracer");
        std::fs::write(&path, "nop").unwrap();
        assert_eq!(
            Reads::new()
                .kernel_state(&path, Filesystem::Trace)
                .unwrap_err()
                .kind(),
            io::ErrorKind::Unsupported
        );
    }
}
