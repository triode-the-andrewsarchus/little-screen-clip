//! Identity-scoped sysfs directory summaries; bounded immediate metadata only.
use super::{
    Document, Relation,
    attributes::{Format, Rule},
    buses::{self, Topology},
    collector::Reads,
    model::{Fact, Outcome, Value},
};
use little_clip_core::kernel_interface::{self, Kind};
use std::path::{Path, PathBuf};

/// Counts immediate, directly registered children without reading their attributes.
pub(super) fn child_devices(document: &mut Document, root: &Path) {
    if !document.interface_directory
        || document.kind
            != (Kind::Kernel {
                filesystem: kernel_interface::Filesystem::Sysfs,
            })
    {
        return;
    }
    let inventory = super::identity::MountIdentity::directory(root).and_then(|mount| {
        std::fs::read_dir(root).map(|entries| {
            let (paths, coverage) = buses::select_children(entries, |_| true, 128);
            (mount, paths, coverage)
        })
    });
    let (mount, paths, mut coverage) = match inventory {
        Ok(inventory) => inventory,
        Err(error) => {
            document
                .facts
                .push(Fact::failure("Child device inventory", root.into(), error));
            return;
        }
    };
    let mut groups = std::collections::BTreeMap::<String, usize>::new();
    let mut retained = 0;
    for path in paths {
        match child_registration(mount, &path) {
            Ok(Some(subsystem)) => {
                *groups.entry(subsystem).or_default() += 1;
                if retained < 16 {
                    document.relations.push(Relation::new("Child device", path));
                    retained += 1;
                }
            }
            Ok(None) => {}
            Err(error) => {
                if coverage != Outcome::Truncated {
                    coverage = Outcome::Unsupported;
                }
                document
                    .facts
                    .push(Fact::failure("Child registration", path, error));
            }
        }
    }
    let total: usize = groups.values().sum();
    let types = groups
        .iter()
        .map(|(name, count)| format!("{name}: {count}"))
        .collect::<Vec<_>>()
        .join(" · ");
    let mut fact = Fact::text(
        "Child device inventory",
        format!(
            "{total} directly registered children{}\n{retained} links · up to 128 entries checked. This non-atomic registration snapshot can include virtual devices.",
            if types.is_empty() {
                String::new()
            } else {
                format!(" · {types}")
            }
        ),
        root.into(),
    );
    fact.semantic = Some(Value::Integer(total as i128));
    fact.outcome = coverage;
    document.facts.push(fact);
}

fn child_registration(
    mount: super::identity::MountIdentity,
    path: &Path,
) -> std::io::Result<Option<String>> {
    // Alias directories and attribute groups must not acquire a parent's registration.
    if !std::fs::symlink_metadata(path)?.is_dir() {
        return Ok(None);
    }
    let subsystem = match path.join("subsystem").canonicalize() {
        Ok(subsystem) => subsystem,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    if !mount.same_hierarchy_mount(super::identity::MountIdentity::directory(path)?)
        || !mount.same_hierarchy_mount(super::identity::MountIdentity::directory(&subsystem)?)
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "Child registration crosses the observed hierarchy mount",
        ));
    }
    Ok(subsystem
        .file_name()
        .map(|name| name.to_string_lossy().into_owned()))
}

