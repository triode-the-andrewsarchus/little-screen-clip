//! The list, saved previews and page geometry use the same row selection.
use super::{graph::Camera, *};
use clip_file_formats::inspection::artwork::Artwork;
use egui::{Sense, Stroke, StrokeKind, TextureHandle};

#[derive(Default)]
pub(super) struct State {
    sheet: usize,
    selected: Option<usize>,
    preview: bool,
    camera: Camera,
    texture: Option<TextureHandle>,
}
impl State {
    fn change(&mut self, sheet: usize, art: &Artwork) {
        self.sheet = sheet;
        self.preview = art.previews.iter().any(|(s, _)| *s == sheet);
        self.camera = Camera::default();
        self.texture = None;
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        doc: &Report,
        art: &Artwork,
        height: f32,
        c: WorkbenchColors,
        selected: usize,
    ) -> Option<usize> {
        if self.selected != Some(selected) {
            let element = art.elements.get(selected)?;
            let sheet = element.sheet.unwrap_or(self.sheet);
            if self.selected.is_none() || sheet != self.sheet {
                self.change(sheet, art);
            }
            if element.bounds.is_some() {
                self.preview = false;
            }
            self.selected = Some(selected);
        }
        let mut go = self.toolbar(ui, art);
        if let Some(i) = swatches(ui, doc, art) {
            go = Some(i);
        }
        let height = if art.saved_model {
            ui.available_height().max(1.)
        } else {
            height
        };
        let (rect, response) = ui.allocate_exact_size(
            vec2(ui.available_width().max(1.), height),
            Sense::click_and_drag(),
        );
        self.camera.navigate(ui, rect, &response);
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 3., c.recessed);
        if self.preview {
            self.picture(ui, rect, art);
        } else {
            let mut scene = Layout {
                art,
                sheet: self.sheet,
                selection: Some(selected),
                c,
            };
            let point = response
                .clicked()
                .then(|| response.interact_pointer_pos())
                .flatten();
            if let Some(i) = scene.draw(ui, rect, &mut self.camera, point) {
                go = Some(i);
            }
        }
        go
    }

    fn toolbar(&mut self, ui: &mut Ui, art: &Artwork) -> Option<usize> {
        let mut go = None;
        ui.horizontal_wrapped(|ui| {
            if art.sheets.len() > 1 {
                egui::ComboBox::from_id_salt("art-sheet")
                    .selected_text(&art.sheets[self.sheet])
                    .show_ui(ui, |ui| {
                        for (i, name) in art.sheets.iter().enumerate() {
                            if ui.selectable_label(i == self.sheet, name).clicked() {
                                self.change(i, art);
                                go = art.elements.iter().position(|e| e.sheet == Some(i));
                            }
                        }
                    });
            }
            if art.previews.iter().any(|(i, _)| *i == self.sheet)
                && art
                    .elements
                    .iter()
                    .any(|e| e.sheet == Some(self.sheet) && e.bounds.is_some())
                && ui.toggle_value(&mut self.preview, "Saved image").changed()
            {
                self.camera = Camera::default();
            }
            let target = self.selected.and_then(|i| art.elements.get(i));
            self.camera.tools(
                ui,
                !self.preview
                    && target.is_some_and(|e| e.sheet == Some(self.sheet) && e.bounds.is_some()),
            );
        });
        go
    }

    fn picture(&mut self, ui: &Ui, rect: Rect, art: &Artwork) {
        let Some((_, image)) = art.previews.iter().find(|(sheet, _)| *sheet == self.sheet) else {
            return;
        };
        let tex = self.texture.get_or_insert_with(|| {
            super::super::upload_texture(
                ui.ctx(),
                "saved design",
                image,
                egui::TextureOptions::LINEAR,
            )
        });
        let source = Rect::from_min_size(egui::Pos2::ZERO, tex.resolution_vec2());
        let max_fit = if art.saved_model { 4. } else { 1.6 };
        if let Some(t) = self.camera.transform_capped(rect, source, None, max_fit) {
            ui.painter_at(rect).image(
                tex.id(),
                t * source,
                Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                Color32::WHITE,
            );
        }
    }
}

