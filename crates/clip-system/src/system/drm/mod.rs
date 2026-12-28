//! Display-controller/connector metadata only: no DRM opens, KMS or framebuffer IO.
mod edid;
use super::{
    Document, Relation,
    attributes::{Format, Rule},
    buses::{self, Topology},
    collector::Reads,
    model::{Fact, Outcome},
};
use std::{
    io,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Access {
    Connector,
    Primary,
    Render,
    Legacy,
}

impl Access {
    pub(super) fn of(name: &str) -> Self {
        if name
            .split_once('-')
            .is_some_and(|(card, _)| buses::numbered(card, "card"))
        {
            Self::Connector
        } else if buses::numbered(name, "renderD") {
            Self::Render
        } else if buses::numbered(name, "controlD") {
            Self::Legacy
        } else {
            Self::Primary
        }
    }

    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Connector => "DRM connector",
            Self::Primary => "DRM primary access node",
            Self::Render => "DRM render access node",
            Self::Legacy => "DRM legacy control node",
        }
    }
}

pub(super) fn directory_group(sys: &Path) -> Option<(Option<PathBuf>, String)> {
    if buses::subsystem(sys).as_deref() != Some("drm") {
        return None;
    }
    let name = sys.file_name()?.to_str()?;
    if !["card", "renderD", "controlD"]
        .iter()
        .any(|prefix| buses::numbered(name, prefix))
    {
        return None;
    }
    Some((
        sys.join("device").canonicalize().ok(),
        Access::of(name).title().into(),
    ))
}

pub(super) fn connected_outputs(topology: &Topology) -> usize {
    topology
        .nodes
        .iter()
        .filter(|node| node.label.contains(" · connected · "))
        .count()
}

