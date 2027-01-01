//! Shared spatial overview and read-only JSON Canvas viewer.
mod assets;
pub(super) use assets::playback::Playback;
mod cards;
mod focus;
pub(super) use focus::{PackageViewer, Paper};
mod paint;
mod web;
use super::{
    media::{PreviewData, PreviewPayload},
    navigation::{CanvasTransform, Wheel, hover_wheel},
};
use crate::{icons::Icon, shell::StudioShell, ui_appearance::WorkbenchColors};
use assets::Assets;
use clip_file_formats::canvas::{Body, Document, MAX_BYTES};
use egui::{ColorImage, Pos2, Rect, TextureHandle, Ui, Vec2, pos2, vec2};
use little_clip_core::{
    eda::CompanionScope, kernel_interface::DocumentResources, palette::AppPalette,
};
use std::{
    collections::HashMap,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
pub(super) use web::{Offline, Shortcut};

pub(super) struct Summary {
    scene: paint::Scene,
}

impl Summary {
    pub(super) fn heap_bytes(&self) -> usize {
        self.scene.heap_bytes()
    }
}

fn connection(
    edge: &clip_file_formats::canvas::Edge,
    node: usize,
) -> Option<(usize, &'static str)> {
    let (here, other) = if edge.from.node == node {
        (&edge.from, &edge.to)
    } else if edge.to.node == node {
        (&edge.to, &edge.from)
    } else {
        return None;
    };
    let marker = match (here.arrow, other.arrow) {
        (false, true) => "→",
        (true, false) => "←",
        (true, true) => "↔",
        (false, false) => "—",
    };
    Some((other.node, marker))
}

fn description(doc: &Document) -> String {
    let mut label = format!(
        "{} nodes · {} connections",
        doc.nodes.len(),
        doc.edges.len()
    );
    if doc.dangling > 0 {
        label.push_str(&format!(" · {} unresolved", doc.dangling));
    }
    label
}

fn read(path: &Path, cancel: &AtomicBool) -> Result<Document, String> {
    let bytes = crate::file_source::read_file_snapshot(path, MAX_BYTES)?;
    if cancel.load(Ordering::Relaxed) {
        return Err("Canvas opening cancelled".into());
    }
    Document::parse(&bytes)
}

pub(super) fn load(path: &Path, cancel: &AtomicBool) -> PreviewData {
    let mut data = PreviewData::new(String::new(), "JSON Canvas".into(), Icon::Text);
    match read(path, cancel) {
        Ok(doc) => {
            let scene = paint::Scene::new(&doc, true);
            data.detail = description(&doc);
            if scene.tiles.len() < doc.nodes.len() || scene.lines.len() < doc.edges.len() {
                data.detail.push_str(" · partial overview");
            }
            data.payload = PreviewPayload::JsonCanvas(Arc::new(Summary { scene }));
        }
        Err(error) => data.detail = error,
    }
    data
}

pub(super) fn show_list(
    ui: &mut Ui,
    rect: Rect,
    summary: &Summary,
    colors: WorkbenchColors,
) -> Option<usize> {
    let scene = &summary.scene;
    if !rect.is_positive() {
        return None;
    }
    let map = if rect.width() > 400. {
        let width = (rect.width() * 0.56).min(rect.height() * 6.);
        Rect::from_min_size(rect.min, vec2(width, rect.height()))
    } else {
        rect
    };
    let view = scene.fit(map.shrink(5.));
    let hover = ui
        .ctx()
        .pointer_hover_pos()
        .filter(|_| super::ui::preview_hovered(ui, rect));
    let mut hit = hover
        .filter(|p| map.contains(*p))
        .and_then(|p| scene.at(view, p));
    if map != rect {
        let legend = Rect::from_min_max(pos2(map.right() + 12., rect.top()), rect.max);
        let painter = ui.painter_at(legend);
        let lines = (rect.height() / 18.).floor() as usize;
        let first = hit
            .unwrap_or(0)
            .min(scene.tiles.len().saturating_sub(lines));
        for (i, tile) in scene.tiles.iter().enumerate().skip(first).take(lines) {
            let y = legend.top() + 9. + (i - first) as f32 * 18.;
            if hover.is_some_and(|p| legend.contains(p) && (p.y - y).abs() < 9.) {
                hit = Some(i);
            }
            painter.circle_filled(
                pos2(legend.left() + 5., y),
                4.,
                tile.tint.unwrap_or(colors.accent),
            );
            painter.text(
                pos2(legend.left() + 16., y),
                egui::Align2::LEFT_CENTER,
                tile.kind,
                egui::FontId::proportional(12.),
                colors.text_secondary,
            );
            painter.text(
                pos2(legend.left() + 72., y),
                egui::Align2::LEFT_CENTER,
                &tile.title,
                egui::FontId::proportional(13.),
                if hit == Some(i) {
                    colors.accent
                } else {
                    colors.text_primary
                },
            );
        }
    }
    scene.paint(ui, map, view, colors, hit, None);
    if hit.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    hit.filter(|_| ui.input(|i| i.pointer.primary_clicked()))
}

pub(super) struct Viewer {
    doc: Document,
    focus: Option<Box<focus::Interaction>>,
    ancestors: Vec<std::path::PathBuf>,
    scene: paint::Scene,
    assets: Assets,
    pub(super) maps: super::geography::Strips,
    web: Option<web::Active>,
    playlist: super::reference::Player,
    selected: Option<usize>,
    center: Option<Pos2>,
    scale: Option<f32>,
    inspect: bool,
    query: String,
    filtered: Vec<usize>,
}

impl Viewer {
    pub fn load(path: &Path, cancel: &AtomicBool, scope: CompanionScope) -> Result<Self, String> {
        let source = crate::file_source::FileSource::capture(path)?;
        let doc = read(path, cancel)?;
        let assets = Assets::new(source.path(), &doc, scope);
        source.check()?;
        if cancel.load(Ordering::Relaxed) {
            return Err("Canvas opening cancelled".into());
        }
        Ok(Self::from_document(
            doc,
            assets,
            vec![source.path().to_owned()],
        ))
    }
    fn from_document(doc: Document, assets: Assets, ancestors: Vec<std::path::PathBuf>) -> Self {
        let scene = paint::Scene::new(&doc, false);
        Self {
            focus: None,
            ancestors,
            scene,
            doc,
            assets,
            maps: Default::default(),
            web: None,
            playlist: Default::default(),
            selected: None,
            center: None,
            scale: None,
            inspect: true,
            query: String::new(),
            filtered: Vec::new(),
        }
    }
    pub fn select(&mut self, index: usize) {
        if let Some(tile) = self.scene.tiles.get(index) {
            self.selected = Some(index);
            self.center = Some(tile.rect.center());
            self.scale = Some(
                (360. / tile.rect.width())
                    .min(300. / tile.rect.height())
                    .clamp(0.00001, 2.),
            );
        }
    }
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        close: &mut bool,
        palette: &AppPalette,
        copies: &mut super::preview_copy::Copies,
    ) {
        self.assets.poll(ui.ctx(), &mut self.scene);
        if let Some(mut focus) = self.focus.take() {
            if !focus.show(self, ui, palette, copies) {
                self.focus = Some(focus)
            } else {
                self.web = None;
                self.assets.tick_player(ui.ctx(), None);
                self.playlist.stop();
            }
            return;
        }
        if self.web.is_some()
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.web = None;
        }
        let mut zoom = 1.;
        StudioShell::new("JSON Canvas", Icon::Text, palette, close)
            .with_badge(description(&self.doc) + &self.assets.status(), None)
            .render_header(ui, |ui| {
                ui.toggle_value(&mut self.inspect, "Inspector");
                if ui.button("Fit").clicked() {
                    self.scale = None;
                    self.center = None;
                }
                if ui.button("+").clicked() {
                    zoom = 1.3;
                }
                if ui.button("−").clicked() {
                    zoom = 1. / 1.3;
                }
            });
        ui.allocate_ui_with_layout(
            ui.available_size(),
            egui::Layout::left_to_right(egui::Align::Min),
            |ui| {
                let width = ui.available_width();
                let side = if self.inspect {
                    (width * 0.3).clamp(180., 340.).min(width * 0.58)
                } else {
                    0.
                };
                let (rect, response) = ui.allocate_exact_size(
                    vec2((width - side - 8.).max(1.), ui.available_height().max(1.)),
                    egui::Sense::click_and_drag(),
                );
                let (view, hover) = self.navigate(ui, rect, response, zoom);
                self.board(ui, rect, view, hover, palette);
                if self.inspect {
                    ui.allocate_ui_with_layout(
                        vec2(side, rect.height()),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_width(side);
                            self.inspector(ui, palette);
                        },
                    );
                }
            },
        );
    }

    fn interact(&mut self, index: usize) {
        if let Some(name) = self.assets.allowed(&self.doc.nodes[index].body) {
            self.selected = Some(index);
            self.web = None;
            self.playlist.stop();
            self.focus = Some(Box::new(focus::Interaction::new(
                self,
                index,
                name.to_owned(),
            )));
        } else {
            self.select(index);
            if matches!(self.doc.nodes[index].body, Body::Link { .. }) {
                self.inspect = true;
            }
        }
    }

    fn navigate(
        &mut self,
        ui: &Ui,
        rect: Rect,
        response: egui::Response,
        zoom: f32,
    ) -> (CanvasTransform, Option<usize>) {
        let mut view = self.scene.fit(rect.shrink(24.));
        view.scale = self.scale.unwrap_or(view.scale);
        view.world = self.center.unwrap_or(view.world);
        if response.dragged() {
            view.world = view.pan_world(response.drag_delta());
            self.center = Some(view.world);
        }
        let (anchor, mut scroll) = hover_wheel(ui.ctx(), rect, &response, Wheel::Vertical)
            .unwrap_or((rect.center(), Vec2::ZERO));
        let page_input = response.hovered()
            && self
                .web
                .as_ref()
                .and_then(web::Active::chromium)
                .is_some_and(|page| {
                    page.interact(&self.scene, view, anchor, scroll.y, response.clicked())
                });
        if page_input {
            scroll.y = 0.;
        }
        if scroll.y != 0. || zoom != 1. {
            let scale = (view.scale * zoom * (scroll.y * 0.006).exp()).clamp(0.000001, 8.);
            view.world = view.zoom_world(anchor, scale);
            view.scale = scale;
            self.scale = Some(scale);
            self.center = Some(view.world);
        }
        let hover = response.hover_pos().and_then(|p| self.scene.at(view, p));
        if response.clicked() {
            self.selected = hover;
        }
        if !page_input
            && response.double_clicked()
            && let Some(i) = hover
        {
            self.interact(i);
        }
        if hover.is_some() {
            response.on_hover_cursor(egui::CursorIcon::PointingHand);
        }
        (view, hover)
    }

    fn board(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        view: CanvasTransform,
        hover: Option<usize>,
        palette: &AppPalette,
    ) {
        let colors = WorkbenchColors::from_palette(palette);
        if let Some(page) = &mut self.web {
            if Some(page.index()) != self.selected {
                self.web = None;
            } else if let web::Active::Chromium(page) = page {
                page.poll(ui.ctx());
            }
        }
        self.playlist
            .retain_selection(self.selected.filter(|_| self.inspect), ui.ctx());
        let selection = self.selected.and_then(|i| self.scene.tiles.get(i));
        self.assets
            .tick_player(ui.ctx(), selection.and_then(|t| t.resource.as_deref()));
        self.assets
            .schedule(ui.ctx(), &self.scene, view, rect, self.selected);
        self.maps.poll(ui.ctx());
        let mut board = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        board.set_clip_rect(ui.clip_rect().intersect(rect));
        self.scene.paint(
            &mut board,
            rect,
            view,
            colors,
            hover.or(self.selected),
            Some(paint::Layer {
                assets: &self.assets,
                palette,
                maps: &mut self.maps,
                web: self.web.as_ref().and_then(web::Active::chromium),
            }),
        );
        if let (Some(page), Some(tile)) = (&self.web, selection) {
            page.show(&mut board, tile.rect, view);
        }
        if let Some(tile) = selection
            && let Some(name) = tile.resource.as_deref()
        {
            let area = Rect::from_min_max(view.point(tile.rect.min), view.point(tile.rect.max))
                .intersect(rect);
            if area.width() >= 70. && area.height() >= 36. {
                let button =
                    Rect::from_center_size(area.center_bottom() - vec2(0., 18.), vec2(60., 26.));
                self.assets.play_button(&mut board, name, Some(button));
            }
        }
    }
    fn attachment(&mut self, ui: &mut Ui, index: usize, palette: &AppPalette) {
        let body = &self.doc.nodes[index].body;
        if let Body::Link { url } = body {
            web::controls(ui, &mut self.web, index, url, self.scene.tiles[index].rect);
        }
        if let Body::File { subpath, .. } = body
            && !subpath.is_empty()
        {
            ui.weak(subpath);
        }
        if let Some(name) = body.resource() {
            self.assets.play_button(ui, name, None);
            self.assets.animation_controls(ui, name);
            if let Some(tex) = self.assets.texture(name) {
                ui.add(egui::Image::new(tex).max_width(ui.available_width()));
            } else if let Some(card) = self.assets.cards.get(name) {
                if let cards::Card::Record(record) = card {
                    use clip_file_formats::reference::Content;
                    match record.reference() {
                        Some(Content::Link(raw)) => web::controls(
                            ui,
                            &mut self.web,
                            index,
                            raw,
                            self.scene.tiles[index].rect,
                        ),
                        Some(Content::Playlist(tracks)) => {
                            self.playlist.select(index);
                            self.playlist.show(
                                ui,
                                tracks,
                                Path::new(name).parent().unwrap_or(Path::new("")),
                                self.assets.resources(),
                            );
                            return;
                        }
                        _ => {}
                    }
                }
                let width = ui.available_width();
                let (rect, _) =
                    ui.allocate_exact_size(vec2(width, width * 0.75), egui::Sense::hover());
                card.paint(ui, rect, palette, &mut self.maps);
            } else if let Some(markdown) = self.assets.markdown.get(name) {
                markdown.show(ui, palette, ui.available_height().clamp(80., 480.));
            } else if let Some(text) = self.assets.notes.get(name) {
                ui.separator();
                ui.add(egui::Label::new(text).wrap());
            } else if self.assets.is_pending(name) {
                ui.weak("Loading local preview…");
            } else {
                ui.weak("Reference only · local preview unavailable");
            }
        }
    }

    fn inspector(&mut self, ui: &mut Ui, palette: &AppPalette) {
        let mut target = None;
        if let Some(i) = self.selected {
            ui.horizontal(|ui| {
                if ui.button("All nodes").clicked() {
                    self.selected = None;
                }
                if self.doc.nodes[i].body.resource().is_some() && ui.button("Interact").clicked() {
                    self.interact(i);
                }
                if ui.button("Center").clicked() {
                    target = Some(i);
                }
            });
            ui.strong(self.doc.nodes[i].body.kind());
            egui::ScrollArea::vertical()
                .id_salt(("canvas-node", i))
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(self.doc.nodes[i].body.content())
                            .wrap()
                            .selectable(true),
                    );
                    self.attachment(ui, i, palette);
                    ui.separator();
                    ui.strong("Connections");
                    for edge in &self.doc.edges {
                        let Some((other, arrow)) = connection(edge, i) else {
                            continue;
                        };
                        let name = &self.scene.tiles[other].title;
                        if ui.link(format!("{arrow} {name}  {}", edge.label)).clicked() {
                            target = Some(other);
                        }
                    }
                });
        } else {
            target = self.node_list(ui);
        }
        if let Some(i) = target {
            self.select(i);
        }
    }

    fn node_list(&mut self, ui: &mut Ui) -> Option<usize> {
        let mut target = None;
        ui.strong("Nodes");
        let changed = ui
            .add(
                egui::TextEdit::singleline(&mut self.query)
                    .hint_text("Find a node")
                    .desired_width(ui.available_width()),
            )
            .changed();
        ui.weak("Drag to pan · Scroll to zoom · Double-click to focus");
        if changed {
            let query = self.query.to_lowercase();
            self.filtered.clear();
            if !query.is_empty() {
                self.filtered
                    .extend(self.scene.tiles.iter().enumerate().filter_map(|(i, tile)| {
                        (tile.title.to_lowercase().contains(&query)
                            || self.doc.nodes[i]
                                .body
                                .content()
                                .to_lowercase()
                                .contains(&query))
                        .then_some(i)
                    }));
            }
        }
        let rows = if self.query.is_empty() {
            self.scene.tiles.len()
        } else {
            self.filtered.len()
        };
        let mut scroll = egui::ScrollArea::vertical().id_salt("canvas-nodes");
        if changed {
            scroll = scroll.vertical_scroll_offset(0.);
        }
        scroll.show_rows(ui, ui.spacing().interact_size.y, rows, |ui, range| {
            for row in range {
                let i = self.filtered.get(row).copied().unwrap_or(row);
                let title = &self.scene.tiles[i].title;
                if ui
                    .add(egui::Button::selectable(false, title).truncate())
                    .clicked()
                {
                    target = Some(i);
                }
            }
        });
        target
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connection_markers_are_relative_to_the_inspected_node() {
        use clip_file_formats::canvas::{Edge, Endpoint};
        for (from, to, left, right) in [
            (true, false, "←", "→"),
            (false, true, "→", "←"),
            (true, true, "↔", "↔"),
            (false, false, "—", "—"),
        ] {
            let edge = Edge {
                from: Endpoint {
                    node: 0,
                    side: None,
                    arrow: from,
                },
                to: Endpoint {
                    node: 1,
                    side: None,
                    arrow: to,
                },
                color: String::new(),
                label: String::new(),
            };
            assert_eq!(connection(&edge, 0), Some((1, left)));
            assert_eq!(connection(&edge, 1), Some((0, right)));
            assert_eq!(connection(&edge, 2), None);
        }
    }

    fn settle(viewer: &mut Viewer) {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(1200., 800.));
        let view = viewer.scene.fit(rect);
        let start = std::time::Instant::now();
        while viewer.assets.loading() {
            viewer.assets.poll(&ctx, &mut viewer.scene);
            viewer
                .assets
                .schedule(&ctx, &viewer.scene, view, rect, viewer.selected);
            assert!(start.elapsed().as_secs() < 10);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    fn board(dir: &Path, names: &[String]) -> std::path::PathBuf {
        let nodes: Vec<_> = names
            .iter()
            .enumerate()
            .map(|(i, name)| {
                serde_json::json!({
                    "type":"file", "file":name, "id":i.to_string(), "x": i*30, "y":0,
                    "width":30, "height":30
                })
            })
            .collect();
        let path = dir.join("test.canvas");
        std::fs::write(&path, serde_json::json!({"nodes":nodes}).to_string()).unwrap();
        path
    }

    #[test]
    fn photo_extensions_use_the_gallery_and_preserve_transparency() {
        for ext in [
            "psd", "kra", "ora", "xcf", "heic", "avif", "jxl", "jp2", "tiff", "exr", "nef", "svgz",
            "blend", "ttf",
        ] {
            assert!(cards::accepts(Path::new(&format!("file.{ext}"))), "{ext}");
        }
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("art.tiff");
        image::RgbaImage::from_pixel(40, 24, image::Rgba([200, 0, 0, 128]))
            .save(&path)
            .unwrap();
        let mut file = std::fs::File::open(&path).unwrap();
        let Some(cards::Output::Pixels(image)) =
            cards::load(&mut file, "art.tiff", 20, &AtomicBool::new(false), None)
        else {
            panic!("expected TIFF")
        };
        assert_eq!(image.resolution(), [20, 12]);
        assert_eq!(image[(0, 0)].to_array(), [100, 0, 0, 128]);

        let name = "art.ora";
        let path = folder.path().join(name);
        std::fs::write(
            &path,
            include_bytes!("../../../little-clip-core/tests/fixtures/layered.ora"),
        )
        .unwrap();
        let mut file = std::fs::File::open(path).unwrap();
        assert!(matches!(
            cards::load(&mut file, name, 16, &AtomicBool::new(false), None),
            Some(cards::Output::Pixels(image)) if image.resolution() == [16, 8]
        ));
    }

    #[test]
    fn engineering_tiles_probe_ambiguous_csv_and_confine_sigmf_pairs() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name| dir.path().join(name);
        std::fs::write(file("channels.csv"), "Location,Name,Frequency,Duplex,Offset,Mode,rToneFreq\n1,North,145.125000,-,0.6,FM,88.5\n").unwrap();
        std::fs::write(file("samples.sigmf-meta"), r#"{"global":{"core:datatype":"cf32_le","core:version":"1.0.0","core:sample_rate":8000},"captures":[{"core:sample_start":0}],"annotations":[]}"#).unwrap();
        std::fs::write(file("samples.sigmf-data"), [0; 8192]).unwrap();
        let path = board(
            dir.path(),
            &[
                "channels.csv".into(),
                "samples.sigmf-meta".into(),
                "samples.sigmf-data".into(),
            ],
        );
        let load = || {
            let mut v =
                Viewer::load(&path, &AtomicBool::new(false), CompanionScope::Local).unwrap();
            settle(&mut v);
            v.assets.cards
        };
        let cards = load();
        assert_eq!(cards.len(), 3);
        assert!(matches!(cards["channels.csv"], cards::Card::Record(_)));
        std::fs::remove_file(file("samples.sigmf-data")).unwrap();
        std::os::unix::fs::symlink("/dev/zero", file("samples.sigmf-data")).unwrap();
        assert_eq!(load().len(), 1);
    }

    #[test]
    fn file_strip_records_load_without_retaining_the_source_workspace() {
        let dir = tempfile::tempdir().unwrap();
        let mut names = Vec::new();
        for (name, source) in [
            (
                "mail.eml",
                include_bytes!("../../../little-clip-core/tests/fixtures/email/harbor.eml")
                    .as_slice(),
            ),
            (
                "events.ics",
                include_bytes!("../../../little-clip-core/tests/fixtures/calendar/harbor.ics"),
            ),
            (
                "subs.vtt",
                include_bytes!("../../../little-clip-core/tests/fixtures/subtitles/sample.vtt"),
            ),
            (
                "job.gcode",
                include_bytes!("../../../little-clip-core/tests/fixtures/gcode/frame.gcode"),
            ),
            (
                "job.GCO",
                include_bytes!("../../../little-clip-core/tests/fixtures/gcode/frame.gcode"),
            ),
            (
                "schedule.gsheet",
                br#"{"url":"https://docs.google.com/spreadsheets/d/example"}"#,
            ),
            (
                "local.asx",
                br#"<ASX><ENTRY><REF HREF="local.wav"/></ENTRY></ASX>"#,
            ),
            (
                "cells.ipynb",
                include_bytes!("../../tests/fixtures/notebooks/sample.ipynb"),
            ),
            (
                "schema.sqlite",
                include_bytes!("../../tests/fixtures/database/harbor.sqlite"),
            ),
        ] {
            names.push(name.to_owned());
            std::fs::write(dir.path().join(name), source).unwrap();
        }
        let mut viewer = Viewer::load(
            &board(dir.path(), &names),
            &AtomicBool::new(false),
            CompanionScope::Local,
        )
        .unwrap();
        settle(&mut viewer);
        for name in names {
            assert!(
                matches!(viewer.assets.cards.get(&name), Some(cards::Card::Record(_))),
                "{name}"
            );
        }
    }

    #[test]
    fn rich_tiles_stay_local_and_nested_boards_cannot_recurse() {
        let folder = tempfile::tempdir().unwrap();
        let dir = folder.path();
        let files = [
            ("test.rs", "fn test() { let _x = 5; }"),
            ("test.ts", "const sample: number = 3;"),
            ("graph.gv", "digraph { A -> B }"),
            ("readme.md", "# Heading\n\n**Formatted** text."),
            ("sheet.csv", "one,two\n3,4\n"),
            (
                "icon.svg",
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10" fill="blue"/></svg>"#,
            ),
            (
                "route.geojson",
                r#"{"type":"LineString","coordinates":[[3,4],[5,6]]}"#,
            ),
            ("bank.sfz", "<region> sample=unavailable.wav key=60"),
            ("link.capnp", "struct Port { name @0 :Text; }"),
            ("link.proto", "message Port { string name = 1; }"),
        ];
        let mut names = vec!["test.canvas".to_string(), "../hidden.rs".to_string()];
        for (name, body) in files {
            std::fs::write(dir.join(name), body).unwrap();
            names.push(name.into());
        }
        let path = board(dir, &names);
        let token = AtomicBool::new(false);
        let mut v = Viewer::load(&path, &token, CompanionScope::Local).unwrap();
        settle(&mut v);
        let cards = &v.assets.cards;
        assert!(matches!(&cards["test.ts"],cards::Card::Code(lines) if !lines.is_empty()));
        assert!(
            matches!(&cards["test.canvas"],cards::Card::Board(b) if b.scene.tiles.iter().all(|t|t.resource.is_none()))
        );
        for name in ["test.rs", "link.capnp", "link.proto"] {
            assert!(matches!(&cards[name], cards::Card::Code(lines) if !lines.is_empty()));
        }
        assert!(matches!(&cards["sheet.csv"],cards::Card::Sheet(sheet) if sheet.cell(1,1)=="4"));
        assert!(matches!(&cards["route.geojson"], cards::Card::Map(_)));
        assert!(matches!(&cards["bank.sfz"],cards::Card::Samples(regions) if regions.len()==1));
        assert!(v.assets.texture("icon.svg").is_some());
        // Diagram workers re-exec the Files binary. The unit-test harness
        // has no worker dispatch, so its expected result is highlighted source.
        assert!(matches!(&cards["graph.gv"], cards::Card::Code(lines) if !lines.is_empty()));
        assert!(v.assets.markdown.contains_key("readme.md"));
        assert!(!cards.contains_key("../hidden.rs"));
        let restricted = Viewer::load(&path, &token, CompanionScope::SourceOnly).unwrap();
        assert!(!restricted.assets.loading());
    }

    #[test]
    fn explicit_project_files_are_cards_without_granting_hidden_path_access() {
        use clip_file_formats::reference::Content;
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        std::fs::create_dir(dir.join("data")).unwrap();
        std::fs::create_dir(dir.join(".secret")).unwrap();
        let files = [
            (".gitignore", "/target\n"),
            (".gitattributes", "*.rs text\n"),
            (".editorconfig", "root = true\n"),
            (
                "data/.zarray",
                r#"{"zarr_format":2,"shape":[2,3],"dtype":"<f4"}"#,
            ),
            (".zgroup", r#"{"zarr_format":2}"#),
            (".env", "TOKEN=hidden\n"),
            (".secret/.gitignore", "hidden\n"),
            ("data/.zattrs", r#"{"owner":"hidden"}"#),
        ];
        let mut names = vec![];
        for (name, body) in files {
            std::fs::write(dir.join(name), body).unwrap();
            names.push(name.to_owned());
        }
        symlink("../.env", dir.join("data/.gitignore")).unwrap();
        symlink("data", dir.join("alias")).unwrap();
        names.extend([
            "data/.gitignore".into(),
            "alias/.zarray".into(),
            "../.gitignore".into(),
        ]);
        let mut viewer =
            Viewer::load(&board(dir, &names), &false.into(), CompanionScope::Local).unwrap();
        settle(&mut viewer);
        let cards = &viewer.assets.cards;
        assert_eq!(cards.len(), 5, "{:?}", cards.keys());
        for name in &names[..3] {
            assert!(matches!(&cards[name], cards::Card::Code(lines) if !lines.is_empty()));
        }
        for (name, title) in [
            ("data/.zarray", "Zarr v2 array"),
            (".zgroup", "Zarr v2 group"),
        ] {
            let cards::Card::Record(card) = &cards[name] else {
                panic!("expected {title}")
            };
            let Some(Content::Inspection(report)) = card.reference() else {
                panic!()
            };
            assert_eq!(report.title, title);
            assert_eq!(report.summary, "Metadata only");
        }
        assert!(assets::Kind::of(".gitignore").is_none());
        let background = Body::Group {
            label: String::new(),
            background: ".gitignore".into(),
            style: Default::default(),
        };
        assert!(viewer.assets.allowed(&background).is_none());
        for node in &viewer.doc.nodes[5..8] {
            assert!(viewer.assets.allowed(&node.body).is_none());
        }
    }

    #[test]
    fn folder_mosaics_never_walk_outside_the_board() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("vault");
        let folder = dir.join("April.2025");
        std::fs::create_dir_all(&folder).unwrap();
        image::RgbImage::new(16, 16)
            .save(folder.join("sample.png"))
            .unwrap();
        std::os::unix::fs::symlink(root.path(), dir.join("escape")).unwrap();
        let path = board(&dir, &["April.2025".into(), "escape".into()]);
        let mut viewer =
            Viewer::load(&path, &AtomicBool::new(false), CompanionScope::Local).unwrap();
        settle(&mut viewer);
        assert!(viewer.assets.texture("April.2025").is_some());
        assert!(!viewer.assets.cards.contains_key("escape"));
    }

    #[test]
    fn vault_images_stream_beyond_the_old_limit_and_reuse_duplicate_textures() {
        let root = tempfile::tempdir().unwrap();
        let nested = root.path().join("boards");
        std::fs::create_dir(&nested).unwrap();
        std::fs::create_dir(root.path().join(".obsidian")).unwrap();
        let names: Vec<_> = (0..40).map(|i| format!("boards/{i}.png")).collect();
        for name in &names {
            image::RgbaImage::from_pixel(16, 10, image::Rgba([10, 120, 250, 255]))
                .save(root.path().join(name))
                .unwrap();
        }
        let mut entries = names.clone();
        entries.push(names[0].clone());
        let path = board(&nested, &entries);
        let cancel = AtomicBool::new(false);
        let mut viewer = Viewer::load(&path, &cancel, CompanionScope::Local).unwrap();
        assert!(viewer.assets.loading());
        assert!(viewer.assets.textures.is_empty());
        settle(&mut viewer);
        assert_eq!(viewer.assets.textures.len(), 40);
        assert!(
            names
                .iter()
                .all(|n| viewer.assets.textures[n].resolution() == [16, 10])
        );
        let restricted = Viewer::load(&path, &cancel, CompanionScope::SourceOnly).unwrap();
        assert!(!restricted.assets.loading());
    }

    #[test]
    fn full_size_images_survive_revisits_and_yield_to_memory_pressure() {
        use assets::Capacity::*;
        let directory = tempfile::tempdir().unwrap();
        let path = board(directory.path(), &["photo.png".into()]);
        image::RgbaImage::from_pixel(900, 600, image::Rgba([20, 130, 50, 255]))
            .save(directory.path().join("photo.png"))
            .unwrap();
        let mut viewer =
            Viewer::load(&path, &AtomicBool::new(false), CompanionScope::Local).unwrap();
        settle(&mut viewer);
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(1200., 800.));
        viewer.scene.tiles[0].rect = Rect::from_center_size(Pos2::ZERO, vec2(800., 600.));
        let mut refine = |world, capacity| {
            viewer.assets.simulate_capacity(capacity);
            let view = CanvasTransform {
                world,
                screen: rect.center(),
                scale: 1.,
            };
            let start = std::time::Instant::now();
            loop {
                viewer
                    .assets
                    .schedule(&ctx, &viewer.scene, view, rect, None);
                if !viewer.assets.details_pending() {
                    break;
                }
                assert!(start.elapsed().as_secs() < 10);
                std::thread::sleep(std::time::Duration::from_millis(3));
            }
            let texture = viewer.assets.texture("photo.png").unwrap();
            (texture.resolution(), texture.id())
        };
        let away = pos2(3000., 0.);
        let first = refine(Pos2::ZERO, Spacious);
        assert_eq!(first.0, [900, 600]);
        assert_eq!(refine(away, Spacious), first);
        assert_eq!(refine(Pos2::ZERO, Spacious), first);
        assert_eq!(refine(Pos2::ZERO, Pressured).0[0], 512);
        assert_eq!(refine(Pos2::ZERO, Normal).0, [900, 600]);
        assert_eq!(refine(away, Normal).0[0], 512);
        assert_eq!(viewer.assets.upgrades().len(), 0);
    }

    #[test]
    fn vault_boundary_requires_a_real_marker_and_confines_every_attachment() {
        let outer = tempfile::tempdir().unwrap();
        let root = outer.path().join("vault");
        let nested = root.join("boards");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(root.join("inside.md"), "vault note").unwrap();
        std::fs::write(outer.path().join("outside.md"), "outside").unwrap();
        let marker = root.join(".obsidian");
        std::fs::write(&marker, "not a directory").unwrap();
        std::os::unix::fs::symlink(outer.path().join("outside.md"), root.join("escape.md"))
            .unwrap();
        let path = board(
            &nested,
            &[
                "inside.md".into(),
                "../outside.md".into(),
                "escape.md".into(),
                ".obsidian/config.md".into(),
            ],
        );
        let open = || {
            let mut v =
                Viewer::load(&path, &AtomicBool::new(false), CompanionScope::Local).unwrap();
            settle(&mut v);
            v.assets.notes
        };
        assert!(open().is_empty());
        std::fs::remove_file(&marker).unwrap();
        std::fs::create_dir(&marker).unwrap();
        std::fs::write(marker.join("config.md"), "settings").unwrap();
        assert_eq!(
            open(),
            HashMap::from([("inside.md".into(), "vault note".into())])
        );
    }

    #[test]
    fn topmost_node_wins_in_both_views_and_only_local_viewers_load_notes() {
        let folder = tempfile::tempdir().unwrap();
        let dir = folder.path().join("board");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(folder.path().join("outside.md"), "Outside").unwrap();
        std::fs::write(dir.join("inside.md"), "A small note").unwrap();
        let path = dir.join("test.canvas");
        std::fs::write(
            &path,
            r#"{"nodes":[
            {"id":"g","type":"group","x":-200,"y":-75,"width":480,"height":150},
            {"id":"i","type":"file","x":-100,"y":-50,"width":100,"height":100,"file":"inside.md"},
            {"id":"o","type":"file","x":100,"y":-50,"width":100,"height":100,"file":"../outside.md"}
        ]}"#,
        )
        .unwrap();
        let token = AtomicBool::new(false);
        let mut viewer = Viewer::load(&path, &token, CompanionScope::Local).unwrap();
        settle(&mut viewer);
        assert_eq!(viewer.assets.notes.len(), 1);
        assert_eq!(viewer.assets.notes["inside.md"], "A small note");
        let strip = load(&path, &token);
        let point = pos2(-50., 0.);
        for scene in [&strip.canvas().unwrap().scene, &viewer.scene] {
            let t = scene.fit(Rect::from_min_size(Pos2::ZERO, vec2(420., 70.)));
            assert_eq!(scene.at(t, t.point(point)), Some(1));
        }
        viewer.select(1);
        assert_eq!(viewer.center, Some(point));
        let restricted = Viewer::load(&path, &token, CompanionScope::SourceOnly).unwrap();
        assert!(restricted.assets.notes.is_empty());
        assert!(Viewer::load(&path, &AtomicBool::new(true), CompanionScope::Local).is_err());
    }
}
#[cfg(test)]
mod bench;
