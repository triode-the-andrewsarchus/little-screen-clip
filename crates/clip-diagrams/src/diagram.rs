//! Native diagram engines and the worker entry point used by desktop applications.
use clip_diagram_protocol::*;
// Native engines may produce more data than the preview protocol can retain.
const MAX_INTERMEDIATE_SVG: usize = 4 * MAX_SVG;
use little_clip_core::diagram::{Format, MAX_DRAWING_SOURCE_BYTES as MAX_DRAWING_SOURCE};
use std::{
    io::{Read, Write},
    sync::{Arc, atomic::Ordering},
};
mod bpmn;
mod bytefield;
mod d2;
pub mod d2_source;
mod dbml;
pub use dbml::source as dbml_source;
mod ditaa;
mod erd;
mod excalidraw;
pub use excalidraw::{
    measure_text as measure_drawing_text, measure_text_runs as measure_drawing_runs,
};
pub mod figure;
mod fonts;
mod goat;
mod graphviz;
/// Resolve DOT colors with the same palette and color spaces as the native worker.
pub use graphviz_pure_core::color::resolve_color as graphviz_color;
/// The renderer's DOT tokens for bounded, layout-free source indexing.
pub use graphviz_pure_parser::lexer as graphviz_source;
mod companion;
mod icons;
mod images;
mod large;
mod pinned_images;
pub mod retained;
mod umlet;
use images::Policy as ImagePolicy;
mod blockdiag;
mod drawio;
pub use document_svg_drawio::source as drawio_source;
pub use drawio::cell_artwork as drawio_cell_artwork;
pub mod lini;
mod math;
mod mermaid;
pub use mermaid::source as mermaid_source;
mod nomnoml;
pub mod pikchr;
mod plantuml;
mod python;
mod script;
mod structurizr;
pub mod structurizr_source;
mod symbolator;
pub mod tikz;
mod vega;
mod wavedrom;
mod wireviz;
/// Dispatches a compiled diagram helper before application/runtime initialization.
///
/// Unrelated arguments return `false`. The helper reads bounded JSON on stdin,
/// writes its result on stdout and exits; it never opens source/output filenames.
/// `--diagram-licenses` prints the bundled renderer notices instead.
pub fn run_worker_cli() -> bool {
    let argument = std::env::args_os().nth(1);
    if argument.as_deref() == Some(std::ffi::OsStr::new("--diagram-licenses")) {
        for notice in [
            include_str!("../../little-clip-render/third_party/diagram-notices.md"),
            include_str!("../../little-clip-render/third_party/bpmnkit-MIT.txt"),
            include_str!("../../little-clip-render/third_party/wavedrom-notices.md"),
            include_str!("../../little-clip-render/third_party/excalidraw-notices.md"),
            include_str!("../../little-clip-render/third_party/excalidraw-rs-LICENSE.txt"),
            include_str!(
                "../../little-clip-render/third_party/excalidraw-render-LICENSE-BUNDLE.txt"
            ),
            include_str!(
                "../../little-clip-render/third_party/excalidraw-document-LICENSE-MIT.txt"
            ),
            include_str!(
                "../../little-clip-render/third_party/excalidraw-document-LICENSE-APACHE.txt"
            ),
            include_str!("../../../vendor/wavedrom/LICENSE"),
            include_str!("../../../vendor/nomnoml/LICENSE"),
            include_str!("../../../vendor/goat/LICENSE"),
            include_str!("../../little-clip-render/third_party/bytefield-notices.md"),
            include_str!("../../little-clip-render/third_party/erd-notices.md"),
            include_str!("../../little-clip-render/third_party/plantuml-notices.md"),
            include_str!("../../little-clip-render/third_party/drawio-notices.md"),
            include_str!("../../little-clip-render/third_party/structurizr-notices.md"),
            include_str!("../../little-clip-render/third_party/vega-notices.md"),
            include_str!("../../../vendor/vega-datasets/README.md"),
            include_str!("../../../vendor/vega-datasets/licenses/us-atlas-LICENSE"),
            include_str!("../../../vendor/vega-datasets/licenses/world-atlas-LICENSE"),
            include_str!("../../../vendor/vega-datasets/licenses/d3-LICENSE"),
            include_str!("../../../vendor/vega-datasets/licenses/r-COPYING"),
            include_str!("../../../vendor/vega-datasets/licenses/r-volcano.R"),
            include_str!("../../../vendor/tikra/LICENSE-MIT"),
            include_str!(
                "../../../vendor/tikra/third_party/mathra-fonts-GUST-FONT-LICENSE-LatinModernMath.txt"
            ),
            include_str!("../../../vendor/tikra/third_party/mathra-fonts-README.md"),
            include_str!("../../little-clip-render/third_party/mathra-lppl-1.3c.txt"),
            include_str!("../../../vendor/tikra/ADAPTATIONS.md"),
            include_str!("../../../vendor/symbolator/upstream/LICENSE"),
            include_str!("../../../vendor/symbolator/ADAPTATIONS.md"),
            include_str!("diagram/blockdiag/parser-MIT.txt"),
            include_str!("../../../vendor/blockdiag-family/blockdiag/LICENSE"),
            include_str!("../../../vendor/blockdiag-family/seqdiag/LICENSE"),
            include_str!("../../../vendor/blockdiag-family/actdiag/LICENSE"),
            include_str!("../../../vendor/blockdiag-family/nwdiag/LICENSE"),
            include_str!("../../../vendor/blockdiag-family/funcparserlib/LICENSE"),
            include_str!("../../../vendor/blockdiag-family/webcolors/LICENSE"),
            include_str!("../../../vendor/ditaa/licenses/GPL-3.0.txt"),
            include_str!("../../../vendor/ditaa/upstream/LICENSE"),
            include_str!("../../../vendor/umlet/upstream/LICENCE.txt"),
            include_str!("../../../vendor/umlet/jlibeps-pristine/license.txt"),
            include_str!("../../../vendor/ditaa/ADAPTATIONS.md"),
            include_str!("../../../vendor/umlet/ADAPTATIONS.md"),
            include_str!("../../../vendor/structurizr-rs/LICENSE-MIT"),
            include_str!("../../../vendor/document-svg-drawio/LICENSE-MIT"),
            include_str!("../../../vendor/document-svg-drawio/LICENSE-APACHE"),
            include_str!("../../../vendor/document-svg-drawio/THIRD_PARTY_NOTICES.md"),
            include_str!("../../../vendor/document-svg-drawio/src/drawio/stencils/LICENSE"),
            include_str!("../../../vendor/plantuml-core/LICENSE"),
            include_str!("../../../vendor/plantuml-core/stdlib/c4/LICENSE"),
            include_str!("../../../vendor/plantuml-core/stdlib/archimate/LICENSE"),
            include_str!("../../../vendor/plantuml-core/stdlib/office/LICENSE"),
            include_str!("../../../vendor/erd-reference/UNLICENSE"),
            include_str!("../../../vendor/bytefield-svg/LICENSE"),
            include_str!("../../../vendor/bytefield-svg/licenses/sci-LICENSE"),
            include_str!("../../../vendor/bytefield-svg/licenses/clojurescript-LICENSE"),
            include_str!("../../../vendor/bytefield-svg/licenses/tools.reader-LICENSE"),
            include_str!("../../../vendor/bytefield-svg/licenses/closure-LICENSE"),
            include_str!("../../../vendor/tdewolff-parse/LICENSE.md"),
            include_str!("../../little-clip-render/third_party/go-runtime-LICENSE.txt"),
            include_str!("../../little-clip-render/third_party/dbml-rs-MIT.txt"),
            include_str!("../../little-clip-render/third_party/dbml-rs-APACHE.txt"),
            include_str!("../../../vendor/graphre/LICENSE"),
            include_str!("../../little-clip-render/third_party/wavedrom-components-MIT.txt"),
            include_str!("../../little-clip-render/third_party/wavedrom-tspan-LICENSE"),
            include_str!("../../little-clip-render/third_party/wavedrom-logidrom-LICENSE.md"),
            include_str!("../../little-clip-render/third_party/rquickjs-MIT.txt"),
            include_str!("../../little-clip-render/third_party/quickjs-MIT.txt"),
            include_str!("../../little-clip-render/third_party/json-five-MIT.txt"),
            include_str!("../../little-clip-render/third_party/json5-MIT.txt"),
            include_str!("../../little-clip-render/third_party/merman-MIT.txt"),
            include_str!("../../../vendor/mermaid-icons/README.md"),
            include_str!("../../../vendor/mermaid-icons/material-icon-theme-LICENSE"),
            include_str!("../../../vendor/mermaid-icons/font-awesome-LICENSE.txt"),
            include_str!("../../little-clip-render/third_party/lini-MIT.txt"),
            include_str!("../../little-clip-render/third_party/lini-google-sans-OFL.txt"),
            include_str!("../../little-clip-render/third_party/lini-google-sans-code-OFL.txt"),
            include_str!("../../little-clip-render/third_party/lini-phosphor-MIT.txt"),
            include_str!("../../little-clip-render/third_party/d2-notices.txt"),
            include_str!("../../little-clip-render/third_party/d2-upstream-notices.md"),
            include_str!("../../little-clip-render/third_party/d2-mathjax-NOTICE.txt"),
            include_str!("../../little-clip-render/third_party/mathra-MIT.txt"),
            include_str!("../../little-clip-render/third_party/mathra-stix-OFL.txt"),
            include_str!("../../little-clip-render/third_party/EPL-2.0.txt"),
            include_str!("../../little-clip-render/third_party/graphviz-NOTICE.txt"),
            include_str!("../../little-clip-render/third_party/graphviz-core-math-MIT.txt"),
            include_str!("../../little-clip-render/third_party/graphviz-expat-MIT.txt"),
            include_str!("../../little-clip-render/assets/fonts/graphviz/OFL-Tinos.txt"),
            include_str!("../../little-clip-render/assets/fonts/graphviz/OFL-Arimo.txt"),
            include_str!("../../little-clip-render/assets/fonts/graphviz/OFL-Cousine.txt"),
            include_str!("../../little-clip-render/assets/fonts/NotoSansCJK-OFL.txt"),
            include_str!("../../little-clip-render/assets/fonts/NotoEmoji-OFL.txt"),
            include_str!("../../little-clip-render/assets/fonts/NotoSans-symbols-OFL.txt"),
        ] {
            println!("{notice}");
        }
        return true;
    }
    if argument.as_deref() != Some(std::ffi::OsStr::new(WORKER_FLAG)) {
        return false;
    }
    let response = (|| {
        little_clip_core::process::restrict_decoder()?;
        let mut bytes = Vec::new();
        std::io::stdin()
            .take((MAX_DRAWING_SOURCE * 8 + 1024) as u64)
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        let request: Request = serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
        reply(request)
    })();
    // JSON emits individual PNG bytes. Batch them before the line-buffered
    // stdout writer, which would otherwise scan each tiny fragment separately.
    let mut output = std::io::BufWriter::with_capacity(64 << 10, std::io::stdout().lock());
    if let Err(error) = write_reply(&mut output, response).and_then(|_| output.flush()) {
        eprintln!("Diagram response failed: {error}");
        std::process::exit(2);
    }
    true
}

