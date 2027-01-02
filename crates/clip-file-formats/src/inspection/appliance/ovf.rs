use super::*;
use std::collections::{BTreeMap, HashMap};

pub(super) fn envelope(
    root: Element<'_>,
    archive: &package::Package,
    cancel: &AtomicBool,
) -> Result<Report, String> {
    let catalog = Catalog::new(root, archive)?;
    let mut diagram = Diagram::new(if archive.count() == 0 {
        "OVF appliance"
    } else {
        "OVA appliance"
    });
    let mut systems = 0;
    let mut summary = Vec::new();
    for vm in root.descendants().filter(|n| named(*n, "VirtualSystem")) {
        if cancel.load(Ordering::Relaxed) {
            return Err("Appliance preview cancelled".into());
        }
        let name = first(&[text(vm, "Name"), attr(vm, "id"), "Virtual machine"]);
        let os = guest(vm);
        let mut tree = Topology::new(
            &mut diagram,
            name,
            &fields(&[
                ("System ID", attr(vm, "id")),
                ("Guest OS", os),
                ("OVF", attr(root, "version")),
            ]),
        )?;
        systems += 1;
        if systems == 1 {
            summary.push(name.to_owned());
        }
        for hardware in children(vm, "VirtualHardwareSection") {
            catalog.hardware(&mut tree, hardware, &mut summary)?;
        }
    }
    if children(root, "VirtualSystemCollection").next().is_some() {
        collections(root, &mut diagram)?;
    } else if systems == 0 {
        return Err("No virtual systems in OVF".into());
    }
    catalog.inventory(&mut diagram)?;
    archive.inventory(&mut diagram)?;
    let mut report = diagram.finish()?;
    report.size_tree(&archive.sizes());
    report.summary = catalog.summary(systems, summary);
    Ok(report)
}

fn collections(root: Element<'_>, diagram: &mut Diagram) -> Result<(), String> {
    diagram.sheet("Collections")?;
    let mut nodes = HashMap::new();
    for node in root
        .descendants()
        .filter(|n| named(*n, "VirtualSystemCollection") || named(*n, "VirtualSystem"))
    {
        let parent = node.parent().and_then(|p| nodes.get(&p.id()).copied());
        let kind = if named(node, "VirtualSystem") {
            "Virtual machine"
        } else {
            "Collection"
        };
        let id = attr(node, "id");
        let name = first(&[text(node, "Name"), id, kind]);
        let detail = fields(&[("ID", id), ("Info", text(node, "Info"))]);
        let index = diagram.node(name, kind, &detail, parent, None)?;
        nodes.insert(node.id(), index);
    }
    Ok(())
}

struct Catalog<'a> {
    archive: &'a package::Package,
    profiles: BTreeMap<&'a str, Element<'a>>,
    files: BTreeMap<&'a str, Element<'a>>,
    disks: BTreeMap<&'a str, Element<'a>>,
    networks: BTreeMap<&'a str, Element<'a>>,
}

impl<'a> Catalog<'a> {
    fn new(root: Element<'a>, archive: &'a package::Package) -> Result<Self, String> {
        let collect = |section, tag, key| {
            let mut map = BTreeMap::new();
            for node in children(root, section).flat_map(|s| children(s, tag)) {
                let id = attr(node, key);
                if id.is_empty() || map.insert(id, node).is_some() {
                    return Err(format!("Missing or duplicate OVF {tag} {key}"));
                }
            }
            Ok(map)
        };
        Ok(Self {
            archive,
            profiles: collect("DeploymentOptionSection", "Configuration", "id")?,
            files: collect("References", "File", "id")?,
            disks: collect("DiskSection", "Disk", "diskId")?,
            networks: collect("NetworkSection", "Network", "name")?,
        })
    }

    fn summary(&self, systems: usize, mut parts: Vec<String>) -> String {
        if systems != 1 {
            parts = vec![format!("{systems} virtual machines")];
        }
        for (n, unit) in [
            (self.profiles.len(), "configuration"),
            (self.disks.len(), "disk"),
            (self.networks.len(), "network"),
            (self.archive.count(), "member"),
        ] {
            if n > 0 {
                parts.push(format!("{n} {unit}{}", if n == 1 { "" } else { "s" }));
            }
        }
        parts.join(" · ")
    }

    fn file(&self, id: &str) -> String {
        let Some(&node) = self.files.get(id) else {
            return format!("Unresolved file ID  {id}");
        };
        let href = attr(node, "href");
        let size = attr(node, "size");
        fields(&[
            ("File ID", id),
            ("File", href),
            ("Declared bytes", size),
            ("Compression", attr(node, "compression")),
            ("Source", &self.archive.reference(href, size)),
        ])
    }

