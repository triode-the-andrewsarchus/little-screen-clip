//! D2's native compiler/layout and resolved scene, without CLI resource loaders.
use super::{HEIGHT, Rendered, WIDTH};
use d2_rs_scenebuild as scene;
use image::ImageEncoder;
mod badges;
mod boards;
mod compatibility;
mod geometry;
mod icons;
mod selectors;
mod strokes;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

pub(super) fn render(source: &str) -> Result<Rendered, String> {
    let (drawing, layout_notice, hints) = compatibility::drawing(source)?;
    let mut result = boards::render(&drawing, &hints)?;
    result.warnings.extend(layout_notice);
    result.warnings = super::bounded_warnings(result.warnings);
    result.validate(little_clip_core::diagram::Format::D2)?;
    Ok(result)
}

fn render_board(
    drawing: &str,
    target: Option<&str>,
    index: usize,
    hints: &compatibility::Hints,
    frame_size: (u32, u32),
) -> Result<Rendered, String> {
    let grid_tracks: &[Option<u16>] = if target.is_none() {
        &hints.grid_tracks
    } else {
        &[]
    };
    let layout_options = serde_json::json!({
        "max_concurrency": 1,
        "seeds": [1],
        "sql_row_ports": true,
        "nested_direction": true,
        "preview_grid_tracks": grid_tracks,
        "preview_fractional_strokes": true,
        "target": target,
    });
    let (graph, mut layout, labels, styles, config) =
        d2_rs_wasm::source_layout_native(drawing, &layout_options.to_string())?;
    let notices = geometry::arrange(&graph, &mut layout, hints);
    let config = config.unwrap_or_default();
    if config.isometric == Some(true) {
        return Err("Turn off isometric layout to preview this D2 diagram.".into());
    }
    let sketch = config.sketch.unwrap_or(false);
    let options = d2_rs_render::RenderOptions {
        pad: config
            .pad
            .map_or(super::d2_source::DEFAULT_PAD, |v| v as f64),
        theme_id: config.theme_id,
        theme_overrides: config.theme_overrides,
        center: config.center.unwrap_or(false),
        salt: (index > 0).then(|| format!("d2-board-{index}")),
        ..Default::default()
    };
    let widths = strokes::widths(&graph);
    let mut svg = String::from_utf8(d2_rs_render::render_d2svg(
        &graph, &layout, &labels, &styles, &options, sketch,
    )?)
    .map_err(|error| error.to_string())?;
    strokes::paint_svg(&mut svg, &widths)?;
    let target =
        d2_rs_render::target_diagram_json(&graph, &layout, &labels, &styles, &options, sketch)?;
    let target: d2_rs_target::Diagram =
        serde_json::from_slice(&target).map_err(|error| error.to_string())?;
    if hints.tinted_numbers {
        badges::paint_svg(&mut svg, &target)?;
    }
    // Reuse SVG structural/dimension budgets and its disabled image resolvers.
    // PNG is painted from D2's native scene: its Markdown/TeX labels cannot be
    // faithfully rasterized by treating SVG foreignObject as ordinary SVG text.
    let (_, images) = super::parse_svg(
        &svg,
        super::default_fonts(),
        "Noto Sans CJK JP",
        super::ImagePolicy::Block,
    )?;
    let mut warnings = preview_warnings(&layout.report.warnings, !images.is_empty());
    warnings.extend(notices);
    let preview_styles = scene::PreviewStyles {
        connection_stroke_widths: widths,
        tinted_sequence_numbers: hints.tinted_numbers,
    };
    let (png, width, height) = rasterize(&target, &options, sketch, frame_size, &preview_styles)?;
    let result = Rendered {
        svg,
        png,
        width,
        height,
        warnings: super::bounded_warnings(warnings),
        math: None,
        drawing: None,
        chart_frame: None,
    };
    result.validate(little_clip_core::diagram::Format::D2)?;
    Ok(result)
}

fn rasterize(
    target: &d2_rs_target::Diagram,
    options: &d2_rs_render::RenderOptions,
    sketch: bool,
    frame_size: (u32, u32),
    preview_styles: &scene::PreviewStyles,
) -> Result<(Vec<u8>, u32, u32), String> {
    let document = scene::build_preview(
        target,
        &scene_options(target, options, sketch)?,
        preview_styles,
    )
    .map_err(|error| error.to_string())?;
    let frame = d2_rs_raster::render(
        &document,
        &frame_options(document.logical_width, document.logical_height, frame_size)?,
    )
    .map_err(|error| error.to_string())?;
    let (width, height) = (frame.width() as u32, frame.height() as u32);
    if frame.stride != width as usize * 4 || frame.pix.len() != width as usize * height as usize * 4
    {
        return Err("Invalid D2 raster stride".into());
    }
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&frame.pix, width, height, image::ExtendedColorType::Rgba8)
        .map_err(|error| error.to_string())?;
    Ok((png, width, height))
}

