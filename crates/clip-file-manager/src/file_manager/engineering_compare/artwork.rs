use crate::file_manager::read_job::{KeyedJob, RASTER_REPAINT, poll_current};
use crate::file_manager::{
    eda::{
        self,
        detail::{TileCache, detail_regions},
    },
    preview_job::Task,
};
use crate::file_source::FileSource;
use egui::{Color32, Rect, TextureHandle, Ui, Vec2, pos2, vec2};
use little_clip_core::jobs::task::AsyncSlot;
use little_clip_core::{
    BackgroundJobs, ImageThumbnail,
    eda::{
        EdaFormat, RasterRegion,
        comparison::{ArtworkComparison, ArtworkRaster, compare_artwork, read_artwork},
        source_compare::{SourceComparison, compare_sources},
    },
};
use std::{
    collections::BTreeSet,
    sync::{Arc, LazyLock},
    task::Poll,
};

pub(super) static GEOMETRY_JOBS: LazyLock<BackgroundJobs> =
    LazyLock::new(|| BackgroundJobs::shared(little_clip_core::jobs::Pool::Render, 1, 2));

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Mode {
    #[default]
    Changes,
    Overlay,
    A,
    B,
}

#[derive(Default)]
pub(super) struct View {
    mode: Mode,
    opacity: f32,
    only_changes: bool,
    tolerance_um: u16,
    zoom: f32,
    pan: Vec2,
    pending: KeyedJob<OverviewKey, Prepared>,
    display: Option<(OverviewKey, Result<Display, String>)>,
    detail: TileCache<(RasterRegion, HiddenLayers), ArtworkRaster, Textures>,
    hidden_layers: HiddenLayers,
    layer_overview: RasterCache<HiddenLayers>,
}

type OverviewKey = ([usize; 2], u16);
type HiddenLayers = BTreeSet<Arc<str>>;

enum Comparison {
    Fabrication(ArtworkComparison),
    Source(SourceComparison),
}

impl Comparison {
    fn frame(&self) -> ([f64; 4], bool) {
        match self {
            Self::Fabrication(result) => (result.bounds_mm, false),
            Self::Source(result) => (result.bounds, true),
        }
    }

    fn overview(&self, cancel: &std::sync::atomic::AtomicBool) -> Result<ArtworkRaster, String> {
        match self {
            Self::Fabrication(result) => result.render_overview(cancel),
            Self::Source(result) => result.render_overview(&HiddenLayers::new(), cancel),
        }
    }

    fn detail(
        &self,
        region: RasterRegion,
        hidden: &HiddenLayers,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<ArtworkRaster, String> {
        match self {
            Self::Fabrication(result) => result.render_region(region, cancel),
            Self::Source(result) => result.render_region(region, hidden, cancel),
        }
    }
}

struct Prepared {
    overview: ArtworkRaster,
    comparison: Comparison,
    roles: [String; 2],
}

struct Display {
    overview: Textures,
    comparison: Arc<Comparison>,
    roles: [String; 2],
}

struct Textures {
    images: [TextureHandle; 3],
    pitch: f64,
}

struct RasterCache<K> {
    pending: KeyedJob<K, ArtworkRaster>,
    display: Option<(K, Textures)>,
    failed: Option<(K, String)>,
}

impl<K> Default for RasterCache<K> {
    fn default() -> Self {
        Self {
            pending: None,
            display: None,
            failed: None,
        }
    }
}

impl View {
    pub(super) fn new() -> Self {
        Self {
            opacity: 0.5,
            zoom: 1.0,
            ..Self::default()
        }
    }

    pub(super) fn cancel_pending(&mut self) {
        self.pending = None;
        self.detail.pending = None;
        self.layer_overview.pending = None;
    }

