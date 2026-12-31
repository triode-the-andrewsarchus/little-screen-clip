//! EDA / PCB fabrication, Excellon drill, centroid, HPGL, and KiCad strips and viewers.
use little_clip_core::jobs::task::AsyncSlot;

pub(super) mod detail;
mod hpgl_canvas;
mod kicad;
mod layouts;
mod retained;
mod simulation;
pub(super) mod spice;
mod spice_schematic;

use super::navigation::CanvasTransform;
use super::read_job::{KeyedJob, RASTER_REPAINT, poll_current, poll_matching};
use super::{
    filesystem::Entry,
    media::PreviewData,
    shelf::preview::Ready,
    table_body::{TableBody, paint_cell},
};
use crate::{
    file_source::FileSource,
    icons::Icon,
    shell::{StudioPanelLayout, StudioShell},
    ui_appearance::WorkbenchColors,
};
use clip_ui::buttons::ButtonRole;
use egui::{Align2, Color32, FontId, Pos2, Rect, Stroke, TextureHandle, Vec2, pos2, vec2};
use little_clip_core::eda::{
    CompanionScope, Document, EdaFormat, RasterRegion, StripSummary,
    drawing::Drawing,
    gerber::GerberDocument,
    hpgl::{HpglDocument, pen_rgb},
    kicad::PcbLayerBucket,
    pick_place::{PickAndPlaceDocument, PlacementSide},
    raster_transform, read_document_scoped,
    spice::SpiceNetlistDocument,
};
use little_clip_core::jobs::{BackgroundJobs, task::Task};
use little_clip_core::palette::AppPalette;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, LazyLock, atomic::AtomicBool};
use std::task::Poll;
#[cfg(test)]
use std::time::Duration;

pub(super) static LARGE_SPICE_JOBS: LazyLock<BackgroundJobs> =
    LazyLock::new(|| BackgroundJobs::shared(little_clip_core::jobs::Pool::Render, 1, 1));
pub(super) const SPICE_LAYOUT_SECONDS: u64 = 10;

/// Resolve ambiguous brush, RAW image and text suffixes on the reader worker.
pub(super) fn identified(path: &Path, cancel: &AtomicBool) -> bool {
    EdaFormat::extension_hint(path).is_some()
        || is_gerber_gbr_file(path)
        || is_spice_raw_file(path)
        || little_clip_core::eda::ltspice::is_schematic_path(path)
        || little_clip_core::eda::is_import_path(path, cancel)
}

pub(super) fn is_gerber_gbr_file(path: &Path) -> bool {
    little_clip_core::eda::is_gerber_gbr_path(path)
}

pub(super) fn is_spice_raw_file(path: &Path) -> bool {
    little_clip_core::eda::is_spice_raw_path(path)
}

pub(super) fn icon_for_format(format: EdaFormat) -> Icon {
    match format {
        EdaFormat::Drawing(..)
        | EdaFormat::Gerber
        | EdaFormat::Excellon
        | EdaFormat::KicadPcb
        | EdaFormat::KicadFootprint
        | EdaFormat::GerberJob => Icon::Layers,
        EdaFormat::PickAndPlace => Icon::Grid,
        EdaFormat::Hpgl => Icon::Pencil,
        EdaFormat::KicadSchematic | EdaFormat::KicadSymbolLib => Icon::NodeTree,
        EdaFormat::KicadProject | EdaFormat::SpiceNetlist => Icon::Code,
        EdaFormat::SpiceRaw => Icon::Waves,
        EdaFormat::LtspicePlot | EdaFormat::LtspiceSchematic => Icon::Zap,
    }
}

pub(super) fn routing_preview(
    path: &Path,
    revision: u64,
    token: &AtomicBool,
) -> Option<PreviewData> {
    let strip = little_clip_core::eda::routing_preview(path, revision, [240, 96], token)?;
    Some(board_preview(strip))
}

fn board_preview(strip: little_clip_core::eda::BoardStrip) -> PreviewData {
    let mut data = summary_preview(strip.summary);
    data.image = strip.image;
    data
}

pub(super) fn load_listing(path: &Path, revision: u64, token: &AtomicBool) -> PreviewData {
    load_listing_scoped(path, revision, CompanionScope::Local, token)
}

pub(super) fn load_listing_scoped(
    path: &Path,
    revision: u64,
    scope: CompanionScope,
    token: &AtomicBool,
) -> PreviewData {
    super::previews::with_listing_revision(path, revision, Icon::Alert, || {
        match little_clip_core::eda::read_board_strip(path, [240, 96], token) {
            Ok(Some(strip)) => board_preview(Arc::unwrap_or_clone(strip)),
            Ok(None) => load_preview(path, scope, token, true),
            Err(error) => PreviewData::new(String::new(), error, Icon::Layers),
        }
    })
}

pub(super) fn load(path: &Path, token: &AtomicBool) -> PreviewData {
    load_scoped(path, CompanionScope::Local, token)
}

pub(super) fn load_scoped(path: &Path, scope: CompanionScope, token: &AtomicBool) -> PreviewData {
    load_preview(path, scope, token, false)
}

fn load_preview(
    path: &Path,
    scope: CompanionScope,
    token: &AtomicBool,
    defer_netlist: bool,
) -> PreviewData {
    match read_document_scoped(path, scope, token) {
        Ok(Document::SpiceNetlist(netlist)) => {
            let mut data = summary_preview(netlist.strip_summary());
            if netlist.no_circuit_reason().is_none() {
                if defer_netlist {
                    data.spice_layout = Some(Arc::from(netlist));
                } else {
                    paint_spice_thumbnail(&mut data, &netlist, token);
                }
            }
            data
        }
        Ok(document) => {
            let mut data = summary_preview(document.strip_summary());
            data.image = document.render_thumbnail([240, 96], token).ok();
            data
        }
        Err(error) => PreviewData::new(String::new(), error, Icon::Layers),
    }
}

fn summary_preview(summary: StripSummary) -> PreviewData {
    let mut data = PreviewData::new(
        String::new(),
        summary.detail.clone(),
        icon_for_format(summary.format),
    );
    data.payload = crate::file_manager::media::PreviewPayload::Eda(Arc::new(summary));
    data
}

pub(super) fn load_spice_artwork(
    path: &Path,
    revision: u64,
    netlist: &SpiceNetlistDocument,
    token: &AtomicBool,
) -> PreviewData {
    super::previews::with_listing_revision(path, revision, Icon::Alert, || {
        let mut data = summary_preview(netlist.strip_summary());
        paint_spice_thumbnail(&mut data, netlist, token);
        data
    })
}

fn paint_spice_thumbnail(
    data: &mut PreviewData,
    netlist: &SpiceNetlistDocument,
    token: &AtomicBool,
) {
    match netlist.render_schematic_thumbnail([240, 144], token) {
        Ok((image, limited)) => {
            data.image = Some(image);
            if limited {
                spice_artwork_notice(
                    data,
                    "Partial schematic",
                    "The drawing omits some source devices",
                );
            }
        }
        Err(reason) => spice_artwork_notice(data, "Schematic unavailable", &reason),
    }
}

pub(super) fn spice_artwork_notice(data: &mut PreviewData, label: &str, detail: &str) {
    if let crate::file_manager::media::PreviewPayload::Eda(summary) = &mut data.payload {
        let specs = &mut Arc::make_mut(summary).specs;
        specs.push_str(" · ");
        specs.push_str(label);
    }
    data.detail.push_str(" · ");
    data.detail.push_str(detail);
}

pub(super) fn show_list(
    ui: &mut egui::Ui,
    row: Rect,
    entry: &Entry,
    columns: Option<super::ui::ListColumns>,
    ready: Option<&Ready>,
    colors: WorkbenchColors,
) {
    let fallback = EdaFormat::extension_hint(&entry.path).map_or("EDA / PCB", |f| f.label());
    let detail = ready.map_or(fallback, |r| r.data.detail.as_str());
    let rect = super::ui::information_strip(ui, row, entry, detail, columns, colors);
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    painter.rect_filled(rect, 3.0, colors.recessed);

    let summary = ready.and_then(|r| r.data.eda());
    let texture = ready.and_then(|r| r.texture.as_ref());
    paint_strip_contents(
        &painter,
        ui,
        rect,
        summary.map(Arc::as_ref),
        texture,
        colors,
    );
}

