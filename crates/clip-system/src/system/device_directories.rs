//! Bounded device-namespace inventories; access nodes are pinned only for metadata.
mod registered;
#[cfg(test)]
mod ui_tests;
use super::{
    Document, Relation,
    buses::{self, Topology},
    identity::ObjectContext,
    model::{Fact, Outcome, Value},
};
use little_clip_core::kernel_interface::{Filesystem, Kind};
use little_clip_core::{natural_sort::natural_cmp, path_address::display_path};
pub(super) use registered::Family;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
};

pub(super) const ENTRY_LIMIT: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Role {
    Root,
    Terminals,
    Aliases(usize),
    Registered(Family),
}

/// Indices reference the same captured nodes as the relationship tree. A
/// registration's sysfs descendants are distinct from its access interfaces.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Directory {
    pub role: Role,
    pub scan: Outcome,
    pub groups: BTreeMap<usize, Group>,
    pub global: Vec<Member>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Group {
    pub name: String,
    pub members: Vec<Member>,
    pub related: std::ops::Range<usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Member {
    pub node: usize,
    pub role: String,
    pub number: Option<(u32, u32)>,
}

impl Topology {
    fn directory(heading: &str, role: Role, scan: Outcome) -> Self {
        let mut topology = Self::new(heading, String::new());
        topology.coverage = scan.clone();
        topology.directory = Some(Directory {
            role,
            scan,
            groups: BTreeMap::new(),
            global: vec![],
        });
        topology
    }

    fn record_group(&mut self, node: usize, name: String) {
        if let Some(directory) = &mut self.directory {
            directory.groups.insert(
                node,
                Group {
                    name,
                    members: vec![],
                    related: node + 1..self.nodes.len(),
                },
            );
        }
    }

    fn add_member(
        &mut self,
        document: &mut Document,
        relation: Relation,
        parent: Option<usize>,
        role: String,
    ) {
        let number = relation.context.and_then(|context| match context.kind {
            Kind::Character { major, minor } | Kind::Block { major, minor } => Some((major, minor)),
            _ => None,
        });
        let node = buses::add_relation(self, document, relation, parent);
        if let Some(directory) = &mut self.directory {
            let entries = match parent.and_then(|id| directory.groups.get_mut(&id)) {
                Some(group) => &mut group.members,
                None => &mut directory.global,
            };
            entries.push(Member { node, role, number });
        }
    }
}

fn role(document: &Document) -> Option<Role> {
    if !document.interface_directory {
        return None;
    }
    if document.path == Path::new("/dev") {
        return Some(Role::Root);
    }
    if document.kind
        == (Kind::Kernel {
            filesystem: Filesystem::Devpts,
        })
    {
        return Some(Role::Terminals);
    }
    for (path, family) in [
        ("/dev/dri", Family::Display),
        ("/dev/snd", Family::Sound),
        ("/dev/input", Family::Input),
        ("/dev/cpu", Family::Cpu),
        ("/dev/bus/usb", Family::Usb),
        ("/dev/vfio", Family::Vfio),
        ("/dev/mapper", Family::Mapper),
    ] {
        if super::boot_firmware::same_object(&document.path, Path::new(path)) {
            return Some(Role::Registered(family));
        }
    }
    for root in ["/dev/disk", "/dev/serial"] {
        if super::boot_firmware::same_object(&document.path, Path::new(root)) {
            return Some(Role::Aliases(1));
        }
        for name in [
            "by-id",
            "by-uuid",
            "by-label",
            "by-path",
            "by-partuuid",
            "by-partlabel",
            "by-diskseq",
        ] {
            if super::boot_firmware::same_object(&document.path, &Path::new(root).join(name)) {
                return Some(Role::Aliases(0));
            }
        }
    }
    None
}

pub(super) fn collect(document: &mut Document) {
    let Some(role) = role(document) else { return };
    collect_role(document, role);
}

fn device_groups(document: &mut Document) {
    document.title = "Device access interfaces".into();
    let mut topology = Topology::directory("Explore by function", Role::Root, Outcome::Observed);
    for (name, purpose) in [
        ("disk", "Storage aliases"),
        ("dri", "Graphics and displays"),
        ("snd", "Audio and MIDI"),
        ("input", "Input interfaces"),
        ("bus/usb", "USB devices"),
        ("pts", "Pseudo-terminals"),
        ("serial", "Serial aliases"),
        ("mapper", "Mapped devices"),
        ("cpu", "CPU access"),
        ("vfio", "VFIO interfaces"),
    ] {
        let group = Relation::new(purpose, document.path.join(name));
        if group.directory
            && matches!(
                group.context.map(|c| c.kind),
                Some(Kind::Kernel {
                    filesystem: Filesystem::DeviceNodes | Filesystem::Devpts
                })
            )
        {
            topology.add_member(document, group, None, purpose.into());
        }
    }
    if let Some(inventory) = document
        .facts
        .iter()
        .find(|f| f.label == "Immediate directory entries")
    {
        topology.summary = inventory
            .value
            .clone()
            .unwrap_or_else(|| inventory.outcome.to_string());
        topology.coverage = inventory.outcome.clone();
    }
    document.facts.push(Fact::text("Directory purpose",
        "Character and block nodes are access points. Aliases can lead to the same node. The inventory scans up to 512 entries and counts aliases alongside their targets. No device streams were opened.",
        document.path.clone()));
    document.topology = Some(topology);
}

/// Never follows directory symlinks; the total entry budget spans all levels.
fn inventory(document: &mut Document, depth: usize) -> (Vec<PathBuf>, Outcome) {
    let mut pending = vec![(document.path.clone(), depth)];
    let mut paths = Vec::new();
    let mut visited = 0;
    let mut coverage = Outcome::Observed;
    'scan: while let Some((root, depth)) = pending.pop() {
        let entries = match std::fs::read_dir(&root) {
            Ok(entries) => entries,
            Err(error) => {
                let fact = Fact::failure("Directory inventory", root, error);
                coverage = fact.outcome.clone();
                document.facts.push(fact);
                continue;
            }
        };
        for entry in entries {
            if visited == ENTRY_LIMIT {
                coverage = Outcome::Truncated;
                break 'scan;
            }
            visited += 1;
            match entry {
                Ok(entry) => match entry.file_type() {
                    Ok(kind) if kind.is_dir() && depth > 0 => {
                        paths.push(entry.path());
                        pending.push((entry.path(), depth - 1));
                    }
                    Ok(_) => paths.push(entry.path()),
                    Err(error) => {
                        coverage = Outcome::Unsupported;
                        document
                            .facts
                            .push(Fact::failure("Directory entry", entry.path(), error));
                    }
                },
                Err(error) => {
                    coverage = Outcome::Unsupported;
                    document
                        .facts
                        .push(Fact::failure("Directory entry", root.clone(), error));
                }
            }
        }
    }
    paths.sort_by(|a, b| {
        natural_cmp(&a.to_string_lossy(), &b.to_string_lossy()).then_with(|| a.cmp(b))
    });
    (paths, coverage)
}

