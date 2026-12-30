//! Rendered standalone diagrams share the visible text-row source/cache owner.
use super::shelf::preview::{Data, Ready};
use little_clip_core::{ImageThumbnail, diagram::Format};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub(super) fn vector_scene(text: &str) -> Result<Arc<clip_ui::vectors::svg::Scene>, String> {
    let svg = clip_studios::retained::prepare_preview(text)?;
    clip_ui::vectors::svg::Scene::new(svg.tree, svg.images)
}

#[derive(Clone)]
pub(super) struct Document {
    pub format: Format,
    source: Arc<str>,
    guard: crate::file_source::FileSource,
}
impl Document {
    /// Reads only the already-guarded handle used by text analysis.
    pub fn read(
        path: &Path,
        file: &mut File,
        bytes: u64,
        cancel: &AtomicBool,
        guard: &crate::file_source::FileSource,
        lossy: bool,
        note: &mut String,
    ) -> Result<Option<Self>, String> {
        let explicit = Format::from_path(path);
        let ambiguous = path
            .extension()
            .and_then(|value| value.to_str())
            .is_some_and(|value| {
                matches!(
                    value.to_ascii_lowercase().as_str(),
                    "json"
                        | "json5"
                        | "dot"
                        | "mmd"
                        | "xml"
                        | "yaml"
                        | "yml"
                        | "edn"
                        | "dsl"
                        | "diag"
                        | "tex"
                        | "bf"
                        | "bob"
                )
            });
        if explicit.is_none() && !ambiguous {
            return Ok(None);
        }
        let limit = if explicit == Some(Format::Excalidraw) {
            little_clip_core::diagram::MAX_DRAWING_SOURCE_BYTES
        } else {
            256 * 1024
        };
        if lossy || bytes > limit as u64 {
            if explicit.is_some() {
                *note = if lossy {
                    "Rendered preview requires UTF-8; showing text"
                } else {
                    "Rendered preview exceeds the source budget; open to inspect"
                }
                .into();
            }
            return Ok(None);
        }
        if cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        file.seek(SeekFrom::Start(0))
            .map_err(|error| error.to_string())?;
        let mut source = String::new();
        file.take(limit as u64 + 1)
            .read_to_string(&mut source)
            .map_err(|error| error.to_string())?;
        if source.len() > limit || cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        Ok(Format::from_source_path(path, &source).map(|format| Self {
            format,
            source: Arc::from(source),
            guard: guard.clone(),
        }))
    }

    fn preview_source(&self) -> Result<String, String> {
        if self.format != Format::Wavedrom {
            return Ok(self.source.to_string());
        }
        let mut value = little_clip_core::diagram::wavejson::parse(&self.source)?;
        // Strip presentation titles only in the passive preview copy. Time
        // ticks, waveform labels, grouping and the editable source are retained.
        if let Some(root) = value.as_object_mut() {
            for key in ["head", "foot"] {
                if let Some(object) = root.get_mut(key).and_then(serde_json::Value::as_object_mut) {
                    object.remove("text");
                    if object.is_empty() {
                        root.remove(key);
                    }
                }
            }
        }
        serde_json::to_string(&value).map_err(|error| error.to_string())
    }

    fn drawing(&self, cancel: &AtomicBool) -> Result<Arc<Drawing>, String> {
        self.cached_drawing(cancel, || {
            let rendered = little_clip_render::diagram::render_strip(
                self.format,
                &self.preview_source()?,
                cancel,
            )?;
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(1536);
            limits.max_image_height = Some(1024);
            limits.max_alloc = Some(8 * 1024 * 1024);
            let image = ImageThumbnail::generate_with_limits(
                &rendered.png,
                Some("image/png"),
                1536,
                1024,
                limits,
            )
            .ok_or("Diagram preview pixels unavailable")?;
            let drawing = Drawing {
                image,
                svg: rendered.svg,
                warnings: rendered.warnings.join("\n"),
            };
            let bytes = drawing.image.premultiplied_rgba.capacity()
                + drawing.svg.capacity()
                + drawing.warnings.capacity();
            Ok((drawing, bytes))
        })
    }

