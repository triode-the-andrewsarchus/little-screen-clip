pub(super) mod artwork;
mod editor;
pub(super) mod files;
pub(super) mod graph;
pub(super) mod picker;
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
    pub(super) hovering: bool,
    art: Option<Artwork>,
    preview: Cache<Preview, TextureHandle>,
    view: View,
    split: Option<f32>,
    method: Option<DitherMethod>,
}
fn compact_spacing(ui: &mut Ui) {
    if ui.available_width() < 1100. {
        ui.spacing_mut().button_padding.x = 6.;
        ui.spacing_mut().item_spacing.x = 4.;
    }
}

impl Studio {
    pub(crate) fn saving(&self) -> bool {
        self.files.saving()
    }
    pub(super) fn poll(&mut self, ctx: &Context, dropped: Option<std::path::PathBuf>) {
        if let Some(path) = dropped {
            self.files.open_path(ctx, path);
        }
        match self.files.poll(ctx) {
            Some(files::Loaded::Art(art)) => {
                self.art = Some(art);
                self.preview = Default::default();
            }
            Some(files::Loaded::Graph(g)) => self.editor.replace(g),
            _ => {}
        }
    }
    pub(super) fn toolbar(&mut self, ui: &mut Ui) {
        compact_spacing(ui);
        self.editor.toolbar(ui);
        if let Some(art) = &self.art {
            ui.separator();
            if ui
                .add_enabled(!art.seeds.is_empty(), egui::Button::new("Extract"))
                .on_hover_text("Build a palette from the reference image")
                .clicked()
            {
                self.editor.replace(Graph::from_colors(art.seeds.clone()));
            }
            self.files.toolbar(ui);
        }
    }
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        item: Option<&crate::ClipItem>,
        samples: &[(Region, Sample)],
    ) {
        let available = ui.available_height();
        egui::ScrollArea::vertical().show(ui, |ui| {
            let Some(art) = self.art.as_ref() else {
                self.files.initial(ui);
                return;
            };
            let method = self.method.get_or_insert(DitherMethod::Bayer4x4);
            let start = ui.cursor().top();
            self.files.show(ui, item, &self.editor.graph, *method, art);
            let controls = ui.cursor().top() - start;
            compact_spacing(ui);
            let height =
                (available - controls - 195.).clamp(158., (ui.available_width() / 3.).max(158.));
            let mut map = Mapping::default();
            let narrow = ui.available_width() < 925.;
            let mut preview = |ui: &mut Ui, editor: &mut editor::Editor| {
                map.colors = editor.graph.colors();
                self.files.references(ui, art);
                map.method = *method;
                let key = Preview(map.clone(), art.small.clone(), ui.ctx().clone());
                let texture = self
                    .preview
                    .get(ui, false, key, render)
                    .cloned()
                    .or_else(|| self.preview.updating().map(|(_, t)| t.clone()));
                let split = self.split.get_or_insert(0.42);
                let point = compare(
                    ui,
                    height,
                    art,
                    texture.as_ref(),
                    &self.view,
                    split,
                    self.hovering,
                );
                if let Some(rgb) = point {
                    editor.assign(rgb);
                }
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut self.view, View::Original, "Original");
                    ui.selectable_value(&mut self.view, View::Split, "Split");
                    ui.selectable_value(&mut self.view, View::Result, "Result")
                        .on_hover_text("Show the recolored image");
                    self.files.save_image(ui, &editor.graph, &map, art);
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
            };
            if narrow {
                ui.columns(2, |cols| {
                    let [graph, picker] = cols else { return };
                    self.editor.show(graph, picker, height);
                });
                ui.separator();
                preview(ui, &mut self.editor);
            } else {
                ui.columns(3, |cols| {
                    let [graph, picker, image] = cols else { return };
                    self.editor.show(graph, picker, height);
                    preview(image, &mut self.editor);
                });
            }
            ui.separator();
            swatches(ui, &map.colors, samples, &mut self.editor);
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
    dropping: bool,
) -> Option<Rgb> {
    let (bounds, r) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
    let size = art.original.resolution_vec2();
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
    if dropping {
        crate::tools::file_input::drop_overlay(ui, bounds, "Drop image or palette");
        return None;
    }
    let r = r.on_hover_text(if *view == View::Split {
        "Drag to compare · click to sample the original"
    } else {
        "Click to sample the original"
    });
    if !r.clicked() || !rect.contains(r.interact_pointer_pos()?) {
        return None;
    }
    let pos = pointer? * vec2(art.full.width() as f32, art.full.height() as f32);
    let [r, g, b, a] = art
        .full
        .get_pixel(
            (pos.x as u32).min(art.full.width() - 1),
            (pos.y as u32).min(art.full.height() - 1),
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
        crate::tools::view::copy_action(ui, "Copy HEX", !colors.is_empty(), || {
            colors
                .iter()
                .map(|&c| hex(color(c)))
                .collect::<Vec<_>>()
                .join("\n")
        });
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