    pub(super) fn ui(
        &mut self,
        ui: &mut Ui,
        pair: [usize; 2],
        files: [&FileSource; 2],
        names: [&str; 2],
        format: EdaFormat,
    ) {
        let fabrication = matches!(format, EdaFormat::Gerber | EdaFormat::Excellon);
        let unit = match format {
            EdaFormat::Drawing(_, units) => units,
            EdaFormat::LtspiceSchematic => "sheet units",
            _ => "mm",
        };
        self.controls(ui, fabrication);
        let show_b = ui
            .horizontal_wrapped(|ui| {
                ui.label(format!("A  {}    B  {}", names[0], names[1]));
                ui.add(clip_ui::buttons::ButtonRole::Secondary.for_ui(ui, "Hold B"))
                    .on_hover_text("Hold Space or press and hold here to view B.")
                    .is_pointer_button_down_on()
            })
            .inner;
        let show_b = show_b || hold_space(ui.ctx());
        let wanted = (pair, self.tolerance_um);
        self.update(ui.ctx(), wanted, files, format);
        let comparing = clip_ui::ui_ext::debounced_busy(
            ui.ctx(),
            ui.scope_id().with("compare_registered"),
            self.pending.is_some(),
            clip_ui::ui_ext::LOADING_SHOW_DELAY_SECS,
        );
        let Some((_, display)) = self.display.as_ref().filter(|(key, _)| *key == wanted) else {
            if comparing {
                ui.label("Comparing registered artwork…");
            }
            return;
        };
        let display = match display {
            Ok(display) => display,
            Err(error) => {
                ui.label(error);
                return;
            }
        };
        if let Comparison::Source(result) = display.comparison.as_ref()
            && !result.board_layers.is_empty()
            && egui::Panel::left("pcb_compare_layers")
                .default_size(162.0)
                .show(ui, |ui| board_layers(ui, result, &mut self.hidden_layers))
                .inner
        {
            self.detail = TileCache::default();
        }
        let overview = if self.hidden_layers.is_empty() {
            self.layer_overview = RasterCache::default();
            &display.overview
        } else {
            let comparison = Arc::clone(&display.comparison);
            self.layer_overview.update(
                ui.ctx(),
                self.hidden_layers.clone(),
                move |hidden, cancel| match comparison.as_ref() {
                    Comparison::Source(result) => result.render_overview(&hidden, cancel),
                    _ => comparison.overview(cancel),
                },
            );
            if let Some((_, error)) = &self.layer_overview.failed {
                ui.label(error);
                return;
            }
            self.layer_overview
                .display
                .as_ref()
                .map_or(&display.overview, |(_, textures)| textures)
        };
        let focus = display.describe(ui, unit, &self.hidden_layers);
        let (bounds, y_down) = display.comparison.frame();
        let (rect, response) = ui.allocate_exact_size(
            vec2(
                ui.available_width(),
                (ui.available_height()
                    - clip_ui::ui_ext::CONTROL_HEIGHT
                    - ui.spacing().item_spacing.y)
                    .max(1.),
            ),
            egui::Sense::click_and_drag(),
        );
        eda::eda_pan_zoom_canvas(
            ui,
            rect,
            rect.center(),
            &response,
            &mut self.zoom,
            &mut self.pan,
        );
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        let size = overview.images[0].resolution_vec2();
        let fit = eda::eda_fit_rect(rect).size() / size;
        let scale = fit.x.min(fit.y) * self.zoom;
        let texture_size = overview.images[0].resolution().map(|n| n as u32);
        let mut drawn = Rect::from_center_size(rect.center() + self.pan, size * scale);
        if let Some(point) = focus
            && let Some(mapping) = eda::RasterMapping::new(drawn, texture_size, bounds, y_down)
        {
            let delta = rect.center() - mapping.screen(point);
            self.pan += delta;
            drawn = drawn.translate(delta);
        }
        let canvas = Canvas {
            mode: if show_b { Mode::B } else { self.mode },
            opacity: self.opacity,
            only_changes: self.only_changes,
        };
        painter.rect_filled(rect, 0.0, background());
        canvas.paint(&painter, drawn, overview);
        let Some(mapping) = eda::RasterMapping::new(drawn, texture_size, bounds, y_down) else {
            return;
        };

        let local = rect.intersect(drawn).intersect(painter.clip_rect());
        let wanted = detail_regions(local, &mapping, scale, ui.ctx().pixels_per_point())
            .into_iter()
            .map(|region| (region, self.hidden_layers.clone()))
            .collect();
        let comparison = Arc::clone(&display.comparison);
        self.detail.update(
            ui.ctx(),
            wanted,
            |(_, a), (_, b)| a == b,
            move |(region, hidden), cancel| comparison.detail(region, &hidden, cancel),
            |ctx, raster| Textures::upload_with_options(ctx, raster, egui::TextureOptions::NEAREST),
        );

        let mut detail_text = String::new();
        let detail_painter = painter.with_clip_rect(local);
        for ((region, _), result) in self.detail.visible() {
            match result {
                Ok(textures) => {
                    let detail_rect = mapping.region_rect(*region);
                    detail_painter.rect_filled(detail_rect, 0.0, background());
                    canvas.paint(&detail_painter, detail_rect, textures);
                    if detail_text.is_empty() {
                        detail_text = format!("Detail {:.4} {unit}/px", textures.pitch);
                    }
                }
                Err(error) => detail_text = format!("Detail unavailable · {error}"),
            }
        }
        eda::paint_crosshair(&painter, rect, mapping.screen([0.0, 0.0]));
        ui.horizontal(|ui| {
            ui.set_min_height(clip_ui::ui_ext::CONTROL_HEIGHT);
            let layers = self.layer_overview.pending.is_some();
            clip_ui::ui_ext::loading_icon_slot(
                ui,
                ui.scope_id().with("detail"),
                layers || self.detail.pending.is_some(),
                if layers {
                    "Rendering selected layers…"
                } else {
                    "Updating detail…"
                },
            );
            if let Some(pointer) = response.hover_pos() {
                let [x, y] = mapping.world(pointer);
                ui.monospace(format!("X {x:.3} · Y {y:.3} {unit}"));
            }
            ui.add(egui::Label::new(&detail_text).truncate())
                .on_hover_text(detail_text);
        });
    }