#[derive(Clone, Copy, PartialEq)]
enum Role {
    Index,
    Plain,
    Buses,
    Bus,
    Members,
    Classes,
    Power,
    Mapping(bool),
}
const ROOTS: &[(&str, &str, &str, Role)] = &[
    (
        "",
        "Kernel objects and subsystems",
        "Start with class to find devices by function, bus to see driver registrations, or devices to trace the hardware hierarchy. Several paths can refer to the same object.",
        Role::Index,
    ),
    (
        "devices",
        "Device hierarchy",
        "Kernel-exposed physical and virtual device hierarchy; directories are not a count of physical devices",
        Role::Plain,
    ),
    (
        "bus",
        "Bus registration inventory",
        "Available kernel bus types, registered device names and driver directories",
        Role::Buses,
    ),
    (
        "class",
        "Functional device classes",
        "Kernel device classes such as DRM, network, sound, thermal and hardware monitoring",
        Role::Classes,
    ),
    (
        "block",
        "Block-device inventory",
        "Kernel block-device objects; inspect individual objects for geometry and mount relationships",
        Role::Plain,
    ),
    (
        "dev",
        "Device-number lookup",
        "Character and block major/minor lookup directories; names link to their kernel objects",
        Role::Plain,
    ),
    (
        "dev/char",
        "Character device-number mappings",
        "Observed major/minor mappings and verified access-node references",
        Role::Mapping(false),
    ),
    (
        "dev/block",
        "Block device-number mappings",
        "Observed major/minor mappings and verified access-node references",
        Role::Mapping(true),
    ),
    (
        "module",
        "Kernel module inventory",
        "Exposed loaded or built-in module objects; directories alone do not distinguish those states",
        Role::Plain,
    ),
    (
        "fs",
        "Filesystem kernel interfaces",
        "Filesystem interfaces, including cgroups when mounted; this is not a complete mounted-filesystem inventory",
        Role::Plain,
    ),
    (
        "kernel",
        "Kernel subsystems and state",
        "Kernel subsystem interfaces and supported global state; unknown payloads remain unread",
        Role::Plain,
    ),
    (
        "power",
        "System sleep configuration",
        "Supported and configured sleep modes, not a promise that the next transition will succeed",
        Role::Power,
    ),
];
const POWER: &[(&str, &str, Format)] = &[
    ("state", "Supported system sleep states", Format::Text),
    ("mem_sleep", "Configured suspend mode", Format::Selection),
    ("disk", "Configured hibernation method", Format::Selection),
];

// Check the entry type and mount on the same no-follow handle. A class or
// bus alias must not accidentally qualify for its target's directory view.
fn direct_member(mount: super::identity::MountIdentity, path: &Path) -> std::io::Result<bool> {
    let member = kernel_interface::pin(path, false)?;
    Ok(member.metadata()?.is_dir()
        && mount.same_hierarchy_mount(super::identity::MountIdentity::pinned(&member)?))
}

/// A deeper inventory is for a direct bus, class or device list only. In
/// particular a member, driver or class alias still belongs to its own schema.
fn branch(root: &Path, sysfs: &Path) -> Option<(&'static str, &'static str, Role)> {
    use super::boot_firmware::same_object;
    use super::identity::MountIdentity;
    let parent = root.parent()?;
    let (anchor, title, purpose, role) = if same_object(parent, &sysfs.join("class")) {
        (
            parent,
            "Class members",
            "Names registered in this class. Open a member to inspect its kernel object.",
            Role::Members,
        )
    } else if same_object(parent, &sysfs.join("bus")) {
        (
            parent,
            "Bus registrations",
            "Explore this bus by registered device name or driver directory.",
            Role::Bus,
        )
    } else {
        let buses = parent.parent()?;
        if !same_object(buses, &sysfs.join("bus")) {
            return None;
        }
        match root.file_name()?.to_str()? {
            "devices" => (
                buses,
                "Registered devices",
                "Names registered on this bus. Several names can resolve to one object.",
                Role::Members,
            ),
            "drivers" => (
                buses,
                "Registered drivers",
                "Select a driver to see its module and verified device bindings.",
                Role::Plain,
            ),
            _ => return None,
        }
    };
    let mount = MountIdentity::directory(anchor).ok()?;
    for path in [root, parent].into_iter().filter(|path| *path != anchor) {
        if !direct_member(mount, path).ok()? {
            return None;
        }
    }
    Some((title, purpose, role))
}

