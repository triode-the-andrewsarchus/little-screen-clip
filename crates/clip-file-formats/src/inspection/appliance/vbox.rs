use super::*;
use std::collections::HashMap;

pub(super) fn machine(root: Element<'_>) -> Result<Report, String> {
    let (vm, hardware) = current(root)?;
    let name = first(&[attr(vm, "name"), "VirtualBox VM"]);
    let os = attr(vm, "OSType");
    let firmware = children(hardware, "Firmware")
        .next()
        .map_or("", |n| attr(n, "type"));
    let mut diagram = Diagram::new("VirtualBox");
    let mut tree = Topology::new(
        &mut diagram,
        name,
        &fields(&[
            ("Guest OS", os),
            ("UUID", attr(vm, "uuid")),
            ("Settings version", attr(root, "version")),
            ("Firmware", firmware),
            ("Current snapshot", attr(vm, "currentSnapshot")),
        ]),
    )?;
    let mut summary = vec![name.to_owned()];
    if !os.is_empty() {
        summary.push(os.to_owned());
    }
    add_hardware(&mut tree, hardware, &mut summary)?;

    let registry = children(vm, "MediaRegistry")
        .flat_map(|r| r.descendants())
        .filter(|n| matches!(n.tag_name().name(), "HardDisk" | "Image"))
        .collect::<Vec<_>>();
    let mut media = HashMap::new();
    for &medium in &registry {
        let id = attr(medium, "uuid");
        if id.is_empty() || media.insert(id, medium).is_some() {
            return Err("Missing or duplicate VirtualBox media UUID".into());
        }
    }
    peripherals(&mut tree, vm, hardware, &media)?;
    if !media.is_empty() {
        summary.push(format!(
            "{} registered {}",
            media.len(),
            if media.len() == 1 { "image" } else { "images" }
        ));
        media_inventory(&mut diagram, registry)?;
    }
    let mut report = diagram.finish()?;
    report.summary = summary.join(" · ");
    Ok(report)
}

fn peripherals(
    tree: &mut Topology<'_>,
    vm: Element<'_>,
    hardware: Element<'_>,
    media: &HashMap<&str, Element<'_>>,
) -> Result<(), String> {
    for section in
        children(vm, "StorageControllers").chain(children(hardware, "StorageControllers"))
    {
        for controller in children(section, "StorageController") {
            storage(tree, controller, media)?;
        }
    }
    for network in children(hardware, "Network") {
        for adapter in children(network, "Adapter") {
            nic(tree, adapter)?;
        }
    }
    Ok(())
}

fn media_inventory(diagram: &mut Diagram, registry: Vec<Element<'_>>) -> Result<(), String> {
    diagram.sheet("Media registry")?;
    let mut nodes = HashMap::new();
    for medium in registry {
        let parent = medium.parent().and_then(|p| nodes.get(&p.id()).copied());
        let label = first(&[attr(medium, "location"), attr(medium, "uuid"), "Medium"]);
        let detail = fields(&[
            ("UUID", attr(medium, "uuid")),
            ("Format", attr(medium, "format")),
            ("Type", attr(medium, "type")),
        ]);
        let index = diagram.node(label, medium.tag_name().name(), &detail, parent, None)?;
        nodes.insert(medium.id(), index);
    }
    Ok(())
}

fn add_hardware(
    tree: &mut Topology<'_>,
    hardware: Element<'_>,
    summary: &mut Vec<String>,
) -> Result<(), String> {
    let (cpu, ram) = quantities(hardware);
    for (quantity, unit, kind) in [(cpu, "vCPU", "Processor"), (ram, "MiB RAM", "Memory")] {
        if !quantity.is_empty() {
            let label = format!("{quantity} {unit}");
            tree.device(&label, kind, &label)?;
            summary.push(label);
        }
    }
    for display in children(hardware, "Display") {
        let label = first(&[attr(display, "controller"), "Display"]);
        let detail = fields(&[
            ("Video RAM (MiB)", attr(display, "VRAMSize")),
            ("Monitors", attr(display, "monitorCount")),
            ("3D", attr(display, "accelerate3D")),
        ]);
        tree.device(label, "Display", &detail)?;
    }
    Ok(())
}