pub(super) fn collect(document: &mut Document, sys: &Path, reads: &mut Reads) {
    if buses::subsystem(sys).as_deref() != Some("drm") {
        return;
    }
    let name = sys.file_name().unwrap_or_default().to_string_lossy();
    let connector = name
        .split_once('-')
        .filter(|(prefix, _)| prefix.starts_with("card"));
    let card = if let Some((prefix, _)) = connector {
        PathBuf::from("/sys/class/drm")
            .join(prefix)
            .canonicalize()
            .ok()
    } else if name.starts_with("card") {
        Some(sys.into())
    } else {
        None
    };
    let gpu = card
        .as_ref()
        .unwrap_or(&sys.to_path_buf())
        .join("device")
        .canonicalize()
        .ok();
    let role = Access::of(&name).title();
    document.title = role.into();
    let mut topology = Topology::new("Display connectors", format!("{name} · {role}"));
    let mut root = None;
    if let Some(gpu) = &gpu {
        let driver = buses::driver(gpu);
        if let Some(driver) = &driver {
            document
                .facts
                .push(Fact::text("Graphics driver", driver, gpu.join("driver")));
        }
        let driver = driver.as_deref().unwrap_or("binding unavailable");
        topology.summary.push_str(&format!(" · {driver}"));
        root = Some(buses::add(
            &mut topology,
            document,
            gpu.clone(),
            format!(
                "{} · {driver}",
                gpu.file_name().unwrap_or_default().to_string_lossy()
            ),
            None,
        ));
    }
    if let Some(card) = card {
        let parent = buses::add(
            &mut topology,
            document,
            card.clone(),
            card.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into(),
            root,
        );
        connectors(
            document,
            &card,
            reads,
            &mut topology,
            parent,
            connector.map(|_| sys),
            true,
        );
        if connector.is_some() {
            document
                .relations
                .push(Relation::new("DRM primary node", card));
        }
    } else if let Some(gpu) = &gpu {
        primary_cards(document, gpu, reads, &mut topology, root, true);
    }
    if connector.is_some() {
        if let Some(selected) = topology.nodes.iter().find(|node| node.path == sys) {
            topology.summary = selected.label.clone();
        }
    } else {
        let connected = connected_outputs(&topology);
        topology
            .summary
            .push_str(&format!(" · {connected} observed connected outputs"));
    }
    if let Some(gpu) = &gpu {
        related_nodes(document, gpu, &mut topology);
    }
    document.facts.push(Fact::text(
        "Display interpretation",
        "Connected means a monitor was detected. Enabled means an encoder is assigned. Mode names and EDID timings describe advertised capabilities. Active settings were not queried. No DRM master or framebuffer access.",
        sys.into(),
    ));
    document.topology = Some(topology);
}
pub(super) fn primary_cards(
    document: &mut Document,
    gpu: &Path,
    reads: &mut Reads,
    topology: &mut Topology,
    root: Option<usize>,
    detailed: bool,
) {
    match std::fs::read_dir(gpu.join("drm")) {
        Ok(entries) => {
            let (paths, coverage) = buses::select_children(
                entries,
                |entry| buses::numbered(&entry.file_name().to_string_lossy(), "card"),
                32,
            );
            if coverage != Outcome::Observed {
                topology.coverage = coverage;
            }
            for path in paths {
                let parent = buses::add(
                    topology,
                    document,
                    path.clone(),
                    path.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into(),
                    root,
                );
                connectors(document, &path, reads, topology, parent, None, detailed);
            }
        }
        Err(error) => {
            topology.inventory_failure(
                document,
                "DRM primary-node inventory",
                &gpu.join("drm"),
                error,
            );
        }
    }
}
fn related_nodes(document: &mut Document, gpu: &Path, topology: &mut Topology) {
    let path = gpu.join("drm");
    let entries = match std::fs::read_dir(&path) {
        Ok(entries) => entries,
        Err(error) => {
            topology.inventory_failure(document, "DRM sibling inventory", &path, error);
            topology
                .summary
                .push_str(" · sibling inventory unavailable");
            return;
        }
    };
    let (paths, coverage) = buses::select_children(
        entries,
        |entry| buses::subsystem(&entry.path()).as_deref() == Some("drm"),
        32,
    );
    if coverage != Outcome::Observed
        && (topology.coverage == Outcome::Observed || coverage == Outcome::Truncated)
    {
        topology.coverage = coverage.clone();
    }
    if coverage != Outcome::Observed {
        topology
            .summary
            .push_str(&format!(" · sibling inventory: {coverage}"));
    }
    let mut fact = Fact::text(
        "DRM sibling inventory",
        format!(
            "{} observed sibling interfaces. At most 128 entries scanned and 32 retained. Registration alone does not establish active device use.",
            paths.len()
        ),
        path,
    );
    fact.outcome = coverage;
    document.facts.push(fact);
    for path in paths {
        document
            .relations
            .push(Relation::new("Related DRM interface", path.clone()));
        buses::access_node(document, &path, "DRM access node");
    }
}

fn connectors(
    document: &mut Document,
    card: &Path,
    reads: &mut Reads,
    topology: &mut Topology,
    parent: usize,
    selected: Option<&Path>,
    detailed: bool,
) {
    // Explicit inspection must not depend on the card overview's inventory cap.
    let paths = if let Some(selected) = selected {
        vec![selected.to_path_buf()]
    } else {
        let entries = match std::fs::read_dir(card) {
            Ok(entries) => entries,
            Err(error) => {
                topology.inventory_failure(document, "Connector inventory", card, error);
                return;
            }
        };
        let prefix = format!(
            "{}-",
            card.file_name().unwrap_or_default().to_string_lossy()
        );
        let (paths, coverage) = buses::select_children(
            entries,
            |entry| {
                entry.file_name().to_string_lossy().starts_with(&prefix)
                    && buses::subsystem(&entry.path()).as_deref() == Some("drm")
            },
            8,
        );
        if coverage != Outcome::Observed {
            topology.coverage = coverage;
        }
        paths
    };
    for path in paths {
        // A direct connector selection may already have these attributes.
        // Reuse the observation (including failures) for the topology and Fields.
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let mut field = |attribute: &str, label: &str| {
            let rule = Rule::new(attribute, &format!("{name} · {label}"), Format::Text);
            let fact = if selected.is_some() {
                reads.observe(document, &path, &rule)
            } else {
                // A directory or card scan owns its own read budget and may
                // revisit a connector in a new inventory.
                let fact = reads.fact(&path, &rule);
                document.facts.push(fact.clone());
                fact
            };
            if topology.coverage == Outcome::Observed {
                topology.coverage = fact.outcome;
            }
            fact.value.unwrap_or_else(|| "unavailable".into())
        };
        let status = field("status", "Connection status");
        let enabled = if detailed {
            let state = field("enabled", "Encoder association");
            field("modes", "Advertised mode names");
            state
        } else {
            "encoder state not queried".into()
        };
        let monitor = detailed
            .then(|| edid_facts(document, &path, reads))
            .flatten();
        let label = format!(
            "{name} · {status} · {enabled}{}",
            monitor
                .filter(|_| status == "connected")
                .and_then(|monitor| monitor.name)
                .map(|name| format!(" · {name}"))
                .unwrap_or_default()
        );
        buses::add(topology, document, path, label, Some(parent));
    }
}

