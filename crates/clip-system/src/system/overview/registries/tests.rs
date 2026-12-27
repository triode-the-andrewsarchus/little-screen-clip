//! Exercise the accepted worker snapshot with interactive egui controls.
use super::*;
use crate::system::buses::{Node, Registration};
use clip_ui::ui_appearance::palette_for_ui;
use egui::vec2;
use egui_kittest::{Harness, kittest::Queryable};

pub(in crate::system::overview) fn fixture(path: &Path, title: &str, heading: &str) -> Document {
    let mut doc = crate::system::retained_provenance_fixture();
    doc.path = path.into();
    doc.title = title.into();
    doc.interface_directory = true;
    doc.kind = Kind::Kernel {
        filesystem: Filesystem::Sysfs,
    };
    doc.relations.clear();
    doc.facts.clear();
    let mut tree = Topology::new(heading, heading.into());
    tree.nodes.push(Node {
        path: path.into(),
        label: title.into(),
        parent: None,
    });
    doc.topology = Some(tree);
    doc
}

pub(in crate::system::overview) fn panel(doc: &Document, width: f32) -> Harness<'_, Focus> {
    Harness::builder()
        .allow_missing_glyphs()
        .with_size(vec2(width, 1420.0))
        .with_context_setup(clip_ui::ui_ext::configure_workbench_style)
        .build_ui_state(
            move |ui, focus| {
                let colors = WorkbenchColors::from_palette(palette_for_ui(ui));
                assert!(crate::system::overview::dashboard(
                    ui,
                    doc,
                    colors,
                    focus,
                    &Default::default()
                ));
                assert!(
                    ui.min_rect().width() <= width + 1.0,
                    "Panel {:?} at {width}",
                    ui.min_rect()
                );
            },
            Focus::default(),
        )
}

#[test]
fn sort_by_count_keeps_the_correct_target_on_narrow_and_wide_panels() {
    let temp = tempfile::tempdir().unwrap();
    let mut doc = fixture(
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
    let mut doc = fixture(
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
    let mut doc = fixture(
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