    fn controls(&mut self, ui: &mut Ui, fabrication: bool) {
        ui.horizontal_wrapped(|ui| {
            for (mode, label) in [
                (Mode::Changes, "Changes"),
                (Mode::Overlay, "Overlay"),
                (Mode::A, "A"),
                (Mode::B, "B"),
            ] {
                clip_ui::buttons::choice(ui, &mut self.mode, mode, label);
            }
            let width = ui.spacing().slider_width
                + clip_ui::ui_ext::equal_button_width(ui, &["B opacity 0.00"], false);
            ui.allocate_ui_with_layout(
                egui::vec2(width, clip_ui::ui_ext::CONTROL_HEIGHT),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_min_width(width);
                    match self.mode {
                        Mode::Overlay => {
                            let opacity_resp = ui
                                .add(
                                    egui::Slider::new(&mut self.opacity, 0.0..=1.0)
                                        .text("B opacity"),
                                )
                                .on_hover_text("Overlay opacity (double-click to reset)");
                            if clip_ui::sliders::slider_double_clicked(ui, &opacity_resp) {
                                self.opacity = 0.5;
                            }
                        }
                        Mode::Changes => {
                            ui.checkbox(&mut self.only_changes, "Changes only");
                        }
                        _ => {}
                    }
                },
            );
            if fabrication {
                egui::ComboBox::from_label("Edge tolerance")
                    .selected_text(if self.tolerance_um == 0 {
                        "0 µm".to_owned()
                    } else {
                        format!("{} µm", self.tolerance_um)
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.tolerance_um, 0, "0 µm");
                        for microns in [10, 25, 50, 100] {
                            ui.selectable_value(
                                &mut self.tolerance_um,
                                microns,
                                format!("{microns} µm"),
                            );
                        }
                    })
                    .response
                    .on_hover_text(
                        "Physical edge tolerance. Geometry snaps to a fixed 0.1 µm grid.",
                    );
            }
            if ui
                .add(clip_ui::buttons::ButtonRole::Secondary.for_ui(ui, "Fit"))
                .clicked()
            {
                self.zoom = 1.0;
                self.pan = Vec2::ZERO;
            }
        });
    }

    fn update(
        &mut self,
        ctx: &egui::Context,
        wanted: OverviewKey,
        files: [&FileSource; 2],
        format: EdaFormat,
    ) {
        if self.display.as_ref().is_some_and(|(key, _)| *key == wanted) {
            return;
        }
        self.display = None;
        self.hidden_layers.clear();
        self.layer_overview = RasterCache::default();
        self.detail = TileCache::default();
        match poll_current(ctx, &mut self.pending, &wanted) {
            Poll::Pending => return,
            Poll::Ready(Some(result)) => {
                self.display = Some((
                    wanted,
                    result.map(|prepared| Display::upload(ctx, prepared)),
                ));
                return;
            }
            Poll::Ready(None) => {}
        }
        let files = files.map(Clone::clone);
        self.pending = Some(AsyncSlot::new(
            wanted,
            Task::start_unbounded(&GEOMETRY_JOBS, move |cancel| {
                let (comparison, roles) =
                    if matches!(format, EdaFormat::Gerber | EdaFormat::Excellon) {
                        let [a, b] = files.map(|file| {
                            let (document, observed) = read_artwork(file.path(), cancel)?;
                            if file != observed {
                                return Err("Comparison source changed".to_owned());
                            }
                            Ok(document)
                        });
                        let [a, b] = [a?, b?];
                        let result =
                            compare_artwork([&a, &b], f64::from(wanted.1) / 1000.0, cancel)?;
                        (
                            Comparison::Fabrication(result),
                            [a.layer_type, b.layer_type],
                        )
                    } else {
                        let result = compare_sources(format, files.each_ref(), cancel)?;
                        (Comparison::Source(result), [String::new(), String::new()])
                    };
                Ok(Prepared {
                    overview: comparison.overview(cancel)?,
                    comparison,
                    roles,
                })
            }),
        ));
        ctx.request_repaint_after(RASTER_REPAINT);
    }
}