enum Reply {
    Json(Rendered),
    Pixels(Vec<u8>),
}

fn write_reply(out: &mut impl Write, response: Result<Reply, String>) -> std::io::Result<()> {
    let json = match response {
        Ok(Reply::Pixels(data)) => return out.write_all(&data),
        Ok(Reply::Json(image)) => Ok(image),
        Err(e) => Err(e),
    };
    serde_json::to_writer(out, &json).map_err(std::io::Error::other)
}

fn reply(request: Request) -> Result<Reply, String> {
    let Request {
        format,
        source,
        foreground,
        chart_frame,
        strip,
        strip_pixels,
    } = request;
    if let Some(frame) = chart_frame {
        return render_chart_frame(format, &source, frame).map(Reply::Json);
    }
    if !strip {
        return render_inline(format, &source, foreground).map(Reply::Json);
    }
    validate_source(format, &source)?;
    let preview = match format {
        Format::Umlet => umlet::preview::render(&source),
        _ => blockdiag::preview::render(format, &source),
    };
    let image = match preview {
        Some(image) => image,
        None => paint_document(format, &source, foreground)?,
    };
    if strip_pixels && let Some(surface) = &image.surface {
        return strip::encode(format, &image.meta, surface.data()).map(Reply::Pixels);
    }
    image.encoded().map(Reply::Json)
}