fn collect_role(document: &mut Document, role: Role) {
    let (heading, depth) = match role {
        Role::Terminals => ("Allocated pseudo-terminals", 0),
        Role::Aliases(depth) => ("Stable device aliases", depth),
        Role::Root => return device_groups(document),
        Role::Registered(family) => return registered::collect(document, family),
    };
    let (paths, coverage) = inventory(document, depth);
    let mut topology = Topology::directory(heading, role, coverage);
    let mut groups = BTreeMap::new();
    for path in paths {
        if role == Role::Terminals {
            terminal(document, &mut topology, path);
        } else {
            alias(document, &mut topology, &mut groups, path);
        }
    }
    topology.summary = if role == Role::Terminals {
        format!("{} observed allocated PTYs", topology.nodes.len())
    } else {
        let scope = if depth > 0 {
            "including subdirectories"
        } else {
            "here"
        };
        format!(
            "{} observed aliases {scope} · {} distinct resolved device targets",
            topology.nodes.len().saturating_sub(groups.len()),
            groups.len()
        )
    };
    let count = matches!(role, Role::Terminals).then_some(topology.nodes.len());
    finish(document, topology, heading, count);
}

fn finish(document: &mut Document, mut topology: Topology, heading: &str, count: Option<usize>) {
    if topology.coverage != Outcome::Observed {
        topology
            .summary
            .push_str(&format!(" · {}", topology.coverage));
    }
    let mut fact = Fact::text(heading, topology.summary.clone(), document.path.clone());
    fact.outcome = topology.coverage.clone();
    if let Some(count) = count {
        fact.semantic = Some(Value::Integer(count as i128));
    }
    document.facts.insert(0, fact);
    document.title = heading.into();
    document.topology = Some(topology);
}

