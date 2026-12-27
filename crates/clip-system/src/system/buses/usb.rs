//! Port numbers belong to one parent hub. Accept direct, registered children only.
use super::{Document, Reads, Topology, add, parse_number, select_children, subsystem};
use crate::system::{
    attributes::{self, Context, Format, Rule},
    identity::MountIdentity,
    model::Outcome,
};
use std::path::Path;

pub(in crate::system) fn downstream_port(hub: &Path, child: &Path) -> Option<u32> {
    if child.parent() != Some(hub) {
        return None;
    }
    let h = hub.file_name()?.to_str()?;
    let name = child.file_name()?.to_str()?;
    let slot = if let Some(bus) = h.strip_prefix("usb") {
        parse_number(bus)?;
        name.strip_prefix(bus)?.strip_prefix('-')?
    } else {
        name.strip_prefix(h)?.strip_prefix('.')?
    };
    // USB_MAXCHILDREN from the Linux USB hub API.
    parse_number(slot).filter(|n| (1..=31).contains(n))
}

pub(super) fn hub(
    topology: &mut Topology,
    document: &mut Document,
    device: &Path,
    reads: &mut Reads,
    parent: Option<usize>,
) {
    reads.observe(
        document,
        device,
        &Rule::new("maxchild", "USB hub ports", Format::Unsigned),
    );
    let inventory = MountIdentity::directory(device)
        .and_then(|id| std::fs::read_dir(device).map(|dir| (id, dir)));
    let (mount, entries) = match inventory {
        Ok(pair) => pair,
        Err(error) => {
            topology.inventory_failure(document, "USB hub inventory", device, error);
            return;
        }
    };
    let (mut children, coverage) = select_children(
        entries,
        |entry| {
            let path = entry.path();
            downstream_port(device, &path).is_some()
                && entry.file_type().is_ok_and(|kind| kind.is_dir())
                && MountIdentity::directory(&path).is_ok_and(|id| mount.same_hierarchy_mount(id))
                && subsystem(&path).as_deref() == Some("usb")
                && path.join("idVendor").is_file()
        },
        31,
    );
    if coverage != Outcome::Observed && topology.coverage == Outcome::Observed {
        topology.coverage = coverage;
    }
    children.sort_by_key(|path| downstream_port(device, path));
    // Preserve links for every registered port while bounding extra name/speed reads.
    for (i, path) in children.into_iter().enumerate() {
        let Some(number) = downstream_port(device, &path) else {
            continue;
        };
        let mut label = format!(
            "Port {number} · {}",
            path.file_name().unwrap_or_default().to_string_lossy()
        );
        if i < 8 {
            let context = Context::discover(&path);
            for key in ["product", "speed"] {
                if let Some(mut rule) = attributes::rule(&context, key) {
                    rule.label = format!("Port {number} · {}", rule.label);
                    let fact = reads.observe(document, &path, &rule);
                    if fact.outcome == Outcome::Observed
                        && let Some(value) = fact.value
                    {
                        label.push_str(&format!(" · {value}"));
                    }
                }
            }
        }
        add(topology, document, path, label, parent);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{collections::BTreeMap, fs, os::unix::fs::symlink};

    #[test]
    fn port_numbers_are_scoped_to_direct_hub_members() {
        let root = Path::new("/sys/usb1");
        let hub = root.join("1-4");
        assert_eq!(downstream_port(root, &hub), Some(4));
        assert_eq!(downstream_port(&hub, &hub.join("1-4.6")), Some(6));
        for name in [
            "1-4:1.0",
            "1-4.0",
            "1-4.32",
            "2-4.1",
            "1-4.1.2",
            "1-4.1/1-4.1.2",
        ] {
            assert_eq!(downstream_port(&hub, &hub.join(name)), None, "{name}");
        }
    }

    #[test]
    fn hub_reads_only_bounded_child_product_and_speed_metadata() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("usb1");
        let bus = temp.path().join("usb");
        fs::create_dir(&bus).unwrap();
        let mut attrs = BTreeMap::from([(root.join("maxchild"), b"12".to_vec())]);
        for n in 1..=10 {
            let path = root.join(format!("1-{n}"));
            fs::create_dir_all(&path).unwrap();
            symlink(&bus, path.join("subsystem")).unwrap();
            fs::write(path.join("idVendor"), "marker").unwrap();
            attrs.insert(path.join("speed"), b"480".to_vec());
            attrs.insert(path.join("product"), format!("Test {n}").into_bytes());
        }
        symlink(root.join("1-3"), root.join("1-11")).unwrap();
        let mut doc = crate::system::retained_provenance_fixture();
        let mut t = Topology::new("USB topology", String::new());
        let mut reads = Reads::fixture(attrs);
        hub(&mut t, &mut doc, &root, &mut reads, None);
        assert_eq!(t.nodes.len(), 10);
        assert!(t.nodes[0].label.contains("Test 1 · 480 Mb/s"));
        assert!(t.nodes[9].label.ends_with("1-10"));
        assert_eq!(reads.attempts().count(), 17);
        assert!(reads.attempts().all(|p| matches!(
            p.file_name().unwrap().to_str(),
            Some("maxchild" | "product" | "speed")
        )));
    }
}