pub(super) fn edid_facts(
    document: &mut Document,
    connector: &Path,
    reads: &mut Reads,
) -> Option<edid::Monitor> {
    let source = connector.join("edid");
    let result = reads.edid(&source).and_then(|bytes| {
        if bytes.is_empty() {
            return Err(io::Error::from(io::ErrorKind::NotFound));
        }
        edid::parse(&bytes)
    });
    let monitor = match result {
        Ok(monitor) => monitor,
        Err(error) => {
            document
                .facts
                .push(Fact::failure("EDID identity", source, error));
            return None;
        }
    };
    let mut values = vec![
        ("EDID manufacturer", monitor.manufacturer.clone()),
        ("EDID product", format!("{:04x}", monitor.product)),
        ("EDID manufacture/model year", monitor.year.to_string()),
    ];
    if monitor.serial != 0 {
        values.push(("EDID numeric serial", monitor.serial.to_string()));
    }
    if let Some(name) = &monitor.name {
        values.push(("Monitor name", name.clone()));
    }
    if let Some(serial) = &monitor.text_serial {
        values.push(("Monitor serial", serial.clone()));
    }
    if let Some((width, height)) = monitor.size {
        values.push(("EDID physical size", format!("{width}×{height} cm")));
    }
    for timing in &monitor.timings {
        values.push(("Advertised base EDID detailed timing", timing.clone()));
    }
    values.push((
        "EDID coverage",
        format!(
            "{} validated extension blocks. Only base EDID timings are decoded. Sysfs advertised mode names are shown separately.",
            monitor.extensions
        ),
    ));
    for (label, value) in values {
        let mut fact = Fact::text(label, value, source.clone());
        fact.origin = "validated EDID metadata".into();
        document.facts.push(fact);
    }
    Some(monitor)
}

#[cfg(test)]
mod tests {
    use super::super::collector::registered_fixture;
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn selected_card_discloses_bounded_sibling_inventory() {
        let (temp, card, mut reads, mut document) =
            super::super::collector::registered_fixture("drm", "card0", &[]);
        let gpu = temp.path().join("gpu");
        std::fs::create_dir_all(gpu.join("drm")).unwrap();
        symlink(&gpu, card.join("device")).unwrap();
        symlink(&card, gpu.join("drm/card0")).unwrap();
        let subsystem = card.join("subsystem").canonicalize().unwrap();
        for index in 0..40 {
            let node = gpu.join("drm").join(format!("renderD{}", 128 + index));
            std::fs::create_dir(&node).unwrap();
            symlink(&subsystem, node.join("subsystem")).unwrap();
        }
        collect(&mut document, &card, &mut reads);
        let fact = document
            .facts
            .iter()
            .find(|fact| fact.label == "DRM sibling inventory")
            .expect("bounded sibling inventory must disclose its coverage");
        assert!(document.summary().contains("sibling inventory: Truncated"));
        assert_eq!(fact.outcome, Outcome::Truncated);
        assert_eq!(
            document.topology.as_ref().unwrap().coverage,
            Outcome::Truncated
        );
        assert_eq!(
            document
                .relations
                .iter()
                .filter(|relation| relation.label == "Related DRM interface")
                .count(),
            32
        );
        assert_eq!(reads.attempts().count(), 0);
    }