impl Display {
    fn upload(ctx: &egui::Context, prepared: Prepared) -> Self {
        Self {
            comparison: Arc::new(prepared.comparison),
            overview: Textures::upload(ctx, prepared.overview),
            roles: prepared.roles,
        }
    }
}

impl Textures {
    fn upload(ctx: &egui::Context, raster: ArtworkRaster) -> Self {
        Self::upload_with_options(ctx, raster, egui::TextureOptions::LINEAR)
    }

    fn upload_with_options(
        ctx: &egui::Context,
        raster: ArtworkRaster,
        options: egui::TextureOptions,
    ) -> Self {
        let upload = |thumb: ImageThumbnail| {
            ctx.load_texture(
                "artwork comparison",
                egui::ColorImage::from_rgba_premultiplied(
                    [thumb.width as usize, thumb.height as usize],
                    &thumb.premultiplied_rgba,
                ),
                options,
            )
        };
        Self {
            images: [raster.before, raster.after, raster.changes].map(upload),
            pitch: raster.pitch_mm,
        }
    }
}

impl<K: Clone + PartialEq + Send + 'static> RasterCache<K> {
    fn update(
        &mut self,
        ctx: &egui::Context,
        wanted: K,
        render: impl FnOnce(K, &std::sync::atomic::AtomicBool) -> Result<ArtworkRaster, String>
        + Send
        + 'static,
    ) {
        if self
            .display
            .as_ref()
            .is_some_and(|(region, _)| *region == wanted)
        {
            self.pending = None;
            self.failed = None;
            return;
        }
        if self
            .failed
            .as_ref()
            .is_some_and(|(region, _)| *region == wanted)
        {
            return;
        }
        self.failed = None;
        match poll_current(ctx, &mut self.pending, &wanted) {
            Poll::Pending => return,
            Poll::Ready(Some(Ok(raster))) => {
                self.display = Some((wanted, Textures::upload(ctx, raster)));
                return;
            }
            Poll::Ready(Some(Err(error))) => {
                self.failed = Some((wanted, error));
                return;
            }
            Poll::Ready(None) => {}
        }
        self.pending = Some(AsyncSlot::new(
            wanted.clone(),
            Task::start_unbounded(BackgroundJobs::global(), move |cancel| {
                render(wanted, cancel)
            }),
        ));
        ctx.request_repaint_after(RASTER_REPAINT);
    }
}

