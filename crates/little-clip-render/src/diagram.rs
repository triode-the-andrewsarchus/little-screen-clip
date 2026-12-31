//! Display thumbnail cache and the daemon's early worker dispatch.
pub use clip_diagram_protocol::{
    ChartFrame, DrawingLayout, MathLayout, Rendered, render, render_chart_frame, render_math,
    render_strip, strip::render as render_strip_pixels,
};
use clip_diagram_protocol::{HEIGHT, WIDTH, WORKER_FLAG, render_request, validate_source};
use little_clip_core::diagram::Format;
use std::{sync::atomic::AtomicBool, time::Duration};

#[cfg(feature = "test-support")]
pub use clip_diagram_protocol::test_support;

/// Replace this process so the parent's process group, pipes, resource limits
/// and cancellation still apply to the actual decoder. Never launch a UI.
pub fn run_worker_cli() -> bool {
    use std::os::unix::process::CommandExt;
    let Some(flag) = std::env::args_os().nth(1) else {
        return false;
    };
    if flag != WORKER_FLAG && flag != "--diagram-licenses" {
        return false;
    }
    let error = match std::env::current_exe() {
        Ok(host) => {
            little_clip_core::CommandRequest::new(host.with_file_name("clip-diagram-worker"))
                .arg(flag)
                .build_command()
                .exec()
        }
        Err(error) => error,
    };
    eprintln!("Cannot start the bundled clip-diagram-worker: {error}");
    std::process::exit(2);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn math_cache_keeps_theme_identity_and_screen_rows_reserve_fraction_height() {
        use crate::markdown::parse_markdown_spans;
        let renderer = crate::ScreenRenderer::fallback(Default::default());
        let foreground = [30, 210, 90];
        let color = tiny_skia::Color::from_rgba8(30, 210, 90, 255);
        let source = r"\frac{1}{\frac{x}{y}}";
        let rendered =
            clip_diagrams::diagram::render_fixture(Format::MathInline, source, Some(foreground))
                .unwrap();
        let thumbnail = std::sync::Arc::new(Thumbnail {
            math: rendered.math,
            image: little_clip_core::ImageThumbnail::generate(&rendered.png, WIDTH, HEIGHT)
                .unwrap(),
            warnings: Vec::new(),
        });
        let mut cache = renderer.diagram_previews.lock().unwrap();
        for (foreground, result) in [
            (Some(foreground), Ok(thumbnail.clone())),
            (Some([200; 3]), Err("Other theme".into())),
        ] {
            cache.0.push_back(Cached {
                format: Format::MathInline,
                source: source.into(),
                foreground,
                result,
                prepared: std::time::Instant::now(),
            });
        }
        assert!(std::sync::Arc::ptr_eq(
            &thumbnail,
            &cache
                .thumbnail_colored(Format::MathInline, source, Some(foreground))
                .unwrap()
        ));
        assert_eq!(
            cache
                .thumbnail_colored(Format::MathInline, source, Some([200; 3]))
                .unwrap_err(),
            "Other theme"
        );
        drop(cache);
        let spans = parse_markdown_spans(&format!("Value ${source}$ end"));
        let mut pixmap = tiny_skia::Pixmap::new(500, 180).unwrap();
        let height = renderer.draw_markdown_spans(
            &mut pixmap,
            &spans,
            10.0,
            10.0,
            20.0,
            color,
            490.0,
            150.0,
            Some(("• ", color)),
        );
        assert!(
            height > 32.0,
            "fraction needs more than an ordinary row: {height}"
        );
        let painted_bottom = pixmap
            .pixels()
            .chunks(500)
            .rposition(|row| row.iter().any(|pixel| pixel.alpha() > 0))
            .unwrap();
        assert!((painted_bottom as f32) < 10.0 + height);
        assert!(
            pixmap
                .pixels()
                .iter()
                .any(|p| p.alpha() > 150 && p.green() > 150 && p.red() < 60)
        );

        let mut clipped = tiny_skia::Pixmap::new(80, 64).unwrap();
        renderer.draw_markdown_spans(
            &mut clipped,
            &parse_markdown_spans(&format!("${source}$")),
            10.0,
            10.0,
            20.0,
            color,
            70.0,
            -1.0,
            None,
        );
        assert!(clipped.pixels().iter().all(|pixel| pixel.alpha() == 0));
    }

    #[test]
    fn markdown_files_and_raw_diagram_files_use_the_screen_diagram_route() {
        use little_clip_core::{ClipItem, ClipPayload, SlotManager};
        const VEGA: &str = include_str!("../../../docs/examples/diagrams/native-vega.vega.json");
        const LITE: &str = include_str!("../../../docs/examples/diagrams/native-vega-lite.vl.json");
        const STRUCTURIZR: &str =
            include_str!("../../../docs/examples/diagrams/architecture.structurizr");
        const DRAWIO: &str = include_str!("../../../docs/examples/diagrams/pipeline.drawio");
        const PUML: &str = include_str!("../../../docs/examples/diagrams/sequence.puml");
        const C4: &str = include_str!("../../../docs/examples/diagrams/architecture.puml");
        const ERD: &str = include_str!("../../../docs/examples/diagrams/people.er");
        const BYTEFIELD: &str = include_str!("../../../docs/examples/diagrams/packet.bytefield");
        const GOAT: &str = include_str!("../../../docs/examples/diagrams/pipeline.goat");
        const SCHEMA: &str = include_str!("../../../docs/examples/diagrams/schema.dbml");
        const HARNESS: &str = include_str!("../../../docs/examples/diagrams/harness.wireviz");
        let directory = tempfile::tempdir().unwrap();
        for (extension, content, format, source) in [
            (
                "",
                "[Source] -> [Preview]",
                Format::Nomnoml,
                "[Source] -> [Preview]",
            ),
            (
                "nomnoml",
                "[Source] -> [Preview]",
                Format::Nomnoml,
                "[Source] -> [Preview]",
            ),
            (
                "md",
                "```nomnoml\n[Source] -> [Preview]\n```",
                Format::Nomnoml,
                "[Source] -> [Preview]\n",
            ),
            (
                "",
                "```nomnoml\n[Source] -> [Preview]\n```",
                Format::Nomnoml,
                "[Source] -> [Preview]\n",
            ),
            ("", VEGA, Format::Vega, VEGA),
            ("vega", VEGA, Format::Vega, VEGA),
            ("vg.json", VEGA, Format::Vega, VEGA),
            ("", LITE, Format::VegaLite, LITE),
            ("vegalite", LITE, Format::VegaLite, LITE),
            ("vl.json", LITE, Format::VegaLite, LITE),
            ("", STRUCTURIZR, Format::Structurizr, STRUCTURIZR),
            ("structurizr", STRUCTURIZR, Format::Structurizr, STRUCTURIZR),
            ("dsl", STRUCTURIZR, Format::Structurizr, STRUCTURIZR),
            ("", DRAWIO, Format::Drawio, DRAWIO),
            ("drawio", DRAWIO, Format::Drawio, DRAWIO),
            ("dio", DRAWIO, Format::Drawio, DRAWIO),
            ("xml", DRAWIO, Format::Drawio, DRAWIO),
            ("", PUML, Format::Plantuml, PUML),
            ("puml", PUML, Format::Plantuml, PUML),
            ("", C4, Format::Plantuml, C4),
            (
                "md",
                "```c4plantuml\n@startuml\nA -> B\n@enduml\n```",
                Format::Plantuml,
                "@startuml\nA -> B\n@enduml\n",
            ),
            ("", ERD, Format::Erd, ERD),
            ("er", ERD, Format::Erd, ERD),
            ("erd", ERD, Format::Erd, ERD),
            (
                "md",
                include_str!("../../../docs/examples/diagrams/erd-user.md"),
                Format::Erd,
                ERD,
            ),
            ("", BYTEFIELD, Format::Bytefield, BYTEFIELD),
            ("bytefield", BYTEFIELD, Format::Bytefield, BYTEFIELD),
            ("edn", BYTEFIELD, Format::Bytefield, BYTEFIELD),
            (
                "md",
                include_str!("../../../docs/examples/diagrams/bytefield-user.md"),
                Format::Bytefield,
                BYTEFIELD,
            ),
            ("", GOAT, Format::Goat, GOAT),
            ("goat", GOAT, Format::Goat, GOAT),
            (
                "md",
                include_str!("../../../docs/examples/diagrams/goat-user.md"),
                Format::Goat,
                GOAT,
            ),
            ("", SCHEMA, Format::Dbml, SCHEMA),
            ("dbml", SCHEMA, Format::Dbml, SCHEMA),
            (
                "",
                include_str!("../../../docs/examples/diagrams/dbml-user.md"),
                Format::Dbml,
                SCHEMA,
            ),
            (
                "md",
                include_str!("../../../docs/examples/diagrams/dbml-user.md"),
                Format::Dbml,
                SCHEMA,
            ),
            ("", HARNESS, Format::Wireviz, HARNESS),
            ("wireviz", HARNESS, Format::Wireviz, HARNESS),
            ("wire.yaml", HARNESS, Format::Wireviz, HARNESS),
            ("yaml", HARNESS, Format::Wireviz, HARNESS),
            (
                "md",
                include_str!("../../../docs/examples/diagrams/harness-user.md"),
                Format::Wireviz,
                HARNESS,
            ),
            (
                "",
                "flowchart LR\nA-->B",
                Format::Mermaid,
                "flowchart LR\nA-->B",
            ),
            (
                "",
                "digraph { a -> b }",
                Format::Graphviz,
                "digraph { a -> b }",
            ),
            (
                "",
                "box \"Read\"; arrow; circle",
                Format::Pikchr,
                "box \"Read\"; arrow; circle",
            ),
            ("", "|box| \"Source\"", Format::Lini, "|box| \"Source\""),
            (
                "",
                "direction: right\na -> b",
                Format::D2,
                "direction: right\na -> b",
            ),
            (
                "",
                "+----+\n|Hi! |\n+----+",
                Format::Svgbob,
                "+----+\n|Hi! |\n+----+",
            ),
            (
                "",
                "<definitions xmlns='http://www.omg.org/spec/BPMN/20100524/MODEL'/>",
                Format::Bpmn,
                "<definitions xmlns='http://www.omg.org/spec/BPMN/20100524/MODEL'/>",
            ),
            (
                "",
                "```mermaid\nflowchart LR\nA-->B\n```",
                Format::Mermaid,
                "flowchart LR\nA-->B\n",
            ),
            (
                "",
                "box \"file.example\"; arrow; circle",
                Format::Pikchr,
                "box \"file.example\"; arrow; circle",
            ),
            (
                "md",
                "```wavedrom\n{signal:[{wave:'01'}]}\n```",
                Format::Wavedrom,
                "{signal:[{wave:'01'}]}\n",
            ),
            (
                "json5",
                "{signal:[{name:'clk',wave:'p...'}]}",
                Format::Wavedrom,
                "{signal:[{name:'clk',wave:'p...'}]}",
            ),
            (
                "wavejson",
                "{signal:[{wave:'01'}]}",
                Format::Wavedrom,
                "{signal:[{wave:'01'}]}",
            ),
            (
                "",
                "{signal:[{name:'clk',wave:'p...'}]}",
                Format::Wavedrom,
                "{signal:[{name:'clk',wave:'p...'}]}",
            ),
            (
                "excalidraw",
                r#"{"type":"excalidraw","version":2,"elements":[]}"#,
                Format::Excalidraw,
                r#"{"type":"excalidraw","version":2,"elements":[]}"#,
            ),
            (
                "json",
                r#"{"type":"excalidraw","version":2,"elements":[]}"#,
                Format::Excalidraw,
                r#"{"type":"excalidraw","version":2,"elements":[]}"#,
            ),
            (
                "",
                r#"{"type":"excalidraw","version":2,"elements":[]}"#,
                Format::Excalidraw,
                r#"{"type":"excalidraw","version":2,"elements":[]}"#,
            ),
            (
                "md",
                concat!(
                    "```excalidraw\n",
                    r#"{"type":"excalidraw","version":2,"elements":[]}"#,
                    "\n```"
                ),
                Format::Excalidraw,
                concat!(r#"{"type":"excalidraw","version":2,"elements":[]}"#, "\n"),
            ),
            ("md", "```d2\na -> b\n```", Format::D2, "a -> b\n"),
            ("d2", "a -> b\n", Format::D2, "a -> b\n"),
            (
                "md",
                "```bpmn\n<definitions/>\n```",
                Format::Bpmn,
                "<definitions/>\n",
            ),
            ("bpmn", "<definitions/>", Format::Bpmn, "<definitions/>"),
            (
                "xml",
                "<definitions xmlns='http://www.omg.org/spec/BPMN/20100524/MODEL'/>",
                Format::Bpmn,
                "<definitions xmlns='http://www.omg.org/spec/BPMN/20100524/MODEL'/>",
            ),
            ("md", "$x$", Format::MathInline, "x"),
            ("md", "$$x$$", Format::Math, "x"),
            ("md", "```pikchr\nbox\n```", Format::Pikchr, "box\n"),
            ("pikchr", "box\n", Format::Pikchr, "box\n"),
            (
                "md",
                "```mermaid\nflowchart LR\nA-->B\n```",
                Format::Mermaid,
                "flowchart LR\nA-->B\n",
            ),
            (
                "mmd",
                "flowchart LR\nA-->B\n",
                Format::Mermaid,
                "flowchart LR\nA-->B\n",
            ),
            (
                "mermaid",
                "flowchart LR\nA-->B\n",
                Format::Mermaid,
                "flowchart LR\nA-->B\n",
            ),
            ("mmd", "# Doc\n```pikchr\nbox\n```", Format::Pikchr, "box\n"),
            (
                "md",
                "```graphviz\ndigraph { a -> b }\n```",
                Format::Graphviz,
                "digraph { a -> b }\n",
            ),
            (
                "gv",
                "digraph { a -> b }\n",
                Format::Graphviz,
                "digraph { a -> b }\n",
            ),
            (
                "dot",
                "digraph { a -> b }\n",
                Format::Graphviz,
                "digraph { a -> b }\n",
            ),
            (
                "graphviz",
                "digraph { a -> b }\n",
                Format::Graphviz,
                "digraph { a -> b }\n",
            ),
            (
                "md",
                "```lini\n|box| \"Source\"\n```",
                Format::Lini,
                "|box| \"Source\"\n",
            ),
            (
                "lini",
                "|box| \"Source\"\n",
                Format::Lini,
                "|box| \"Source\"\n",
            ),
        ] {
            let path = directory.path().join(format!("drawing.{extension}"));
            if !extension.is_empty() {
                std::fs::write(&path, content).unwrap();
            }
            let renderer = crate::ScreenRenderer::fallback(Default::default());
            let math = matches!(format, Format::Math | Format::MathInline);
            let color = renderer.color_from_hex(&renderer.palette.colors.text_muted);
            let foreground = math.then(|| {
                [color.red(), color.green(), color.blue()]
                    .map(|value| (value * 255.0).round() as u8)
            });
            let image = image::RgbaImage::from_pixel(32, 16, image::Rgba([255, 0, 0, 255]));
            renderer
                .diagram_previews
                .lock()
                .unwrap()
                .0
                .push_back(Cached {
                    format,
                    foreground,
                    source: source.into(),
                    result: Ok(std::sync::Arc::new(Thumbnail {
                        image: little_clip_core::ImageThumbnail::from_rgba(image),
                        warnings: Vec::new(),
                        math: math.then_some(MathLayout {
                            width_em: 4.0,
                            height_em: 1.0,
                            baseline_em: 0.8,
                        }),
                    })),
                    prepared: std::time::Instant::now(),
                });
            let mut item = ClipItem::from_text(content);
            if !extension.is_empty() {
                item.payload = ClipPayload::FileBatch(vec![path]);
            }
            let mut slots = SlotManager::new();
            slots.push_left(item);
            let frame = renderer.render_pixmap(&slots).unwrap();
            let red = frame
                .pixels()
                .iter()
                .filter(|pixel| pixel.red() > 240 && pixel.green() < 10 && pixel.blue() < 10)
                .count();
            assert!(
                red > 100,
                "{extension} must paint the prepared diagram, not source code"
            );
        }
    }
}

struct Cached {
    format: Format,
    foreground: Option<[u8; 3]>,
    source: String,
    result: Result<std::sync::Arc<Thumbnail>, String>,
    prepared: std::time::Instant,
}

impl Cached {
    fn fresh(&self) -> bool {
        let ttl = if self.result.is_err() {
            Some(Duration::from_secs(10))
        } else if self.format == Format::Mermaid {
            Some(Duration::from_secs(60))
        } else {
            None
        };
        ttl.is_none_or(|ttl| self.prepared.elapsed() < ttl)
    }
}

#[derive(Debug)]
pub(crate) struct Thumbnail {
    pub math: Option<MathLayout>,
    pub image: little_clip_core::ImageThumbnail,
    pub warnings: Vec<String>,
}

#[derive(Default)]
pub(crate) struct Cache(std::collections::VecDeque<Cached>);
impl Cache {
    pub(crate) fn thumbnail(
        &mut self,
        format: Format,
        source: &str,
    ) -> Result<std::sync::Arc<Thumbnail>, String> {
        self.thumbnail_colored(format, source, None)
    }

    pub(crate) fn thumbnail_colored(
        &mut self,
        format: Format,
        source: &str,
        foreground: Option<[u8; 3]>,
    ) -> Result<std::sync::Arc<Thumbnail>, String> {
        if let Some(index) = self.0.iter().position(|entry| {
            entry.foreground == foreground
                && entry.format == format
                && entry.source == source
                && entry.fresh()
        }) {
            let entry = self.0.remove(index).ok_or("Diagram cache changed")?;
            let result = entry.result.clone();
            self.0.push_back(entry);
            return result;
        }
        validate_source(format, source)?;
        self.0.retain(|entry| {
            entry.format != format || entry.source != source || entry.foreground != foreground
        });
        let result = render_request(format, source, foreground, &AtomicBool::new(false)).and_then(
            |rendered| {
                little_clip_core::ImageThumbnail::generate(&rendered.png, WIDTH, HEIGHT)
                    .map(|image| {
                        std::sync::Arc::new(Thumbnail {
                            image,
                            warnings: rendered.warnings,
                            math: rendered.math,
                        })
                    })
                    .ok_or_else(|| "Invalid diagram raster".into())
            },
        );
        // Many small inline formulas share this cache with large diagrams.
        // Bound both entry count and retained pixels instead of evicting every
        // formula in a dense visible row on each screen refresh.
        let incoming = result
            .as_ref()
            .map_or(0, |preview| preview.image.premultiplied_rgba.len());
        while self.0.len() >= 32
            || self
                .0
                .iter()
                .map(|entry| {
                    entry
                        .result
                        .as_ref()
                        .map_or(0, |preview| preview.image.premultiplied_rgba.len())
                })
                .sum::<usize>()
                + incoming
                > 48 * 1024 * 1024
        {
            if self.0.pop_front().is_none() {
                break;
            }
        }
        self.0.push_back(Cached {
            format,
            foreground,
            source: source.to_owned(),
            result: result.clone(),
            prepared: std::time::Instant::now(),
        });
        result
    }
}
