//! Hardware-independent snapshots for source scope and navigation behavior.
use super::super::testing::{panel, sysfs_fixture};
use super::*;
use crate::system::model::Value;
use egui_kittest::kittest::Queryable;

fn pci() -> Document {
    let mut doc = sysfs_fixture(
        Path::new("/fixture/pci/0000:02:00.0"),
        "PCI/PCIe device",
        "PCI/PCIe topology",
    );
    doc.facts = vec![
        Fact::text("PCI address", "0000:02:00.0", doc.path.clone()),
        Fact::text("PCI domain", "0x0000", doc.path.clone()),
        Fact::text(
            "Model (device database)",
            "Wrong parent",
            doc.path.parent().unwrap().into(),
        ),
        Fact::text("Model (device database)", "Endpoint", doc.path.clone()),
        Fact::text(
            "Negotiated link speed",
            "8.0 GT/s PCIe",
            doc.path.join("current_link_speed"),
        ),
        Fact::text(
            "Maximum link speed",
            "16.0 GT/s PCIe",
            doc.path.join("max_link_speed"),
        ),
    ];
    for (key, field, value) in [
        ("Negotiated link width", "current_link_width", 8),
        ("Maximum link width", "max_link_width", 16),
    ] {
        let mut fact = Fact::text(key, value.to_string(), doc.path.join(field));
        fact.semantic = Some(Value::Integer(value));
        doc.facts.push(fact);
    }
    doc.stamp_fact_generations();
    doc
}

#[test]
fn pci_links_and_address_controls_use_the_selected_function() {
    let doc = pci();
    assert_eq!(headline(&doc).as_deref(), Some("0000:02:00.0 · Endpoint"));
    for width in [254.0, 915.0] {
        let mut ui = panel(&doc, width);
        ui.run();
        ui.get_by_label("×8 / ×16");
        ui.get_by_label("8 / 16 GT/s");
        ui.get_by_label("Address fields").click();
        ui.run();
        ui.get_by_label_contains("Inspect Domain").click();
        ui.run();
        assert_eq!(ui.state().query, "PCI domain");
        ui.get_by_label("Signaling rate").click();
        ui.run();
        assert_eq!(ui.state().query, "link speed");
    }
}

#[test]
fn pci_comparisons_drop_stale_incoherent_and_parent_link_readings() {
    for variation in ["generation", "parent", "retained", "invalid"] {
        let mut doc = pci();
        for fact in doc
            .facts
            .iter_mut()
            .filter(|f| f.label.starts_with("Maximum link"))
        {
            match variation {
                "generation" => fact.observed_generation = Some(12),
                "parent" => fact.source = doc.path.parent().unwrap().join("wrong_function"),
                "retained" => {
                    fact.retained = true;
                    fact.outcome = Outcome::TimedOut;
                }
                _ => {
                    fact.semantic = Some(Value::Integer(2));
                    fact.value = Some("NaN GT/s".into());
                }
            }
        }
        let mut ui = panel(&doc, 660.0);
        ui.run();
        assert!(ui.query_by_label("PCIe lanes").is_none());
        assert!(ui.query_by_label("Signaling rate").is_none());
    }
    let mut doc = pci();
    doc.topology.as_mut().unwrap().retained = true;
    assert!(page(&doc).is_none());
    doc.topology.as_mut().unwrap().retained = false;
    doc.interface_directory = false;
    assert!(page(&doc).is_none());
}