fn terminal(document: &mut Document, topology: &mut Topology, path: PathBuf) {
    let Some(number) = path
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(buses::parse_number)
    else {
        return;
    };
    let child = match super::worker::interface(&path) {
        Ok(child) => child,
        Err(error) => {
            unavailable(document, topology, path, io::Error::other(error));
            return;
        }
    };
    let same_mount = document
        .interface_context
        .zip(child.interface_context)
        .is_some_and(|(parent, child)| parent.object.same_hierarchy_mount(child.object));
    if same_mount
        && matches!(
            child.kind,
            Kind::Character {
                major: 136..=143,
                ..
            }
        )
    {
        let owner = child.observed_raw("Owner").unwrap_or("—");
        let mode = child.observed_raw("Permissions").unwrap_or("—");
        topology.add_member(
            document,
            Relation::observed_interface(format!("PTY {number}"), path, &child),
            None,
            format!("{owner} · {mode}"),
        );
    } else {
        unavailable(
            document,
            topology,
            path,
            io::Error::new(
                io::ErrorKind::Unsupported,
                "Not a slave PTY in the selected devpts mount",
            ),
        );
    }
}

fn unavailable(document: &mut Document, topology: &mut Topology, path: PathBuf, error: io::Error) {
    let fact = Fact::failure("Directory target", path, error);
    if topology.coverage == Outcome::Observed {
        topology.coverage = fact.outcome.clone();
    }
    document.facts.push(fact);
}