fn paint_strip_contents(
    painter: &egui::Painter,
    ui: &egui::Ui,
    rect: Rect,
    summary: Option<&StripSummary>,
    texture: Option<&TextureHandle>,
    colors: WorkbenchColors,
) {
    let thumb_w = (rect.height() * 1.65).clamp(48.0, (rect.width() * 0.42).max(48.0));
    let thumb_rect = Rect::from_min_size(
        rect.min + vec2(4.0, 4.0),
        vec2((thumb_w - 8.0).max(16.0), (rect.height() - 8.0).max(16.0)),
    );
    painter.rect_filled(thumb_rect, 2.0, Color32::from_rgb(18, 22, 26));
    painter.rect_stroke(
        thumb_rect,
        2.0,
        Stroke::new(1.0, colors.border),
        egui::StrokeKind::Inside,
    );

    if let Some(tex) = texture {
        let tex_size = tex.resolution_vec2();
        if tex_size.x > 0.0 && tex_size.y > 0.0 {
            let scale = (thumb_rect.width() / tex_size.x).min(thumb_rect.height() / tex_size.y);
            let drawn = Rect::from_center_size(thumb_rect.center(), tex_size * scale);
            painter.image(
                tex.id(),
                drawn,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
    }

    let text_left = thumb_rect.right() + 10.0;
    if let Some(summary) = summary
        && rect.right() - text_left > 60.0
    {
        let text_w = (rect.right() - text_left - 8.0).max(20.0);
        let headline_font = egui::TextStyle::Body.resolve(ui.style());
        let sub_font = egui::TextStyle::Small.resolve(ui.style());
        let headline_galley = painter.layout(
            summary.headline.clone(),
            headline_font,
            colors.text_primary,
            text_w,
        );
        painter.galley(
            pos2(text_left, rect.top() + 8.0),
            headline_galley,
            colors.text_primary,
        );
        let specs_galley = painter.layout(
            summary.specs.clone(),
            sub_font,
            colors.text_secondary,
            text_w,
        );
        painter.galley(
            pos2(text_left, rect.top() + 30.0),
            specs_galley,
            colors.text_secondary,
        );
    }
}

#[derive(Default)]
struct ViewerState {
    drawing: Option<Result<retained::Drawing, String>>,
    raster: ViewerRaster,
    detail: detail::TileCache<RasterRequest, egui::ColorImage, TextureHandle>,
    hpgl: hpgl_canvas::PlotCache,
    source_lines: Vec<std::ops::Range<usize>>,
    selected_line: Option<usize>,
    source_scroll: bool,
    selected_aperture: Option<i32>,
    selected_tool: Option<u32>,
    selected_placement: Option<usize>,
    side_filter: Option<PlacementSide>,
    placement_rows_by_side: [Vec<usize>; 3],
    hidden_pens: BTreeSet<u16>,
    show_rapid_moves: bool,
    show_vector_overlay: bool,
    hidden_layers: BTreeSet<Arc<str>>,
    fit_board: bool,
    pads_side: Option<&'static str>,
    pcb_layers: BTreeSet<PcbLayerBucket>,
    pcb_footprint_rows: Option<(String, Vec<usize>)>,
    filter_query: String,
    show_spice_source: bool,
    spice_node: Option<String>,
    spice_outline: Vec<(usize, String)>,
    spice_find: String,
    spice_find_missed: bool,
    selected_symbol: usize,
    selected_unit: i64,
    selected_plot: usize,
    hidden_traces: BTreeSet<usize>,
    show_phase: bool,
    zoom: f32,
    pan: Vec2,
}

impl ViewerState {
    fn new(source_lines: Vec<std::ops::Range<usize>>) -> Self {
        Self {
            source_lines,
            show_rapid_moves: true,
            pcb_layers: PcbLayerBucket::ALL.into_iter().collect(),
            selected_unit: 1,
            zoom: 1.0,
            ..Self::default()
        }
    }

    fn select_line(&mut self, line: usize) {
        self.selected_line = Some(line);
        self.source_scroll = true;
    }
}

#[derive(Clone)]
pub(super) struct CompanionLink {
    pub format: EdaFormat,
    pub source: FileSource,
}

fn companion_links(source: &FileSource, format: EdaFormat) -> Vec<CompanionLink> {
    use EdaFormat::*;
    use little_clip_core::eda::{
        ltspice::is_schematic_bytes,
        spice::{is_spice_raw_bytes, looks_like_ltspice_plt},
    };
    use std::io::Read;
    let candidates: &[(&str, EdaFormat)] = match format {
        KicadProject => &[("kicad_pcb", KicadPcb), ("kicad_sch", KicadSchematic)],
        SpiceNetlist | SpiceRaw | LtspicePlot | LtspiceSchematic => &[
            ("asc", LtspiceSchematic),
            ("cir", SpiceNetlist),
            ("sp", SpiceNetlist),
            ("spice", SpiceNetlist),
            ("raw", SpiceRaw),
            ("plt", LtspicePlot),
        ],
        _ => &[],
    };
    candidates
        .iter()
        .filter_map(|&(extension, kind)| {
            let path = source.path().with_extension(extension);
            if path == source.path() {
                return None;
            }
            let file = crate::file_source::open_regular_file(&path, false).ok()?;
            let sibling = FileSource::capture_file(&file).ok()?;
            if sibling.path() != path {
                return None;
            }
            let probe: fn(&[u8]) -> bool = match kind {
                SpiceRaw => is_spice_raw_bytes,
                LtspiceSchematic => is_schematic_bytes,
                LtspicePlot => looks_like_ltspice_plt,
                _ => {
                    return Some(CompanionLink {
                        format: kind,
                        source: sibling,
                    });
                }
            };
            let mut header = Vec::new();
            file.take(8192).read_to_end(&mut header).ok()?;
            if !probe(&header) || sibling.check().is_err() {
                return None;
            }
            Some(CompanionLink {
                format: kind,
                source: sibling,
            })
        })
        .collect()
}

pub(super) struct Viewer {
    doc: Arc<Document>,
    layouts: Option<layouts::Selector>,
    state: ViewerState,
    source: FileSource,
    related: Vec<CompanionLink>,
    project_parent: Option<CompanionLink>,
    requested: Option<CompanionLink>,
    plot_selection_note: Option<String>,
    show_project_source: bool,
    project_previews: kicad::ProjectPreviews,
    links_enabled: bool,
    simulation: simulation::View,
    spice_schematic: spice_schematic::View,
}

impl Viewer {
    pub(super) fn is_waveform(&self) -> bool {
        matches!(self.doc.as_ref(), Document::SpiceRaw(_))
    }

    pub(super) fn source(&self) -> &FileSource {
        &self.source
    }

    pub fn load(path: &Path, cancelled: &AtomicBool) -> Result<Self, String> {
        Self::load_scoped(path, CompanionScope::Local, cancelled)
    }

    pub fn load_scoped(
        path: &Path,
        scope: CompanionScope,
        cancelled: &AtomicBool,
    ) -> Result<Self, String> {
        let (doc, source) =
            little_clip_core::eda::read_viewer_document_scoped(path, scope, cancelled)?;
        let local = scope == CompanionScope::Local;
        let related = if local {
            companion_links(&source, doc.format())
        } else {
            Vec::new()
        };
        let source_lines = index_source_lines(source_text_for(&doc));
        let mut state = ViewerState::new(source_lines);
        if let Document::SpiceNetlist(net) = &doc {
            state.spice_outline = spice::netlist_outline(&net.source_excerpt);
        }
        state.fit_board = matches!(&doc, Document::Drawing(d) if d.board_bounds.is_some());
        state.drawing = retained::Drawing::prepare(&doc, cancelled);
        if cancelled.load(std::sync::atomic::Ordering::Relaxed) {
            return Err("EDA viewer preparation cancelled".into());
        }
        source.check()?;
        if let Document::PickAndPlace(placements) = &doc {
            for (index, placement) in placements.placements.iter().enumerate() {
                state.placement_rows_by_side[placement_side_index(placement.side)].push(index);
            }
        }
        if let Document::KicadSymbolLib(lib) = &doc
            && let Some(symbol) = lib.symbols.first()
        {
            state.selected_unit = symbol.units[0];
        }
        let simulation = if local
            && matches!(&doc, Document::SpiceNetlist(net) if net.no_circuit_reason().is_none())
        {
            simulation::View::for_deck(&source, cancelled)
        } else {
            simulation::View::default()
        };
        let doc = Arc::new(doc);
        Ok(Self {
            layouts: layouts::Selector::new(&doc),
            doc,
            state,
            source,
            related,
            project_parent: None,
            requested: None,
            plot_selection_note: None,
            show_project_source: false,
            project_previews: Default::default(),
            links_enabled: local,
            simulation,
            spice_schematic: Default::default(),
        })
    }

    pub(super) fn enable_companion_links(&mut self, enabled: bool) {
        self.links_enabled = enabled;
    }

    pub(super) fn enable_simulation(&mut self, enabled: bool) {
        self.simulation.set_enabled(enabled);
    }

    pub(super) fn take_companion_link(&mut self) -> Option<(FileSource, CompanionLink)> {
        self.requested
            .take()
            .map(|link| (self.source.clone(), link))
    }

    pub(super) fn follow_companion_link(
        origin: FileSource,
        link: CompanionLink,
        cancelled: &AtomicBool,
    ) -> Result<(Self, FileSource), String> {
        origin.check()?;
        link.source.check()?;
        let mut viewer = Self::load(link.source.path(), cancelled)?;
        if viewer.source != link.source || viewer.doc.format() != link.format {
            return Err(
                "The related file changed. Reopen the original to refresh its links.".into(),
            );
        }
        origin.check()?;
        match (
            EdaFormat::extension_hint(origin.path()),
            viewer.doc.as_ref(),
        ) {
            (Some(EdaFormat::KicadProject), _) => {
                viewer.project_parent = Some(CompanionLink {
                    format: EdaFormat::KicadProject,
                    source: origin,
                });
            }
            (_, Document::SpiceRaw(raw))
                if origin
                    .path()
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("plt")) =>
            {
                let (doc, observed) =
                    little_clip_core::eda::read_viewer_document(origin.path(), cancelled)?;
                if observed != origin {
                    return Err(
                        "The plot settings changed. Reopen them before opening the waveform."
                            .into(),
                    );
                }
                if let Document::LtspicePlot(settings) = doc {
                    viewer.plot_selection_note =
                        Some(spice::apply_trace_names(&settings, raw, &mut viewer.state));
                }
            }
            _ => {}
        }
        Ok((viewer, link.source))
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, close: &mut bool, palette: &AppPalette) {
        let format = self.doc.format();
        let mut reset_view = false;
        StudioShell::new(format.label(), icon_for_format(format), palette, close).render_header(
            ui,
            |ui| {
                if format == EdaFormat::SpiceNetlist {
                    self.simulation.navigation(ui, palette);
                }
                if !matches!(
                    format,
                    EdaFormat::KicadProject | EdaFormat::SpiceNetlist | EdaFormat::LtspicePlot
                ) && ui
                    .add(ButtonRole::Secondary.button("Fit view", palette))
                    .clicked()
                {
                    reset_view = true;
                }
            },
        );
        if self.simulation.render_result(ui, palette) {
            return;
        }
        if let Some(layouts) = &mut self.layouts
            && let Some((doc, state)) = layouts.ui(ui, &self.source)
        {
            self.doc = doc;
            self.state = state;
            ui.ctx().request_repaint();
            return;
        }
        self.simulation.status(ui, &mut self.state);
        if self.project_navigation(ui) {
            return;
        }
        if self.links_enabled
            && matches!(
                format,
                EdaFormat::SpiceNetlist
                    | EdaFormat::SpiceRaw
                    | EdaFormat::LtspiceSchematic
                    | EdaFormat::LtspicePlot
            )
        {
            self.render_spice_companions(ui);
        }
        if let Some(note) = &self.plot_selection_note {
            ui.weak(note);
        }
        if reset_view {
            self.state.fit_board = false;
            self.state.zoom = 1.0;
            self.state.pan = Vec2::ZERO;
        }
        match self.doc.as_ref() {
            Document::LtspicePlot(settings) => {
                spice_tabs(ui, &mut self.state, "Plot settings");
                if self.state.show_spice_source {
                    render_source_rows(ui, &settings.source_excerpt, &mut self.state);
                } else {
                    egui::ScrollArea::vertical()
                        .show(ui, |ui| spice::render_plt_details(ui, settings));
                }
            }
            Document::LtspiceSchematic(sheet) => {
                spice_tabs(ui, &mut self.state, "Schematic");
                if self.state.show_spice_source {
                    render_source_rows(ui, &sheet.source_excerpt, &mut self.state);
                } else {
                    render_with_panels(ui, &self.doc, &mut self.state, palette);
                }
            }
            Document::SpiceNetlist(_) => {
                let related = self.links_enabled.then_some(self.related.as_slice());
                if !self.spice_schematic.ui(
                    ui,
                    &self.doc,
                    &self.source,
                    related.unwrap_or_default(),
                    palette,
                    &mut self.state,
                ) {
                    render_with_panels(ui, &self.doc, &mut self.state, palette);
                }
            }
            _ => render_with_panels(ui, &self.doc, &mut self.state, palette),
        }
    }

    // The project overview occupies the viewer. A child document only
    // needs a route back to it, then continues to its own controls.
    fn project_navigation(&mut self, ui: &mut egui::Ui) -> bool {
        let Document::KicadProject(project) = self.doc.as_ref() else {
            if self.links_enabled
                && let Some(link) = &self.project_parent
                && ui
                    .add(ButtonRole::Secondary.for_ui(ui, "Back to project"))
                    .clicked()
            {
                self.requested = Some(link.clone());
            }
            return false;
        };
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.show_project_source, false, "Overview");
            ui.selectable_value(&mut self.show_project_source, true, "Source JSON");
        });
        ui.separator();
        if self.show_project_source {
            render_source_rows(ui, &project.source_excerpt, &mut self.state);
        } else {
            egui::ScrollArea::vertical()
                .id_salt("project-overview")
                .show(ui, |ui| {
                    if self.links_enabled
                        && let Some(link) = self.project_previews.ui(ui, &self.related)
                    {
                        self.requested = Some(link);
                    }
                    kicad::render_project_details(ui, project);
                });
        }
        true
    }

    fn render_spice_companions(&mut self, ui: &mut egui::Ui) {
        if !self.related.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label("Same-name files");
                for link in &self.related {
                    let label = match link.format {
                        EdaFormat::SpiceRaw => "Waveform",
                        EdaFormat::LtspiceSchematic => "Schematic",
                        EdaFormat::LtspicePlot => "Plot settings",
                        _ => "Deck",
                    };
                    let file = link
                        .source
                        .path()
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy();
                    if ui
                        .link(format!("{label} · {file}"))
                        .on_hover_text("Matched by filename in this folder")
                        .clicked()
                    {
                        self.requested = Some(link.clone());
                    }
                }
            });
        }
        if self.doc.format() == EdaFormat::LtspicePlot
            && !self
                .related
                .iter()
                .any(|link| link.format == EdaFormat::SpiceRaw)
        {
            ui.weak("No same-name waveform file in this folder");
        }
    }
}