fn preview_warnings(warnings: &[String], has_images: bool) -> Vec<String> {
    let image_note = "Linked images use registered offline copies or bundled symbols. Other links use placeholders. No external links are opened.";
    let layout = warnings
        .iter()
        .filter_map(|warning| match warning.as_str() {
            // The sequence adapter reports its name even on a clean render.
            "Sequence layout uses the in-process d2sequence adapter." => None,
            text if text.starts_with("ELK source Random provider") => Some(
                "With a zero seed, the ELK random layout can move shapes between previews.".into(),
            ),
            text if text.starts_with("ELK source") || text.ends_with("parity is pending.") => {
                Some("This D2 layout may differ from the reference renderer.".into())
            }
            _ => Some(warning.clone()),
        });
    has_images
        .then(|| image_note.into())
        .into_iter()
        .chain(layout)
        .collect()
}

// The native scene includes Latin text and emoji. When a label is still
// missing glyphs, let it try the same bundled face as the SVG viewer. D2
// reuses returned faces across label styles, so retain at most one copy.
#[derive(Debug, Default)]
struct LabelFallback(AtomicBool);

impl scene::FallbackResolver for LabelFallback {
    fn resolve_fallbacks(
        &self,
        _: &scene::FallbackRequest,
    ) -> Result<Vec<scene::FallbackFont>, String> {
        if self.0.swap(true, Ordering::Relaxed) {
            return Ok(Vec::new());
        }
        Ok(vec![scene::FallbackFont {
            name: "NotoSansCJK-JP-Regular.ttf".into(),
            mime_type: "font/ttf".into(),
            data: Arc::from(little_clip_core::font_assets::CJK_FONT_BYTES),
            face_index: 0,
        }])
    }
}

fn scene_options(
    target: &d2_rs_target::Diagram,
    options: &d2_rs_render::RenderOptions,
    sketch: bool,
) -> Result<scene::Options, String> {
    let fonts = scene::BundledFallbackResolver::new(
        Some(Arc::new(LabelFallback::default())),
        scene::BundledFallbackLimits {
            max_requested_runes: 64 * 1024,
            max_bundled_bytes: 8 * 1024 * 1024,
            max_resolved_bytes: 8 * 1024 * 1024
                + little_clip_core::font_assets::CJK_FONT_BYTES.len() as i64,
        },
    )?;
    let overrides: std::collections::BTreeMap<_, _> = options
        .theme_overrides
        .iter()
        .map(|(key, value)| (key.to_ascii_lowercase(), value))
        .collect();
    let theme_overrides =
        serde_json::from_value(serde_json::to_value(overrides).map_err(|error| error.to_string())?)
            .map_err(|error| error.to_string())?;
    Ok(scene::Options {
        pad: Some(options.pad as i64),
        theme_id: options.theme_id,
        theme_overrides: Some(theme_overrides),
        sketch,
        max_nodes: 16_384,
        max_path_commands: 256 * 1024,
        link_budget: scene::LinkBudget {
            max_regions: 1024,
            max_string_bytes: 256 * 1024,
        },
        sketch_budget: scene::SketchBudget {
            max_operation_sets: 16_384,
            max_operations: 256 * 1024,
            max_path_commands: 256 * 1024,
        },
        assets: Some(scene::AssetOptions {
            resolver_impl: Some(Arc::new(icons::PreviewImages::new(target))),
            // Native TeX labels also pass through this SVG importer. Supplying
            // finite limits admits generated vector labels without granting
            // the resolver access to any external image bytes.
            svg_import_limits: scene::SvgImportLimits {
                max_bytes: super::MAX_SVG as i64,
                max_depth: 64,
                max_elements: 16_384,
                max_attributes: 64 * 1024,
                max_attribute_bytes: 2 * 1024 * 1024,
                max_path_commands: 256 * 1024,
                max_transform_functions: 16_384,
                max_use_depth: 32,
                max_resources: 8192,
            },
            svg_import_budget: scene::SvgImportBudget {
                max_source_bytes: 4 * 1024 * 1024,
                max_elements: 32 * 1024,
                max_attributes: 128 * 1024,
                max_attribute_bytes: 4 * 1024 * 1024,
                max_path_commands: 256 * 1024,
                max_transform_functions: 32 * 1024,
                max_declared_resources: 16_384,
                max_expanded_use_instances: 16_384,
            },
            ..Default::default()
        }),
        fonts: Some(scene::FontFallbackOptions {
            resolver_impl: Some(Arc::new(fonts)),
            max_assets: 32,
            max_bytes: 32 * 1024 * 1024,
            max_runes_per_text: 64 * 1024,
            max_total_runes: 256 * 1024,
            max_coverage_checks: 1024 * 1024,
            max_font_faces_per_text: 16,
            max_shaping_runs: 16_384,
            max_shaped_glyphs: 256 * 1024,
            ..Default::default()
        }),
        ..Default::default()
    })
}