    fn disk(&self, id: &str) -> (String, String) {
        let Some(&node) = self.disks.get(id) else {
            return (String::new(), format!("Unresolved disk ID  {id}"));
        };
        let capacity = quantity(
            attr(node, "capacity"),
            attr(node, "capacityAllocationUnits"),
        );
        let file = attr(node, "fileRef");
        let mut detail = fields(&[
            ("Disk ID", id),
            ("Capacity", &capacity),
            ("Declared capacity", attr(node, "capacity")),
            ("Capacity units", attr(node, "capacityAllocationUnits")),
            ("Format", attr(node, "format")),
            ("Populated bytes", attr(node, "populatedSize")),
            ("Parent disk", attr(node, "parentRef")),
        ]);
        if !file.is_empty() {
            detail.push('\n');
            detail.push_str(&self.file(file));
        }
        (capacity, detail)
    }

    fn inventory(&self, diagram: &mut Diagram) -> Result<(), String> {
        if self.files.is_empty()
            && self.disks.is_empty()
            && self.networks.is_empty()
            && self.profiles.is_empty()
        {
            return Ok(());
        }
        diagram.sheet("Resources")?;
        for (&id, &profile) in &self.profiles {
            let detail = fields(&[
                ("Label", text(profile, "Label")),
                ("Default", attr(profile, "default")),
                ("Description", text(profile, "Description")),
            ]);
            diagram.node(id, "Configuration", &detail, None, None)?;
        }
        let mut file_nodes = HashMap::new();
        for (&id, &file) in &self.files {
            let node = diagram.node(attr(file, "href"), "File", &self.file(id), None, None)?;
            file_nodes.insert(id, node);
        }
        for (&id, &disk) in &self.disks {
            let parent = file_nodes.get(attr(disk, "fileRef")).copied();
            diagram.node(id, "Virtual disk", &self.disk(id).1, parent, None)?;
        }
        for (&name, &network) in &self.networks {
            diagram.node(
                name,
                "Logical network",
                text(network, "Description"),
                None,
                None,
            )?;
        }
        Ok(())
    }

    fn hardware(
        &self,
        tree: &mut Topology<'_>,
        hardware: Element<'_>,
        summary: &mut Vec<String>,
    ) -> Result<(), String> {
        for system in children(hardware, "System") {
            let family = text(system, "VirtualSystemType");
            if !family.is_empty() {
                tree.device(
                    family,
                    "Hardware family",
                    text(system, "VirtualSystemIdentifier"),
                )?;
            }
        }
        let (direct, mut connections) = attachments(hardware);
        for item in direct {
            let (label, kind, detail) = self.device(item);
            if matches!(kind, "Processor" | "Memory")
                && summary.len() < 3
                && attr(item, "configuration").is_empty()
            {
                summary.push(label.clone());
            }
            let parent = tree.device(&label, kind, &detail)?;
            if controller(item)
                && let Some(drives) = connections.remove(instance(item))
            {
                for drive in drives {
                    let (label, kind, detail) = self.device(drive);
                    tree.attach(parent, &label, kind, &detail)?;
                }
            }
            for connection in children(item, "Connection").filter_map(|c| c.text()) {
                let description = self
                    .networks
                    .get(connection)
                    .map_or("", |n| text(*n, "Description"));
                tree.attach(parent, connection, "Network", description)?;
            }
        }
        Ok(())
    }

    fn device(&self, item: Element<'_>) -> (String, &'static str, String) {
        let ty = text(item, "ResourceType");
        let subtype = text(item, "ResourceSubType");
        let name = first(&[
            text(item, "ElementName"),
            text(item, "Caption"),
            text(item, "Description"),
        ]);
        let kind = match ty {
            "3" => "Processor",
            "4" => "Memory",
            "5" => "IDE controller",
            "6" => "SCSI controller",
            "10" => "Network adapter",
            "14" => "Floppy drive",
            "15" => "CD drive",
            "16" => "DVD drive",
            "17" => "Disk",
            "20" => "Storage controller",
            "23" => "USB controller",
            "24" => "Display",
            _ => "Device",
        };
        let host = text(item, "HostResource");
        let (capacity, resource) = self.resolve(host);
        let amount = text(item, "VirtualQuantity");
        let units = text(item, "AllocationUnits");
        let label = match ty {
            "3" if !amount.is_empty() => format!("{amount} vCPU"),
            "4" if !amount.is_empty() => format!("{} RAM", quantity(amount, units)),
            "17" if !capacity.is_empty() => format!("Disk · {capacity}"),
            _ => first(&[name, subtype, kind]).to_owned(),
        };
        let configuration = attr(item, "configuration");
        let label = if configuration.is_empty() {
            label
        } else {
            format!("{configuration} · {label}")
        };
        let mut detail = fields(&[
            ("Instance", instance(item)),
            ("Name", name),
            ("Type", ty),
            ("Model", subtype),
            ("Quantity", amount),
            ("Units", units),
            ("Address", text(item, "Address")),
            ("Parent", text(item, "Parent")),
            ("Port", text(item, "AddressOnParent")),
            ("Connection", text(item, "Connection")),
            ("Host resource", host),
            ("Configuration", attr(item, "configuration")),
        ]);
        if !resource.is_empty() {
            detail.push('\n');
            detail.push_str(&resource);
        }
        (label, kind, detail)
    }

