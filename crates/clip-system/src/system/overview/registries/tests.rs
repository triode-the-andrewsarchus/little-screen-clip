//! Exercise the accepted worker snapshot with interactive egui controls.
use super::*;
use crate::system::{
    buses::Registration,
    overview::testing::{panel, sysfs_fixture},
};
use egui_kittest::{Harness, kittest::Queryable};

#[test]
fn sort_by_count_keeps_the_correct_target_on_narrow_and_wide_panels() {
    let temp = tempfile::tempdir().unwrap();
    let mut doc = sysfs_fixture(
        temp.path(),
        "Bus registration inventory",
        "Bus registration inventory",
    );
    doc.facts
        .push(Fact::text("Directory purpose", "Buses", temp.path().into()));
    let mut tree = doc.topology.take().unwrap();
    for (bus, primary, drivers) in [("alpha", 12, 7), ("beta", 18, 4)] {
        let path = temp.path().join(bus);
        std::fs::create_dir(&path).unwrap();
        buses::add(&mut tree, &mut doc, path.clone(), bus.into(), Some(0));
        // Only the navigation binding is under test. Fixtures have real
        // metadata identities but live outside sysfs.
        doc.relations.last_mut().unwrap().system = true;
        for (field, label, count) in [
            ("devices", "Registered device names", primary),
            ("drivers", "Driver directories", drivers),
        ] {
            let mut fact = Fact::text(
                format!("{bus} · {label}"),
                count.to_string(),
                path.join(field),
            );
            fact.origin = "sysfs registration count".into();
            fact.semantic = Some(Value::Integer(count));
            doc.facts.push(fact);
        }
    }
    doc.topology = Some(tree);
    for width in [266.0, 930.0] {
        let mut ui = panel(&doc, width);
        ui.run();
        let above = |ui: &Harness<'_, Focus>, first, second| {
            assert!(ui.get_by_label(first).rect().min.y < ui.get_by_label(second).rect().min.y);
        };
        above(&ui, "alpha", "beta");
        ui.get_by_label("Most names").click();
        ui.run();
        above(&ui, "beta", "alpha");
        ui.get_by_label("Most drivers").click();
        ui.run();
        above(&ui, "alpha", "beta");
        ui.get_by_label("beta").click();
        ui.run();
        let selected = ui.state().inspect.as_ref().unwrap();
        assert_eq!(selected.target, temp.path().join("beta"));
        selected.verify_metadata().unwrap();
    }
    doc.topology.as_mut().unwrap().retained = true;
    assert!(!applies(&doc));
}

#[test]
fn ten_bit_cells_preserve_every_matching_address_and_never_open_an_arbitrary_member() {
    let mut doc = sysfs_fixture(
        Path::new("/fixture/i2c-4"),
        "I²C adapter",
        "Registered bus devices",
    );
    doc.facts.push(Fact::text(
        "Registered controller",
        "Fixture",
        doc.path.clone(),
    ));
    doc.facts
        .push(Fact::text("Registered bus number", "4", doc.path.clone()));
    let entries = [
        (7, 0x20, "Clock"),
        (10, 0x202, "Sensor"),
        (10, 0x205, "Display"),
    ];
    doc.topology.as_mut().unwrap().addresses = Some(
        entries
            .into_iter()
            .map(|(bits, address, label)| Registration {
                address,
                bits,
                target: false,
                label: label.into(),
                path: doc.path.join(format!("n{address}")),
                selected: false,
            })
            .collect(),
    );
    for width in [266.0, 930.0] {
        let mut ui = panel(&doc, width);
        ui.run();
        ui.get_by_label("Clock");
        ui.get_by_label("Filter 10-bit registrations at 0x200")
            .click();
        ui.run();
        assert!(ui.state().inspect.is_none());
        ui.get_by_label("Sensor");
        ui.get_by_label("Display");
        assert!(ui.query_by_label("Clock").is_none());
        ui.get_by_label("Show all").click();
        ui.run();
        ui.get_by_label("Clock");
    }
}

#[test]
fn parameter_names_filter_permissions_without_offering_to_read_values() {
    let mut doc = sysfs_fixture(
        Path::new("/fixture/module/example"),
        "Kernel module object",
        "Module/driver relationships",
    );
    let path = doc.path.join("parameters/token");
    let mut fact = Fact::text("Parameter token", "Permissions 0600 · value not read", path);
    fact.origin = "Module parameter permissions".into();
    fact.outcome = Outcome::NotRequested;
    fact.semantic = Some(Value::Text("0600".into()));
    doc.facts.push(fact);
    let mut ui = panel(&doc, 270.0);
    ui.run();
    ui.get_by_label("0600");
    ui.get_by_label("token").click();
    ui.run();
    assert_eq!(ui.state().query, "Parameter token");
    assert!(ui.state().inspect.is_none());
}