fn render_with_panels(
    ui: &mut egui::Ui,
    doc: &Arc<Document>,
    state: &mut ViewerState,
    palette: &AppPalette,
) {
    let layout = StudioPanelLayout::default()
        .with_left()
        .allocate_resizable(ui, palette, "eda/mod");
    if let Some(left) = layout.left {
        StudioPanelLayout::show_region(ui, left, |ui| render_left_panel(ui, doc, state, palette));
    }
    StudioPanelLayout::show_region(ui, layout.center, |ui| {
        render_center_panel(ui, doc, state, WorkbenchColors::from_palette(palette));
    });
}

fn render_left_panel(
    ui: &mut egui::Ui,
    doc: &Document,
    state: &mut ViewerState,
    palette: &AppPalette,
) {
    let mut render = |ui: &mut egui::Ui| match doc {
        Document::Gerber(gerber) => render_gerber_details(ui, gerber, state),
        Document::PickAndPlace(pos_doc) => {
            render_pick_place_details(ui, pos_doc, state, WorkbenchColors::from_palette(palette));
        }
        Document::Hpgl(hpgl) => render_hpgl_details(ui, hpgl, state, palette),
        Document::Drawing(sheet) => drawing_details(ui, sheet, state),
        Document::KicadPcb(pcb) => kicad::render_pcb_details(ui, pcb, state),
        Document::KicadSchematic(sch) => kicad::render_schematic_details(ui, sch, state),
        Document::KicadFootprint(fp) => kicad::render_footprint_details(ui, fp),
        Document::KicadSymbolLib(lib) => kicad::render_symbol_lib_details(ui, lib, state),
        Document::GerberJob(job) => kicad::render_gbrjob_details(ui, job),
        Document::KicadProject(_) => {}
        Document::SpiceNetlist(net) => spice::render_netlist_details(ui, net, state),
        Document::SpiceRaw(raw) => spice::render_raw_details(ui, raw, state),
        Document::LtspicePlot(_) => {}
        Document::LtspiceSchematic(sch) => {
            ui.label(sch.summary_line());
            if !sch.unresolved.is_empty() {
                ui.strong("Unresolved local symbol definitions");
                for name in &sch.unresolved {
                    ui.label(name);
                }
            }
            if sch.limited {
                ui.label("Drawing reached the preview limits.");
            }
        }
    };
    if matches!(doc, Document::PickAndPlace(_)) {
        render(ui);
    } else {
        egui::ScrollArea::vertical()
            .id_salt("eda-details")
            .auto_shrink([false, false])
            .show(ui, render);
    }
}

fn on_board_side(layer: &str, side: &str) -> bool {
    layer.starts_with(side) || matches!(layer, "Vias" | "Drills" | "Through pads" | "Board outline")
}

impl ViewerState {
    fn layer_visibility(&mut self, layer: &Arc<str>, visible: bool) {
        if visible {
            self.hidden_layers.remove(layer);
        } else {
            self.hidden_layers.insert(layer.clone());
        }
    }
}

fn layer_group(
    ui: &mut egui::Ui,
    sheet: &Drawing,
    state: &mut ViewerState,
    label: &str,
    include: fn(&str) -> bool,
) {
    let side = state.pads_side;
    let layers = sheet
        .layers
        .keys()
        .filter(|l| include(l) && side.is_none_or(|s| on_board_side(l, s)));
    if layers.clone().next().is_none() {
        return;
    }
    let mut visible = layers.clone().any(|l| !state.hidden_layers.contains(l));
    if ui.checkbox(&mut visible, label).changed() {
        for layer in layers {
            state.layer_visibility(layer, visible);
        }
    }
}

fn pads_controls(ui: &mut egui::Ui, sheet: &Drawing, state: &mut ViewerState) {
    ui.horizontal_wrapped(|ui| {
        for side in ["Top", "Bottom"] {
            if ui
                .selectable_label(state.pads_side == Some(side), side)
                .on_hover_text("Show this side and shared through holes")
                .clicked()
            {
                state.pads_side = Some(side);
                state.hidden_layers = sheet
                    .layers
                    .keys()
                    .filter(|layer| !on_board_side(layer, side))
                    .cloned()
                    .collect();
            }
        }
        if sheet.board_bounds.is_some()
            && ui
                .small_button("Fit board")
                .on_hover_text(
                    "Zoom to the board outline. Fit view shows off-board components too.",
                )
                .clicked()
        {
            state.fit_board = true;
        }
    });
    ui.horizontal_wrapped(|ui| {
        layer_group(ui, sheet, state, "Pours", |l| l.contains("pour"));
        layer_group(ui, sheet, state, "References", |l| {
            matches!(l, "Top" | "Bottom")
        });
    });
}

fn drawing_layers(ui: &mut egui::Ui, sheet: &Drawing, state: &mut ViewerState) {
    let pads = sheet.name == "PADS binary PCB" && sheet.units == "mm";
    ui.horizontal_wrapped(|ui| {
        ui.strong("Layers");
        if ui.small_button("Show all").clicked() {
            state.hidden_layers.clear();
            state.pads_side = None;
        }
    });
    if pads {
        pads_controls(ui, sheet, state);
    }
    for (layer, count) in &sheet.layers {
        let mut on = !state.hidden_layers.contains(layer);
        ui.horizontal(|ui| {
            let [r, g, b, _] = sheet.layer_color(layer);
            ui.colored_label(Color32::from_rgb(r, g, b), "■");
            let label = match layer.as_ref() {
                "Top" if pads => "Top references",
                "Bottom" if pads => "Bottom references",
                name => name,
            };
            let response = ui
                .checkbox(&mut on, format!("{label} · {count}"))
                .on_hover_text("Right-click to isolate this layer");
            if response.secondary_clicked() {
                state.pads_side = None;
                state.hidden_layers = sheet
                    .layers
                    .keys()
                    .filter(|l| *l != layer)
                    .cloned()
                    .collect();
            } else if response.changed() {
                if on
                    && state
                        .pads_side
                        .is_some_and(|side| !on_board_side(layer, side))
                {
                    state.pads_side = None;
                }
                state.layer_visibility(layer, on);
            }
        });
    }
}

fn drawing_details(ui: &mut egui::Ui, sheet: &Drawing, state: &mut ViewerState) {
    ui.strong(&sheet.title);
    ui.label(sheet.summary_line());
    for note in &sheet.notes {
        ui.weak(note);
    }
    ui.separator();
    drawing_layers(ui, sheet, state);
    if !sheet.details.is_empty() {
        ui.separator();
        let label = ui.strong("Details");
        ui.text_edit_singleline(&mut state.filter_query)
            .labelled_by(label.id);
        let query = state.filter_query.trim().to_lowercase();
        for (key, value) in sheet
            .details
            .iter()
            .filter(|(k, v)| {
                query.is_empty()
                    || k.to_lowercase().contains(&query)
                    || v.to_lowercase().contains(&query)
            })
            .take(256)
        {
            ui.label(egui::RichText::new(key).strong());
            ui.add(egui::Label::new(value).wrap().selectable(true));
        }
    }
}

fn paint_canvas_document(
    ui: &mut egui::Ui,
    rect: Rect,
    response: &egui::Response,
    doc: &Document,
    state: &mut ViewerState,
    colors: WorkbenchColors,
) -> String {
    let mut raw_readout = None;
    let cursor_mm = match doc {
        Document::Gerber(gerber) => paint_gerber_canvas(ui, rect, gerber, state, colors),
        Document::PickAndPlace(pos_doc) => {
            paint_pick_place_canvas(ui, rect, response, pos_doc, state, colors)
        }
        Document::Hpgl(hpgl) => paint_hpgl_canvas(ui, rect, response, hpgl, state, colors),
        Document::Drawing(_)
        | Document::KicadSchematic(_)
        | Document::LtspiceSchematic(_)
        | Document::KicadPcb(_)
        | Document::KicadFootprint(_) => {
            paint_drawing_canvas(ui, rect, detail_geometry(doc), state)
        }
        Document::KicadSymbolLib(_) | Document::GerberJob(_) => {
            paint_drawing_canvas(ui, rect, None, state)
        }
        Document::SpiceRaw(raw) => {
            raw_readout = Some(spice::paint_raw_center(ui, rect, raw, state, colors));
            None
        }
        Document::KicadProject(_) | Document::SpiceNetlist(_) | Document::LtspicePlot(_) => None,
    };

    let zoom_pct = (state.zoom * 100.0).round() as i32;
    let units = if let Document::Drawing(sheet) = doc {
        sheet.units
    } else if matches!(doc, Document::LtspiceSchematic(_)) {
        "sheet units"
    } else {
        "mm"
    };
    raw_readout.unwrap_or_else(|| {
        cursor_mm
            .map(|[x, y]| {
                format!(
                    "Cursor {x:.3}, {y:.3} {units} · {zoom_pct}% · drag to pan · scroll to zoom · double-click to fit"
                )
            })
            .unwrap_or_else(|| {
                format!("{zoom_pct}% · drag to pan · scroll to zoom · double-click to fit")
            })
    })
}

const EDA_MIN_ZOOM: f32 = 0.1;
const EDA_MAX_ZOOM: f32 = 64.0;

pub(super) fn eda_pan_zoom_canvas(
    ui: &egui::Ui,
    rect: Rect,
    center: Pos2,
    response: &egui::Response,
    zoom: &mut f32,
    pan: &mut Vec2,
) {
    let max_pan = rect.size() * (*zoom).max(1.0) * 8.0;
    if response.dragged() {
        *pan = (*pan + ui.input(|i| i.pointer.delta())).clamp(-max_pan, max_pan);
    }
    if response.double_clicked() {
        *zoom = 1.0;
        *pan = Vec2::ZERO;
        return;
    }
    if !response.hovered() {
        return;
    }

    let wheel_y = crate::ui_ext::wheel_delta_including_start(ui.ctx()).y;
    let pinch = ui.input(|i| i.zoom_delta());
    let scroll_y = if wheel_y != 0.0 || (pinch - 1.0).abs() > f32::EPSILON {
        wheel_y
    } else {
        ui.input(|i| i.smooth_scroll_delta.y)
    };
    let factor = (scroll_y * 0.004).exp() * pinch;
    if (factor - 1.0).abs() <= f32::EPSILON {
        return;
    }

    let prev_zoom = *zoom;
    let next_zoom = (prev_zoom * factor).clamp(EDA_MIN_ZOOM, EDA_MAX_ZOOM);
    let camera = CanvasTransform {
        world: Pos2::ZERO,
        screen: pan.to_pos2(),
        scale: prev_zoom.max(f32::EPSILON),
    };
    let anchor = ui.input(|i| i.pointer.hover_pos()).unwrap_or(center) - center;
    let clamped_pan = rect.size() * next_zoom.max(1.0) * 8.0;
    *pan = camera
        .zoom_screen(anchor.to_pos2(), next_zoom)
        .to_vec2()
        .clamp(-clamped_pan, clamped_pan);
    *zoom = next_zoom;
}

pub(super) fn eda_fit_rect(rect: Rect) -> Rect {
    if rect.width() > 48.0 && rect.height() > 48.0 {
        rect.shrink(12.0)
    } else {
        rect
    }
}