struct Canvas {
    mode: Mode,
    opacity: f32,
    only_changes: bool,
}

impl Canvas {
    fn paint(&self, painter: &egui::Painter, rect: Rect, textures: &Textures) {
        let paint = |index: usize, color| {
            painter.image(
                textures.images[index].id(),
                rect,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                color,
            );
        };
        match self.mode {
            Mode::Changes => {
                if !self.only_changes {
                    paint(0, Color32::from_white_alpha(70));
                    paint(1, Color32::from_white_alpha(70));
                }
                paint(2, Color32::WHITE);
            }
            Mode::Overlay => {
                paint(
                    0,
                    Color32::from_rgba_unmultiplied(
                        248,
                        140,
                        78,
                        ((1.0 - self.opacity) * 255.0) as u8,
                    ),
                );
                paint(
                    1,
                    Color32::from_rgba_unmultiplied(92, 220, 247, (self.opacity * 255.0) as u8),
                );
            }
            Mode::A => paint(0, Color32::WHITE),
            Mode::B => paint(1, Color32::WHITE),
        }
    }
}

impl Display {
    fn describe(&self, ui: &mut Ui, unit: &str, hidden: &HiddenLayers) -> Option<[f64; 2]> {
        let mut focus = None;
        ui.horizontal_wrapped(|ui| {
            let [a, b] = &self.roles;
            if !a.is_empty() || !b.is_empty() {
                ui.label(format!("{a} / {b}"));
            }
            let (added, removed) = match self.comparison.as_ref() {
                Comparison::Fabrication(result) => {
                    if result.both_empty() {
                        ui.label("Both layers are empty");
                    }
                    (area(result.added_mm2), area(result.removed_mm2))
                }
                Comparison::Source(result) => {
                    let counts = if hidden.is_empty() {
                        result.counts
                    } else {
                        let mut counts = [0, 0];
                        for change in &result.changes {
                            if change_visible(change, hidden) {
                                counts[change.side] += 1;
                            }
                        }
                        counts
                    };
                    (
                        format!("{} objects", counts[1]),
                        format!("{} objects", counts[0]),
                    )
                }
            };
            ui.colored_label(
                clip_ui::ui_ext::trace_ink(
                    ui.visuals().panel_fill,
                    Color32::from_rgb(92, 220, 247),
                ),
                format!("Added {added}"),
            );
            ui.colored_label(
                clip_ui::ui_ext::trace_ink(
                    ui.visuals().panel_fill,
                    Color32::from_rgb(248, 140, 78),
                ),
                format!("Removed {removed}"),
            );
            ui.label(format!("Overview {:.4} {unit}/px", self.overview.pitch));
        });
        if let Comparison::Source(result) = self.comparison.as_ref() {
            source_changes(ui, result, &mut focus, hidden);
        }
        focus
    }
}

fn hold_space(ctx: &egui::Context) -> bool {
    !egui::Popup::is_any_open(ctx)
        && !ctx
            .memory(|memory| memory.focused())
            .is_some_and(|id| egui::TextEdit::load_state(ctx, id).is_some())
        && ctx.input(|input| {
            input.focused && input.modifiers.is_none() && input.key_down(egui::Key::Space)
        })
}

