//! Reuse the passive part of a Files strip. Decoding and image preparation
//! finish before the temporary source goes away. No row can initiate a read.
use super::*;
use files::{
    filesystem::Entry,
    shelf::preview::{Ready, Source},
    ui::ListColumns,
};

pub(in crate::file_manager::canvas) struct Record {
    entry: Option<Entry>,
    format: Option<Format>,
    pub(in crate::file_manager::canvas) ready: Ready,
    image: Option<ColorImage>,
}

pub(super) fn load(path: &Path, format: Format, edge: u32, token: &AtomicBool) -> Option<Output> {
    if format == Format::AnalysisSession {
        return Some(Output::Card(
            match files::signal_view::session::Timeline::read(path) {
                Ok(timeline) => Card::Analysis(timeline),
                Err(error) => Card::Label(error),
            },
        ));
    }
    let entry = snapshot(path)?;
    let mut data = if format == Format::Notebook {
        files::notebook::canvas_excerpt(path, token)?
    } else {
        let source = Source::for_document(format, path.into(), entry.revision);
        let data = source.load_scoped(CompanionScope::SourceOnly, token);
        if matches!(data.payload, PreviewPayload::Empty) {
            return None;
        }
        data
    };
    if format == Format::Book
        && let Some(image) = data.image.take()
    {
        return pixels(image, edge);
    }
    record(Some(entry), Some(format), data, edge)
}

pub(super) fn binary(path: &Path, edge: u32, token: &AtomicBool) -> Option<Output> {
    if files::binary_strip::raw(path) {
        let data = files::binary_strip::inspection(path, token).ok()?;
        return record(None, Some(Format::Reference), data, edge);
    }
    let mut data = files::binary_strip::load(path, token);
    let doc = data.binary()?;
    data.text = doc.section_list();
    data.image = files::binary_strip::render(data.binary()?, edge, edge / 2, token);
    data.payload = PreviewPayload::Empty;
    record(Some(snapshot(path)?), None, data, edge)
}

fn snapshot(path: &Path) -> Option<Entry> {
    let child = std::fs::read_dir(path.parent()?)
        .ok()?
        .flatten()
        .find(|child| child.path() == path)?;
    Some(files::filesystem::read_entry(child, false))
}

pub(super) fn inspect(
    file: &mut File,
    ext: &str,
    edge: u32,
    token: &AtomicBool,
    root: Option<&DocumentResources>,
) -> Option<Output> {
    let data = files::reference::inspect(file, ext, token, root).ok()?;
    record(None, Some(Format::Reference), data, edge)
}

fn record(
    entry: Option<Entry>,
    format: Option<Format>,
    mut data: PreviewData,
    edge: u32,
) -> Option<Output> {
    let image = data.image.take().and_then(|image| {
        bounded(
            image,
            if data.reference().is_some() {
                1024
            } else {
                edge
            },
        )
    });
    let ready = Ready::new(data);
    Some(Output::Card(Card::Record(Box::new(Record {
        entry,
        format,
        ready,
        image,
    }))))
}

impl Record {
    pub(in crate::file_manager::canvas) fn reference(
        &self,
    ) -> Option<&clip_file_formats::reference::Content> {
        self.ready.data.reference().map(AsRef::as_ref)
    }

    pub(in crate::file_manager::canvas) fn upload(&mut self, ctx: &egui::Context) {
        if let Some(image) = self.image.take() {
            self.ready.texture =
                Some(ctx.load_texture("canvas-record", image, egui::TextureOptions::LINEAR));
        }
    }

    fn excerpt(&self, ui: &Ui, rect: Rect, colors: WorkbenchColors) {
        let mut body = rect;
        let painter = ui.painter_at(rect);
        if let Some(texture) = &self.ready.texture {
            let size = texture.resolution_vec2();
            let fit = (rect.size() * vec2(1., 0.54) / size).min_elem();
            let art = Rect::from_center_size(
                rect.center_bottom() - vec2(0., size.y * fit / 2.),
                size * fit,
            );
            painter.image(
                texture.id(),
                art,
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                egui::Color32::WHITE,
            );
            body.max.y = art.top() - 3.;
        }
        let p = ui.painter_at(body);
        p.text(
            body.min,
            egui::Align2::LEFT_TOP,
            &self.ready.data.detail,
            egui::FontId::proportional(13.),
            colors.link,
        );
        p.galley(
            body.min + vec2(0., 20.),
            p.layout(
                self.ready.data.text.clone(),
                egui::FontId::monospace(12.),
                colors.text_primary,
                body.width(),
            ),
            colors.text_primary,
        );
    }

    pub(super) fn paint(&self, parent: &mut Ui, rect: Rect, colors: WorkbenchColors) {
        if files::reference::canvas_image(parent, rect, &self.ready) {
            return;
        }
        if rect.width() < 105. || rect.height() < 48. {
            parent.painter_at(rect).text(
                rect.min,
                egui::Align2::LEFT_TOP,
                &self.ready.data.detail,
                egui::FontId::proportional(11.),
                colors.text_secondary,
            );
            return;
        }
        let mut child = parent.new_child(egui::UiBuilder::new().max_rect(rect));
        child.set_clip_rect(rect.intersect(parent.clip_rect()));
        // Selection and dragging belong to the board. No strip copy actions.
        child.disable();
        child.set_opacity(1.);
        let columns = ListColumns::canvas(rect);
        let Some(entry) = &self.entry else {
            files::reference::paint(&child, rect, &self.ready, colors);
            return;
        };
        let ready = Some(&self.ready);
        match self.format {
            Some(format) if format.is_engineering() => {
                let mut response = child.response();
                files::previews::EntryPreviews::paint_engineering(
                    &mut child,
                    rect,
                    entry,
                    columns,
                    colors,
                    format,
                    ready,
                    &mut None,
                    &mut response,
                );
            }
            None | Some(Format::Notebook) => self.excerpt(&child, rect, colors),
            Some(Format::Toolpath) => {
                files::gcode::show_list(&mut child, rect, entry, columns, ready, colors);
            }
            Some(Format::Subtitle) => {
                files::subtitle_strip::show_list(&mut child, rect, entry, columns, ready, colors);
            }
            _ => {
                files::previews::EntryPreviews::paint_record(
                    &mut child, rect, entry, columns, colors, ready,
                );
            }
        }
    }
}