    #[test]
    fn selected_card_distinguishes_unavailable_siblings_from_an_empty_inventory() {
        for state in ["missing", "not_directory", "empty"] {
            let (temp, card, mut reads, mut document) =
                super::super::collector::registered_fixture("drm", "card0", &[]);
            let gpu = temp.path().join("gpu");
            std::fs::create_dir(&gpu).unwrap();
            symlink(&gpu, card.join("device")).unwrap();
            let expected = match state {
                "not_directory" => {
                    std::fs::write(gpu.join("drm"), "metadata only fixture").unwrap();
                    Outcome::Unsupported
                }
                "empty" => {
                    std::fs::create_dir(gpu.join("drm")).unwrap();
                    Outcome::Observed
                }
                _ => Outcome::Missing,
            };
            collect(&mut document, &card, &mut reads);
            let fact = document
                .facts
                .iter()
                .find(|fact| fact.label == "DRM sibling inventory")
                .expect("sibling inventory must record errors as well as success");
            assert_eq!(fact.outcome, expected, "{state}");
            assert_eq!(
                document.topology.as_ref().unwrap().coverage,
                expected,
                "{state}"
            );
            if state == "empty" {
                assert!(fact.value.as_deref().unwrap().starts_with("0 "));
            } else {
                assert!(document.summary().contains("sibling inventory unavailable"));
                assert!(fact.error.is_some());
                assert!(fact.value.is_none());
            }
            assert_eq!(reads.attempts().count(), 0);
        }
    }

    #[test]
    fn direct_connector_rows_reuse_missing_and_observed_sources() {
        let (_temp, connector, mut reads, mut doc) = registered_fixture("drm", "card5-DP-1", &[]);
        doc.facts = vec![
            Fact::text("Connection status", "connected", connector.join("status")),
            Fact::failure(
                "Encoder association",
                connector.join("enabled"),
                io::ErrorKind::PermissionDenied.into(),
            ),
            Fact::text(
                "Advertised mode names",
                "1920x1080",
                connector.join("modes"),
            ),
        ];
        let mut tree = Topology::new("Display connectors", String::new());
        connectors(
            &mut doc,
            connector.parent().unwrap(),
            &mut reads,
            &mut tree,
            0,
            Some(&connector),
            true,
        );
        assert_eq!(tree.coverage, doc.facts[1].outcome);
        assert!(tree.nodes[0].label.contains("connected · unavailable"));
        assert_eq!(
            doc.facts.len(),
            4,
            "one row per source including unavailable EDID"
        );
        assert!(reads.attempts().all(|path| path.ends_with("edid")));
    }

    #[test]
    fn explicit_connector_is_observed_without_reading_parent_inventory() {
        let (temp, connector, mut reads, mut document) = registered_fixture(
            "drm",
            "card0-DP-9",
            &[
                ("status", "connected"),
                ("enabled", "enabled"),
                ("modes", "1920x1080"),
            ],
        );
        // A missing parent inventory must not suppress a selected connector.
        let card = temp.path().join("card0");
        document.facts.clear();
        let mut topology = Topology::new("Display connectors", String::new());
        connectors(
            &mut document,
            &card,
            &mut reads,
            &mut topology,
            0,
            Some(&connector),
            true,
        );
        assert_eq!(topology.nodes.len(), 1);
        assert_eq!(topology.nodes[0].path, connector);
        assert!(topology.nodes[0].label.contains("connected · enabled"));
        assert_eq!(topology.coverage, Outcome::Observed);
        assert!(
            document
                .facts
                .iter()
                .any(|fact| fact.label.ends_with("Advertised mode names")
                    && fact.value.as_deref() == Some("1920x1080"))
        );
        assert!(
            !document
                .facts
                .iter()
                .any(|fact| fact.label == "Connector inventory")
        );
        assert!(
            document
                .facts
                .iter()
                .any(|fact| fact.label == "EDID identity" && fact.outcome == Outcome::Missing)
        );
    }
}