// All adapters share the transport/display budget, including overflow reporting.
fn bounded_warnings(warnings: Vec<String>) -> Vec<String> {
    let omitted = warnings.len().saturating_sub(15);
    let mut bounded: Vec<_> = warnings
        .into_iter()
        .take(15)
        .map(|warning| warning.chars().take(1024).collect())
        .collect();
    if omitted > 0 {
        bounded.push(format!("{omitted} additional diagram warnings omitted"));
    }
    bounded
}

fn render_inline(
    format: Format,
    source: &str,
    foreground: Option<[u8; 3]>,
) -> Result<Rendered, String> {
    validate_source(format, source)?;
    paint_document(format, source, foreground)?.encoded()
}

// These engines all produce a normalized SVG plus warnings. Engines with
// their own raster, layout metadata or input policy are handled below.
type SvgEngine = fn(&str) -> Result<(String, Vec<String>), String>;
const SVG_ENGINES: &[(Format, SvgEngine)] = &[
    (Format::Bpmn, bpmn::svg),
    (Format::Bytefield, bytefield::svg),
    (Format::Dbml, dbml::svg),
    (Format::Ditaa, ditaa::svg),
    (Format::Drawio, drawio::svg),
    (Format::Erd, erd::svg),
    (Format::Goat, goat::svg),
    (Format::Graphviz, graphviz::svg),
    (Format::Lini, lini::svg),
    (Format::Mermaid, mermaid::svg),
    (Format::Nomnoml, nomnoml::svg),
    (Format::Plantuml, plantuml::svg),
    (Format::Structurizr, structurizr::svg),
    (Format::Symbolator, symbolator::svg),
    (Format::Tikz, tikz::svg),
    (Format::Umlet, umlet::svg),
    (Format::Wavedrom, wavedrom::svg),
    (Format::Wireviz, wireviz::svg),
];

fn paint_document(
    format: Format,
    source: &str,
    foreground: Option<[u8; 3]>,
) -> Result<Painting, String> {
    let mut math_layout = None;
    let (svg, warnings) = match format {
        Format::D2 => {
            return d2::render(source).map(|meta| Painting {
                meta,
                surface: None,
            });
        }
        Format::Excalidraw => return excalidraw::render(source),
        Format::Math | Format::MathInline => {
            let (svg, layout) = math::svg(
                source,
                format == Format::Math,
                foreground.unwrap_or([17; 3]),
            )?;
            math_layout = Some(layout);
            (svg, Vec::new())
        }
        Format::Vega | Format::VegaLite => return vega::render(source, format, None),
        Format::Blockdiag
        | Format::Seqdiag
        | Format::Actdiag
        | Format::Nwdiag
        | Format::Packetdiag
        | Format::Rackdiag => blockdiag::svg(
            format
                .source_extension()
                .ok_or("Missing BlockDiag dialect")?,
            source,
        )?,
        Format::Pikchr => (pikchr::svg(source)?, Vec::new()),
        Format::Svgbob => {
            let width = source
                .lines()
                .map(|line| line.chars().count())
                .max()
                .unwrap_or(0);
            if !little_clip_core::diagram::fits_character_grid(
                format,
                width,
                source.lines().count(),
            ) {
                return Err("SvgBob preview exceeds 256 rows, 256 columns or 32,768 cells".into());
            }
            (svgbob::to_svg(source), Vec::new())
        }
        _ => {
            let (_, engine) = SVG_ENGINES
                .iter()
                .find(|(kind, _)| format == *kind)
                .ok_or("Diagram renderer unavailable")?;
            engine(source)?
        }
    };
    let mut painting = paint_output(format, svg, warnings)?;
    painting.meta.math = math_layout;
    Ok(painting)
}