    fn resolve(&self, host: &str) -> (String, String) {
        match host
            .strip_prefix("ovf:")
            .unwrap_or(host)
            .trim_start_matches('/')
            .split_once('/')
        {
            Some(("disk", id)) => self.disk(id),
            Some(("file", id)) => (String::new(), self.file(id)),
            _ => (String::new(), String::new()),
        }
    }
}

type Attachments<'a> = HashMap<&'a str, Vec<Element<'a>>>;

fn attachments(hardware: Element<'_>) -> (Vec<Element<'_>>, Attachments<'_>) {
    // Parent is an instance ID, not a row number. Drives can precede
    // their controller and IDs are scoped to this hardware section.
    let items = hardware.children().filter(|n| {
        matches!(
            n.tag_name().name(),
            "Item" | "StorageItem" | "EthernetPortItem"
        )
    });
    let mut connections = HashMap::new();
    for item in items.clone().filter(|n| controller(*n)) {
        let id = instance(item);
        if !id.is_empty() {
            connections.insert(id, Vec::new());
        }
    }
    let mut direct = Vec::new();
    for item in items {
        if !controller(item)
            && let Some(drives) = connections.get_mut(text(item, "Parent"))
        {
            drives.push(item);
        } else {
            direct.push(item);
        }
    }
    (direct, connections)
}

fn controller(item: Element<'_>) -> bool {
    matches!(text(item, "ResourceType"), "5" | "6" | "20" | "23")
}

fn instance(item: Element<'_>) -> &str {
    first(&[text(item, "InstanceID"), text(item, "InstanceId")])
}

fn quantity(amount: &str, units: &str) -> String {
    bytes(amount, units).map_or_else(|| format!("{amount} {units}"), format_size)
}

fn bytes(amount: &str, units: &str) -> Option<u64> {
    let scale = match units.to_ascii_lowercase().replace(' ', "").as_str() {
        "" | "byte" | "bytes" => 1,
        "byte*2^10" | "kilobytes" | "kib" => 1 << 10,
        "byte*2^20" | "byte*1024*1024" | "megabytes" | "mib" => 1 << 20,
        "byte*2^30" | "gigabytes" | "gib" => 1 << 30,
        "byte*2^40" | "terabytes" | "tib" => 1 << 40,
        _ => return None,
    };
    amount
        .parse::<u64>()
        .ok()
        .and_then(|n| n.checked_mul(scale))
}

fn guest(vm: Element<'_>) -> &str {
    children(vm, "OperatingSystemSection")
        .next()
        .map_or("", |n| {
            first(&[text(n, "Description"), attr(n, "osType"), attr(n, "id")])
        })
}

pub(super) fn inventory(root: Element<'_>) -> Result<Machine, String> {
    let mut systems = root.descendants().filter(|n| named(*n, "VirtualSystem"));
    let count = systems.clone().count();
    let vm = systems.next().ok_or("No virtual systems in OVF")?;
    let mut out = Machine {
        systems: count,
        name: first(&[text(vm, "Name"), attr(vm, "id")]).into(),
        guest: guest(vm).into(),
        hardware: children(vm, "VirtualHardwareSection")
            .flat_map(|h| children(h, "System"))
            .map(|s| text(s, "VirtualSystemType"))
            .find(|name| !name.is_empty())
            .unwrap_or_default()
            .into(),
        ..Default::default()
    };
    for item in children(vm, "VirtualHardwareSection")
        .flat_map(|n| children(n, "Item"))
        .filter(|n| attr(*n, "configuration").is_empty())
    {
        let n = text(item, "VirtualQuantity");
        match text(item, "ResourceType") {
            "3" => out.cpus = n.parse().ok(),
            "4" => out.ram = bytes(n, text(item, "AllocationUnits")),
            _ => {}
        }
    }
    Ok(out)
}