#[test]
fn vfio_access_is_scoped_to_the_device_while_standalone_groups_stay_in_the_catalog() {
    let group = Path::new("/fixture/groups/15");
    let mut doc = sysfs_fixture(group, "VFIO/IOMMU group", "IOMMU group membership");
    doc.topology.as_mut().unwrap().coverage = Outcome::PermissionDenied;
    doc.facts = vec![
        Fact::text("IOMMU group number", "15", group.into()),
        Fact::failure(
            "IOMMU membership",
            group.join("devices"),
            std::io::ErrorKind::PermissionDenied.into(),
        ),
    ];
    assert!(page(&doc).is_none());
    assert!(super::super::catalog::applies(&doc));
    doc.path = "/fixture/vfio/15".into();
    doc.interface_directory = false;
    doc.kind = Kind::Character {
        major: 240,
        minor: 15,
    };
    for (key, value) in [("Permissions", "0660"), ("Owner", "101:102")] {
        let mut fact = Fact::text(key, value, doc.path.clone());
        fact.interface = true;
        doc.facts.push(fact);
    }
    let mut ui = panel(&doc, 270.0);
    ui.run();
    ui.get_by_label_contains("Partial membership · Permission denied");
    ui.get_by_label("Character device · 240:15");
    ui.get_by_label_contains("Inspect IOMMU group · 15");
    ui.get_by_label_contains("Inspect Permissions · 0660");
    ui.get_by_label_contains("Inspect Owner · UID:GID · 101:102");
}

#[test]
fn a_conventional_vfio_control_node_cannot_imply_a_registered_device_or_group() {
    let mut doc = crate::system::worker::interface(Path::new("/dev/null")).unwrap();
    doc.path = "/dev/vfio/vfio".into();
    doc.relations.clear();
    doc.kind = Kind::Character {
        major: 10,
        minor: 196,
    };
    crate::system::vfio::unmapped(&mut doc);
    for frame in super::super::testing::full_strips(&doc, [158., 360., 640.]) {
        assert!(frame.labels.iter().any(|s| s == "10:196"));
        if frame.rect.width() > 300. {
            assert!(frame.labels.iter().any(|s| s == "Not exposed"));
        }
    }
    for width in [212., 860.] {
        let mut ui = panel(&doc, width);
        ui.run();
        ui.get_by_label("VFIO container control");
        ui.get_by_label_contains("Only the device node was found");
        ui.get_by_label_contains("Inspect Sysfs registration · Not exposed")
            .click();
        ui.run();
        assert_eq!(ui.state().query, "VFIO registration");
    }
    doc.path = "/dev/vfio/other".into();
    assert!(page(&doc).is_none());
}

#[test]
fn legacy_line_marker_is_bounded_by_the_captured_controller_geometry() {
    let mut doc = sysfs_fixture(
        Path::new("/fixture/gpio515"),
        "Exported GPIO line",
        "GPIO/PWM registration",
    );
    for (label, field, value) in [
        ("Legacy GPIO base", "base", 512),
        ("GPIO line count", "ngpio", 16),
        ("GPIO line offset", "offset", 3),
    ] {
        let mut fact = Fact::text(label, value.to_string(), doc.path.join(field));
        fact.semantic = Some(Value::Integer(value));
        doc.facts.push(fact);
    }
    {
        let mut ui = panel(&doc, 255.0);
        ui.run();
        ui.get_by_label("Legacy GPIO range · 512–527");
        ui.get_by_label_contains("Marked line 515");
    }
    doc.facts[1].semantic = Some(Value::Integer(0));
    let mut ui = panel(&doc, 255.0);
    ui.run();
    assert!(ui.query_by_label_contains("Marked line").is_none());
}

#[test]
fn pci_window_sizes_are_bound_to_the_resource_fact_selected_by_the_user() {
    let mut doc = pci();
    let mut window = Fact::text(
        "Resource/BAR metadata",
        "BAR2 · memory · 1 KiB",
        doc.path.join("resource"),
    );
    window.origin = "PCI resource 2 · BAR2".into();
    window.semantic = Some(Value::Integer(1024));
    doc.facts.push(window);
    let mut ui = panel(&doc, 255.0);
    ui.run();
    ui.get_by_label_contains("Resource windows").click();
    ui.run();
    ui.get_by_label_contains("BAR2 · memory").click();
    ui.run();
    assert_eq!(ui.state().query, "PCI resource 2 · BAR2");
}