fn render_center_panel(
    ui: &mut egui::Ui,
    doc: &Arc<Document>,
    state: &mut ViewerState,
    colors: WorkbenchColors,
) {
    if let Document::SpiceNetlist(net) = doc.as_ref() {
        spice::source_search(ui, &net.source_excerpt, state);
        render_source_rows(ui, &net.source_excerpt, state);
        return;
    }

    let has_source = matches!(doc.as_ref(), Document::Hpgl(_)) && !state.source_lines.is_empty();
    let canvas_h = if has_source {
        (ui.available_height() - 160.0).max(120.0)
    } else {
        (ui.available_height() - 26.0).max(120.0)
    };
    let (rect, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), canvas_h),
        egui::Sense::click_and_drag(),
    );
    let zoom_center = if matches!(doc.as_ref(), Document::SpiceRaw(_)) {
        spice::raw_plot_rect(rect).center()
    } else {
        rect.center()
    };
    eda_pan_zoom_canvas(
        ui,
        rect,
        zoom_center,
        &response,
        &mut state.zoom,
        &mut state.pan,
    );

    if !matches!(state.drawing, Some(Ok(_))) {
        if let Some(request) = RasterRequest::for_document(doc, state) {
            state.raster.update(ui.ctx(), doc, request);
        }
        if state.fit_board
            && let Document::Drawing(sheet) = doc.as_ref()
        {
            fit_board(rect, state, sheet);
        }
        update_detail(ui, rect, doc, state);
    }
    let coord_text = paint_canvas_document(ui, rect, &response, doc, state, colors);
    match state.raster.display.as_ref().map(|(_, image)| image) {
        Some(Err(error)) => {
            ui.label(error);
        }
        None if state.raster.pending.is_some() => {
            ui.label("Rendering preview…");
        }
        _ => {
            ui.label(coord_text);
            if let Some(Err(reason)) = &state.drawing {
                ui.weak("Viewport rendering").on_hover_text(reason);
            }
        }
    }

    if has_source {
        render_source_rows(ui, source_text_for(doc), state);
    }
}

// Adjust the camera once the overview arrives. Keep the original world
// transform so detail tiles, cursor coordinates and off-board parts still agree.
fn fit_board(rect: Rect, state: &mut ViewerState, sheet: &Drawing) {
    let Some([x, y, right, bottom]) = sheet.board_bounds else {
        return;
    };
    let Some(texture) = state.raster.texture() else {
        return;
    };
    let (full, _) = fit_preview(rect, texture.resolution_vec2(), 1., Vec2::ZERO);
    let size = texture.resolution().map(|v| v as u32);
    let Some(mapping) = RasterMapping::new(full, size, sheet.bounds, true) else {
        return;
    };
    let board = Rect::from_two_pos(mapping.screen([x, y]), mapping.screen([right, bottom]));
    let ratio = eda_fit_rect(rect).size() / board.size();
    state.zoom = (ratio.x.min(ratio.y) * 0.96).clamp(1., EDA_MAX_ZOOM);
    state.pan = (rect.center() - board.center()) * state.zoom;
    state.fit_board = false;
}

fn update_detail(ui: &egui::Ui, rect: Rect, doc: &Arc<Document>, state: &mut ViewerState) {
    let regions = detail_geometry(doc)
        .and_then(|(bounds, y_down)| {
            let view = RasterView::new(rect, state)?;
            let mapping = view.mapping(bounds, y_down)?;
            let visible = rect.intersect(view.drawn).intersect(ui.clip_rect());
            Some(detail::detail_regions(
                visible,
                &mapping,
                view.scale,
                ui.ctx().pixels_per_point(),
            ))
        })
        .unwrap_or_default();
    let layers = matches!(doc.as_ref(), Document::KicadPcb(_)).then(|| state.pcb_layers.clone());
    let wanted = regions
        .into_iter()
        .map(|region| {
            if matches!(doc.as_ref(), Document::Drawing(_)) {
                RasterRequest::Drawing(Some(region), state.hidden_layers.clone())
            } else {
                RasterRequest::Detail(region, layers.clone())
            }
        })
        .collect();
    let document = Arc::clone(doc);
    state.detail.update(
        ui.ctx(),
        wanted,
        RasterRequest::compatible,
        move |request, cancel| request.render(&document, cancel),
        |ctx, image| ctx.load_texture("eda-detail", image, egui::TextureOptions::NEAREST),
    );
}

fn spice_tabs(ui: &mut egui::Ui, state: &mut ViewerState, primary: &str) {
    ui.horizontal(|ui| {
        ui.selectable_value(&mut state.show_spice_source, false, primary);
        ui.selectable_value(&mut state.show_spice_source, true, "Source");
    });
    ui.separator();
}

#[derive(Clone, PartialEq)]
enum RasterRequest {
    Drawing(Option<RasterRegion>, BTreeSet<Arc<str>>),
    Fixed([u32; 2]),
    Pcb(BTreeSet<PcbLayerBucket>),
    Symbol(usize, i64),
    Detail(RasterRegion, Option<BTreeSet<PcbLayerBucket>>),
}

impl RasterRequest {
    fn for_document(doc: &Document, state: &ViewerState) -> Option<Self> {
        Some(match doc {
            Document::Drawing(_) => Self::Drawing(None, state.hidden_layers.clone()),
            Document::KicadPcb(_) => Self::Pcb(state.pcb_layers.clone()),
            Document::KicadSymbolLib(_) => Self::Symbol(state.selected_symbol, state.selected_unit),
            Document::Gerber(_) => Self::Fixed(retained::ARTWORK_SIZE),
            Document::KicadFootprint(_) => Self::Fixed([1024, 1024]),
            Document::KicadSchematic(_) | Document::LtspiceSchematic(_) => {
                Self::Fixed([1400, 1000])
            }
            Document::GerberJob(_) => Self::Fixed([1024, 700]),
            _ => return None,
        })
    }

    fn compatible(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Drawing(_, layers), Self::Drawing(_, other_layers)) => layers == other_layers,
            (Self::Detail(_, layers), Self::Detail(_, other_layers)) => layers == other_layers,
            _ => self == other,
        }
    }

    fn render(self, doc: &Document, cancelled: &AtomicBool) -> Result<egui::ColorImage, String> {
        let image = match (self, doc) {
            (Self::Drawing(region, hidden), Document::Drawing(sheet)) => {
                sheet.render(region, [1400, 1000], &hidden, cancelled)
            }
            (Self::Fixed(size), doc) => doc.render_thumbnail(size, cancelled),
            (Self::Pcb(layers), Document::KicadPcb(pcb)) => {
                pcb.render_layers([1400, 1000], &layers, cancelled)
            }
            (Self::Symbol(index, unit), Document::KicadSymbolLib(lib)) => {
                lib.render_symbol_thumbnail(index, unit, [1024, 1024], cancelled)
            }
            (Self::Detail(region, Some(layers)), Document::KicadPcb(pcb)) => {
                pcb.render_region(region, &layers, cancelled)
            }
            (Self::Detail(region, None), Document::KicadSchematic(sch)) => {
                sch.render_region(region, cancelled)
            }
            (Self::Detail(region, None), Document::KicadFootprint(fp)) => {
                fp.render_region(region, cancelled)
            }
            (Self::Detail(region, None), Document::LtspiceSchematic(sch)) => {
                sch.render_region(region, cancelled)
            }
            (Self::Detail(region, None), Document::Gerber(artwork)) => {
                artwork.render_region(region, cancelled)
            }
            _ => return Err("Invalid EDA raster request".into()),
        }?;
        Ok(egui::ColorImage::from_rgba_premultiplied(
            [image.width as usize, image.height as usize],
            &image.premultiplied_rgba,
        ))
    }
}

#[derive(Default)]
struct ViewerRaster {
    pending: KeyedJob<RasterRequest, egui::ColorImage>,
    display: Option<(RasterRequest, Result<TextureHandle, String>)>,
}

impl ViewerRaster {
    fn update(&mut self, ctx: &egui::Context, doc: &Arc<Document>, wanted: RasterRequest) {
        if self
            .display
            .as_ref()
            .is_some_and(|(request, _)| *request == wanted)
        {
            self.retire_pending(ctx);
            return;
        }
        if self
            .display
            .as_ref()
            .is_some_and(|(request, result)| !request.compatible(&wanted) || result.is_err())
        {
            self.display = None;
        }
        match poll_current(ctx, &mut self.pending, &wanted) {
            Poll::Pending => return,
            Poll::Ready(Some(image)) => {
                self.display = Some((
                    wanted,
                    image.map(|image| {
                        ctx.load_texture("eda-viewer", image, egui::TextureOptions::LINEAR)
                    }),
                ));
                return;
            }
            Poll::Ready(None) => {}
        }

        let document = Arc::clone(doc);
        let request = wanted.clone();
        self.pending = Some(AsyncSlot::new(
            wanted,
            Task::start_unbounded(BackgroundJobs::global(), move |cancelled| {
                request.render(&document, cancelled)
            }),
        ));
        ctx.request_repaint_after(RASTER_REPAINT);
    }

    fn retire_pending(&mut self, ctx: &egui::Context) {
        let _ = poll_matching(ctx, &mut self.pending, |_| false);
    }

    fn texture(&self) -> Option<&TextureHandle> {
        self.display
            .as_ref()
            .and_then(|(_, result)| result.as_ref().ok())
    }
}

pub(super) struct RasterMapping {
    center: Pos2,
    center_world: [f64; 2],
    points_per_mm: [f64; 2],
}

impl RasterMapping {
    pub(super) fn new(drawn: Rect, size: [u32; 2], bounds: [f64; 4], y_down: bool) -> Option<Self> {
        let transform = raster_transform(bounds, size, y_down)?;
        let scale = drawn.width() / size[0] as f32;
        Some(Self {
            center: drawn.center(),
            center_world: [
                bounds[0] * 0.5 + bounds[2] * 0.5,
                bounds[1] * 0.5 + bounds[3] * 0.5,
            ],
            points_per_mm: [
                f64::from(transform.sx * scale),
                f64::from(transform.sy * scale),
            ],
        })
    }

    pub(super) fn screen(&self, [x, y]: [f64; 2]) -> Pos2 {
        self.center + self.offset([x - self.center_world[0], y - self.center_world[1]])
    }

    fn offset(&self, [x, y]: [f64; 2]) -> Vec2 {
        vec2(
            (x * self.points_per_mm[0]) as f32,
            (y * self.points_per_mm[1]) as f32,
        )
    }

    pub(super) fn region_rect(&self, region: RasterRegion) -> Rect {
        Rect::from_two_pos(self.screen(region.origin), self.screen(region.far_corner()))
    }

    pub(super) fn world(&self, pos: Pos2) -> [f64; 2] {
        let delta = pos - self.center;
        [
            self.center_world[0] + f64::from(delta.x) / self.points_per_mm[0],
            self.center_world[1] + f64::from(delta.y) / self.points_per_mm[1],
        ]
    }
}

fn paint_drawing_canvas(
    ui: &egui::Ui,
    rect: Rect,
    geometry: Option<([f64; 4], bool)>,
    state: &ViewerState,
) -> Option<[f64; 2]> {
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    paint_drawing(&painter, rect, geometry, state)
        .and_then(|mapping| raster_cursor(ui, rect, &mapping))
}

fn paint_drawing(
    painter: &egui::Painter,
    rect: Rect,
    geometry: Option<([f64; 4], bool)>,
    state: &ViewerState,
) -> Option<RasterMapping> {
    if let Some(Ok(drawing)) = &state.drawing {
        drawing.paint(painter, rect, state.zoom, state.pan)
    } else {
        paint_raster(painter, rect, geometry, state)
    }
}

fn paint_raster(
    painter: &egui::Painter,
    rect: Rect,
    geometry: Option<([f64; 4], bool)>,
    state: &ViewerState,
) -> Option<RasterMapping> {
    painter.rect_filled(rect, 3.0, Color32::from_rgb(18, 22, 26));
    let view = RasterView::new(rect, state)?;
    let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
    painter.image(view.texture.id(), view.drawn, uv, Color32::WHITE);
    let (bounds, y_down) = geometry?;
    let mapping = view.mapping(bounds, y_down)?;
    let detail_painter = painter.with_clip_rect(view.drawn.intersect(painter.clip_rect()));
    for (request, texture) in state.detail.visible() {
        if let (
            RasterRequest::Detail(region, _) | RasterRequest::Drawing(Some(region), _),
            Ok(texture),
        ) = (request, texture)
        {
            detail_painter.image(
                texture.id(),
                mapping.region_rect(*region),
                uv,
                Color32::WHITE,
            );
        }
    }
    Some(mapping)
}