    fn cached_drawing(
        &self,
        cancel: &AtomicBool,
        build: impl FnOnce() -> Result<(Drawing, usize), String>,
    ) -> Result<Arc<Drawing>, String> {
        static CACHE: little_clip_core::preview_cache::Cache<Format, Drawing> =
            little_clip_core::preview_cache::Cache::new(48 << 20);
        // Only share the output of self-contained grammars. In particular,
        // charts with optional data tables and engines with time-dependent
        // expressions must keep their own source revision. The format is
        // part of the key even for syntaxes that accept the same input.
        use Format::*;
        match self.format {
            Blockdiag | Seqdiag | Actdiag | Nwdiag | Packetdiag | Rackdiag | Symbolator
            | Wavedrom | Ditaa | Umlet | Svgbob | Goat | Pikchr | Erd | Dbml | Lini | Bpmn => {
                self.guard.check()?;
                let drawing = CACHE.render(self.source.as_bytes(), self.format, cancel, build)?;
                self.guard.check()?;
                Ok(drawing)
            }
            _ => CACHE.load(&self.guard, self.format, cancel, build),
        }
    }

    pub fn render(&self, data: &mut Data, cancel: &AtomicBool) {
        let result = self.drawing(cancel).and_then(|drawing| {
            let mut detail = drawing.warnings.clone();
            let vector = strip_scene(self.format, &drawing.svg).unwrap_or_else(|error| {
                if !detail.is_empty() {
                    detail.push('\n');
                }
                detail.push_str(&error);
                None
            });
            self.guard.check()?;
            if cancel.load(Ordering::Relaxed) {
                return Err("Diagram preview cancelled".into());
            }
            Ok((drawing.image.clone(), vector, detail))
        });
        match result {
            Ok((image, vector, detail)) => {
                data.image = Some(image);
                data.diagram_vector = vector;
                data.rendered_diagram = true;
                data.detail = detail;
            }
            Err(error) => data.detail = format!("Rendered preview unavailable: {error}"),
        }
    }
}

// Cache the bounded worker output, never a renderer's live scene or texture.
struct Drawing {
    image: ImageThumbnail,
    svg: String,
    warnings: String,
}

fn strip_scene(
    format: Format,
    svg: &str,
) -> Result<Option<Arc<clip_ui::vectors::svg::Scene>>, String> {
    // The D2 editor uses SVG for hit areas only. Its native raster includes
    // rich labels and icon substitutions that a geometry tree would lose.
    if format == Format::D2 {
        return Ok(None);
    }
    vector_scene(svg).map(Some)
}

/// Fit the whole drawing first. If there is room for a closer look, let
/// consecutive horizontal sections share the same texture, left to right.
pub(super) fn show(ui: &mut egui::Ui, rect: egui::Rect, id: uuid::Uuid, ready: &Ready) -> bool {
    let Some(texture) = ready
        .texture
        .as_ref()
        .filter(|_| ready.data.rendered_diagram)
    else {
        return false;
    };
    let Some(layout) = StripLayout::fit(rect, texture.resolution_vec2()) else {
        return false;
    };
    paint(ui, layout.overview, ready, texture);
    for (section, uv) in layout.sections() {
        ui.painter().rect_filled(section, 3., egui::Color32::WHITE);
        let full_h = section.height() / uv.height();
        let image_rect = egui::Rect::from_min_size(
            egui::pos2(section.left(), section.top() - uv.top() * full_h),
            egui::vec2(section.width(), full_h),
        );
        if let Some(scene) = &ready.data.diagram_vector
            && scene
                .paint(ui, section, image_rect, Default::default())
                .is_ok()
        {
            continue;
        }
        ui.painter()
            .image(texture.id(), section, uv, egui::Color32::WHITE);
    }
    if super::ui::preview_hovered(ui, rect) {
        egui::Tooltip::always_open(
            ui.ctx().clone(),
            ui.layer_id(),
            egui::Id::unique(("diagram_strip_hover", id)),
            egui::PopupAnchor::Pointer,
        )
        .show(|ui| {
            hover(ui, ready);
        });
    }
    true
}