fn frame_options(
    width: f64,
    height: f64,
    (max_width, max_height): (u32, u32),
) -> Result<d2_rs_raster::FrameOptions, String> {
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return Err("D2 scene has invalid dimensions".into());
    }
    Ok(d2_rs_raster::FrameOptions {
        scale: ((max_width - 1) as f64 / width)
            .min((max_height - 1) as f64 / height)
            .min(2.0),
        time: 0,
        background: Some(d2_rs_raster::Nrgba::new(255, 255, 255, 255)),
        max_width: max_width as i64,
        max_height: max_height as i64,
        max_pixels: (max_width * max_height) as i64,
        max_nodes: 16_384,
        max_depth: 64,
        max_path_commands: 256 * 1024,
        max_text_runes_per_run: 64 * 1024,
        max_font_faces_per_text: 16,
        max_text_coverage_checks: 1024 * 1024,
        max_text_shaping_runs: 16_384,
        max_animation_tracks: 16_384,
        max_animation_keyframes: 64 * 1024,
        max_assets: 64,
        max_asset_bytes: 64 * 1024 * 1024,
        max_decoded_asset_bytes: 64 * 1024 * 1024,
        max_import_depth: 64,
        max_offscreen_bytes: 128 * 1024 * 1024,
        max_even_odd_clip_work: 64 * 1024 * 1024,
        max_scanline_work: 512 * 1024 * 1024,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn japanese_labels_produce_distinct_glyphs_in_the_native_preview() {
        let first = render("a: あ").unwrap();
        let second = render("a: い").unwrap();
        assert!(
            first.png != second.png,
            "both labels rendered the missing-glyph box"
        );
    }

    #[test]
    fn d2_renders_native_engines_shapes_markdown_math_and_sketch() {
        for source in [
            "direction: right\na -> b: hello",
            "vars: { d2-config: { layout-engine: elk } }\na -> b",
            "vars: { d2-config: { layout-engine: tala } }\na -> b",
            "a: {shape: sql_table; id: int {constraint: primary_key}; name: varchar}\nb: {shape: class; +field: string; method(): bool}\na -> b",
            "x: { shape: text; label: |md\n# Heading\n**Bold** label\n|\n}",
            "equation: |latex x^2 + y^2 = z^2 |",
            "vars: { d2-config: { sketch: true } }\na -> b",
            "shape: sequence_diagram\na -> b: request\nb -> a: response",
            "container: { grid-columns: 2; a; b; c; d }",
            "vars: { d2-config: {theme-id: 300; theme-overrides: {B1: \"#a12929\"}} }\na -> b",
        ] {
            let rendered = render(source).unwrap_or_else(|error| panic!("{source}: {error}"));
            let image = image::load_from_memory(&rendered.png).unwrap().to_rgba8();
            assert!(
                image
                    .pixels()
                    .any(|pixel| pixel[0] < 180 && pixel[1] < 180 && pixel[2] < 180),
                "{source}"
            );
        }
    }

    #[test]
    fn compatibility_limits_remain_visible_without_implementation_status_messages() {
        let sequence = render("shape: sequence_diagram\na -> b: request").unwrap();
        assert!(
            !sequence
                .warnings
                .iter()
                .any(|warning| warning.contains("in-process"))
        );
        for source in [
            "a -> b",
            "vars: { d2-config: { layout-engine: elk } }\na -> b",
        ] {
            let layout = render(source).unwrap();
            assert!(layout.warnings.iter().any(|w| w.contains("may differ")));
            assert!(!layout.warnings.iter().any(|w| w.contains("qualification")));
        }
    }

    #[test]
    fn d2_board_sheets_include_inherited_steps_and_named_layers() {
        let source = concat!(
            "A: Root label\n",
            "layers: {detail: {X -> Y: Layer connection}}\n",
            "steps: {one: {A -> B: First}; two: {B -> C: Second}}\n",
        );
        let sheet = render(source).unwrap();
        let svg = roxmltree::Document::parse(&sheet.svg).unwrap();
        assert_eq!(svg.root_element().attribute("data-d2-boards"), Some("true"));
        for name in [
            "Root label",
            "Layer connection",
            "layers.detail",
            "steps.one",
            "steps.two",
            "First",
            "Second",
        ] {
            assert!(sheet.svg.contains(name), "{name}");
        }
        assert_eq!(sheet.svg.matches(">First</text>").count(), 2);
        let pix = image::load_from_memory(&sheet.png).unwrap();
        assert_eq!((pix.width(), pix.height()), (WIDTH, HEIGHT));
    }

    #[test]
    fn fractional_connection_width_survives_in_vector_and_native_pixels() {
        let source = "a -> b: Work\n(* -> *)[*].style.stroke-width: 2.5";
        let fractional = render(source).unwrap();
        let rounded = render(&source.replace("2.5", "3")).unwrap();
        assert!(fractional.svg.contains("stroke-width:2.5;"));
        assert_eq!(
            (fractional.width, fractional.height),
            (rounded.width, rounded.height)
        );
        assert_ne!(fractional.png, rounded.png);
    }

    #[test]
    fn tinted_sequence_messages_keep_number_backgrounds_and_captions() {
        let source =
            "layout: sequence {numbered: tinted}\nA -> B: Request\nB -> B: Check\nB -> A: Reply";
        let result = render(source).unwrap();
        let document = roxmltree::Document::parse(&result.svg).unwrap();
        assert_eq!(
            document
                .descendants()
                .filter(|n| n.attribute("class") == Some("clip-d2-sequence-number"))
                .count(),
            3
        );
        for text in ["Request", "Check", "Reply"] {
            assert!(result.svg.contains(text));
        }
    }

    #[test]
    fn compound_graph_keeps_each_containers_flow_axis() {
        let source = concat!(
            "direction: right\n",
            "ingest: Import {direction: down; start: Open; parse: Parse; start -> parse}\n",
            "publish: Output {direction: right; send: Send; audit: Audit; send -> audit}\n",
            "ingest.parse -> publish.send\n",
        );
        let result = render(source).unwrap();
        let doc = roxmltree::Document::parse(&result.svg).unwrap();
        let coordinate = |label: &str, axis: &str| {
            doc.descendants()
                .find(|node| node.has_tag_name("text") && node.text() == Some(label))
                .and_then(|node| node.attribute(axis))
                .unwrap()
                .parse::<f64>()
                .unwrap()
        };
        assert!(coordinate("Parse", "y") - coordinate("Open", "y") > 40.0);
        assert!(coordinate("Audit", "x") - coordinate("Send", "x") > 40.0);
    }

    #[test]
    fn d2_errors_preserve_diagnostics_and_imports_have_no_filesystem_capability() {
        for source in [
            "a: {",
            "...@/etc/passwd",
            "a: @missing.d2",
            "vars: { d2-config: { isometric: true } }\na",
        ] {
            assert!(render(source).is_err(), "{source}");
        }
    }

    #[test]
    fn valid_local_imports_are_denied_and_large_diagrams_fit_the_raster_budget() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("ordinary.d2");
        std::fs::write(&path, "a -> b: readable local fixture").unwrap();
        let error = render(&format!("...@{}", path.display()))
            .map(|_| ())
            .expect_err("a valid local import must still be denied");
        assert!(
            error.to_ascii_lowercase().contains("import") || error.contains("opener"),
            "{error}"
        );
        let rendered = render("a: {width: 5000; height: 600}\na -> b").unwrap();
        assert!(rendered.width <= WIDTH && rendered.height <= HEIGHT);
        assert!(rendered.width > 1000);
    }

    #[test]
    fn d2_catalog_icons_render_locally_and_keep_the_link_policy_visible() {
        let source =
            "db: {shape: image; icon: https://icons.terrastruct.com/essentials/117-database.svg}";
        let rendered = render(source).unwrap();
        assert!(
            rendered
                .warnings
                .iter()
                .any(|note| note.contains("bundled symbols"))
        );
        let pixels = image::load_from_memory(&rendered.png).unwrap().to_rgba8();
        assert!(
            pixels
                .pixels()
                .filter(|p| p.0 == [53, 91, 131, 255])
                .count()
                > 100
        );
    }

    #[test]
    fn d2_image_requests_are_inert_and_reported() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("private.png");
        image::RgbaImage::from_pixel(8, 8, image::Rgba([255, 0, 0, 255]))
            .save(&path)
            .unwrap();
        for source in [
            format!("a: {{shape: image; icon: {}}}", path.display()),
            "a: {shape: image; icon: https://example.invalid/secret.png}".into(),
        ] {
            let rendered = render(&source).unwrap();
            let image = image::load_from_memory(&rendered.png).unwrap().to_rgba8();
            assert!(
                !image.pixels().any(|p| p[0] > 240 && p[1] < 10 && p[2] < 10),
                "private red image must not enter the preview"
            );
            assert!(
                rendered
                    .warnings
                    .iter()
                    .any(|warning| warning.contains("images"))
            );
        }
    }
}