struct RasterView<'a> {
    texture: &'a TextureHandle,
    drawn: Rect,
    scale: f32,
}

impl<'a> RasterView<'a> {
    fn new(rect: Rect, state: &'a ViewerState) -> Option<Self> {
        let texture = state.raster.texture()?;
        let size = texture.resolution_vec2();
        let (drawn, scale) = fit_preview(rect, size, state.zoom, state.pan);
        Some(Self {
            texture,
            drawn,
            scale,
        })
    }

    fn mapping(&self, bounds: [f64; 4], y_down: bool) -> Option<RasterMapping> {
        RasterMapping::new(
            self.drawn,
            self.texture.resolution().map(|dim| dim as u32),
            bounds,
            y_down,
        )
    }
}

fn fit_preview(rect: Rect, size: Vec2, zoom: f32, pan: Vec2) -> (Rect, f32) {
    let fit = eda_fit_rect(rect).size().max(Vec2::splat(1.0)) / size;
    let scale = fit.x.min(fit.y) * zoom;
    (
        Rect::from_center_size(rect.center() + pan, size * scale),
        scale,
    )
}

fn detail_geometry(doc: &Document) -> Option<([f64; 4], bool)> {
    match doc {
        Document::Drawing(sheet) => Some((sheet.bounds, true)),
        Document::Gerber(artwork) => Some((artwork.bounds_mm, false)),
        Document::LtspiceSchematic(sch) => Some((sch.bounds, true)),
        Document::KicadPcb(pcb) => Some((pcb.bounds_mm, true)),
        Document::KicadFootprint(fp) => Some((fp.bounds_mm, true)),
        Document::KicadSchematic(sch) => Some((
            sch.bounds_mm,
            sch.scene
                .as_ref()
                .is_none_or(|scene| scene.items.is_empty() || scene.y_down),
        )),
        _ => None,
    }
}

fn raster_cursor(ui: &egui::Ui, rect: Rect, mapping: &RasterMapping) -> Option<[f64; 2]> {
    super::ui::preview_hovered(ui, rect)
        .then(|| ui.input(|i| i.pointer.hover_pos()))
        .flatten()
        .map(|pos| mapping.world(pos))
}

fn paint_gerber_canvas(
    ui: &mut egui::Ui,
    rect: Rect,
    gerber: &GerberDocument,
    state: &ViewerState,
    colors: WorkbenchColors,
) -> Option<[f64; 2]> {
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let mapping = paint_drawing(&painter, rect, Some((gerber.bounds_mm, false)), state)?;

    if state.show_vector_overlay
        || state.selected_aperture.is_some()
        || state.selected_tool.is_some()
    {
        paint_gerber_overlays(&painter, &mapping, gerber, state, colors);
    }
    paint_crosshair(&painter, rect, mapping.screen([0.0, 0.0]));
    raster_cursor(ui, rect, &mapping)
}

fn is_poly_selected(
    state: &ViewerState,
    poly: &little_clip_core::eda::gerber::VectorPolyline,
) -> bool {
    match (state.selected_tool, state.selected_aperture, poly.aperture) {
        (Some(t), _, Some(ap)) => i32::try_from(t).ok() == Some(ap),
        (_, Some(sel_d), Some(ap)) => sel_d == ap,
        _ => false,
    }
}

fn paint_gerber_overlays(
    painter: &egui::Painter,
    mapping: &RasterMapping,
    gerber: &GerberDocument,
    state: &ViewerState,
    colors: WorkbenchColors,
) {
    for poly in &gerber.polylines {
        let selected_match = is_poly_selected(state, poly);
        if !state.show_vector_overlay && !selected_match {
            continue;
        }
        let color = if selected_match {
            colors.focus
        } else if poly.clear {
            Color32::from_rgba_unmultiplied(240, 92, 92, 160)
        } else {
            Color32::from_rgba_unmultiplied(220, 230, 240, 95)
        };
        let stroke = Stroke::new(if selected_match { 2.2 } else { 1.0 }, color);
        let screen_pts: Vec<Pos2> = poly
            .points
            .iter()
            .map(|&point| mapping.screen(point))
            .collect();
        for seg in screen_pts.windows(2) {
            painter.line_segment([seg[0], seg[1]], stroke);
        }
        if poly.closed && screen_pts.len() >= 3 {
            painter.line_segment([*screen_pts.last().unwrap(), screen_pts[0]], stroke);
        }
    }
}

fn paint_pick_place_canvas(
    ui: &mut egui::Ui,
    rect: Rect,
    response: &egui::Response,
    pos_doc: &PickAndPlaceDocument,
    state: &mut ViewerState,
    colors: WorkbenchColors,
) -> Option<[f64; 2]> {
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    painter.rect_filled(rect, 3.0, Color32::from_rgb(18, 22, 26));
    let fit_rect = eda_fit_rect(rect);
    let bounds = pos_doc.bounds_mm;
    paint_origin_crosshair(&painter, fit_rect, rect, bounds, state.zoom, state.pan);

    let hover = super::ui::preview_hovered(ui, rect)
        .then(|| ui.input(|i| i.pointer.hover_pos()))
        .flatten();
    let mut best_hit: Option<(usize, f32)> = None;
    let show_labels = state.zoom >= 2.2 || pos_doc.placements.len() <= 36;

    for (idx, item) in pos_doc.placements.iter().enumerate() {
        if state.side_filter.is_some_and(|side| item.side != side) {
            continue;
        }
        let center = crate::ui_ext::fit_cartesian_point(
            fit_rect,
            bounds,
            [item.x_mm, item.y_mm],
            state.zoom,
            state.pan,
        );
        let [r, g, b] = item.side.rgb();
        let is_selected = state.selected_placement == Some(idx);
        let fill = Color32::from_rgba_unmultiplied(r, g, b, if is_selected { 245 } else { 190 });
        let size = (5.0 * state.zoom.sqrt()).clamp(4.0, 18.0);
        let rad = (-item.rotation_deg).to_radians() as f32;
        let (s, c) = rad.sin_cos();
        let hw = size * 0.7;
        let hh = size * 0.45;
        let poly: Vec<Pos2> = [[-hw, -hh], [hw, -hh], [hw, hh], [-hw, hh]]
            .into_iter()
            .map(|[lx, ly]| pos2(center.x + lx * c - ly * s, center.y + lx * s + ly * c))
            .collect();
        painter.add(egui::Shape::convex_polygon(
            poly,
            fill,
            Stroke::new(
                if is_selected { 2.0 } else { 1.0 },
                if is_selected {
                    colors.focus
                } else {
                    Color32::from_rgb(235, 240, 245)
                },
            ),
        ));
        let pin_tip = pos2(center.x + hw * 1.1 * c, center.y + hw * 1.1 * s);
        painter.line_segment([center, pin_tip], Stroke::new(1.5, Color32::WHITE));
        if show_labels && rect.contains(center) {
            painter.text(
                center + vec2(0.0, -hh - 3.0),
                Align2::CENTER_BOTTOM,
                &item.ref_des,
                FontId::proportional(10.5),
                colors.text_primary,
            );
        }
        if let Some(pointer) = hover {
            let d2 = pointer.distance_sq(center);
            if d2 < 144.0 && best_hit.is_none_or(|(_, best)| d2 < best) {
                best_hit = Some((idx, d2));
            }
        }
    }
    if response.clicked()
        && let Some((idx, _)) = best_hit
    {
        state.selected_placement = Some(idx);
    }
    cursor_coords(ui, fit_rect, bounds, state.zoom, state.pan, false)
}

fn paint_hpgl_canvas(
    ui: &mut egui::Ui,
    rect: Rect,
    response: &egui::Response,
    hpgl: &HpglDocument,
    state: &mut ViewerState,
    colors: WorkbenchColors,
) -> Option<[f64; 2]> {
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    painter.rect_filled(rect, 3.0, Color32::from_rgb(20, 23, 28));
    let fit_rect = eda_fit_rect(rect);
    let bounds = hpgl.bounds_mm;
    paint_origin_crosshair(&painter, fit_rect, rect, bounds, state.zoom, state.pan);

    let pointer = (response.hovered() && super::ui::preview_hovered(ui, rect))
        .then(|| response.hover_pos())
        .flatten();
    let hit_line = hpgl_canvas::paint_segments(&painter, fit_rect, hpgl, state, pointer, colors);
    if state.zoom >= 1.4 {
        paint_hpgl_labels(&painter, fit_rect, hpgl, state);
    }
    if response.clicked()
        && let Some(line) = hit_line
    {
        state.select_line(line);
    }
    cursor_coords(ui, fit_rect, bounds, state.zoom, state.pan, false)
}

fn paint_hpgl_labels(
    painter: &egui::Painter,
    rect: Rect,
    hpgl: &HpglDocument,
    state: &ViewerState,
) {
    let bounds = hpgl.bounds_mm;
    for label in &hpgl.labels {
        if state.hidden_pens.contains(&label.pen) {
            continue;
        }
        let p = crate::ui_ext::fit_cartesian_point(rect, bounds, label.pos, state.zoom, state.pan);
        let [r, g, b] = pen_rgb(label.pen);
        painter.text(
            p,
            Align2::LEFT_BOTTOM,
            &label.text,
            FontId::proportional(11.0),
            Color32::from_rgb(r, g, b),
        );
    }
}

fn render_gerber_details(ui: &mut egui::Ui, gerber: &GerberDocument, state: &mut ViewerState) {
    let w = (gerber.bounds_mm[2] - gerber.bounds_mm[0]).max(0.0);
    let h = (gerber.bounds_mm[3] - gerber.bounds_mm[1]).max(0.0);
    ui.strong(&gerber.layer_type);
    ui.label(format!("Size: {w:.2} × {h:.2} mm"));
    ui.label(format!("Units: {}", gerber.units));
    ui.label(format!("Format: {}", gerber.coordinate_format));
    ui.label(format!("Polarity: {}", gerber.polarity));
    if let Some(cu) = &gerber.copper_thickness {
        ui.label(format!("Copper thickness: {cu}"));
    }
    ui.checkbox(&mut state.show_vector_overlay, "Show vector boundaries");

    ui.separator();
    if gerber.is_excellon {
        ui.strong(format!(
            "{} tools · {} holes · {} routed paths",
            gerber.tools.len(),
            gerber.hole_count,
            gerber.route_count
        ));
        for tool in &gerber.tools {
            let selected = state.selected_tool == Some(tool.number);
            let label = format!(
                "T{}  Ø {:.3} mm  ({} hits{})",
                tool.number,
                tool.diameter_mm,
                tool.hit_count,
                if tool.route_count > 0 {
                    format!(", {} routed paths", tool.route_count)
                } else {
                    String::new()
                }
            );
            if ui.selectable_label(selected, label).clicked() {
                state.selected_tool = (!selected).then_some(tool.number);
            }
        }
    } else {
        ui.label(format!(
            "Flashes: {} · Draws: {} · Regions: {}",
            gerber.flash_count, gerber.stroke_count, gerber.region_count
        ));
        if !gerber.attributes.is_empty() {
            ui.separator();
            ui.strong("Gerber X2 Attributes");
            for (k, v) in &gerber.attributes {
                ui.label(format!("{k}: {v}"));
            }
        }
        if !gerber.apertures.is_empty() {
            ui.separator();
            ui.strong(format!("Apertures ({})", gerber.apertures.len()));
            for ap in &gerber.apertures {
                let selected = state.selected_aperture == Some(ap.d_code);
                let label = format!(
                    "D{} · {} ({}) · {}x",
                    ap.d_code,
                    ap.kind,
                    ap.dimensions,
                    ap.flash_count + ap.stroke_count
                );
                if ui.selectable_label(selected, label).clicked() {
                    state.selected_aperture = (!selected).then_some(ap.d_code);
                }
            }
        }
    }
    if !gerber.issues.is_empty() {
        ui.separator();
        ui.strong(format!("Notes ({})", gerber.issues.len()));
        for note in gerber.issues.iter().take(12) {
            ui.add(egui::Label::new(note).wrap());
        }
    }
}