// A composite has already discarded unauthorized source images, but may
// contain a plane painted by the worker. Raw outputs must still block images.
// Keep this match exhaustive so new engines make their own admission choice.
fn final_image_policy(format: Format) -> ImagePolicy {
    use Format::*;
    match format {
        Math | MathInline | Pikchr | Lini | Svgbob | D2 => ImagePolicy::Block,
        Graphviz | Erd | Dbml | Wireviz | Wavedrom | Nomnoml | Goat | Bytefield | Plantuml
        | Drawio | Excalidraw | Structurizr | Vega | VegaLite | Blockdiag | Seqdiag | Actdiag
        | Nwdiag | Packetdiag | Rackdiag | Ditaa | Tikz | Umlet | Symbolator | Bpmn | Mermaid => {
            ImagePolicy::EmbeddedRaster
        }
    }
}

use little_clip_core::font_assets::svg_fonts as default_fonts;

fn parse_svg(
    svg: &str,
    fonts: &Arc<resvg::usvg::fontdb::Database>,
    family: &str,
    images: ImagePolicy,
) -> Result<(resvg::usvg::Tree, Vec<String>), String> {
    let document = engine_document(svg)?;
    let (image_href_resolver, image_budget) = images::resolver(images);
    let mut options = resvg::usvg::Options {
        font_family: family.into(),
        image_href_resolver,
        fontdb: Arc::clone(fonts),
        max_depth: 64,
        ..Default::default()
    };
    // Responsive SVGs use percentages for their root size. Their viewBox,
    // rather than usvg's 100×100 fallback, supplies the native viewport.
    if let Some(viewbox) = svg_viewbox(document.root_element())? {
        options.default_size = resvg::usvg::Size::from_wh(viewbox.width(), viewbox.height())
            .ok_or("Diagram viewBox has non-positive dimensions")?;
    }
    let tree =
        resvg::usvg::Tree::from_xmltree(&document, &options).map_err(|error| error.to_string())?;
    if tree.size().width() > 16_384.0 || tree.size().height() > 16_384.0 {
        return Err("Diagram dimensions exceed 16384 pixels".into());
    }
    let has_images = document
        .descendants()
        .any(|node| node.has_tag_name("image"));
    let omitted = image_budget.rejected.load(Ordering::Relaxed)
        || (has_images && images::invalid_declarations(&document));
    let warnings = match images {
        ImagePolicy::Block if has_images => vec!["Linked or embedded images are not displayed in diagram previews".into()],
        ImagePolicy::Drawing | ImagePolicy::DrawingTile if omitted => vec!["Some drawing assets were omitted. Only bounded embedded rasters and static vector shapes can be displayed.".into()],
        ImagePolicy::EmbeddedRaster if omitted => vec!["Some images were omitted: only bounded embedded PNG, JPEG and WebP rasters are displayed".into()],
        _ => Vec::new(),
    };
    Ok((tree, warnings))
}

const MAX_RETAINED_NODES: u32 = 16_384;

// Only renderer output in the disposable worker gets the larger parse budget.
// The viewer, comparison tools and nested images still use the protocol limits.
fn engine_document(svg: &str) -> Result<roxmltree::Document<'_>, String> {
    if svg.len() > MAX_INTERMEDIATE_SVG {
        return Err("Intermediate diagram SVG exceeds 8 MiB".into());
    }
    bounded_document(svg, MAX_RETAINED_NODES * 4)
}

fn svg_document(svg: &str) -> Result<roxmltree::Document<'_>, String> {
    if svg.len() > MAX_SVG {
        return Err("Diagram SVG exceeds 2 MiB".into());
    }
    bounded_document(svg, MAX_RETAINED_NODES)
}

fn bounded_document(svg: &str, nodes_limit: u32) -> Result<roxmltree::Document<'_>, String> {
    let options = roxmltree::ParsingOptions {
        nodes_limit,
        ..Default::default()
    };
    let document =
        roxmltree::Document::parse_with_options(svg, options).map_err(|error| error.to_string())?;
    if document
        .descendants()
        .any(|node| node.ancestors().take(66).count() > 64)
    {
        return Err("Diagram SVG exceeds structural limits".into());
    }
    Ok(document)
}