pub(super) fn collect(
    document: &mut Document,
    root: &Path,
    reads: &mut Reads,
    checkpoint: &mut dyn FnMut(&Document),
) -> bool {
    collect_at(document, root, Path::new("/sys"), reads, checkpoint)
}
fn collect_at(
    document: &mut Document,
    root: &Path,
    sysfs: &Path,
    reads: &mut Reads,
    checkpoint: &mut dyn FnMut(&Document),
) -> bool {
    let Some((title, description, role)) = ROOTS
        .iter()
        .find(|(name, _, _, _)| super::boot_firmware::same_object(root, &sysfs.join(name)))
        .map(|&(_, title, description, role)| (title, description, role))
        .or_else(|| {
            document
                .interface_directory
                .then(|| branch(root, sysfs))
                .flatten()
        })
    else {
        return false;
    };
    let requested = document.requested_attribute();
    if requested.is_some() && role != Role::Power {
        return false;
    }
    if requested
        .as_deref()
        .is_some_and(|name| !POWER.iter().any(|(field, _, _)| name == *field))
    {
        return false;
    }
    document.title = title.into();
    document
        .facts
        .push(Fact::text("Directory purpose", description, root.into()));
    checkpoint(document);
    if role == Role::Power {
        for (name, label, format) in POWER
            .iter()
            .filter(|(name, _, _)| requested.as_deref().is_none_or(|request| request == *name))
        {
            document
                .facts
                .push(reads.fact(root, &Rule::new(name, label, *format)));
            checkpoint(document);
        }
    }
    if document.interface_directory {
        inventory(document, root, title, role, checkpoint);
    }
    document
        .facts
        .sort_by_key(|fact| (fact.interface, fact.label == "Directory purpose"));
    checkpoint(document);
    true
}
fn children(root: &Path, maximum: usize) -> std::io::Result<(Vec<PathBuf>, Outcome)> {
    Ok(buses::select_children(
        std::fs::read_dir(root)?,
        |entry| {
            entry
                .file_type()
                .is_ok_and(|kind| kind.is_dir() || kind.is_symlink())
        },
        maximum,
    ))
}
fn inventory(
    document: &mut Document,
    root: &Path,
    title: &str,
    role: Role,
    checkpoint: &mut dyn FnMut(&Document),
) {
    let mut topology = Topology::new(title, title.into());
    buses::add(&mut topology, document, root.into(), title.into(), None);
    let mut observed = None;
    match children(root, 128) {
        Ok((mut paths, mut coverage)) => {
            observed = Some(paths.len());
            let priority: &[&str] = match role {
                Role::Index => &["class", "bus", "devices", "block", "fs", "module", "power"],
                Role::Classes => &["drm", "net", "sound", "thermal", "hwmon", "power_supply"],
                Role::Buses => &["usb", "pci", "platform", "i2c", "spi", "nvme"],
                Role::Bus => &["devices", "drivers"],
                _ => &[],
            };
            paths.sort_by_key(|path| {
                (
                    priority
                        .iter()
                        .position(|name| path.file_name().is_some_and(|leaf| leaf == *name))
                        .unwrap_or(usize::MAX),
                    path.clone(),
                )
            });
            if paths.len() > 16 {
                paths.truncate(16);
                coverage = Outcome::Truncated;
            }
            topology.coverage = coverage;
            for path in paths {
                register(document, &mut topology, role, root, path);
                checkpoint(document);
            }
        }
        Err(error) => {
            topology.coverage = Outcome::Unsupported;
            document
                .facts
                .push(Fact::failure("Directory inventory", root.into(), error));
        }
    }
    let retained = topology.nodes.len().saturating_sub(1);
    let mut fact = Fact::text(
        "Inventory coverage",
        format!(
            "{retained} immediate entries retained; {} coverage; at most 128 entries scanned and 16 retained. Counts describe observed registration names, not physical devices; no recursive traversal",
            topology.coverage
        ),
        root.into(),
    );
    fact.semantic = observed.map(|n| Value::Integer(n as i128));
    fact.outcome = topology.coverage.clone();
    document.facts.push(fact);
    topology.summary = format!("{title} · {retained} entries shown");
    if role == Role::Power {
        topology.summary = buses::attribute_summary(document, root);
    }
    document.topology = Some(topology);
}