fn placement_side_index(side: PlacementSide) -> usize {
    match side {
        PlacementSide::Top => 0,
        PlacementSide::Bottom => 1,
        PlacementSide::Other => 2,
    }
}

fn render_pick_place_details(
    ui: &mut egui::Ui,
    pos_doc: &PickAndPlaceDocument,
    state: &mut ViewerState,
    colors: WorkbenchColors,
) {
    let w = (pos_doc.bounds_mm[2] - pos_doc.bounds_mm[0]).max(0.0);
    let h = (pos_doc.bounds_mm[3] - pos_doc.bounds_mm[1]).max(0.0);
    ui.strong(format!("{} Components", pos_doc.placements.len()));
    ui.label(format!("Size: {w:.2} × {h:.2} mm"));
    ui.label(format!("Units: {}", pos_doc.units));
    ui.label(format!(
        "Top: {} · Bottom: {} · {} packages",
        pos_doc.top_count, pos_doc.bottom_count, pos_doc.unique_packages
    ));
    ui.horizontal(|ui| {
        for (label, filter) in [
            ("All", None),
            ("Top", Some(PlacementSide::Top)),
            ("Bottom", Some(PlacementSide::Bottom)),
        ] {
            if ui
                .selectable_label(state.side_filter == filter, label)
                .clicked()
            {
                state.side_filter = filter;
            }
        }
    });
    if let Some(idx) = state.selected_placement
        && let Some(item) = pos_doc.placements.get(idx)
    {
        ui.separator();
        ui.strong(format!("Selected: {} ({})", item.ref_des, item.side_raw));
        ui.label(format!("Package: {}", item.package));
        ui.label(format!("Value: {}", item.value));
        ui.label(format!(
            "X {:.3} mm · Y {:.3} mm · {:.1}°",
            item.x_mm, item.y_mm, item.rotation_deg
        ));
    }
    ui.separator();
    let filter = state.side_filter;
    let filtered =
        filter.map(|side| state.placement_rows_by_side[placement_side_index(side)].as_slice());
    let count = filtered.map_or(pos_doc.placements.len(), <[_]>::len);
    let area = egui::ScrollArea::vertical()
        .id_salt(("placement-rows", filter.map(PlacementSide::label)))
        .auto_shrink([false, false])
        .min_scrolled_height(0.0)
        .max_height(ui.available_height().max(0.0));
    let scroll = TableBody {
        rows: 0..count as u64,
        width: (ui.available_width() - ui.spacing().scroll.allocated_width()).max(0.0),
        selected: state.selected_placement.map(|index| index as u64),
        selected_range: None,
        selected_fill: 0.38,
        hover_fill: 0.18,
    }
    .show(
        ui,
        area,
        colors,
        |index| {
            let index = index as usize;
            let source = filtered.map_or(index, |rows| rows[index]);
            (Some(source as u64), &pos_doc.placements[source])
        },
        |ui, rect, _, item| {
            let package = if item.package.is_empty() {
                &item.value
            } else {
                &item.package
            };
            let row = format!(
                "{} · {} · {} ({:.1}, {:.1}) {:.0}°",
                item.ref_des,
                item.side.label(),
                package,
                item.x_mm,
                item.y_mm,
                item.rotation_deg
            );
            paint_cell(ui, rect, &row, colors.text_primary);
            Some(row)
        },
    );
    if let Some((source, _)) = scroll.inner.clicked {
        state.selected_placement = Some(source as usize);
    }
}

fn render_hpgl_details(
    ui: &mut egui::Ui,
    hpgl: &HpglDocument,
    state: &mut ViewerState,
    _palette: &AppPalette,
) {
    let w = (hpgl.bounds_mm[2] - hpgl.bounds_mm[0]).max(0.0);
    let h = (hpgl.bounds_mm[3] - hpgl.bounds_mm[1]).max(0.0);
    ui.strong("HPGL Vector Plot");
    ui.label(format!("Size: {w:.2} × {h:.2} mm"));
    ui.label(format!(
        "Draws: {} · Moves: {}",
        hpgl.draw_count, hpgl.move_count
    ));
    ui.label(format!("Draw length: {:.1} mm", hpgl.draw_length_mm));
    for note in &hpgl.preview_notes {
        ui.label(note);
    }
    ui.checkbox(&mut state.show_rapid_moves, "Show pen-up travel moves");

    if !hpgl.pens_used.is_empty() {
        ui.separator();
        ui.strong("Pens");
        for &pen in &hpgl.pens_used {
            let mut visible = !state.hidden_pens.contains(&pen);
            let [r, g, b] = pen_rgb(pen);
            ui.horizontal(|ui| {
                let (swatch, _) = ui.allocate_exact_size(vec2(12.0, 12.0), egui::Sense::hover());
                ui.painter()
                    .rect_filled(swatch, 2.0, Color32::from_rgb(r, g, b));
                if ui.checkbox(&mut visible, format!("Pen {pen}")).changed() {
                    if visible {
                        state.hidden_pens.remove(&pen);
                    } else {
                        state.hidden_pens.insert(pen);
                    }
                }
            });
        }
    }
    if !hpgl.labels.is_empty() {
        ui.separator();
        ui.strong(format!("Labels ({})", hpgl.labels.len()));
        for label in hpgl.labels.iter().take(64) {
            if ui
                .selectable_label(
                    state.selected_line == Some(label.line),
                    format!("L{}: {}", label.line, label.text),
                )
                .clicked()
            {
                state.select_line(label.line);
            }
        }
    }
}

fn render_source_rows(ui: &mut egui::Ui, source: &str, state: &mut ViewerState) {
    let row_height = crate::ui_ext::selectable_text_row_height(ui, 22.0);
    let digits = state.source_lines.len().max(1).ilog10() as usize + 1;
    let selected = state.selected_line;
    let mut area = egui::ScrollArea::vertical();
    if std::mem::take(&mut state.source_scroll) {
        area = area.vertical_scroll_offset(
            selected.unwrap_or(1).saturating_sub(1) as f32
                * (row_height + ui.spacing().item_spacing.y),
        );
    }
    area.id_salt("eda-source")
        .auto_shrink([false, false])
        .min_scrolled_height(0.0)
        .show_rows(ui, row_height, state.source_lines.len(), |ui, rows| {
            for index in rows {
                let range = state.source_lines[index].clone();
                let line = &source[range];
                let capped = &line[..line.floor_char_boundary(220.min(line.len()))];
                let text =
                    egui::RichText::new(format!("{:>digits$}  {capped}", index + 1)).monospace();
                if ui
                    .add(
                        egui::Button::selectable(selected == Some(index + 1), text)
                            .truncate()
                            .min_size(vec2(0.0, row_height)),
                    )
                    .on_hover_text(line)
                    .clicked()
                {
                    state.select_line(index + 1);
                }
            }
        });
}

fn source_text_for(doc: &Document) -> &str {
    match doc {
        Document::Drawing(sheet) => &sheet.source_excerpt,
        Document::Gerber(g) => &g.source_excerpt,
        Document::PickAndPlace(p) => &p.source_excerpt,
        Document::Hpgl(h) => &h.source_excerpt,
        Document::KicadPcb(p) => &p.source_excerpt,
        Document::KicadSchematic(s) => &s.source_excerpt,
        Document::KicadProject(p) => &p.source_excerpt,
        Document::KicadFootprint(f) => &f.source_excerpt,
        Document::KicadSymbolLib(l) => &l.source_excerpt,
        Document::GerberJob(j) => &j.source_excerpt,
        Document::SpiceNetlist(n) => &n.source_excerpt,
        Document::SpiceRaw(_) => "",
        Document::LtspicePlot(p) => &p.source_excerpt,
        Document::LtspiceSchematic(sch) => &sch.source_excerpt,
    }
}

fn index_source_lines(source: &str) -> Vec<std::ops::Range<usize>> {
    let mut offset = 0;
    source
        .split_inclusive('\n')
        .map(|line| {
            let range = offset..offset + line.trim_end_matches(['\r', '\n']).len();
            offset += line.len();
            range
        })
        .collect()
}

fn paint_origin_crosshair(
    painter: &egui::Painter,
    fit_rect: Rect,
    clip_rect: Rect,
    bounds: [f64; 4],
    zoom: f32,
    pan: Vec2,
) {
    let origin = crate::ui_ext::fit_cartesian_point(fit_rect, bounds, [0.0, 0.0], zoom, pan);
    paint_crosshair(painter, clip_rect, origin);
}

pub(super) fn paint_crosshair(painter: &egui::Painter, rect: Rect, origin: Pos2) {
    if rect.contains(origin) {
        let stroke = Stroke::new(1.0, Color32::from_rgba_unmultiplied(120, 145, 175, 110));
        painter.line_segment([origin - vec2(8.0, 0.0), origin + vec2(8.0, 0.0)], stroke);
        painter.line_segment([origin - vec2(0.0, 8.0), origin + vec2(0.0, 8.0)], stroke);
    }
}

fn cursor_coords(
    ui: &egui::Ui,
    rect: Rect,
    bounds: [f64; 4],
    zoom: f32,
    pan: Vec2,
    y_down: bool,
) -> Option<[f64; 2]> {
    let pos = super::ui::preview_hovered(ui, rect)
        .then(|| ui.input(|i| i.pointer.hover_pos()))
        .flatten()?;
    let width = (bounds[2] - bounds[0]).max(0.00001);
    let height = (bounds[3] - bounds[1]).max(0.00001);
    let scale = ((rect.width() - 24.0).max(1.0) as f64 / width)
        .min((rect.height() - 24.0).max(1.0) as f64 / height)
        * f64::from(zoom);
    let delta = pos - rect.center() - pan;
    let x = (bounds[0] + bounds[2]) * 0.5 + f64::from(delta.x) / scale;
    let y_sign = if y_down { 1.0 } else { -1.0 };
    let y = (bounds[1] + bounds[3]) * 0.5 + y_sign * f64::from(delta.y) / scale;
    Some([x, y])
}