fn alias(
    document: &mut Document,
    topology: &mut Topology,
    groups: &mut BTreeMap<ObjectContext, usize>,
    path: PathBuf,
) {
    match std::fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {}
        Ok(_) => return,
        Err(error) => {
            unavailable(document, topology, path, error);
            return;
        }
    }
    if let Err(error) = std::fs::metadata(&path) {
        unavailable(document, topology, path, error);
        return;
    }
    let child = match super::worker::interface(&path) {
        Ok(child) if matches!(child.kind, Kind::Character { .. } | Kind::Block { .. }) => child,
        result => {
            unavailable(
                document,
                topology,
                path,
                io::Error::new(
                    io::ErrorKind::Unsupported,
                    format!(
                        "Device alias target unavailable: {}",
                        result
                            .err()
                            .unwrap_or_else(|| "not a device interface".into())
                    ),
                ),
            );
            return;
        }
    };
    let Some(context) = child.interface_context else {
        unavailable(
            document,
            topology,
            path,
            io::Error::new(
                io::ErrorKind::Unsupported,
                "Device target mount identity unavailable",
            ),
        );
        return;
    };
    let parent = *groups.entry(context).or_insert_with(|| {
        let index = buses::add_relation(
            topology,
            document,
            Relation::observed_interface(display_path(&child.path), child.path.clone(), &child),
            None,
        );
        topology.record_group(index, display_path(&child.path));
        index
    });
    let relative = path.strip_prefix(&document.path).unwrap_or(&path);
    let namespace = relative
        .parent()
        .and_then(Path::file_name)
        .or_else(|| document.path.file_name())
        .map(|name| display_path(Path::new(name)))
        .unwrap_or_default();
    let label = format!("{} → {}", display_path(relative), display_path(&child.path));
    topology.add_member(
        document,
        Relation::observed_interface(label, path, &child),
        Some(parent),
        namespace,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    pub(super) fn document(path: &Path) -> Document {
        let mut document = super::super::worker::interface(Path::new("/proc/uptime")).unwrap();
        let pinned = little_clip_core::kernel_interface::pin(path, true).unwrap();
        document.interface_context = ObjectContext::pinned(&pinned).ok();
        document.path = path.into();
        document.kind = little_clip_core::kernel_interface::classify_handle(&pinned).unwrap();
        document.interface_directory = true;
        document.relations.clear();
        document.facts.clear();
        document
    }

    #[test]
    fn stable_aliases_share_targets_and_keep_distinct_interfaces_and_alias_links() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::create_dir(temp.path().join("by-id")).unwrap();
        for (name, target) in [
            ("first", "/dev/null"),
            ("same", "/dev/null"),
            ("other", "/dev/zero"),
        ] {
            symlink(target, temp.path().join("by-id").join(name)).unwrap();
        }
        symlink(temp.path(), temp.path().join("loop")).unwrap();
        let mut doc = document(temp.path());
        collect_role(&mut doc, Role::Aliases(1));
        let topology = doc.topology.unwrap();
        assert_eq!(topology.coverage, Outcome::Unsupported);
        assert_eq!(topology.nodes.len(), 5);
        assert_eq!(
            topology
                .nodes
                .iter()
                .filter(|node| node.parent.is_none())
                .count(),
            2
        );
        let first = topology
            .nodes
            .iter()
            .find(|node| node.label.starts_with("by-id/first"))
            .unwrap();
        let same = topology
            .nodes
            .iter()
            .find(|node| node.label.starts_with("by-id/same"))
            .unwrap();
        assert_eq!(first.parent, same.parent);
        assert!(topology.summary.contains("3 observed aliases"));
        assert_eq!(doc.relations.len(), 5);
    }

    #[test]
    fn broken_non_device_and_truncated_alias_inventories_never_claim_successful_empty() {
        let temp = tempfile::tempdir().unwrap();
        symlink(temp.path().join("missing"), temp.path().join("broken")).unwrap();
        let mut doc = document(temp.path());
        collect_role(&mut doc, Role::Aliases(0));
        assert_eq!(doc.topology.as_ref().unwrap().coverage, Outcome::Missing);
        assert_eq!(
            doc.facts
                .iter()
                .find(|fact| fact.label == "Directory target")
                .unwrap()
                .outcome,
            Outcome::Missing
        );
        std::fs::remove_file(temp.path().join("broken")).unwrap();
        std::fs::write(
            temp.path().join("ordinary"),
            b"Never preview alias payloads here",
        )
        .unwrap();
        symlink(temp.path().join("ordinary"), temp.path().join("not-device")).unwrap();
        let mut doc = document(temp.path());
        collect_role(&mut doc, Role::Aliases(0));
        assert_eq!(
            doc.topology.as_ref().unwrap().coverage,
            Outcome::Unsupported
        );
        assert!(doc.topology.as_ref().unwrap().nodes.is_empty());
        std::fs::remove_file(temp.path().join("not-device")).unwrap();
        std::fs::remove_file(temp.path().join("ordinary")).unwrap();
        for index in 0..140 {
            symlink("/dev/null", temp.path().join(format!("alias{index}"))).unwrap();
        }
        let mut doc = document(temp.path());
        collect_role(&mut doc, Role::Aliases(0));
        assert_eq!(doc.topology.as_ref().unwrap().coverage, Outcome::Truncated);
        assert_eq!(doc.topology.as_ref().unwrap().nodes.len(), ENTRY_LIMIT + 1);
    }

    #[test]
    fn pty_directory_counts_owned_slave_and_excludes_allocator() {
        use std::os::fd::{AsRawFd, FromRawFd};
        // Allocate only this fixture's PTY pair; never open an existing terminal.
        let (mut master, mut slave) = (-1, -1);
        // SAFETY: output descriptors point to initialized writable integers;
        // null optional arguments request default termios/window size and no name.
        assert_eq!(
            unsafe {
                libc::openpty(
                    &mut master,
                    &mut slave,
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    std::ptr::null(),
                )
            },
            0
        );
        // SAFETY: successful openpty returned two new descriptors, each adopted once.
        let _master = unsafe { std::fs::File::from_raw_fd(master) };
        // SAFETY: slave is the other newly owned descriptor from openpty.
        let slave = unsafe { std::fs::File::from_raw_fd(slave) };
        let target = std::fs::read_link(format!("/proc/self/fd/{}", slave.as_raw_fd())).unwrap();
        let root = target.parent().unwrap();
        let mut doc = document(root);
        collect(&mut doc);
        let topology = doc.topology.unwrap();
        assert!(topology.nodes.iter().any(|node| node.path == target));
        assert!(
            !topology
                .nodes
                .iter()
                .any(|node| node.path.file_name().unwrap() == "ptmx")
        );
        assert!(topology.nodes.iter().all(|node| node.parent.is_none()));
        assert_eq!(
            doc.facts[0].semantic,
            Some(Value::Integer(topology.nodes.len() as i128))
        );
    }
}
