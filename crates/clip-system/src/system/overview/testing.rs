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
pub(in crate::system) fn panel(doc: &Document, width: f32) -> Harness<'_, Focus> {
    let builder = Harness::builder()
        .allow_missing_glyphs()
        .with_context_setup(clip_ui::ui_ext::configure_workbench_style);
    dashboard(doc, vec2(width, 1420.0), None, builder)
}

// A strip has its own clip inside the same list row as links and file actions.
// Check text clipping in both appearances before making domain-specific assertions.
pub(in crate::system) struct Strip {
    pub rect: egui::Rect,
    pub colors: WorkbenchColors,
    pub shapes: Vec<egui::epaint::ClippedShape>,
    pub labels: Vec<String>,
}

pub(in crate::system) fn strips<const N: usize>(
    widths: [f32; N],
    paint: impl Fn(&mut egui::Ui, egui::Rect, WorkbenchColors, &little_clip_core::palette::AppPalette),
) -> Vec<Strip> {
    strip_frames(widths, 42., paint)
}

/// Exercise the headline, freshness badge and preview together in a full file row.
pub(in crate::system) fn full_strips(doc: &Document, widths: [f32; 3]) -> Vec<Strip> {
    strip_frames(widths, 68., |ui, rect, c, palette| {
        crate::system::strip::paint(ui, rect, doc, c, palette);
    })
}

fn strip_frames<const N: usize>(
    widths: [f32; N],
    height: f32,
    paint: impl Fn(&mut egui::Ui, egui::Rect, WorkbenchColors, &little_clip_core::palette::AppPalette),
) -> Vec<Strip> {
    use little_clip_core::{config::WorkbenchAppearance, palette::AppPalette};
    let mut strips = Vec::new();
    for appearance in [WorkbenchAppearance::Light, WorkbenchAppearance::Dark] {
        let palette = AppPalette::for_appearance(appearance);
        let colors = WorkbenchColors::from_palette(&palette);
        for width in widths {
            let rect = egui::Rect::from_min_size(egui::pos2(20., 40.), vec2(width, height));
            let frame = clip_ui::test_support::run_frame(
                &egui::Context::default(),
                Default::default(),
                |ctx| {
                    ctx.root_ui(|ui| paint(ui, rect, colors, &palette));
                },
            );
            let labels = frame
                .shapes
                .iter()
                .filter_map(|s| {
                    let egui::Shape::Text(t) = &s.shape else {
                        return None;
                    };
                    assert!(
                        rect.contains_rect(s.clip_rect),
                        "Text outside {rect:?} in {appearance:?}"
                    );
                    assert_eq!(t.galley.rows.len(), 1, "Wrapped text in {rect:?}");
                    Some(t.galley.job.text.clone())
                })
                .collect();
            strips.push(Strip {
                rect,
                colors,
                shapes: frame.shapes,
                labels,
            });
        }
    }
    strips
}