#[cfg(test)]
pub(super) fn ltspice_companion_fixture(directory: &Path) -> std::path::PathBuf {
    let path = directory.join("circuit.asc");
    std::fs::write(&path, "Version 4\nSHEET 1 880 680\nSYMBOL local 20 10 R0\n").unwrap();
    std::fs::write(
        directory.join("local.asy"),
        "Version 4\nSymbolType CELL\nLINE Normal 0 0 10 0\n",
    )
    .unwrap();
    path
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};
    use little_clip_core::config::WorkbenchAppearance;

    #[test]
    fn pads_side_presets_show_shared_holes_without_opposite_copper() {
        for side in ["Top", "Bottom"] {
            for shared in ["Drills", "Vias", "Board outline", "Through pads"] {
                assert!(on_board_side(shared, side));
            }
            assert!(on_board_side(&format!("{side} pads"), side));
            assert!(!on_board_side("Inner 2", side));
        }
        assert!(!on_board_side("Top copper", "Bottom"));
        assert!(!on_board_side("Bottom pours", "Top"));
    }

    fn viewer_harness(viewer: Viewer) -> Harness<'static, Viewer> {
        let palette = crate::ui_appearance::palette(WorkbenchAppearance::Dark);
        Harness::builder()
            .allow_missing_glyphs()
            .with_size(vec2(780.0, 460.0))
            .build_ui_state(
                move |ui, viewer: &mut Viewer| viewer.ui(ui, &mut false, &palette),
                viewer,
            )
    }

    #[test]
    fn easyeda_project_picker_survives_unavailable_and_replaced_source() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("project.epro");
        let mut archive = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        archive
            .start_file("project.json", zip::write::SimpleFileOptions::default())
            .unwrap();
        archive
            .write_all(br#"{"pcbs":{"one":"Main","two":"Shell"}}"#)
            .unwrap();
        archive
            .start_file("PCB/one.epcb", zip::write::SimpleFileOptions::default())
            .unwrap();
        archive
            .write_all(
                b"[\"DOCTYPE\",\"PCB\",\"1.6\"]\n[\"LINE\",\"a\",0,\"GND\",1,0,0,200,100,10,0]",
            )
            .unwrap();
        drop(archive.finish().unwrap());
        let viewer = Viewer::load(&path, &false.into()).unwrap();
        let mut h = viewer_harness(viewer);
        h.step();
        let mut select = |name: &str, expected: &str| {
            h.get_by_label("EasyEDA Pro layout").click();
            h.run_steps(3);
            h.get_by_label(name).click();
            h.run_steps(3);
            let until = std::time::Instant::now() + Duration::from_secs(2);
            while h.query_by_label_contains(expected).is_none() && std::time::Instant::now() < until
            {
                std::thread::yield_now();
                h.step();
            }
            h.get_by_label_contains(expected);
            assert!(matches!(h.state().doc.as_ref(), Document::Drawing(_)));
        };
        select("2 · Shell", "Layout 2 · PCB/two.epcb");
        std::fs::rename(&path, dir.path().join("old.epro")).unwrap();
        std::fs::write(&path, b"now unrelated").unwrap();
        select("1 · Main", "Layout 1 · File source changed");
    }

    #[test]
    fn project_overview_opens_a_local_board_and_keeps_json_secondary() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("demo.kicad_pro");
        let board = dir.path().join("demo.kicad_pcb");
        let sheet = dir.path().join("demo.kicad_sch");
        std::fs::write(
            &project,
            r#"{"board":{"design_settings":{"rules":{"min_track_width":0.2}}}}"#,
        )
        .unwrap();
        std::fs::write(&board, "(kicad_pcb (version 20240108) (gr_rect (start 0 0) (end 40 30) (layer \"Edge.Cuts\")))").unwrap();
        let other = dir.path().join("other.kicad_sch");
        std::fs::write(&other, "(kicad_sch (version 20231120))").unwrap();
        std::os::unix::fs::symlink(&other, &sheet).unwrap();
        let cancel = AtomicBool::new(false);
        assert_eq!(Viewer::load(&project, &cancel).unwrap().related.len(), 1);
        std::fs::remove_file(&sheet).unwrap();
        std::fs::write(
            &sheet,
            "(kicad_sch (version 20231120) (wire (pts (xy 0 0) (xy 10 10))))",
        )
        .unwrap();
        let viewer = Viewer::load(&project, &cancel).unwrap();
        let mut harness = viewer_harness(viewer);
        harness.run();
        assert!(!harness.state().show_project_source);
        assert!(
            harness
                .query_by_label("Min track width: 0.200 mm")
                .is_some()
        );
        assert_eq!(harness.state().related.len(), 2);
        harness.get_by_label("Source JSON").click();
        harness.run();
        assert!(harness.state().show_project_source);
        harness.get_by_label("Overview").click();
        harness.run();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let board_preview = "Open KiCad PCB preview";
        let sheet_preview = "Open KiCad Schematic preview";
        while harness.query_by_label(board_preview).is_none()
            || harness.query_by_label(sheet_preview).is_none()
        {
            assert!(std::time::Instant::now() < deadline);
            harness.step();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        harness.get_by_label(board_preview).click();
        harness.run();
        let (origin, link) = harness.state_mut().take_companion_link().unwrap();
        let (child, _) =
            Viewer::follow_companion_link(origin.clone(), link.clone(), &cancel).unwrap();
        assert_eq!(child.doc.format(), EdaFormat::KicadPcb);
        assert_eq!(child.project_parent.unwrap().source, origin);
        std::fs::write(&board, "(kicad_pcb)").unwrap();
        assert!(Viewer::follow_companion_link(origin, link, &cancel).is_err());
    }

    #[test]
    fn detail_tile_covers_the_view_and_keeps_both_axis_directions_registered() {
        let viewport = Rect::from_min_size(pos2(100.0, 200.0), vec2(1100.0, 500.0));
        let base = Rect::from_center_size(pos2(830.0, 320.0), vec2(6000.0, 3000.0));
        for y_down in [true, false] {
            let mapping =
                RasterMapping::new(base, [1200, 600], [-40.0, -20.0, 40.0, 20.0], y_down).unwrap();
            let tiles = detail::detail_regions(viewport, &mapping, 5.0, 2.0);
            let coverage = tiles.iter().fold(Rect::NOTHING, |coverage, tile| {
                coverage.union(mapping.region_rect(*tile))
            });
            assert!(coverage.expand(0.001).contains_rect(viewport));
            assert!(tiles.len() > 1);
            let tile = tiles[0];
            assert!(tile.pixels_per_mm >= mapping.points_per_mm[0] * 2.0);
            let rect = Rect::from_two_pos(
                mapping.screen(tile.origin),
                mapping.screen(tile.far_corner()),
            );
            assert!(
                tile.size
                    .into_iter()
                    .all(|side| side <= RasterRegion::MAX_SIDE)
            );
            assert_eq!(tile.y_down, y_down);
            let anchor = [2.0, -1.0];
            let device = [
                (anchor[0] - tile.origin[0]) * tile.pixels_per_mm,
                (anchor[1] - tile.origin[1]) * tile.pixels_per_mm * if y_down { 1.0 } else { -1.0 },
            ];
            let from_tile = rect.min
                + vec2(
                    device[0] as f32 / tile.size[0] as f32 * rect.width(),
                    device[1] as f32 / tile.size[1] as f32 * rect.height(),
                );
            assert!(from_tile.distance(mapping.screen(anchor)) < 0.001);
        }
    }

    #[test]
    fn netlist_source_and_connected_elements_share_selection() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("divider.cir");
        std::fs::write(
            &path,
            "Divider
V1 in 0 12
R1 in out 1k
R2 out 0 1k
.op
.end
",
        )
        .unwrap();
        let viewer = Viewer::load(&path, &AtomicBool::new(false)).unwrap();
        let mut harness = viewer_harness(viewer);
        // Source is available while the background schematic is still rendering.
        // Its spinner need not settle before we can switch views.
        harness.step();
        harness.get_by_label("Source").click();
        harness.run();
        assert!(harness.query_by_label("Find next").is_some());
        assert!(harness.query_by_label_contains("V1 in 0 12").is_some());
        harness.get_by_label("R1").click();
        harness.run();
        assert_eq!(harness.state().state.selected_line, Some(3));
        harness.get_by_label("out").click();
        harness.run();
        assert_eq!(harness.state().state.spice_node.as_deref(), Some("out"));
        assert!(harness.query_by_label("V1").is_none());
        harness.get_by_label("R2").click();
        harness.run();
        assert_eq!(harness.state().state.selected_line, Some(4));
    }

    #[test]
    fn parameter_only_spice_view_explains_empty_drawing_and_opens_source() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("corner.spice");
        std::fs::write(&path, "* Corner parameters\n.param\n+ threshold = 0.6\n").unwrap();
        let mut viewer = Viewer::load(&path, &AtomicBool::new(false)).unwrap();
        viewer.enable_simulation(true);
        let mut harness = viewer_harness(viewer);
        harness.run();
        assert!(harness.query_by_label("Run Simulation").is_none());
        assert!(
            harness
                .query_by_label_contains("no circuit to draw")
                .is_some()
        );
        harness.get_by_label("Source").click();
        harness.run();
        assert!(harness.query_by_label_contains("threshold = 0.6").is_some());
    }

    fn render_single_frame(viewer: &mut Viewer, palette: &AppPalette) {
        let ctx = egui::Context::default();
        let mut close = false;
        let _ = clip_ui::test_support::run_frame(&ctx, egui::RawInput::default(), |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| viewer.ui(ui, &mut close, palette));
            });
        });
        assert!(!close);
    }

    #[test]
    fn placement_table_scrolls_to_late_rows_and_selects_the_original_index() {
        use std::fmt::Write;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("many.pos");
        let mut source = String::from("Ref,Val,Package,PosX,PosY,Rot,Side\n");
        for index in 0..=1024 {
            let side = match index {
                0 => "unclassified",
                n if n % 2 == 0 => "bottom",
                _ => "top",
            };
            writeln!(&mut source, "R{index},10k,R0603,{index},0,0,{side}").unwrap();
        }
        std::fs::write(&path, source).unwrap();
        let viewer = Viewer::load(&path, &AtomicBool::new(false)).unwrap();
        let palette = crate::ui_appearance::palette(WorkbenchAppearance::Dark);
        let mut harness = Harness::builder()
            .with_size(vec2(380.0, 355.0))
            .with_max_steps(24)
            .build_ui_state(
                move |ui, viewer: &mut Viewer| {
                    render_left_panel(ui, &viewer.doc, &mut viewer.state, &palette);
                },
                viewer,
            );
        harness.run();
        assert!(harness.query_by_label_contains("R0 · Other").is_some());
        assert!(harness.query_by_label_contains("R1024 · Bottom").is_none());

        harness.get_by_label("Bottom").click();
        harness.run();
        assert!(harness.query_by_label_contains("R0 · Other").is_none());
        harness.get_by_label_contains("R2 · Bottom").hover();
        harness.event(clip_ui::test_support::scroll(vec2(0.0, -25_000.0)));
        harness.run();

        harness.get_by_label_contains("R1024 · Bottom").click();
        harness.run();
        assert_eq!(harness.state().state.selected_placement, Some(1024));
    }

    #[test]
    fn eda_formats_load_strips_viewers_and_disambiguate_gbr_from_brushes() {
        let dir = tempfile::tempdir().unwrap();
        let gbr_path = dir.path().join("top-F_Cu.gbr");
        std::fs::write(
            &gbr_path,
            "%TF.FileFunction,Copper,L1,Top*%\n%MOMM*%\n%FSLAX46Y46*%\n%ADD10C,0.400000*%\nD10*\nX0Y0D02*\nX5000000Y5000000D01*\nM02*\n",
        )
        .unwrap();
        let pho_path = gbr_path.with_extension("pho");
        std::fs::copy(&gbr_path, &pho_path).unwrap();
        let drl_path = dir.path().join("drill.xln");
        std::fs::write(
            &drl_path,
            "M48\nMETRIC,TZ\nT1C0.800\n%\nT1\nX5.0Y5.0\nM30\n",
        )
        .unwrap();
        let pos_path = dir.path().join("parts.pos");
        std::fs::write(
            &pos_path,
            "# Ref Val Package PosX PosY Rot Side\nC1 100nF C_0603 5.0 5.0 90.0 top\n",
        )
        .unwrap();
        let hpgl_path = dir.path().join("cut.hpgl");
        std::fs::write(&hpgl_path, "IN;SP1;PU0,0;PD1000,0,1000,1000;SP0;").unwrap();

        let mut gimp = Vec::new();
        gimp.extend_from_slice(&34_u32.to_be_bytes());
        gimp.extend_from_slice(&2_u32.to_be_bytes());
        gimp.extend_from_slice(&4_u32.to_be_bytes());
        gimp.extend_from_slice(&4_u32.to_be_bytes());
        gimp.extend_from_slice(&1_u32.to_be_bytes());
        gimp.extend_from_slice(b"GIMP");
        gimp.extend_from_slice(&20_u32.to_be_bytes());
        gimp.extend_from_slice(b"Tip\0\0\0");
        gimp.extend_from_slice(&[240_u8; 16]);
        let brush_gbr = dir.path().join("brush.gbr");
        std::fs::write(&brush_gbr, gimp).unwrap();

        let cancel = AtomicBool::new(false);
        let gerber_strip = super::super::brush_strip::load(&gbr_path, &cancel);
        assert!(gerber_strip.eda().is_some());
        assert!(gerber_strip.image.is_some());
        let brush_strip = super::super::brush_strip::load(&brush_gbr, &cancel);
        assert!(brush_strip.brush().is_some());
        assert!(brush_strip.eda().is_none());

        let palette = crate::ui_appearance::palette(WorkbenchAppearance::Dark);
        for path in [&gbr_path, &pho_path, &drl_path, &pos_path, &hpgl_path] {
            let mut viewer = Viewer::load(path, &cancel).unwrap();
            render_single_frame(&mut viewer, &palette);
            if matches!(viewer.doc.as_ref(), Document::Gerber(_)) {
                assert!(matches!(viewer.state.drawing, Some(Ok(_))), "{path:?}");
                assert!(viewer.state.raster.pending.is_none(), "{path:?}");
                assert!(viewer.state.raster.display.is_none(), "{path:?}");
            }
        }

        let proc_link = dir.path().join("bad.drl");
        std::os::unix::fs::symlink("/proc/uptime", &proc_link).unwrap();
        assert!(Viewer::load(&proc_link, &cancel).is_err());
        assert!(Viewer::load(&gbr_path, &AtomicBool::new(true)).is_err());
    }

    #[test]
    fn kicad_formats_load_strips_and_render_interactive_viewers() {
        let dir = tempfile::tempdir().unwrap();
        let pcb = dir.path().join("board.kicad_pcb");
        std::fs::write(
            &pcb,
            "(kicad_pcb (version 20240108) (layers (0 \"F.Cu\" signal) (44 \"Edge.Cuts\" user)) (net 1 \"VCC\") (gr_rect (start 0 0) (end 20 10) (layer \"Edge.Cuts\")) (segment (start 2 2) (end 12 2) (width 0.3) (layer \"F.Cu\") (net 1)))",
        )
        .unwrap();
        let sch = dir.path().join("sheet.kicad_sch");
        std::fs::write(
            &sch,
            "(kicad_sch (version 20231120) (paper \"A4\") (title_block (title \"Demo\")) (wire (pts (xy 10 10) (xy 30 10))) (label \"NET1\" (at 20 10 0)))",
        )
        .unwrap();
        let pro = dir.path().join("proj.kicad_pro");
        std::fs::write(
            &pro,
            r#"{"meta":{"filename":"proj.kicad_pro","version":1},"board":{"design_settings":{"rules":{"min_track_width":0.2}}},"net_settings":{"classes":[{"name":"Default","clearance":0.2,"track_width":0.25}]}}"#,
        )
        .unwrap();
        let fp = dir.path().join("part.kicad_mod");
        std::fs::write(
            &fp,
            "(footprint \"Test:Pad\" (layer \"F.Cu\") (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\")))",
        )
        .unwrap();
        let sym = dir.path().join("lib.kicad_sym");
        std::fs::write(
            &sym,
            "(kicad_symbol_lib (version 20231120) (symbol \"Res\" (property \"Reference\" \"R\") (symbol \"Res_0_1\" (rectangle (start -1 -2) (end 1 2)))))",
        )
        .unwrap();
        let gbrjob = dir.path().join("fab.gbrjob");
        std::fs::write(
            &gbrjob,
            r#"{"GeneralSpecs":{"Size":{"X":50,"Y":30},"LayerNumber":2,"Finish":"ENIG"},"MaterialStackup":[{"Type":"Copper","Name":"F.Cu","Thickness":0.035},{"Type":"Dielectric","Name":"Core","Material":"FR4","Thickness":1.5}]}"#,
        )
        .unwrap();

        let cancel = AtomicBool::new(false);
        let palette = crate::ui_appearance::palette(WorkbenchAppearance::Dark);
        for path in [&pcb, &sch, &pro, &fp, &sym, &gbrjob] {
            let strip = load(path, &cancel);
            assert!(
                strip.eda().is_some(),
                "missing summary for {}",
                path.display()
            );
            let mut viewer = Viewer::load(path, &cancel).unwrap();
            render_single_frame(&mut viewer, &palette);
            if path == &sch {
                assert!(matches!(viewer.state.drawing, Some(Ok(_))));
                for zoom in [8.0, 1.5] {
                    viewer.state.zoom = zoom;
                    render_single_frame(&mut viewer, &palette);
                    assert!(viewer.state.raster.pending.is_none());
                    assert!(viewer.state.detail.pending.is_none());
                    assert!(viewer.state.raster.display.is_none());
                }
            }
        }
    }

    #[test]
    fn spice_ltspice_viewers_and_raw_plt_disambiguation() {
        let dir = tempfile::tempdir().unwrap();
        let cir = dir.path().join("filter.cir");
        std::fs::write(
            &cir,
            "* LP\nV1 in 0 1\nR1 in out 1k\nC1 out 0 1u\n.tran 1u 2m\n.end\n",
        )
        .unwrap();
        let raw = dir.path().join("sim.raw");
        std::fs::write(
            &raw,
            "Title: Demo\nPlotname: Transient Analysis\nFlags: real\nNo. Variables: 2\nNo. Points: 2\nVariables:\n\t0\ttime\ttime\n\t1\tV(out)\tvoltage\nValues:\n 0\t0.0\n\t0.0\n 1\t1.0e-3\n\t3.3\n",
        )
        .unwrap();
        let lt_plt = dir.path().join("sim.plt");
        std::fs::write(
            &lt_plt,
            "[Transient Analysis]\n{\n   Npanes: 1\n   {\n      traces: 1 { (524290,0,\"V(out)\") }\n   }\n}\n",
        )
        .unwrap();
        let hpgl_plt = dir.path().join("plotter.plt");
        std::fs::write(&hpgl_plt, "IN;SP1;PU0,0;PD500,500;SP0;").unwrap();

        let camera_raw = dir.path().join("photo.raw");
        std::fs::write(&camera_raw, b"II*\0\x08\0\0\0fake tiff").unwrap();

        let cancel = AtomicBool::new(false);
        let listing = super::super::filesystem::read_directory(dir.path(), &cancel).unwrap();
        let revision_for = |target: &Path| {
            let canon = target.canonicalize().unwrap();
            listing
                .entries
                .iter()
                .find(|e| e.path == canon)
                .unwrap()
                .revision
        };
        let raw_strip = super::super::image_strip::load(&raw, revision_for(&raw), &cancel);
        assert!(raw_strip.eda().is_some());
        let cam_strip =
            super::super::image_strip::load(&camera_raw, revision_for(&camera_raw), &cancel);
        assert!(cam_strip.eda().is_none());
        assert!(is_spice_raw_file(&raw));
        assert!(!is_spice_raw_file(&camera_raw));

        let palette = crate::ui_appearance::palette(WorkbenchAppearance::Dark);
        for path in [&cir, &raw, &lt_plt, &hpgl_plt] {
            let strip = load(path, &cancel);
            assert!(strip.eda().is_some());
            let mut viewer = Viewer::load(path, &cancel).unwrap();
            render_single_frame(&mut viewer, &palette);
        }
    }

    #[test]
    fn listing_preview_rejects_a_replaced_source_revision() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("plot.hpgl");
        let cancel = AtomicBool::new(false);
        std::fs::write(&path, "IN;PD300,500;").unwrap();
        let listing = super::super::filesystem::read_directory(dir.path(), &cancel).unwrap();
        let revision = listing.entries[0].revision;
        assert!(load_listing(&path, revision, &cancel).eda().is_some());

        let replacement = dir.path().join("replacement");
        std::fs::write(&replacement, "IN;PD600,1000;").unwrap();
        std::fs::rename(replacement, &path).unwrap();
        assert!(load_listing(&path, revision, &cancel).eda().is_none());
    }

    #[test]
    fn raster_worker_publishes_only_the_current_layer_request() {
        let ctx = egui::Context::default();
        let doc = Arc::new(
            little_clip_core::eda::parse_bytes(
                Path::new("board.kicad_pcb"),
                br#"(kicad_pcb (segment (start 2 2) (end 12 2) (width 0.3) (layer "F.Cu")))"#,
                &AtomicBool::new(false),
            )
            .unwrap(),
        );
        let mut raster = ViewerRaster::default();
        raster.update(
            &ctx,
            &doc,
            RasterRequest::Pcb(PcbLayerBucket::ALL.into_iter().collect()),
        );
        let wanted = RasterRequest::Pcb(BTreeSet::new());
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            raster.update(&ctx, &doc, wanted.clone());
            if let Some((request, result)) = &raster.display {
                assert!(*request == wanted);
                assert!(result.is_ok());
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "raster did not finish"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn narrow_canvas_fits_gerber_and_wheel_zooms_below_100_percent() {
        // Check the physical transform for a letterboxed single-axis layer.
        let draw_rect = Rect::from_min_size(pos2(260.0, 60.0), vec2(512.0, 8.0));
        let bounds = [75.0, 20.0, 125.0, 20.0];
        let transform = RasterMapping::new(draw_rect, [1024, 16], bounds, false).unwrap();
        let world = transform.world(draw_rect.center());
        assert!((world[0] - 100.0).abs() < 1e-4);
        assert!((world[1] - 20.0).abs() < 1e-4);
        assert!((transform.screen([125.0, 20.0]).x - (draw_rect.right() - 1.5)).abs() < 1e-3);

        // Scroll out below 100% and back in above 100% in an interactive viewer frame.
        let dir = tempfile::tempdir().unwrap();
        let gbr = dir.path().join("wide-Edge_Cuts.gbr");
        std::fs::write(
            &gbr,
            "%MOMM*%\n%FSLAX46Y46*%\n%ADD10C,0.050000*%\nD10*\nX66600000Y-145000000D02*\nX215600000Y-50000000D01*\nM02*\n",
        )
        .unwrap();
        let mut viewer = Viewer::load(&gbr, &AtomicBool::new(false)).unwrap();
        let palette = crate::ui_appearance::palette(WorkbenchAppearance::Dark);
        let ctx = egui::Context::default();
        let pointer = pos2(520.0, 480.0);
        let run_events = |viewer: &mut Viewer, events: Vec<egui::Event>| {
            let mut close = false;
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 1000.0))),
                events,
                ..Default::default()
            };
            let _ = clip_ui::test_support::run_frame(&ctx, raw, |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default()
                        .show(ui, |ui| viewer.ui(ui, &mut close, &palette));
                });
            });
            assert!(!close);
        };

        run_events(&mut viewer, vec![egui::Event::PointerMoved(pointer)]);
        run_events(
            &mut viewer,
            vec![
                egui::Event::PointerMoved(pointer),
                clip_ui::test_support::scroll(vec2(0.0, -180.0)),
            ],
        );
        assert!(
            viewer.state.zoom < 1.0 && viewer.state.zoom >= EDA_MIN_ZOOM,
            "expected zoom < 1.0 after zoom-out scroll, got {}",
            viewer.state.zoom
        );

        for _ in 0..3 {
            run_events(
                &mut viewer,
                vec![
                    egui::Event::PointerMoved(pointer),
                    clip_ui::test_support::scroll(vec2(0.0, 200.0)),
                ],
            );
        }
        assert!(
            viewer.state.zoom > 1.0 && viewer.state.zoom <= EDA_MAX_ZOOM,
            "expected zoom > 1.0 after zoom-in scroll, got {}",
            viewer.state.zoom
        );
        assert!(matches!(viewer.state.drawing, Some(Ok(_))));
        assert!(viewer.state.raster.pending.is_none());
        assert!(viewer.state.detail.pending.is_none());
    }
}
