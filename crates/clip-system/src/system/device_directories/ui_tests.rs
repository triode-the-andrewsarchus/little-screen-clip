//! Exercise the rendered directory controls with owned links and captured snapshots.
use super::{tests::document, *};
use crate::system::overview::{self, Focus};
use clip_ui::ui_appearance::{WorkbenchColors, palette_for_ui};
use egui::{Rect, pos2, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use little_clip_core::config::WorkbenchAppearance;
use std::os::unix::fs::symlink;

#[test]
fn alias_filter_and_selection_keep_the_original_target_bound_to_its_exact_path() {
    let temp = tempfile::tempdir().unwrap();
    for name in ["by-id", "by-path"] {
        std::fs::create_dir(temp.path().join(name)).unwrap();
    }
    let direct = temp.path().join("by-id/first");
    let alias = temp.path().join("by-path/selected");
    symlink("/dev/null", &direct).unwrap();
    symlink("/dev/zero", &alias).unwrap();
    let mut doc = document(temp.path());
    collect_role(&mut doc, Role::Aliases(1));
    let encoded = serde_json::to_vec(&doc).unwrap();
    let doc: Document = serde_json::from_slice(&encoded).unwrap();
    assert!(doc.panoramic());
    std::fs::remove_file(&alias).unwrap();
    symlink("/dev/null", &alias).unwrap();
    for width in [265.0, 960.0] {
        let mut harness = Harness::builder()
            .with_size(vec2(width, 620.0))
            .build_ui_state(
                |ui, focus| {
                    let colors = WorkbenchColors::from_palette(palette_for_ui(ui));
                    assert!(overview::dashboard(
                        ui,
                        &doc,
                        colors,
                        focus,
                        &Default::default()
                    ));
                    assert!(ui.min_rect().width() <= width + 1.0);
                },
                Focus::default(),
            );
        harness.run();
        harness.get_by_label("first");
        harness.get_by_label_contains("/dev/zero").click();
        harness.run();
        harness.get_by_label("selected");
        harness.get_by_label_contains("by-id  ").click();
        harness.run();
        harness.get_by_label("first");
        assert!(harness.query_by_label("selected").is_none());
        harness.get_by_label_contains("by-path  ").click();
        harness.run();
        harness.get_by_label("selected").click();
        harness.run();
        let relation = harness.state().inspect.as_ref().unwrap();
        assert_eq!(relation.target, alias);
        assert!(relation.verify_metadata().is_err());
    }
}

fn inputs(count: usize) -> Document {
    let temp = tempfile::tempdir().unwrap();
    let mut doc = document(temp.path());
    let mut tree = Topology::directory(
        "Input-device interfaces",
        Role::Registered(Family::Input),
        Outcome::Observed,
    );
    let child = crate::system::worker::interface(Path::new("/dev/null")).unwrap();
    for i in 0..count {
        let parent = buses::add(
            &mut tree,
            &mut doc,
            temp.path().join(format!("input{i}")),
            "Input device".into(),
            None,
        );
        for j in 0..6 {
            buses::add(
                &mut tree,
                &mut doc,
                temp.path().join(format!("{i}-{j}")),
                "Registered peer".into(),
                Some(parent),
            );
        }
        tree.record_group(parent, format!("Keypad {i}"));
        let path = temp.path().join(format!("event{i}"));
        tree.add_member(
            &mut doc,
            Relation::observed_interface("Event interface", path, &child),
            Some(parent),
            "Event interface".into(),
        );
    }
    doc.topology = Some(tree);
    doc
}

#[test]
fn wide_catalog_presents_a_selectable_page_of_groups_with_independent_access_links() {
    let doc = inputs(22);
    let mut harness = Harness::builder()
        .with_size(vec2(935.0, 540.0))
        .with_context_setup(clip_ui::ui_ext::configure_workbench_style)
        .build_ui_state(
            |ui, focus| {
                let colors = WorkbenchColors::from_palette(palette_for_ui(ui));
                assert!(overview::dashboard(
                    ui,
                    &doc,
                    colors,
                    focus,
                    &Default::default()
                ));
            },
            Focus::default(),
        );
    harness.run();
    harness.get_by_label_contains("Keypad 7").click();
    harness.run();
    harness.get_by_label("event7").click();
    harness.run();
    assert_eq!(
        harness.state().inspect.as_ref().unwrap().target,
        doc.path.join("event7")
    );
}

#[test]
fn strip_counts_only_registered_input_groups_even_with_many_related_objects() {
    let mut doc = inputs(4);
    assert_eq!(
        overview::headline(&doc).unwrap(),
        "4 input-device groups · 4 access nodes"
    );
    for appearance in [WorkbenchAppearance::Light, WorkbenchAppearance::Dark] {
        let colors = WorkbenchColors::from_palette(&clip_ui::ui_appearance::palette(appearance));
        for width in [48.0, 206.0, 690.0] {
            let rect = Rect::from_min_size(pos2(10.0, 12.0), vec2(width, 41.0));
            let output = clip_ui::test_support::run_frame(
                &egui::Context::default(),
                Default::default(),
                |ctx| {
                    ctx.root_ui(|ui| assert!(overview::strip(ui, rect, &doc, colors)));
                },
            );
            let mut labels = Vec::new();
            for shape in output.shapes {
                if let egui::Shape::Text(text) = shape.shape {
                    assert!(rect.contains_rect(shape.clip_rect));
                    assert_eq!(text.galley.rows.len(), 1);
                    labels.push(text.galley.text().to_owned());
                }
            }
            assert!(labels.iter().any(|s| s.contains("Keypad")), "{labels:?}");
            if width == 206.0 {
                assert!(labels.iter().any(|s| s == "+3"), "{labels:?}");
            }
        }
    }
    doc.topology.as_mut().unwrap().retained = true;
    assert!(!doc.panoramic());
    assert!(overview::headline(&doc).is_none());
}