pub(super) fn hover(ui: &mut egui::Ui, ready: &Ready) -> bool {
    let Some(diagram) = ready
        .data
        .document
        .as_ref()
        .and_then(|doc| doc.diagram.as_ref())
    else {
        return false;
    };
    let Some(texture) = &ready.texture else {
        ui.label(diagram.format.name());
        if !ready.data.detail.is_empty() {
            ui.label(&ready.data.detail);
        }
        return false;
    };
    let screen = ui.ctx().content_rect().size();
    let Some(size) = hover_size(screen, texture.resolution_vec2()) else {
        return false;
    };
    // A stack of validation messages can push the drawing off the screen.
    // Keep the first one here. The full set stays available in the editor.
    let mut notes = ready.data.detail.lines();
    let first = notes.next();
    let caption_width = if first.is_some() { 360.0 } else { 96.0 };
    ui.set_width(size.x.max(caption_width).min((screen.x - 40.).max(1.)));
    ui.horizontal(|ui| {
        ui.strong(diagram.format.name());
        if notes.next().is_some() {
            ui.weak("Open for all notes");
        }
    });
    if let Some(note) = first {
        ui.add(egui::Label::new(note).truncate());
    }
    ui.vertical_centered(|ui| {
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        paint(ui, rect, ready, texture);
    });
    true
}

fn hover_size(screen: egui::Vec2, source: egui::Vec2) -> Option<egui::Vec2> {
    let bounds = egui::vec2(
        (screen.x - 40.).min(960.),
        (screen.y - 100.).min(screen.y * 0.75).min(640.),
    );
    // Fit vectors and raster fallbacks on screen without first enlarging
    // small worker images to the texture budget on the CPU.
    super::ui::fitted_preview_size(bounds, source, true)
}

struct StripLayout {
    overview: egui::Rect,
    count: usize,
    zoom: f32,
}

impl StripLayout {
    const OVERVIEW_GAP: f32 = 9.;
    const SECTION_GAP: f32 = 4.;

    fn fit(rect: egui::Rect, source: egui::Vec2) -> Option<Self> {
        let size = super::ui::fitted_preview_size(rect.size(), source, true)?;
        // Doubling both the magnification and the section count takes four
        // times the width. Leave wide timelines as one continuous drawing.
        let space = (rect.width() - size.x - Self::OVERVIEW_GAP).max(0.);
        let n = (space / (size.x + Self::SECTION_GAP))
            .sqrt()
            .round()
            .clamp(2., 10.);
        let gaps = (n - 1.) * Self::SECTION_GAP;
        // A small overlap keeps labels and wires recognizable at section edges.
        let zoom = ((space - gaps) / (n * size.x)).min(1. + 0.9 * (n - 1.));
        let mut layout = Self {
            overview: egui::Rect::from_center_size(rect.center(), size),
            count: 0,
            zoom: 1.,
        };
        if zoom >= 1.7 {
            let extra = Self::OVERVIEW_GAP + n * size.x * zoom + gaps;
            layout.overview = layout.overview.translate(egui::vec2(-extra * 0.5, 0.));
            layout.count = n as usize;
            layout.zoom = zoom;
        }
        Some(layout)
    }

    fn sections(&self) -> impl Iterator<Item = (egui::Rect, egui::Rect)> {
        let size = self.overview.size() * egui::vec2(self.zoom, 1.);
        (0..self.count).map(move |i| {
            let offset = Self::OVERVIEW_GAP + i as f32 * (size.x + Self::SECTION_GAP);
            let pos = self.overview.right_top() + egui::vec2(offset, 0.);
            let height = self.zoom.recip();
            let top = (1. - height) * i as f32 / (self.count - 1) as f32;
            let uv = egui::Rect::from_x_y_ranges(0.0..=1.0, top..=top + height);
            (egui::Rect::from_min_size(pos, size), uv)
        })
    }
}