fn svg_viewbox(root: roxmltree::Node<'_, '_>) -> Result<Option<resvg::usvg::NonZeroRect>, String> {
    let Some(viewbox) = root.attribute("viewBox") else {
        return Ok(None);
    };
    let values = viewbox
        .split(|value: char| value.is_ascii_whitespace() || value == ',')
        .filter(|value| !value.is_empty())
        .take(5)
        .map(str::parse::<f32>)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("Invalid diagram viewBox: {error}"))?;
    let [x, y, width, height] = values.as_slice() else {
        return Err("Diagram viewBox needs four coordinates".into());
    };
    if values.iter().any(|value| !value.is_finite()) || *width > 16_384.0 || *height > 16_384.0 {
        return Err("Diagram viewBox exceeds dimension limits".into());
    }
    resvg::usvg::NonZeroRect::from_xywh(*x, *y, *width, *height)
        .map(Some)
        .ok_or_else(|| "Diagram viewBox has non-positive dimensions".into())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ViewportPolicy {
    FitContent,
    Preserve,
}

impl ViewportPolicy {
    fn bounds(self, tree: &resvg::usvg::Tree) -> Result<resvg::usvg::NonZeroRect, String> {
        let size = tree.size();
        // usvg resolves the authored viewBox and glyph geometry into pixel space.
        // Expand the composed viewport in that same space to retain overflow labels.
        let mut viewport = size.to_non_zero_rect(0.0, 0.0);
        if self == Self::FitContent
            && let Some(bounds) = tree.root().abs_bounding_box()
        {
            viewport = resvg::usvg::NonZeroRect::from_ltrb(
                viewport.left().min(bounds.left() - 2.0),
                viewport.top().min(bounds.top() - 2.0),
                viewport.right().max(bounds.right() + 2.0),
                viewport.bottom().max(bounds.bottom() + 2.0),
            )
            .ok_or("Invalid diagram content bounds")?;
        }
        if viewport.width() > 16_384.0 || viewport.height() > 16_384.0 {
            return Err("Diagram labels exceed the viewport budget".into());
        }
        Ok(viewport)
    }
}

/// Character and bit grids use the same fixed-pitch font for SVG metrics.
/// Include the bounds of labels that extend past the grid.
fn compose_grid(svg: String) -> Result<(String, Vec<String>), String> {
    compose_svg(
        [svg],
        fonts::metric_fonts(),
        "Cousine",
        ImagePolicy::Block,
        ViewportPolicy::FitContent,
    )
}

/// Compose locally measured Arimo layouts under the same content bounds.
/// Python engines apply their warning budget after adding SVG limitations.
fn compose_metric(
    pages: impl IntoIterator<Item = String>,
    mut warnings: Vec<String>,
    warning_limit: Option<usize>,
) -> Result<(String, Vec<String>), String> {
    let (svg, limitations) = compose_svg(
        pages,
        fonts::metric_fonts(),
        "Arimo",
        ImagePolicy::Block,
        ViewportPolicy::FitContent,
    )?;
    warnings.extend(limitations);
    if let Some(limit) = warning_limit {
        warnings.truncate(limit);
    }
    Ok((svg, warnings))
}

const LABEL_RASTER_NOTE: &str = "Using a raster preview because the labels exceed the vector budget. Text may look soft at high zoom.";

// Text can be much smaller than the matching glyph paths. Keep labels
// from the sanitized tree if outlining them would exhaust the output
// budget. The rasterizer and retained worker resolve these spans with
// the same bundled faces and enforce their own geometry budgets.
fn normalized_plane(
    tree: &resvg::usvg::Tree,
    index: usize,
    viewport: resvg::usvg::NonZeroRect,
    remaining: usize,
    planes_left: usize,
    warnings: &mut Vec<String>,
) -> Result<String, String> {
    let mut options = resvg::usvg::WriteOptions {
        id_prefix: Some(format!("graph-{index}-")),
        indent: resvg::usvg::Indent::None,
        ..Default::default()
    };
    if let Some(precise) = large::fit(tree.to_string(&options), remaining) {
        return Ok(precise);
    }
    if let Some(precision) = large::path_precision(tree) {
        options.coordinates_precision = precision;
        // An overflow retry may replace a small text plane with a large
        // outline. Leave the other pages their share of the remaining space.
        if let Some(svg) = large::fit(tree.to_string(&options), remaining / planes_left) {
            return Ok(svg);
        }
    }
    options.preserve_text = true;
    if let Some(svg) = large::fit(tree.to_string(&options), remaining) {
        return Ok(svg);
    }
    let preview = large::plane(tree, viewport, remaining)?;
    warnings.push(large::NOTICE.into());
    Ok(preview)
}

