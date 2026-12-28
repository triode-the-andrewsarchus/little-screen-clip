//! Fixed observations for the sandboxed guides. Decode sample values with
//! the same schemas as Files, without resolving paths or starting helpers.
use super::{
    Document, attributes,
    model::{Fact, now_ms},
    proc_reports, telemetry,
};
use little_clip_core::kernel_interface::{Filesystem, Kind, Namespace};
use std::path::Path;

fn sample(path: &str, kind: Kind, title: &str, facts: Vec<Fact>) -> Document {
    let mut doc = Document {
        path: path.into(),
        interface_directory: false,
        identity: vec![],
        namespace: Namespace {
            mount: None,
            pid: None,
            network: None,
            cgroup: None,
        },
        kernel_identity: None,
        interface_context: None,
        kernel_context: None,
        generation: 1,
        event_revision: 0,
        last_error: None,
        kind,
        title: title.into(),
        observed_ms: now_ms(),
        facts,
        relations: vec![],
        storage: None,
        topology: None,
        cpu: None,
        telemetry: None,
        numa: None,
    };
    doc.stamp_fact_generations();
    doc
}

pub fn null_device() -> Document {
    let path = "/dev/null";
    sample(
        path,
        Kind::Character { major: 1, minor: 3 },
        "Null device · character 1:3",
        vec![
            Fact::text(
                "Interface semantics",
                "Discard sink / EOF source",
                path.into(),
            ),
            Fact::text("Reads", "End of file", path.into()),
            Fact::text("Writes", "Discarded", path.into()),
        ],
    )
}

pub fn memory() -> Document {
    let fields = proc_reports::memory(
        "MemTotal: 16777216 kB\nMemAvailable: 9437184 kB\nMemFree: 2097152 kB\n\
        SwapTotal: 4194304 kB\nSwapFree: 3670016 kB\nCached: 7340032 kB\n\
        Buffers: 294912 kB\nShmem: 393216 kB\nAnonPages: 5505024 kB\n\
        Active: 6291456 kB\nInactive: 6553600 kB\nDirty: 6144 kB\n\
        Writeback: 0 kB\nSlab: 917504 kB\nSReclaimable: 655360 kB\n",
    );
    sample(
        "/proc/meminfo",
        Kind::Kernel {
            filesystem: Filesystem::Proc,
        },
        "Memory and swap",
        fields,
    )
}

pub fn sensors() -> Document {
    let path = "/sys/class/hwmon/hwmon0";
    let root = Path::new(path);
    let mut facts = vec![Fact::text("Driver", "example", root.join("name"))];
    for (name, value) in [
        ("temp1_label", "Processor"),
        ("temp1_input", "54500"),
        ("temp1_max", "85000"),
        ("temp1_crit", "96000"),
        ("temp2_label", "Board"),
        ("temp2_input", "36700"),
        ("temp2_max", "75000"),
        ("fan1_label", "Intake"),
        ("fan1_input", "1240"),
        ("fan1_min", "500"),
        ("fan1_max", "2400"),
        ("power1_label", "Package"),
        ("power1_input", "24750000"),
    ] {
        let rule = attributes::channel_rule(name).expect("known sample sensor");
        facts.push(Fact::attribute(
            &rule.label,
            root.join(name),
            "documented sysfs attribute",
            Ok(value.into()),
            |v| attributes::parse(&rule, v),
        ));
    }
    let mut doc = sample(
        path,
        Kind::Kernel {
            filesystem: Filesystem::Sysfs,
        },
        "Hardware sensors",
        facts,
    );
    doc.interface_directory = true;
    doc.telemetry = telemetry::assemble(&doc, telemetry::Kind::Hwmon, root);
    doc
}