fn paint(ui: &egui::Ui, rect: egui::Rect, ready: &Ready, texture: &egui::TextureHandle) {
    let painter = ui.painter();
    painter.rect_filled(rect, 3.0, egui::Color32::WHITE);
    if let Some(scene) = &ready.data.diagram_vector
        && scene.paint(ui, rect, rect, Default::default()).is_ok()
    {
        return;
    }
    painter.image(
        texture.id(),
        rect,
        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
        egui::Color32::WHITE,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_sections_cover_both_ends_and_keep_the_original_proportions() {
        let row = egui::Rect::from_min_size(egui::pos2(410., 281.), egui::vec2(760., 66.));
        for shape in [egui::vec2(187., 1024.), egui::vec2(1500., 1024.)] {
            let layout = StripLayout::fit(row, shape).unwrap();
            assert!(row.expand(0.01).contains_rect(layout.overview));
            assert!((layout.overview.aspect_ratio() - shape.x / shape.y).abs() < 0.001);
            assert!((2..=10).contains(&layout.count));
            let mut last = layout.overview.right();
            let mut end = 0.;
            for (rect, uv) in layout.sections() {
                assert!(row.expand(0.01).contains_rect(rect) && rect.left() > last);
                assert!(uv.top() <= end && uv.bottom() > end);
                assert_eq!(uv.x_range(), egui::Rangef::new(0., 1.));
                assert!((rect.aspect_ratio() * uv.height() - shape.x / shape.y).abs() < 0.001);
                last = rect.right();
                end = uv.bottom();
            }
            assert!((end - 1.).abs() < 0.001);
        }
    }

    #[test]
    fn wide_signals_and_narrow_rows_only_show_the_whole_drawing() {
        for width in [120., 760.] {
            let row = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 66.));
            let layout = StripLayout::fit(row, egui::vec2(1440., 96.)).unwrap();
            assert_eq!(layout.overview.center(), row.center());
            assert_eq!(layout.overview.width(), width);
            assert_eq!(layout.sections().count(), 0);
            assert!(StripLayout::fit(row, egui::Vec2::ZERO).is_none());
        }
    }

    #[test]
    fn hover_fits_both_ends_of_a_rack_and_preserves_room_for_notes() {
        let screen = egui::vec2(1100., 720.);
        let rack = egui::vec2(187., 1024.);
        let size = hover_size(screen, rack).unwrap();
        assert_eq!(size, rack * (540. / 1024.));
        let wide = egui::vec2(1536., 256.);
        assert_eq!(hover_size(screen, wide), Some(egui::vec2(960., 160.)));
        assert_eq!(hover_size(screen, wide / 8.), Some(egui::vec2(960., 160.)));
        assert_eq!(hover_size(egui::vec2(320., 200.), rack).unwrap().y, 100.);
        assert_eq!(hover_size(screen, egui::Vec2::ZERO), None);
    }

    fn load(name: &str, source: &str) -> Arc<super::super::text_strip::Document> {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(name);
        std::fs::write(&path, source).unwrap();
        super::super::text_strip::load(&path, &AtomicBool::new(false)).unwrap()
    }

    #[test]
    fn d2_uses_the_complete_native_image_even_when_its_pick_geometry_is_drawable() {
        let geometry = r#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40"><rect width="40" height="40"/></svg>"#;
        assert!(strip_scene(Format::D2, geometry).unwrap().is_none());
        assert!(strip_scene(Format::Graphviz, geometry).unwrap().is_some());
    }

    #[test]
    fn diagram_sources_use_shared_classification_and_keep_text_fallbacks() {
        for (name, source, format) in [
            ("graph.gv", "digraph { A -> B }", Format::Graphviz),
            (
                "timing.json5",
                "{signal:[{name:'clk',wave:'p...'}]}",
                Format::Wavedrom,
            ),
            ("flow.mmd", "flowchart LR\n A --> B", Format::Mermaid),
            ("uml.nomnoml", "[Source] -> [Preview]", Format::Nomnoml),
            ("draft.noml", "[Unclosed", Format::Nomnoml),
            ("schema.dbml", "Table users { id int }", Format::Dbml),
            ("shape.goat", ".----.\n| hi |\n'----'", Format::Goat),
            ("packet.bytefield", "(draw-box 0)", Format::Bytefield),
            ("packet.edn", "(draw-box 0)", Format::Bytefield),
            ("packet.bf", "(draw-box 0)", Format::Bytefield),
            ("drawing.bob", "+---+\n| a |\n+---+", Format::Svgbob),
            ("graph.diag", "blockdiag { a -> b; }", Format::Blockdiag),
            (
                "legacy.diag",
                "diagram { network office { A; B; } }",
                Format::Nwdiag,
            ),
            (
                "gallery.bob",
                "o->  Network\n .----.\n | OK |\n '----'",
                Format::Svgbob,
            ),
            (
                "scoped.dsl",
                "workspace {\n !identifiers hierarchical\n model { }\n}",
                Format::Structurizr,
            ),
            (
                "drawing.tex",
                r"\begin{tikzpicture}\draw (0,0)--(1,1);\end{tikzpicture}",
                Format::Tikz,
            ),
            (
                "architecture.dsl",
                r#"workspace { model { app = softwareSystem "Library" } }"#,
                Format::Structurizr,
            ),
            ("schema.er", "[Person]\n*name", Format::Erd),
            ("schema.erd", "[Person]\n*name", Format::Erd),
            (
                "sequence.puml",
                "@startuml\nAlice -> Bob\n@enduml",
                Format::Plantuml,
            ),
            (
                "drawing.excalidraw.json",
                "{\"type\":\"excalidraw\",\"version\":2,\"elements\":[]}",
                Format::Excalidraw,
            ),
        ] {
            let document = load(name, source);
            let diagram = document.diagram.as_ref().unwrap();
            assert_eq!(diagram.format, format);
            assert_eq!(&*diagram.source, source);
            assert!(
                document.lines > 0,
                "failed renders still retain the text summary"
            );
        }
        for (name, source) in [
            ("data.json", "{\"title\":\"ordinary data\"}"),
            ("page.mmd", "# Ordinary Markdown\n\nWords here."),
            ("data.xml", "<ordinary/>"),
            ("eclipse.erd", "<?xml version=\"1.0\"?><diagram/>"),
            (
                "legacy.dbml",
                r#"<Database xmlns="http://schemas.microsoft.com/linqtosql/dbml/2007"/>"#,
            ),
            ("notes.txt", "digraph { A -> B }"),
            ("program.bf", "+++++[>+++++<-]>."),
            ("scene.bob", "sphere { radius 1 }"),
            ("system.diag", "Diagnostics: graph ready"),
            ("ambiguous.diag", "diagram { A -> B; }"),
        ] {
            assert!(load(name, source).diagram.is_none(), "{name}");
        }
        let oversized = format!("digraph {{\n{}\n}}", " ".repeat(256 * 1024));
        let document = load("large.gv", &oversized);
        assert!(document.diagram.is_none());
        assert!(document.note.contains("source budget"));
    }

    #[test]
    fn waveform_preview_omits_titles_but_keeps_time_ticks_and_original_source() {
        let source = "{head:{text:'Long title',tick:0},foot:{text:'Footer'},signal:[{name:'clock',wave:'p...'}]}";
        let document = load("clock.wavejson", source);
        let diagram = document.diagram.as_ref().unwrap();
        let passive: serde_json::Value =
            serde_json::from_str(&diagram.preview_source().unwrap()).unwrap();
        assert_eq!(passive["head"]["tick"], 0);
        assert!(passive["head"].get("text").is_none());
        assert!(passive.get("foot").is_none());
        assert_eq!(passive["signal"][0]["name"], "clock");
        assert_eq!(&*diagram.source, source);
    }
    #[test]
    fn identical_waveforms_share_a_render_but_each_file_keeps_its_guard() {
        let root = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        let source = "{signal:[{name:'test_clock',wave:'p...'}]}";
        let read = |name: &str, data: &str| {
            let path = root.path().join(name);
            std::fs::write(&path, data).unwrap();
            super::super::text_strip::load(&path, &cancel)
                .unwrap()
                .diagram
                .clone()
                .unwrap()
        };
        let first = read("first.wavejson", source);
        let other = read("other.wavejson", source);
        let build = || {
            Ok((
                Drawing {
                    image: ImageThumbnail {
                        width: 1,
                        height: 1,
                        premultiplied_rgba: vec![255; 4],
                    },
                    svg: String::new(),
                    warnings: String::new(),
                },
                4,
            ))
        };
        let drawing = first.cached_drawing(&cancel, build).unwrap();
        let hit = || panic!("unexpected render");
        assert!(Arc::ptr_eq(
            &drawing,
            &other.cached_drawing(&cancel, hit).unwrap()
        ));
        let changed = read("other.wavejson", "{signal:[{name:'reset',wave:'1.0.'}]}");
        assert!(other.cached_drawing(&cancel, hit).is_err());
        assert!(!Arc::ptr_eq(
            &drawing,
            &changed.cached_drawing(&cancel, build).unwrap()
        ));
        assert!(Arc::ptr_eq(
            &drawing,
            &first.cached_drawing(&cancel, hit).unwrap()
        ));
    }

    #[test]
    fn replaced_diagram_source_is_rejected_before_rendering() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("graph.gv");
        std::fs::write(&path, "digraph { a -> b }").unwrap();
        let document = super::super::text_strip::load(&path, &AtomicBool::new(false)).unwrap();
        std::fs::write(&path, "digraph { replaced -> source }").unwrap();
        let mut data = Data::new(String::new(), String::new(), crate::icons::Icon::Text);
        document
            .diagram
            .as_ref()
            .unwrap()
            .render(&mut data, &AtomicBool::new(false));
        assert!(data.image.is_none());
        assert!(data.detail.contains("changed"), "{}", data.detail);
    }
}