// Outline and namespace each document before stacking, so marker, gradient and
// clipping IDs cannot cross between independently authored diagrams.
fn compose_svg(
    diagrams: impl IntoIterator<Item = String>,
    fonts: &Arc<resvg::usvg::fontdb::Database>,
    family: &str,
    images: ImagePolicy,
    viewport_policy: ViewportPolicy,
) -> Result<(String, Vec<String>), String> {
    use std::fmt::Write;
    let mut body = String::new();
    let mut warnings = Vec::new();
    let (mut width, mut height) = (0.0_f32, 0.0_f32);
    let mut planes = diagrams.into_iter().enumerate();
    while let Some((index, svg)) = planes.next() {
        if index >= 16 {
            return Err("Previews support at most sixteen diagram planes".into());
        }
        let (tree, limitations) = parse_svg(&svg, fonts, family, images)?;
        let viewport = viewport_policy.bounds(&tree)?;
        warnings.extend(limitations);
        width = width.max(viewport.width());
        let remaining = MAX_SVG.saturating_sub(body.len() + 512);
        let normalized = normalized_plane(
            &tree,
            index,
            viewport,
            remaining,
            planes.size_hint().0.saturating_add(1),
            &mut warnings,
        )?;
        let (_, contents) = normalized
            .split_once('>')
            .ok_or("Missing normalized SVG root")?;
        let contents = if contents.is_empty() {
            "</svg>"
        } else {
            contents
        };
        let (x, y, w, h) = (
            viewport.x(),
            viewport.y(),
            viewport.width(),
            viewport.height(),
        );
        write!(
            body,
            "<g transform=\"translate(0 {height})\"><svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" width=\"{w}\" height=\"{h}\" viewBox=\"{x} {y} {w} {h}\">{contents}</g>"
        )
        .map_err(|error| error.to_string())?;
        height += h + 16.0;
        if height > 16_384.0 {
            return Err("Combined diagrams exceed the viewport budget".into());
        }
        if body.len() > MAX_SVG {
            return Err("Combined diagram SVG exceeds 2 MiB".into());
        }
    }
    if height == 0.0 {
        return Err("No diagram planes to render".into());
    }
    height -= 16.0;
    Ok((
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" viewBox=\"0 0 {width} {height}\">{body}</svg>"
        ),
        warnings,
    ))
}

fn rasterize_svg(svg: String, white_paper: bool, images: ImagePolicy) -> Result<Rendered, String> {
    paint_svg(svg, white_paper, images, DEFAULT_FAMILY)?.encoded()
}

// Keep the raster until the caller selects its transport. D2 supplies
// its own composed PNG and has no intermediate surface here.
struct Painting {
    meta: Rendered,
    surface: Option<tiny_skia::Pixmap>,
}

impl Painting {
    fn encoded(mut self) -> Result<Rendered, String> {
        if let Some(surface) = self.surface {
            self.meta.png = preview_png(&surface)?;
        }
        if self.meta.png.len() > MAX_OUTPUT / 2 {
            return Err("Diagram worker exceeded output limits".into());
        }
        Ok(self.meta)
    }
}

const DEFAULT_FAMILY: &str = "Noto Sans CJK JP";

fn paint_output(format: Format, svg: String, warnings: Vec<String>) -> Result<Painting, String> {
    let family = if format == Format::Pikchr {
        "Arimo"
    } else {
        DEFAULT_FAMILY
    };
    let paper = !matches!(format, Format::Math | Format::MathInline);
    let mut painting = paint_svg(svg, paper, final_image_policy(format), family)?;
    let mut all = std::mem::take(&mut painting.meta.warnings);
    all.extend(warnings);
    painting.meta.warnings = bounded_warnings(all);
    Ok(painting)
}

fn paint_svg(
    svg: String,
    white_paper: bool,
    images: ImagePolicy,
    family: &str,
) -> Result<Painting, String> {
    let (tree, mut warnings) = parse_svg(&svg, default_fonts(), family, images)?;
    // Some small engines return text-bearing SVG rather than going through the
    // compositor. Reuse the exact bundled-font outlines already used for PNG
    // painting, so desktop views need neither a second font stack nor a scaled
    // thumbnail. Already outlined exports keep their interactive plane wrappers.
    let document = svg_document(&svg)?;
    let svg = if document.descendants().any(|node| node.has_tag_name("text")) {
        let outlined = tree.to_string(&resvg::usvg::WriteOptions::default());
        if svg_document(&outlined).is_ok() {
            outlined
        } else {
            if retained::compact_labels(&document).is_err() {
                warnings.push(LABEL_RASTER_NOTE.into());
            }
            svg
        }
    } else {
        svg
    };
    let scale = (WIDTH as f32 / tree.size().width())
        .min(HEIGHT as f32 / tree.size().height())
        .min(2.0);
    let width = ((tree.size().width() * scale).ceil().max(1.0) as u32).min(WIDTH);
    let height = ((tree.size().height() * scale).ceil().max(1.0) as u32).min(HEIGHT);
    let mut pixmap =
        tiny_skia::Pixmap::new(width, height).ok_or("Diagram raster allocation failed")?;
    // White paper preserves renderer-defined colors in either application theme.
    if white_paper {
        pixmap.fill(tiny_skia::Color::WHITE);
    }
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let meta = Rendered {
        svg,
        png: Vec::new(),
        width,
        height,
        warnings,
        math: None,
        drawing: None,
        chart_frame: None,
    };
    Ok(Painting {
        meta,
        surface: Some(pixmap),
    })
}

fn preview_png(pixmap: &tiny_skia::Pixmap) -> Result<Vec<u8>, String> {
    use image::{
        ExtendedColorType, ImageEncoder,
        codecs::png::{CompressionType, FilterType, PngEncoder},
    };
    // Opaque pixels already have straight alpha. Encode them in place without
    // tiny-skia's full-surface clone and per-channel alpha conversion.
    if pixmap.pixels().iter().all(|pixel| pixel.alpha() == 255) {
        let mut png = Vec::new();
        PngEncoder::new_with_quality(&mut png, CompressionType::Level(1), FilterType::Sub)
            .write_image(
                pixmap.data(),
                pixmap.width(),
                pixmap.height(),
                ExtendedColorType::Rgba8,
            )
            .map_err(|error| error.to_string())?;
        // Dense artwork can lose too much compression for the bounded JSON
        // transport. Retain normal encoding and transparent equation handling.
        if png.len() <= MAX_OUTPUT / 16 {
            return Ok(png);
        }
    }
    pixmap.encode_png().map_err(|error| error.to_string())
}