fn swatches(ui: &mut Ui, doc: &Report, art: &Artwork) -> Option<usize> {
    let mut go = None;
    let mut colors = art
        .elements
        .iter()
        .enumerate()
        .filter(|(_, e)| e.bounds.is_none() && e.color.is_some())
        .peekable();
    colors.peek()?;
    egui::ScrollArea::horizontal()
        .id_salt("design-colors")
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                for (i, elem) in colors.take(128) {
                    let [r, g, b] = elem.color.unwrap();
                    let (rect, response) = ui.allocate_exact_size(vec2(22., 18.), Sense::click());
                    ui.painter()
                        .rect_filled(rect, 2., Color32::from_rgb(r, g, b));
                    if response.on_hover_text(&doc.rows[i].name).clicked() {
                        go = Some(i);
                    }
                }
            });
        });
    go
}

struct Layout<'a> {
    art: &'a Artwork,
    sheet: usize,
    selection: Option<usize>,
    c: WorkbenchColors,
}

impl Layout<'_> {
    fn draw(
        &mut self,
        ui: &Ui,
        rect: Rect,
        camera: &mut Camera,
        click: Option<egui::Pos2>,
    ) -> Option<usize> {
        let frames = || {
            self.art.elements.iter().enumerate().filter_map(|(i, e)| {
                let [x, y, w, h] = e.bounds?;
                (e.sheet == Some(self.sheet)).then_some((
                    i,
                    Rect::from_min_size(pos2(x, y), vec2(w.max(1.), h.max(1.))),
                    e.color,
                ))
            })
        };
        let p = ui.painter_at(rect);
        let bounds = frames().fold(Rect::NOTHING, |r, (_, b, _)| r.union(b));
        let target = frames()
            .find(|(i, _, _)| Some(*i) == self.selection)
            .map(|(_, b, _)| b);
        let Some(t) = camera.transform(rect, bounds, target.map(|r| r.center())) else {
            let text = if self.art.previews.is_empty() {
                "No saved image or frame bounds"
            } else {
                "Saved preview"
            };
            p.text(
                rect.center(),
                Align2::CENTER_CENTER,
                text,
                FontId::proportional(12.),
                self.c.text_muted,
            );
            return None;
        };
        let mut hit = None;
        for (index, bounds, color) in frames() {
            let area = t * bounds;
            if !area.intersects(rect) {
                continue;
            }
            let fill = color
                .map(|[r, g, b]| Color32::from_rgb(r, g, b))
                .unwrap_or(self.c.link.gamma_multiply(0.13));
            p.rect_filled(area, 0., fill);
            p.rect_stroke(
                area,
                0.,
                Stroke::new(1., self.c.text_secondary),
                StrokeKind::Inside,
            );
            if click.is_some_and(|pt| area.contains(pt)) {
                hit = Some(index);
            }
        }
        if let Some(area) = target {
            p.rect_stroke(
                t * area,
                0.,
                Stroke::new(2., self.c.accent),
                StrokeKind::Outside,
            );
        }
        hit
    }
}

pub(super) fn strip(ui: &Ui, rect: Rect, doc: &Report, art: &Artwork, c: WorkbenchColors) {
    if art
        .elements
        .iter()
        .any(|e| e.sheet == Some(0) && e.bounds.is_some())
    {
        let (rect, info) = crate::file_manager::ui::split_image_strip(rect);
        if info.is_positive() {
            super::facts(ui, info, &doc.summary, doc.rows.iter(), c);
        }
        Layout {
            art,
            sheet: 0,
            selection: None,
            c,
        }
        .draw(ui, rect, &mut Camera::default(), None);
    } else {
        super::facts(ui, rect, &doc.summary, doc.rows.iter().skip(1), c);
    }
}
