//! Non-interactive saved content while Office conversion runs separately.
use super::{Entry, Icon, Pages, Path, PreviewData, Source, WorkbenchColors};
use crate::file_manager::{filesystem, shelf::preview::Ready};
use egui::{Align2, FontId, Rect, Ui, vec2};
use std::sync::atomic::AtomicBool;
use uuid::Uuid;

pub(in crate::file_manager) fn load(path: &Path, revision: u64, token: &AtomicBool) -> PreviewData {
    let mut data = PreviewData::new(String::new(), String::new(), Icon::Pdf);
    if filesystem::check_revision(path, revision).is_ok()
        && let Some(summary) = little_clip_core::document::office_summary(path, token)
        && filesystem::check_revision(path, revision).is_ok()
    {
        data.image = summary.thumbnail;
        data.detail = summary.label.into();
        data.text = summary.excerpt;
    }
    data
}

impl Pages {
    pub(super) fn request_summary(&mut self, entry: &Entry, identity: Uuid) {
        if self.summaries.get(&entry.path) != Some(&identity)
            && let Some(old) = self.summaries.insert(entry.path.clone(), identity)
        {
            self.cache.invalidate(old);
        }
        if self.cache.needs(identity) {
            self.cache.request(
                identity,
                Source::OfficeSummary(entry.path.clone(), entry.revision)
                    .checked(&entry.path, &self.context),
            );
        }
    }

    // An excerpt can outlive pagination, but never a source change or the
    // first rendered page. It cannot activate a page hover or copy action.
    pub(super) fn waiting_summary(&mut self, path: &Path, identity: Uuid) -> Option<&Ready> {
        let id = *self.summaries.get(path)?;
        let page_ready = self.files.get(path)?.pages.values().any(|page| {
            self.cache
                .get(*page)
                .is_some_and(|ready| ready.texture.is_some())
        });
        if id != identity || page_ready {
            self.summaries.remove(path);
            self.cache.invalidate(id);
            return None;
        }
        self.summary(path)
    }

    pub(in crate::file_manager) fn summary(&self, path: &Path) -> Option<&Ready> {
        let ready = self.cache.get(*self.summaries.get(path)?)?;
        (!ready.data.transient_error && (ready.texture.is_some() || !ready.data.text.is_empty()))
            .then_some(ready)
    }
}

pub(super) fn paint(ui: &Ui, strip: Rect, ready: &Ready, colors: WorkbenchColors) {
    let painter = ui.painter_at(strip);
    painter.rect_filled(strip, 3.0, colors.recessed);
    let mut body = strip.shrink2(vec2(8.0, 4.0));
    if let Some(texture) = &ready.texture
        && let Some(size) = crate::file_manager::ui::fitted_preview_size(
            body.size(),
            texture.resolution_vec2(),
            false,
        )
    {
        let image = Rect::from_center_size(body.left_center() + vec2(size.x / 2.0, 0.0), size);
        painter.image(
            texture.id(),
            image,
            Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
        body.min.x = image.right() + 12.0;
    }
    if !body.is_positive() {
        return;
    }
    let header = painter.text(
        body.left_top(),
        Align2::LEFT_TOP,
        &ready.data.detail,
        FontId::proportional(12.0),
        colors.text_secondary,
    );
    if !ready.data.text.is_empty() {
        let text = painter.layout(
            ready.data.text.clone(),
            FontId::proportional(14.0),
            colors.text_primary,
            body.width(),
        );
        painter.galley(
            header.left_bottom() + vec2(0.0, 3.0),
            text,
            colors.text_primary,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::Harness;
    use std::{
        collections::BTreeSet,
        time::{Duration, Instant},
    };

    #[test]
    fn excerpt_is_noninteractive_retires_on_scroll_and_yields_to_real_pages() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("example.rtf");
        std::fs::write(&path, br"{\rtf1\ansi\b Pier 4\b0\par Boarding}").unwrap();
        let entry = filesystem::read_directory(root.path(), &AtomicBool::new(false))
            .unwrap()
            .entries
            .remove(0);
        let identity = Uuid::new_v4();
        let colors =
            WorkbenchColors::from_palette(&little_clip_core::palette::AppPalette::default());
        let mut harness = Harness::builder()
            .with_size(vec2(720.0, 180.0))
            .build_ui_state(
                move |ui, (pages, count): &mut (Pages, Option<usize>)| {
                    pages.poll(ui.ctx());
                    let row = Rect::from_min_size(egui::pos2(10.0, 10.0), vec2(680.0, 108.0));
                    let mut response = ui.interact(
                        row,
                        egui::Id::unique("office_summary"),
                        egui::Sense::click_and_drag(),
                    );
                    let hovered =
                        pages.show(ui, row, &entry, identity, *count, colors, &mut response);
                    if count.is_none() || pages.summary(&entry.path).is_some() {
                        assert_eq!(hovered, (None, false));
                    }
                },
                (Pages::default(), None),
            );
        harness.hover_at(egui::pos2(140.0, 70.0));
        let deadline = Instant::now() + Duration::from_secs(5);
        while harness.state().0.summary(&path).is_none() {
            assert!(Instant::now() < deadline);
            harness.step();
        }
        assert_eq!(
            harness.state().0.summary(&path).unwrap().data.text,
            "Pier 4 Boarding"
        );
        harness.hover_at(egui::pos2(2.0, 2.0));
        harness.step();
        let ctx = harness.ctx.clone();
        harness.state_mut().1 = Some(1);
        let pages = &mut harness.state_mut().0;
        let page = Uuid::new_v4();
        let mut file = super::super::groups::File::new(identity, 128);
        file.pages.insert(1, page);
        pages.files.insert(path.clone(), file);
        let mut data = PreviewData::new(String::new(), String::new(), Icon::Pdf);
        data.image = Some(little_clip_core::ImageThumbnail::from_rgba(
            image::RgbaImage::new(10, 14),
        ));
        pages.cache.complete(&ctx, page, Ok(data));
        harness.step();
        assert!(harness.state().0.summary(&path).is_none());
        assert!(harness.state().0.cache.get(page).unwrap().texture.is_some());
        let pages = &mut harness.state_mut().0;
        pages.retain(&BTreeSet::new());
        assert!(pages.cache.needs(page) && pages.cache.needs(identity));
    }
}
