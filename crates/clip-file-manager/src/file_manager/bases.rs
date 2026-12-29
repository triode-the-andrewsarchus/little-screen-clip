//! The strip summarizes the definition without scanning nearby notes.
use super::media::{PreviewData, PreviewPayload};
use crate::{
    icons::Icon,
    shell::StudioShell,
    text_preview::{InlineTextPreview, TextPreviewData},
    ui_appearance::WorkbenchColors,
};
use clip_file_formats::bases::{Base, Snapshot};
use clip_studios::text_preview::BasePreview;
use little_clip_core::{eda::CompanionScope, palette::AppPalette};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub(super) struct Summary {
    views: Vec<String>,
    fields: Vec<String>,
    filter: String,
}
impl Summary {
    pub fn heap_bytes(&self) -> usize {
        self.filter.capacity()
            + self
                .views
                .iter()
                .chain(&self.fields)
                .map(|s| size_of::<String>() + s.capacity())
                .sum::<usize>()
    }
}

fn brief(text: &str) -> String {
    let mut value: String = text.chars().take(50).collect();
    if value.len() < text.len() {
        value.push('…')
    }
    value
}

pub(super) fn load(path: &Path, token: &AtomicBool, _scope: CompanionScope) -> PreviewData {
    let mut data = PreviewData::new(String::new(), "Obsidian Base".into(), Icon::Text);
    if token.load(Ordering::Relaxed) {
        return data;
    }
    match Base::read(path).and_then(|s| Base::parse(&s)) {
        Ok(base) => {
            let first = &base.views[0];
            data.detail = format!(
                "Obsidian Base · {} views · {} properties · {} formulas",
                base.views.len(),
                first.order.len(),
                base.formulas.len()
            );
            let filter = base.criteria(first);
            data.payload = PreviewPayload::ObsidianBase(Arc::new(Summary {
                views: base
                    .views
                    .iter()
                    .map(|v| format!("{} · {}", brief(&v.name), brief(&v.kind)))
                    .collect(),
                fields: first
                    .order
                    .iter()
                    .map(|key| brief(base.label(key)))
                    .collect(),
                filter,
            }));
        }
        Err(e) => data.detail = e,
    }
    data
}

pub(super) fn show_list(
    ui: &egui::Ui,
    strip: egui::Rect,
    summary: &Summary,
    colors: WorkbenchColors,
) {
    use egui::{Align2, FontId, Rect, Stroke, pos2, vec2};
    if strip.width() < 30. || strip.height() < 12. {
        return;
    }
    let paint = ui.painter_at(strip);
    paint.rect_filled(strip, 4., colors.recessed);
    let views = (strip.width() * 0.28).min(225.);
    let left = Rect::from_min_max(strip.min, pos2(strip.left() + views, strip.bottom()));
    let p = paint.with_clip_rect(left.intersect(paint.clip_rect()));
    let height = if strip.height() > 55. {
        22.
    } else {
        strip.height() / 2.
    };
    for (index, label) in summary.views.iter().enumerate() {
        let top = left.top() + height * index as f32;
        if top + height > left.bottom() {
            break;
        }
        let rect = Rect::from_min_size(pos2(left.left(), top), vec2(views, height));
        if index == 0 {
            p.rect_filled(rect, 3., colors.raised);
            p.rect_filled(
                Rect::from_min_size(rect.min, vec2(3., height)),
                1.,
                colors.accent,
            );
        }
        p.text(
            rect.left_center() + vec2(9., 0.),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(12.),
            if index == 0 {
                colors.text_primary
            } else {
                colors.text_secondary
            },
        );
    }
    let grid = Rect::from_min_max(left.right_top() + vec2(6., 0.), strip.max);
    let n = summary
        .fields
        .len()
        .min((grid.width() / 86.).max(1.) as usize);
    let width = grid.width() / n as f32;
    for (i, name) in summary.fields.iter().take(n).enumerate() {
        let rect = Rect::from_min_size(grid.min + vec2(i as f32 * width, 0.), vec2(width, height));
        paint.rect_filled(rect.shrink(1.), 2., colors.panel);
        paint
            .with_clip_rect(rect.intersect(paint.clip_rect()))
            .text(
                rect.left_center() + vec2(6., 0.),
                Align2::LEFT_CENTER,
                name,
                FontId::proportional(12.),
                colors.text_primary,
            );
    }
    let y = grid.top() + height;
    paint.line_segment(
        [pos2(grid.left(), y), pos2(grid.right(), y)],
        Stroke::new(1., colors.border),
    );
    paint.text(
        pos2(grid.left() + 6., y + height * 0.55),
        Align2::LEFT_CENTER,
        &summary.filter,
        FontId::monospace(11.),
        colors.text_secondary,
    );
}

pub(super) struct Viewer {
    preview: BasePreview,
    source: InlineTextPreview,
    show_source: bool,
}

impl Viewer {
    pub fn load(path: &Path, token: &AtomicBool, scope: CompanionScope) -> Result<Self, String> {
        Self::from_snapshot(Snapshot::load(path, token, scope)?)
    }

    pub fn from_snapshot(snapshot: Snapshot) -> Result<Self, String> {
        let source = InlineTextPreview::new(
            TextPreviewData::from_source(Arc::new(snapshot.source.clone()), Some("yaml")),
            egui::vec2(800., 500.),
        );
        Ok(Self {
            preview: BasePreview::new(snapshot, None)?,
            source,
            show_source: false,
        })
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, close: &mut bool, palette: &AppPalette) {
        StudioShell::new("Obsidian Base", Icon::Text, palette, close)
            .with_badge("Read only", None)
            .render_header(ui, |ui| {
                clip_ui::buttons::choice(ui, &mut self.show_source, true, "Source");
                clip_ui::buttons::choice(ui, &mut self.show_source, false, "Views");
            });
        if self.show_source {
            self.source
                .resize(ui.available_size().max(egui::vec2(1., 1.)));
            self.source.show(ui, palette);
        } else {
            self.preview.ui(ui, ui.available_height());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn strip_identifies_each_view_and_first_view_column_aliases() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("Books.base");
        std::fs::write(&path,"properties:\n  file.name: {displayName: Book}\nviews:\n  - type: table\n    name: Reading\n    order: [file.name, author]\n  - type: cards\n    name: Shelf\n").unwrap();
        let token = AtomicBool::new(false);
        let data = load(&path, &token, CompanionScope::SourceOnly);
        let summary = data.obsidian_base().unwrap();
        assert_eq!(summary.views, ["Reading · table", "Shelf · cards"]);
        assert_eq!(summary.fields, ["Book", "author"]);
        assert!(Viewer::load(&path, &token, CompanionScope::Local).is_ok());
    }
}
