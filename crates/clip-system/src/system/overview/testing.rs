//! Interactive tests exercise the same dashboard dispatch as the inspector.
use super::{Comparison, Document, Focus};
use crate::system::buses::{Node, Topology};
use clip_ui::ui_appearance::{WorkbenchColors, palette_for_ui};
use egui::{Vec2, vec2};
use egui_kittest::{Harness, HarnessBuilder};
use little_clip_core::kernel_interface::{Filesystem, Kind};
use std::path::Path;

pub(super) fn sysfs_fixture(path: &Path, title: &str, heading: &str) -> Document {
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

/// Keep the existing comparison across frames and verify the width after every click.
pub(in crate::system) fn dashboard<'a>(
    doc: &'a Document,
    size: Vec2,
    history: Option<&'a Comparison>,
    builder: HarnessBuilder<Focus>,
) -> Harness<'a, Focus> {
    let empty = Comparison::default();
    builder.with_size(size).build_ui_state(
        move |ui, focus| {
            let colors = WorkbenchColors::from_palette(palette_for_ui(ui));
            assert!(super::dashboard(
                ui,
                doc,
                colors,
                focus,
                history.unwrap_or(&empty)
            ));
            assert!(
                ui.min_rect().width() <= size.x + 1.0,
                "{} exceeded {} pixels with {:?}",
                doc.path.display(),
                size.x,
                ui.min_rect()
            );
        },
        Focus::default(),
    )
}

/// Tall workbench panels can include glyphs outside the built-in test fonts.
pub(super) fn panel(doc: &Document, width: f32) -> Harness<'_, Focus> {
    let builder = Harness::builder()
        .allow_missing_glyphs()
        .with_context_setup(clip_ui::ui_ext::configure_workbench_style);
    dashboard(doc, vec2(width, 1420.0), None, builder)
}