fn render_chart_frame(format: Format, source: &str, frame: ChartFrame) -> Result<Rendered, String> {
    validate_source(format, source)?;
    if !frame.valid(format) {
        return Err("Invalid chart playback request".into());
    }
    vega::render(source, format, Some(frame))?.encoded()
}

#[cfg(feature = "test-support")]
pub fn render_chart_fixture(
    format: Format,
    source: &str,
    frame: ChartFrame,
) -> Result<Rendered, String> {
    render_chart_frame(format, source, frame)
}

#[cfg(feature = "test-support")]
pub fn render_fixture(
    format: Format,
    source: &str,
    foreground: Option<[u8; 3]>,
) -> Result<Rendered, String> {
    render_inline(format, source, foreground)
}

#[cfg(test)]
mod tests {
    use super::*;
    pub(super) fn unique_svg_ids<'a>(
        document: &'a roxmltree::Document<'_>,
    ) -> std::collections::HashSet<&'a str> {
        let mut ids = std::collections::HashSet::new();
        for id in document.descendants().filter_map(|n| n.attribute("id")) {
            assert!(ids.insert(id), "Repeated SVG identifier {id}");
        }
        ids
    }

    #[test]
    fn composed_svg_expands_transformed_content_only_when_requested() {
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="50" viewBox="10 20 200 100"><rect x="210" y="20" width="40" height="40" fill="red"/></svg>"#;
        for (policy, expected_width) in [
            (ViewportPolicy::Preserve, 100.0),
            (ViewportPolicy::FitContent, 122.0),
        ] {
            let (output, _) = compose_svg(
                [svg.into()],
                default_fonts(),
                "Noto Sans CJK JP",
                ImagePolicy::Block,
                policy,
            )
            .unwrap();
            let tree = resvg::usvg::Tree::from_str(&output, &Default::default()).unwrap();
            assert_eq!(tree.size().width(), expected_width);
        }
    }

    #[test]
    fn only_an_opted_in_strip_uses_a_binary_reply() {
        for (strip, strip_pixels) in [(false, false), (false, true), (true, false), (true, true)] {
            let request = Request {
                format: Format::Pikchr,
                source: "box \"frame\"".into(),
                foreground: None,
                chart_frame: None,
                strip,
                strip_pixels,
            };
            let output = reply(request).unwrap();
            assert_eq!(matches!(output, Reply::Pixels(_)), strip && strip_pixels);
            let mut bytes = vec![];
            write_reply(&mut bytes, Ok(output)).unwrap();
            if !(strip && strip_pixels) {
                let image = serde_json::from_slice::<Result<Rendered, String>>(&bytes)
                    .unwrap()
                    .unwrap();
                image.validate(Format::Pikchr).unwrap();
                assert!(image.png.starts_with(b"\x89PNG"));
            }
        }
        let mut errors = vec![];
        write_reply(&mut errors, Err("unsupported".into())).unwrap();
        assert_eq!(errors, br#"{"Err":"unsupported"}"#);
    }

    #[test]
    fn worker_png_round_trips_opaque_ink_and_transparent_edges() {
        let mut painted = tiny_skia::Pixmap::new(64, 32).unwrap();
        for alpha in [255, 128, 0] {
            painted.fill(tiny_skia::Color::from_rgba8(70, 31, 224, alpha));
            painted.pixels_mut()[0] =
                tiny_skia::PremultipliedColorU8::from_rgba(0, 0, 0, 255).unwrap();
            let png = preview_png(&painted).unwrap();
            assert_eq!(tiny_skia::Pixmap::decode_png(&png).unwrap(), painted);
        }
    }

    #[test]
    fn responsive_svg_keeps_its_viewbox_aspect_ratio() {
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="100%" height="100%" viewBox="0 0 400 100"><rect width="400" height="100" fill="black"/></svg>"#;
        let rendered = rasterize_svg(svg.into(), true, ImagePolicy::Block).unwrap();
        assert_eq!((rendered.width, rendered.height), (800, 200));
    }

    #[test]
    fn vector_budget_retry_rounds_paths_but_keeps_small_transforms() {
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100">
          <path d="M1.234567 2.345678L18.456789 8.567891L56.786123 83.123456Z"/>
          <g transform="scale(0.000125)">
            <path d="M10000.125 20000.28L10000.125 30000.789L60000.456 30000.789Z"/>
          </g></svg>"#;
        let (tree, _) = parse_svg(svg, default_fonts(), "Arimo", ImagePolicy::Block).unwrap();
        let mut options = resvg::usvg::WriteOptions {
            id_prefix: Some("graph-0-".into()),
            indent: resvg::usvg::Indent::None,
            ..Default::default()
        };
        let original = tree.to_string(&options);
        options.coordinates_precision = large::path_precision(&tree).unwrap();
        let compact = tree.to_string(&options);
        assert!(compact.len() < original.len());
        assert!(compact.contains("0.000125"));
        let result = normalized_plane(
            &tree,
            0,
            tree.size().to_non_zero_rect(0.0, 0.0),
            compact.len(),
            1,
            &mut Vec::new(),
        )
        .unwrap();
        assert_eq!(result, compact);
        let enlarged = svg.replace("scale(0.000125)", "scale(1000)");
        let (tree, _) = parse_svg(&enlarged, default_fonts(), "Arimo", ImagePolicy::Block).unwrap();
        assert_eq!(large::path_precision(&tree), None);
    }

    #[test]
    fn dense_labels_survive_the_outline_budget_as_a_bounded_preview() {
        use std::fmt::Write;
        let mut page =
            String::from(r#"<svg xmlns="http://www.w3.org/2000/svg" width="720" height="1000">"#);
        let label = "Geometry &amp; &lt;areas&gt; ".repeat(6);
        for y in (16..1000).step_by(18) {
            write!(
                page,
                r#"<text x="4" y="{y}" font-family="Arimo" font-size="12">{label}</text>"#
            )
            .unwrap();
        }
        page.push_str("</svg>");
        let (svg, _) = compose_svg(
            [page],
            default_fonts(),
            "Arimo",
            ImagePolicy::Block,
            ViewportPolicy::Preserve,
        )
        .unwrap();
        let preview = rasterize_svg(svg, true, ImagePolicy::Block).unwrap();
        preview.validate(Format::Umlet).unwrap();
        assert!(preview.warnings.is_empty(), "{:?}", preview.warnings);
        let retained = retained::prepare_preview(&preview.svg).unwrap();
        assert!(retained.tree.root().abs_bounding_box().unwrap().width() > 200.);
        let mut painted = tiny_skia::Pixmap::new(preview.width, preview.height).unwrap();
        painted.fill(tiny_skia::Color::WHITE);
        let scale = preview.height as f32 / retained.tree.size().height();
        resvg::render(
            &retained.tree,
            tiny_skia::Transform::from_scale(scale, scale),
            &mut painted.as_mut(),
        );
        assert!(
            painted == tiny_skia::Pixmap::decode_png(&preview.png).unwrap(),
            "retained labels diverged from the worker"
        );
        let document = svg_document(&preview.svg).unwrap();
        assert!(document.descendants().any(|node| {
            node.text()
                .is_some_and(|s| s.contains("Geometry & <areas>"))
        }));
        let pixels = image::load_from_memory(&preview.png).unwrap().to_rgb8();
        for offset in [0, pixels.height() - 32] {
            assert!(
                pixels
                    .rows()
                    .skip(offset as usize)
                    .take(32)
                    .flatten()
                    .any(|pixel| pixel[0] < 128)
            );
        }
    }

    #[test]
    fn native_engines_render_vectors_and_bounded_readable_rasters() {
        for (format, source) in [
            (Format::Pikchr, "box \"Read\"; arrow; circle \"Think\""),
            (Format::Mermaid, "flowchart LR\nA[Source] --> B[Preview]"),
            (Format::Lini, "|box#a| \"Read\"\n|box#b| \"Think\"\na -> b"),
            (Format::Graphviz, "digraph { a [label=\"Source\"]; a -> b }"),
            (
                Format::Svgbob,
                "+------+     +------+\n| Read +---->| Think|\n+------+     +------+",
            ),
        ] {
            let rendered = render_inline(format, source, None).unwrap();
            assert!(rendered.svg.contains("<svg"));
            assert!(
                !svg_document(&rendered.svg)
                    .unwrap()
                    .descendants()
                    .any(|node| node.has_tag_name("text")),
                "{format:?} must share the rasterizer's real glyph outlines"
            );
            retained::prepare_preview(&rendered.svg).unwrap();
            let pixels = image::load_from_memory(&rendered.png).unwrap().to_rgba8();
            assert_eq!(pixels.dimensions(), (rendered.width, rendered.height));
            assert!(
                pixels
                    .pixels()
                    .any(|pixel| pixel[0] < 128 && pixel[1] < 128)
            );
            assert!(rendered.width <= WIDTH && rendered.height <= HEIGHT);
        }
    }

    #[test]
    fn malformed_inputs_and_resource_exhaustion_are_errors() {
        assert!(render_inline(Format::Lini, "|box", None).is_err());
        assert!(render_inline(Format::Pikchr, "box at invalid nonsense", None).is_err());
        assert!(render_inline(Format::Pikchr, "\0", None).is_err());
        assert!(render_inline(Format::Pikchr, &"x".repeat(MAX_SOURCE + 1), None).is_err());
        assert!(render_inline(Format::Svgbob, &"+".repeat(257), None).is_err());
        assert!(render_inline(Format::Svgbob, &"x\n".repeat(257), None).is_err());
    }

    #[test]
    fn diagrams_keep_warnings_in_the_raster_result() {
        let rendered =
            render_inline(Format::Lini, "|box#cat| \"cat\"\ncta -> bird\n", None).unwrap();
        assert!(
            rendered
                .warnings
                .iter()
                .any(|item| item.contains("did you mean"))
        );
        let rendered = render_inline(
            Format::Lini,
            "|image| { src: \"https://example.invalid/photo.png\"; width: 40; height: 40 }",
            None,
        )
        .unwrap();
        assert!(
            rendered
                .warnings
                .iter()
                .any(|item| item.contains("images are not displayed"))
        );
    }
}