fn storage(
    tree: &mut Topology<'_>,
    node: Element<'_>,
    media: &HashMap<&str, Element<'_>>,
) -> Result<(), String> {
    let name = first(&[attr(node, "name"), attr(node, "type"), "Controller"]);
    let detail = fields(&[
        ("Type", attr(node, "type")),
        ("Ports", attr(node, "PortCount")),
        ("Bootable", attr(node, "Bootable")),
    ]);
    let parent = tree.device(name, "Storage controller", &detail)?;
    for drive in children(node, "AttachedDevice") {
        let kind = first(&[attr(drive, "type"), "Drive"]);
        let uuid = children(drive, "Image")
            .next()
            .map_or("", |image| attr(image, "uuid"));
        let host = children(drive, "HostDrive")
            .next()
            .map_or("", |h| attr(h, "src"));
        let location = media.get(uuid).map_or("", |m| attr(*m, "location"));
        let format = media.get(uuid).map_or("", |m| attr(*m, "format"));
        let file = first(&[location, host])
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or_default();
        let label = first(&[file, kind]);
        let detail = fields(&[
            ("Port", attr(drive, "port")),
            ("Device", attr(drive, "device")),
            ("Image", location),
            ("Format", format),
            ("Media UUID", uuid),
            ("Host drive", host),
        ]);
        tree.attach(parent, label, kind, &detail)?;
    }
    Ok(())
}

fn nic(tree: &mut Topology<'_>, adapter: Element<'_>) -> Result<(), String> {
    let enabled = attr(adapter, "enabled");
    let slot = attr(adapter, "slot");
    let detail = fields(&[
        ("Type", attr(adapter, "type")),
        ("MAC", attr(adapter, "MACAddress")),
        ("Enabled", enabled),
        ("Cable connected", attr(adapter, "cable")),
    ]);
    let label = if matches!(enabled, "true" | "1") {
        format!("NIC {slot}")
    } else {
        format!("NIC {slot} · disabled")
    };
    let parent = tree.device(&label, "Network adapter", &detail)?;
    for mode in adapter
        .children()
        .filter(|n| n.is_element() && !named(*n, "DisabledModes"))
    {
        let kind = mode.tag_name().name();
        let label = first(&[attr(mode, "name"), attr(mode, "network"), kind]);
        tree.attach(parent, label, "Network", kind)?;
    }
    Ok(())
}

fn current(root: Element<'_>) -> Result<(Element<'_>, Element<'_>), String> {
    let vm = children(root, "Machine")
        .next()
        .ok_or("No VirtualBox machine")?;
    // Snapshot trees also have Hardware and StorageControllers. Only the
    // machine's direct children describe its current configuration.
    let hardware = children(vm, "Hardware")
        .next()
        .ok_or("Missing VirtualBox hardware")?;
    Ok((vm, hardware))
}

fn quantities(hardware: Element<'_>) -> (&str, &str) {
    let cpu = hardware
        .descendants()
        .find(|n| named(*n, "CPU"))
        .map_or("", |n| attr(n, "count"));
    let ram = children(hardware, "Memory")
        .next()
        .map_or("", |n| attr(n, "RAMSize"));
    (cpu, ram)
}
pub(super) fn inventory(root: Element<'_>) -> Result<Machine, String> {
    let (vm, hardware) = current(root)?;
    let (cpu, ram) = quantities(hardware);
    Ok(Machine {
        systems: 1,
        name: attr(vm, "name").into(),
        guest: attr(vm, "OSType").into(),
        hardware: attr(hardware, "version").into(),
        snapshots: Some(vm.descendants().filter(|n| named(*n, "Snapshot")).count()),
        cpus: cpu.parse().ok(),
        ram: ram.parse::<u64>().ok().and_then(|n| n.checked_mul(1 << 20)),
    })
}