fn register(doc: &mut Document, tree: &mut Topology, role: Role, root: &Path, path: PathBuf) {
    let caption = match role {
        Role::Index => ROOTS
            .iter()
            .find(|(key, ..)| path == root.join(key))
            .map(|(_, name, ..)| (*name).to_string()),
        Role::Members => buses::driver(&path).map(|name| format!("Driver · {name}")),
        _ => None,
    };
    if let Some(caption) = caption {
        buses::add(tree, doc, path.clone(), caption, Some(0));
    } else {
        buses::add_descendant(tree, doc, path.clone(), 0);
    }
    match role {
        Role::Buses => {
            count(doc, &path, &path.join("devices"), "Registered device names");
            count(doc, &path, &path.join("drivers"), "Driver directories");
        }
        Role::Bus => match path.file_name().and_then(|name| name.to_str()) {
            Some("devices") => count(doc, root, &path, "Registered device names"),
            Some("drivers") => count(doc, root, &path, "Driver directories"),
            _ => {}
        },
        Role::Classes => count(doc, &path, &path, "Class member names"),
        Role::Mapping(block) => access_node(doc, &path, block),
        _ => {}
    }
}
fn count(document: &mut Document, context: &Path, root: &Path, label: &str) {
    let context = context.file_name().unwrap_or_default().to_string_lossy();
    let label = format!("{context} · {label}");
    let mut fact = match children(root, 128) {
        Ok((paths, coverage)) => {
            let count = paths.len();
            let unit = if count == 1 { "name" } else { "names" };
            let mut fact = Fact::text(label, format!("{count} observed {unit}"), root.into());
            fact.semantic = Some(Value::Integer(count as i128));
            fact.outcome = coverage;
            fact
        }
        Err(error) => Fact::failure(label, root.into(), error),
    };
    fact.origin = "sysfs registration count".into();
    document.facts.push(fact);
}
fn access_node(document: &mut Document, path: &Path, block: bool) {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return;
    };
    let Some((major, minor)) = name
        .split_once(':')
        .and_then(|(major, minor)| Some((major.parse::<u32>().ok()?, minor.parse::<u32>().ok()?)))
    else {
        return;
    };
    let Ok(canonical) = path.canonicalize() else {
        return;
    };
    let Ok(device) = udev::Device::from_syspath(&canonical) else {
        return;
    };
    let Some(node) = device.devnode() else { return };
    let expected = if block {
        Kind::Block { major, minor }
    } else {
        Kind::Character { major, minor }
    };
    if kernel_interface::classify(node).ok() == Some(expected) {
        document.relations.push(Relation::new(
            format!("Verified access node {name}"),
            node.into(),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use little_clip_core::kernel_interface::Filesystem;

    #[test]
    fn generic_children_require_direct_registration_and_exclude_aliases_and_attribute_groups() {
        use std::os::unix::fs::symlink;
        let (temp, root, reads, mut document) = fixture("devices", &[]);
        for (name, subsystem) in [("tty0", "tty"), ("tty1", "tty"), ("input0", "input")] {
            let target = temp.path().join("class").join(subsystem);
            std::fs::create_dir_all(&target).unwrap();
            let child = root.join(name);
            std::fs::create_dir(&child).unwrap();
            symlink(target, child.join("subsystem")).unwrap();
            std::fs::write(child.join("payload"), b"must not be read").unwrap();
        }
        std::fs::create_dir(root.join("power")).unwrap();
        std::fs::create_dir(root.join("power/nested-device")).unwrap();
        symlink(
            temp.path().join("class/tty"),
            root.join("power/nested-device/subsystem"),
        )
        .unwrap();
        symlink(root.join("tty0"), root.join("alias")).unwrap();
        child_devices(&mut document, &root);
        let inventory = document
            .facts
            .iter()
            .find(|fact| fact.label == "Child device inventory")
            .unwrap();
        assert_eq!(inventory.outcome, Outcome::Observed);
        let value = inventory.value.as_ref().unwrap();
        assert!(value.contains("3 directly registered children"));
        assert!(value.contains("input: 1 · tty: 2"));
        assert_eq!(
            document
                .relations
                .iter()
                .filter(|relation| relation.label == "Child device")
                .count(),
            3
        );
        assert_eq!(reads.attempts().count(), 0);
    }

    #[test]
    fn generic_child_inventory_discloses_caps_and_failures_and_rejects_other_contexts() {
        use std::os::unix::fs::symlink;
        let (temp, root, _, mut document) = fixture("devices", &[]);
        let class = temp.path().join("class/fixture");
        for index in 0..140 {
            let child = root.join(format!("child{index:03}"));
            std::fs::create_dir(&child).unwrap();
            symlink(&class, child.join("subsystem")).unwrap();
        }
        child_devices(&mut document, &root);
        let inventory = document
            .facts
            .iter()
            .find(|fact| fact.label == "Child device inventory")
            .unwrap();
        assert_eq!(inventory.outcome, Outcome::Truncated);
        assert_eq!(
            document
                .relations
                .iter()
                .filter(|relation| relation.label == "Child device")
                .count(),
            16
        );
        document.facts.clear();
        child_devices(&mut document, &root.join("missing"));
        assert_eq!(document.facts[0].outcome, Outcome::Missing);
        document.facts.clear();
        let errors = temp.path().join("errors");
        std::fs::create_dir(&errors).unwrap();
        let broken = errors.join("broken");
        std::fs::create_dir(&broken).unwrap();
        symlink("subsystem", broken.join("subsystem")).unwrap();
        assert!(
            child_registration(
                super::super::identity::MountIdentity::directory(&root).unwrap(),
                &broken
            )
            .is_err()
        );
        child_devices(&mut document, &errors);
        assert!(
            document
                .facts
                .iter()
                .any(|fact| fact.label == "Child registration" && fact.error.is_some())
        );
        assert!(
            document
                .facts
                .iter()
                .any(|fact| fact.label == "Child device inventory"
                    && fact.outcome == Outcome::Unsupported)
        );
        document.facts.clear();
        document.kind = Kind::Kernel {
            filesystem: Filesystem::DeviceNodes,
        };
        child_devices(&mut document, &root);
        assert!(document.facts.is_empty());
    }
    fn fixture(
        name: &str,
        values: &[(&str, &str)],
    ) -> (tempfile::TempDir, PathBuf, Reads, Document) {
        let (temp, root, reads, mut document) = super::super::collector::registered_fixture(
            "fixture",
            &format!("registration-{}", name.replace('/', "-")),
            values,
        );
        let reference = temp.path().join("sysfs").join(name);
        std::fs::create_dir_all(reference.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&root, reference).unwrap();
        document.kind = Kind::Kernel {
            filesystem: Filesystem::Sysfs,
        };
        document.path = root.clone();
        document.interface_directory = true;
        (temp, root, reads, document)
    }
    #[test]
    fn names_alone_do_not_admit_root_schemas_and_large_inventories_are_disclosed() {
        let (temp, root, mut reads, mut document) = fixture("class", &[]);
        for index in 0..160 {
            std::fs::create_dir(root.join(format!("class{index:03}"))).unwrap();
        }
        assert!(!collect_at(
            &mut document,
            &root,
            Path::new("/unrelated"),
            &mut reads,
            &mut |_| {}
        ));
        assert!(collect_at(
            &mut document,
            &root,
            &temp.path().join("sysfs"),
            &mut reads,
            &mut |_| {}
        ));
        assert_eq!(
            document.topology.as_ref().unwrap().coverage,
            Outcome::Truncated
        );
        assert_eq!(document.topology.as_ref().unwrap().nodes.len(), 17);
        assert_eq!(reads.attempts().count(), 0);
    }
    #[test]
    fn bus_counts_are_bounded_registered_names_and_not_device_reads() {
        use std::os::unix::fs::symlink;
        let (temp, root, mut reads, mut document) = fixture("bus", &[]);
        let bus = root.join("usb");
        std::fs::create_dir_all(bus.join("devices")).unwrap();
        std::fs::create_dir(bus.join("drivers")).unwrap();
        symlink("/missing", bus.join("devices/registered")).unwrap();
        std::fs::create_dir(bus.join("drivers/driver")).unwrap();
        collect_at(
            &mut document,
            &root,
            &temp.path().join("sysfs"),
            &mut reads,
            &mut |_| {},
        );
        assert!(document.facts.iter().any(|fact| {
            fact.label == "usb · Registered device names"
                && fact.semantic == Some(Value::Integer(1))
                && fact.value.as_deref() == Some("1 observed name")
        }));
        assert_eq!(reads.attempts().count(), 0);
    }

    #[test]
    fn registration_drill_down_stays_with_direct_class_and_bus_directories() {
        use std::os::unix::fs::symlink;
        let (temp, root, mut reads, mut doc) = fixture("bus", &[]);
        let sysfs = temp.path().join("sysfs");
        let bus = root.join("usb");
        let driver = bus.join("drivers/example");
        let devices = bus.join("devices");
        let class = sysfs.join("class/net");
        let target = sysfs.join("devices/device0");
        for path in [&driver, &devices, &class, &target] {
            std::fs::create_dir_all(path).unwrap();
        }
        symlink(&driver, target.join("driver")).unwrap();
        symlink(&target, devices.join("01")).unwrap();
        symlink(&target, class.join("adapter")).unwrap();
        symlink(&target, root.join("alias")).unwrap();
        assert!(branch(&root.join("alias"), &sysfs).is_none());
        let shortcut = root.join("shortcut");
        symlink(&bus, &shortcut).unwrap();
        assert!(branch(&shortcut.join("devices"), &sysfs).is_none());
        std::fs::remove_file(shortcut).unwrap();
        assert!(branch(&driver, &sysfs).is_none());
        assert!(branch(&class.join("adapter"), &sysfs).is_none());
        assert!(branch(&devices, &temp.path().join("unrelated")).is_none());

        for (path, title) in [
            (bus.clone(), "Bus registrations"),
            (devices, "Registered devices"),
            (bus.join("drivers"), "Registered drivers"),
            (class, "Class members"),
        ] {
            doc.path = path.clone();
            doc.facts.clear();
            doc.relations.clear();
            doc.topology = None;
            assert!(collect_at(&mut doc, &path, &sysfs, &mut reads, &mut |_| {}));
            assert_eq!(doc.title, title);
            let tree = doc.topology.as_ref().unwrap();
            assert_eq!(tree.coverage, Outcome::Observed);
            if matches!(title, "Class members" | "Registered devices") {
                assert_eq!(tree.nodes[1].label, "Driver · example");
            }
            if path == bus {
                let counts = doc
                    .facts
                    .iter()
                    .filter(|f| f.origin == "sysfs registration count");
                assert_eq!(
                    counts
                        .filter(|f| f.semantic == Some(Value::Integer(1)))
                        .count(),
                    2
                );
            }
        }
        assert_eq!(reads.attempts().count(), 0);
    }
    #[test]
    fn sleep_getters_are_scoped_and_do_not_use_handshake_or_transition_controls() {
        let (temp, root, mut reads, mut document) = fixture(
            "power",
            &[
                ("state", "freeze mem disk"),
                ("mem_sleep", "s2idle [deep]"),
                ("disk", "[platform] shutdown"),
                ("wakeup_count", "secret"),
                ("resume", "secret"),
            ],
        );
        collect_at(
            &mut document,
            &root,
            &temp.path().join("sysfs"),
            &mut reads,
            &mut |_| {},
        );
        assert_eq!(reads.attempts().count(), 3);
        assert!(reads.attempts().all(|path| {
            POWER
                .iter()
                .any(|(name, _, _)| path.file_name().unwrap() == *name)
        }));
        document.path = root.join("mem_sleep");
        document.interface_directory = false;
        document.facts.clear();
        collect_at(
            &mut document,
            &root,
            &temp.path().join("sysfs"),
            &mut reads,
            &mut |_| {},
        );
        assert!(
            document
                .facts
                .iter()
                .any(|fact| fact.label == "Configured suspend mode")
        );
        assert!(
            !document
                .facts
                .iter()
                .any(|fact| fact.label == "Supported system sleep states")
        );
    }
}
