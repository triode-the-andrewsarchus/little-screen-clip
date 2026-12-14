mod artwork;
mod editor;
mod files;
mod graph;
mod picker;
use super::{super::cache::Cache, measure::*};
use artwork::*;
use egui::{Color32, Context, Pos2, Rect, Sense, TextureHandle, Ui, pos2, vec2};
use graph::*;
use little_clip_ops::creative_fx::DitherMethod;

#[derive(Default, PartialEq)]
enum View {
    Original,
    #[default]
    Split,
    Result,
}
#[derive(Default)]
pub(crate) struct Studio {
    pub(super) editor: editor::Editor,
    files: files::Files,
    art: Option<Artwork>,
    preview: Cache<Preview, TextureHandle>,
    view: View,
    split: Option<f32>,
    method: Option<DitherMethod>,
}
impl Studio {
    pub(crate) fn saving(&self) -> bool {
        self.files.saving()
    }
    pub(crate) fn poll(&mut self, ctx: &Context) {
        match self.files.poll(ctx) {
            Some(files::Loaded::Art(art)) => {
                self.art = Some(art);
                self.preview = Default::default();
            }
            Some(files::Loaded::Graph(g)) => self.editor.replace(g),
            _ => {}
        }
    }
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        item: Option<&crate::ClipItem>,
        samples: &[(Region, Sample)],
    ) {
        let height =
            (ui.available_height() - 252.).clamp(226., (ui.available_width() / 3.).max(226.));
        egui::ScrollArea::vertical().show(ui, |ui| {
            let Some(art) = self.art.as_ref() else {
                self.files.initial(ui);
                return;
            };
            let method = self.method.get_or_insert(DitherMethod::None);
            let mut map = Mapping::default();
            ui.columns(3, |cols| {
                let [graph, picker, ui] = cols else { return };
                self.editor.show(graph, picker, height);
                map.colors = self.editor.graph.colors();

                self.files.references(ui, art);
                map.method = *method;
                let key = Preview(map.clone(), art.small.clone(), ui.ctx().clone());
                let texture = self
                    .preview
                    .get(ui, false, key, render)
                    .cloned()
                    .or_else(|| self.preview.updating().map(|(_, t)| t.clone()));
                let split = self.split.get_or_insert(0.42);
                let point = compare(ui, height, art, texture.as_ref(), &self.view, split);
                if let Some(rgb) = point {
                    self.editor.assign(rgb);
                }
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut self.view, View::Original, "Original");
                    ui.selectable_value(&mut self.view, View::Split, "Split");
                    ui.selectable_value(&mut self.view, View::Result, "Recolored");
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("Dither");
                    for (value, name) in [
                        (DitherMethod::None, "None"),
                        (DitherMethod::Bayer4x4, "Ordered"),
                        (DitherMethod::FloydSteinberg, "Floyd–Steinberg"),
                    ] {
                        ui.selectable_value(method, value, name);
                    }
                });
            });
            ui.separator();
            swatches(ui, &map.colors, samples, &mut self.editor);
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.weak(format!("{} × {}", art.full.width(), art.full.height()));
                if ui
                    .add_enabled(!art.seeds.is_empty(), egui::Button::new("Extract"))
                    .on_hover_text("Build a palette from the image")
                    .clicked()
                {
                    self.editor.replace(Graph::from_colors(art.seeds.clone()));
                }
                ui.separator();
                self.files.show(ui, item, &self.editor.graph, &map, art);
            });
        });
    }
}
fn compare(
    ui: &mut Ui,
    height: f32,
    art: &Artwork,
    texture: Option<&TextureHandle>,
    view: &View,
    split: &mut f32,
) -> Option<Rgb> {
    let (bounds, r) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
    let size = art.original.size_vec2();
    let rect = Rect::from_center_size(
        bounds.center(),
        size * (bounds.width() / size.x).min(height / size.y),
    );
    let p = ui.painter_at(bounds);
    p.rect_filled(bounds, 6., Color32::from_gray(17));
    let uv = Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));
    p.image(art.original.id(), rect, uv, Color32::WHITE);
    let pointer = r
        .interact_pointer_pos()
        .map(|pos| (rect.clamp(pos) - rect.min) / rect.size());
    if r.dragged()
        && let Some(pos) = pointer
    {
        *split = pos.x;
    }
    if let Some(texture) = texture
        && *view != View::Original
    {
        let mut clip = rect;
        if *view == View::Split {
            clip.min.x += rect.width() * *split;
        }
        p.with_clip_rect(clip.intersect(p.clip_rect())).rect_filled(
            rect,
            0.,
            Color32::from_gray(17),
        );
        p.with_clip_rect(clip.intersect(p.clip_rect())).image(
            texture.id(),
            rect,
            uv,
            Color32::WHITE,
        );
        if *view == View::Split {
            p.vline(clip.left(), rect.y_range(), (2., Color32::WHITE));
            p.circle_filled(clip.left_center(), 5., Color32::WHITE);
            r.clone()
                .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        }
    }
    let r = r.on_hover_text(if *view == View::Split {
        "Drag to compare · click to sample the original"
    } else {
        "Click to sample the original"
    });
    if !r.clicked() || !rect.contains(r.interact_pointer_pos()?) {
        return None;
    }
    let pos = pointer? * size;
    let [r, g, b, a] = art
        .small
        .get_pixel(
            (pos.x as u32).min(art.small.width() - 1),
            (pos.y as u32).min(art.small.height() - 1),
        )
        .0;
    (a != 0).then_some([r, g, b])
}
fn swatches(
    ui: &mut Ui,
    colors: &[Rgb],
    samples: &[(Region, Sample)],
    editor: &mut editor::Editor,
) {
    ui.horizontal(|ui| {
        ui.strong(format!("{} colors", colors.len()));
        if ui.button("Copy HEX").clicked() {
            ui.ctx().copy_text(
                colors
                    .iter()
                    .map(|&c| hex(color(c)))
                    .collect::<Vec<_>>()
                    .join("\n"),
            );
        }
        egui::ScrollArea::horizontal()
            .id_salt("strip")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let width = (ui.available_width() / colors.len() as f32).clamp(18., 60.);
                    ui.spacing_mut().item_spacing.x = 0.;
                    for &c in colors {
                        if chip(ui, color(c), width, "Copy") {
                            ui.ctx().copy_text(hex(color(c)));
                        }
                    }
                })
            });
    });
    if !samples.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.label("Screen picks");
            ui.add_enabled_ui(editor.node_selected(), |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (_, sample) in samples {
                        for c in [sample.average, sample.common] {
                            if chip(ui, c, 32., "Assign") {
                                editor.assign(rgb(c));
                            }
                            if sample.average == sample.common {
                                break;
                            }
                        }
                    }
                });
            });
        });
    }
}
fn chip(ui: &mut Ui, c: Color32, width: f32, verb: &str) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(width, 33.), Sense::click());
    ui.painter().rect_filled(rect, 0., c);
    if r.hovered() {
        ui.painter()
            .rect_stroke(rect, 0., (2., Color32::WHITE), egui::StrokeKind::Inside);
    }
    r.on_hover_text(format!("{verb} {}", hex(c))).clicked()
}