fn board_layers(ui: &mut Ui, result: &SourceComparison, hidden: &mut HiddenLayers) -> bool {
    ui.strong("Layers · A and B");
    let mut changed = false;
    ui.horizontal(|ui| {
        if ui
            .add(
                clip_ui::buttons::ButtonRole::Secondary
                    .for_ui(ui, "Show all")
                    .small(),
            )
            .clicked()
        {
            changed = !hidden.is_empty();
            hidden.clear();
        }
        if ui
            .add(
                clip_ui::buttons::ButtonRole::Secondary
                    .for_ui(ui, "Hide all")
                    .small(),
            )
            .clicked()
        {
            changed = hidden.len() != result.board_layers.len();
            hidden.extend(result.board_layers.keys().cloned());
        }
    });
    egui::ScrollArea::vertical().show(ui, |ui| {
        for (layer, [r, g, b, _]) in &result.board_layers {
            let mut visible = !hidden.contains(layer);
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(8.0, 8.0), egui::Sense::hover());
                ui.painter()
                    .rect_filled(rect, 2.0, Color32::from_rgb(*r, *g, *b));
                if ui.checkbox(&mut visible, layer.as_ref()).changed() {
                    changed = true;
                    if visible {
                        hidden.remove(layer);
                    } else {
                        hidden.insert(Arc::clone(layer));
                    }
                }
            });
        }
    });
    changed
}

fn change_visible(
    change: &little_clip_core::eda::source_compare::SourceChange,
    hidden: &HiddenLayers,
) -> bool {
    change.layers.is_empty() || change.layers.iter().any(|layer| !hidden.contains(layer))
}

fn source_changes(
    ui: &mut Ui,
    result: &SourceComparison,
    focus: &mut Option<[f64; 2]>,
    hidden: &HiddenLayers,
) {
    for warning in &result.warnings {
        ui.weak(warning);
    }
    if result.changes.is_empty() {
        return;
    }
    ui.collapsing("Changed source objects", |ui| {
        let changes: Vec<_> = result
            .changes
            .iter()
            .filter(|change| change_visible(change, hidden))
            .collect();
        let height = ui.spacing().interact_size.y;
        egui::ScrollArea::vertical().max_height(120.0).show_rows(
            ui,
            height,
            changes.len(),
            |ui, rows| {
                for index in rows {
                    let change = changes[index];
                    let side = if change.side == 0 { "A" } else { "B" };
                    if ui
                        .add_enabled(
                            change.center.is_some(),
                            egui::Button::selectable(false, format!("{side} · {}", change.label))
                                .truncate(),
                        )
                        .clicked()
                    {
                        *focus = change.center;
                    }
                }
            },
        );
    });
}

fn area(mm2: f64) -> String {
    if mm2 == 0.0 {
        "0 mm²".into()
    } else if mm2 < 0.01 {
        format!("{:.3} µm²", mm2 * 1_000_000.0)
    } else {
        format!("{mm2:.4} mm²")
    }
}

fn background() -> Color32 {
    Color32::from_rgb(18, 22, 26)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};

    #[test]
    fn space_shows_b_only_while_held_and_outside_text_editing() {
        let mut harness = Harness::builder().build_ui_state(
            |ui, (text, focus): &mut (String, bool)| {
                let edit = ui.add(egui::TextEdit::singleline(text).hint_text("Filter"));
                if *focus {
                    edit.request_focus();
                }
                ui.label(if hold_space(ui.ctx()) { "B" } else { "Changes" });
            },
            (String::new(), false),
        );
        let space = |pressed| egui::Event::Key {
            key: egui::Key::Space,
            physical_key: Some(egui::Key::Space),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        harness.event(space(true));
        harness.step();
        assert!(harness.query_by_label("B").is_some());
        harness.step();
        assert!(harness.query_by_label("B").is_some());
        harness.event(space(false));
        harness.step();
        assert!(harness.query_by_label("Changes").is_some());
        harness.state_mut().1 = true;
        harness.step();
        harness.event(space(true));
        harness.step();
        assert!(harness.query_by_label("Changes").is_some());
    }
}
