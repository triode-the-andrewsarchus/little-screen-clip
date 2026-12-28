use super::*;
use crate::system::overview::peripherals::tests::{assert_layout, snapshot};
use little_clip_core::{config::WorkbenchAppearance, palette::AppPalette};

fn trace() -> Document {
    let mut doc = snapshot(
        "Tracing facilities",
        "tracing",
        &[
            (
                "Passive inspection policy",
                "Only tracer configuration.",
                "",
            ),
            ("Permissions", "0700", ""),
            ("Owner", "0:0", ""),
        ],
    );
    doc.kind = Kind::Kernel {
        filesystem: Filesystem::Trace,
    };
    doc.facts[1].interface = true;
    doc.facts[2].interface = true;
    for (key, name) in [
        ("Configured tracer", "current_tracer"),
        ("Ring-buffer recording", "tracing_on"),
        ("Interface directory inventory", ""),
    ] {
        doc.facts.push(Fact::failure(
            key,
            doc.path.join(name),
            std::io::ErrorKind::PermissionDenied.into(),
        ));
    }
    doc.topology.as_mut().unwrap().coverage = Outcome::PermissionDenied;
    doc
}

#[test]
fn tracing_failures_are_grouped_without_exposing_retained_values() {
    let mut doc = trace();
    doc.facts[3].retained = true;
    doc.facts[3].value = Some("stale tracer".into());
    let ctx = egui::Context::default();
    let c = WorkbenchColors::from_palette(&AppPalette::for_appearance(WorkbenchAppearance::Dark));
    let frame = clip_ui::test_support::run_frame(&ctx, Default::default(), |ctx| {
        ctx.root_ui(|ui| assert!(inspector(ui, &doc, c, &mut Focus::default())));
    });
    let text = frame
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Text(text) => Some(text.galley.text()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join(" ");
    assert_eq!(text.matches("Permission denied").count(), 1, "{text}");
    assert!(text.contains("3 checks") && text.contains("Ring-buffer recording"));
    assert!(!text.contains("stale tracer"));
    assert_eq!(
        doc.facts
            .iter()
            .filter(|f| f.outcome == Outcome::PermissionDenied)
            .count(),
        3
    );
}

#[test]
fn a_directory_sample_is_distinct_from_its_visible_links_or_an_unavailable_listing() {
    use crate::system::{kernel_state::EntryTypes, overview::testing};
    use egui_kittest::kittest::Queryable;
    let mut doc = testing::sysfs_fixture(
        std::path::Path::new("/fixture/config"),
        "Interfaces",
        "Interface directories",
    );
    doc.kind = Kind::Kernel {
        filesystem: Filesystem::Config,
    };
    doc.facts = vec![
        Fact::text(
            "Passive inspection policy",
            "Metadata only",
            doc.path.clone(),
        ),
        Fact::text(
            "Inventory coverage",
            "At most 128 entries",
            doc.path.clone(),
        ),
    ];
    let tree = doc.topology.as_mut().unwrap();
    tree.coverage = Outcome::Truncated;
    tree.entry_types = Some(EntryTypes {
        directories: 24,
        files: 8,
        links: 2,
        other: 1,
        unknown: 1,
    });
    assert_layout(&doc, strip, inspector);
    for width in [248., 890.] {
        let mut ui = testing::panel(&doc, width);
        ui.run();
        ui.get_by_label("Directory sample");
        ui.get_by_label_contains("Inspect Subdirectories · 24")
            .click();
        ui.run();
        assert_eq!(ui.state().query, "Inventory coverage");
    }
    let failed = trace();
    let mut ui = testing::panel(&failed, 276.);
    ui.run();
    ui.get_by_label_contains("No directory listing");
    assert!(ui.query_by_label("Directory sample").is_none());
    assert!(
        kernel::readings(&doc, Filesystem::Config)
            .iter()
            .any(|(label, value)| *label == "Regular files" && value == "8")
    );
    doc.topology.as_mut().unwrap().retained = true;
    assert!(
        !kernel::readings(&doc, Filesystem::Config)
            .iter()
            .any(|(label, _)| *label == "Regular files")
    );
}

#[test]
fn platform_layouts_fit_both_themes_and_narrow_views() {
    let mut wmi = snapshot(
        "Firmware/platform relationships",
        "wmi",
        &[
            ("WMI registered firmware device", "WMI", ""),
            (
                "WMI interface GUID",
                "12345678-1234-5678-ABCD-123456789ABC",
                "guid",
            ),
            ("WMI instance count", "4", "instance_count"),
            ("Registered driver binding", "example-driver", "driver"),
        ],
    );
    wmi.topology.as_mut().unwrap().summary = "WMI interface · Driver example-driver".into();
    for doc in [
        wmi,
        trace(),
        snapshot(
            "Machine firmware identity",
            "dmi",
            &[
                (
                    "System product/model",
                    "System Product Name",
                    "product_name",
                ),
                (
                    "Board manufacturer",
                    "Example Manufacturer International",
                    "board_vendor",
                ),
                ("Board model", "Board-123", "board_name"),
                ("BIOS/UEFI version", "7.4", "bios_version"),
            ],
        ),
        snapshot(
            "EFI interfaces",
            "efi",
            &[
                ("EFI presence", "Present", ""),
                ("EFI firmware ABI width", "64-bit", "fw_platform_size"),
                ("EFI variable interface", "Exposed", "efivars"),
            ],
        ),
        snapshot(
            "Device-tree hierarchy",
            "uart",
            &[
                ("Device-tree node name", "uart", ""),
                ("DT compatible", "vendor,uart", "compatible"),
            ],
        ),
    ] {
        assert_layout(&doc, strip, inspector);
    }
}
