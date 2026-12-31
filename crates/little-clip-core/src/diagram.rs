//! Diagram syntax identities shared by Markdown and standalone file viewers.
use std::{ops::Range, path::Path};

/// Source-preserving scanner for the six BlockDiag languages.
pub mod blocks;

/// Bounded WaveJSON parsing shared by rendering and graphical editing.
pub mod wavejson;

/// Preserving scene snapshots and transactional native drawing edits.
pub mod drawing;

/// Bounded harness data shared by WireViz previews and direct editing.
pub mod wireviz;

/// Erd schema syntax and authored token locations.
pub mod erd;

/// Parser-backed flowchart facts and source-preserving edits.
pub mod mermaid;

/// Maximum decoded UTF-8 source size for an explicit native drawing.
pub const MAX_DRAWING_SOURCE_BYTES: usize = 2 * 1024 * 1024;

/// Maximum path segments in a native diagram frame, including glyph outlines.
pub const MAX_PAINT_SEGMENTS: usize = 262_144;

/// Upper bound on either axis of the character drawing canvas.
pub const GRID_AXIS_LIMIT: usize = 256;

/// Narrow GoAT and SvgBob drawings can spend more of the existing cell
/// budget vertically. The Ditaa bridge has a separate row limit.
pub fn fits_character_grid(format: Format, width: usize, height: usize) -> bool {
    let max_rows = if format == Format::Ditaa {
        128
    } else {
        GRID_AXIS_LIMIT
    };
    width <= GRID_AXIS_LIMIT && height <= max_rows && width * height <= 32_768
}

/// Return a physical line if the statement begins at its first non-space.
pub fn entry_line(s: &str, span: Range<usize>) -> Option<Range<usize>> {
    let start = s.get(..span.start)?.rfind('\n').map_or(0, |i| i + 1);
    let end = s
        .get(span.end..)?
        .find('\n')
        .map_or(s.len(), |i| span.end + i + 1);
    s[start..span.start].trim().is_empty().then_some(start..end)
}

/// Preserve the source's line ending when inserting diagram statements.
pub fn source_newline(source: &str) -> &'static str {
    if source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    }
}

/// Apply disjoint UTF-8 byte ranges from a single source revision. Insertions
/// at the same boundary retain input order and must precede a replacement there.
/// Reject the whole change if a range overlaps or splits a character.
pub fn apply_edits(
    source: &str,
    mut changes: Vec<(Range<usize>, impl AsRef<str>)>,
) -> Result<String, String> {
    changes.sort_by_key(|(span, _)| span.start);
    let mut next = String::with_capacity(source.len());
    let mut cursor = 0;
    for (span, value) in changes {
        source
            .get(span.clone())
            .ok_or("Invalid diagram edit range")?;
        next.push_str(
            source
                .get(cursor..span.start)
                .ok_or("Overlapping diagram edits")?,
        );
        next.push_str(value.as_ref());
        cursor = span.end;
    }
    next.push_str(&source[cursor..]);
    Ok(next)
}

/// A diagram syntax with an integrated native renderer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Pikchr,
    Svgbob,
    Mermaid,
    Lini,
    Graphviz,
    D2,
    Bpmn,
    Wavedrom,
    Excalidraw,
    Wireviz,
    Nomnoml,
    Dbml,
    Goat,
    Bytefield,
    Erd,
    Plantuml,
    Drawio,
    Structurizr,
    Vega,
    VegaLite,
    Blockdiag,
    Seqdiag,
    Actdiag,
    Nwdiag,
    Packetdiag,
    Rackdiag,
    Ditaa,
    Tikz,
    Umlet,
    Symbolator,
    Math,
    MathInline,
}
impl Format {
    /// Recognizes a Markdown fence's language, without executing its attributes.
    pub fn from_language(language: &str) -> Option<Self> {
        match language
            .split_whitespace()
            .next()?
            .to_ascii_lowercase()
            .as_str()
        {
            "bob" => Some(Self::Svgbob),
            "mmd" => Some(Self::Mermaid),
            "dot" => Some(Self::Graphviz),
            "diagramsnet" => Some(Self::Drawio),
            name => Self::shared_name(name),
        }
    }

    /// Recognizes standalone extension candidates.
    ///
    /// DBML and Erd candidates still need XML disambiguation once source is available.
    ///
    /// Ambiguous `.bob` files need content classification and are not claimed here.
    pub fn from_path(path: &Path) -> Option<Self> {
        let name = path.file_name()?.as_encoded_bytes();
        for (suffix, format) in [
            (b".excalidraw.json".as_slice(), Self::Excalidraw),
            (b".vega.json".as_slice(), Self::Vega),
            (b".vg.json".as_slice(), Self::Vega),
            (b".vega-lite.json".as_slice(), Self::VegaLite),
            (b".vegalite.json".as_slice(), Self::VegaLite),
            (b".vl.json".as_slice(), Self::VegaLite),
            (b".drawio.xml".as_slice(), Self::Drawio),
            (b".dio.xml".as_slice(), Self::Drawio),
            (b".wire.yaml".as_slice(), Self::Wireviz),
            (b".wire.yml".as_slice(), Self::Wireviz),
            (b".symbolator.v".as_slice(), Self::Symbolator),
            (b".symbolator.vlog".as_slice(), Self::Symbolator),
            (b".symbolator.vhd".as_slice(), Self::Symbolator),
            (b".symbolator.vhdl".as_slice(), Self::Symbolator),
        ] {
            if name
                .get(name.len().saturating_sub(suffix.len())..)
                .is_some_and(|tail| tail.eq_ignore_ascii_case(suffix))
            {
                return Some(format);
            }
        }
        Self::from_extension(path.extension()?.to_str()?)
    }

    /// Keeps compound drawing names identifiable when a text viewer stores only
    /// an extension hint. Other formats retain their original suffix and aliases.
    pub fn source_extension_hint(path: &Path) -> Option<&str> {
        match Self::from_path(path) {
            Some(Self::Excalidraw) => Some("excalidraw"),
            Some(Self::Wireviz) => Some("wireviz"),
            Some(Self::Vega) => Some("vega"),
            Some(Self::VegaLite) => Some("vegalite"),
            Some(Self::Symbolator) => Some("symbolator"),
            Some(Self::Drawio) => Some(if path.extension()?.eq_ignore_ascii_case("dio") {
                "dio"
            } else {
                "drawio"
            }),
            _ => path.extension()?.to_str(),
        }
    }

    /// Recognizes extension candidates without treating fence aliases as paths.
    pub fn from_extension(extension: &str) -> Option<Self> {
        match extension.to_ascii_lowercase().as_str() {
            "gv" => Some(Self::Graphviz),
            "pu" | "iuml" => Some(Self::Plantuml),
            "dio" => Some(Self::Drawio),
            name => Self::shared_name(name),
        }
    }

    // These spellings are unambiguous in both file names and Markdown fences.
    fn shared_name(name: &str) -> Option<Self> {
        match name {
            "pikchr" => Some(Self::Pikchr),
            "svgbob" => Some(Self::Svgbob),
            "mermaid" => Some(Self::Mermaid),
            "lini" => Some(Self::Lini),
            "graphviz" => Some(Self::Graphviz),
            "d2" => Some(Self::D2),
            "bpmn" | "bpmn2" => Some(Self::Bpmn),
            "wavedrom" | "wavejson" => Some(Self::Wavedrom),
            "excalidraw" => Some(Self::Excalidraw),
            "wireviz" => Some(Self::Wireviz),
            "nomnoml" | "noml" => Some(Self::Nomnoml),
            "dbml" => Some(Self::Dbml),
            "goat" => Some(Self::Goat),
            "bytefield" => Some(Self::Bytefield),
            "erd" | "er" => Some(Self::Erd),
            "plantuml" | "puml" | "c4plantuml" => Some(Self::Plantuml),
            "drawio" => Some(Self::Drawio),
            "structurizr" => Some(Self::Structurizr),
            "vega" => Some(Self::Vega),
            "vegalite" | "vega-lite" => Some(Self::VegaLite),
            "blockdiag" => Some(Self::Blockdiag),
            "seqdiag" => Some(Self::Seqdiag),
            "actdiag" => Some(Self::Actdiag),
            "nwdiag" => Some(Self::Nwdiag),
            "packetdiag" => Some(Self::Packetdiag),
            "rackdiag" => Some(Self::Rackdiag),
            "ditaa" => Some(Self::Ditaa),
            "tikz" | "pgf" | "pgfplots" => Some(Self::Tikz),
            "umlet" | "uxf" => Some(Self::Umlet),
            "symbolator" => Some(Self::Symbolator),
            _ => None,
        }
    }

    /// Uses content signatures for extensions shared with ordinary Markdown.
    pub fn from_source_path(path: &Path, source: &str) -> Option<Self> {
        if let Some(extension) = path.extension().and_then(|ext| ext.to_str())
            && matches!(
                extension.to_ascii_lowercase().as_str(),
                "dbml" | "erd" | "er" | "dio" | "pgf"
            )
        {
            return Self::from_source_extension(extension, source);
        }
        Self::from_path(path)
            .or_else(|| Self::from_source_extension(path.extension()?.to_str()?, source))
    }

    /// Combines unambiguous extensions with conservative content classification.
    pub fn from_source_extension(extension: &str, source: &str) -> Option<Self> {
        Self::from_extension(extension)
            .filter(|_| !extension.eq_ignore_ascii_case("dio") || drawio_signature(source))
            .filter(|_| !extension.eq_ignore_ascii_case("pgf") || tex_source(source))
            .filter(|format| {
                // Microsoft LINQ-to-SQL and ERMaster share DBML/Erd suffixes.
                // Incomplete XML drafts also remain in the ordinary XML viewer.
                !matches!(format, Self::Dbml | Self::Erd)
                    || !source
                        .trim_start_matches('\u{feff}')
                        .trim_start()
                        .starts_with('<')
            })
            .or_else(|| match extension.to_ascii_lowercase().as_str() {
                "dsl" => structurizr_signature(source).then_some(Self::Structurizr),
                "tex" => tikz_signature(source).then_some(Self::Tikz),
                "diag" => blockdiag_format(source).or_else(|| anonymous_diag_file(source)),
                "edn" | "bf" => bytefield_signature(source).then_some(Self::Bytefield),
                "bob" => svgbob_file(source).then_some(Self::Svgbob),
                "mmd" => mermaid_signature(source).then_some(Self::Mermaid),
                "dot" => dot_signature(source).then_some(Self::Graphviz),
                "xml" => {
                    if bpmn_signature(source) {
                        Some(Self::Bpmn)
                    } else if umlet_signature(source) {
                        Some(Self::Umlet)
                    } else {
                        drawio_signature(source).then_some(Self::Drawio)
                    }
                }
                "json" if excalidraw_signature(source) => Some(Self::Excalidraw),
                "json" => vega_format(source)
                    .or_else(|| wavejson::signature(source).then_some(Self::Wavedrom)),
                "json5" => wavejson::signature(source).then_some(Self::Wavedrom),
                "yaml" | "yml" => wireviz::signature(source).then_some(Self::Wireviz),
                _ => None,
            })
    }

    /// Eligibility for both automatic and user-selected clipboard diagrams.
    pub fn accepts_snippet(source: &str) -> bool {
        source.len() <= 256 * 1024
            && !source.contains('\0')
            && !source.trim_start_matches('\u{feff}').trim().is_empty()
    }

    /// Recognizes distinctive diagram syntax in extensionless clipboard text.
    ///
    /// This is a bounded hint, not validation. Callers must fall back to text
    /// when native rendering fails. Ambiguous edge-only D2 and bare math are not
    /// claimed; explicit files and Markdown fences remain available for them.
    pub fn from_snippet(source: &str) -> Option<Self> {
        if !Self::accepts_snippet(source) {
            return None;
        }
        let source = source.trim_start_matches('\u{feff}').trim();
        let signatures = [
            (Self::Mermaid, mermaid_signature as fn(&str) -> bool),
            (Self::Graphviz, dot_signature),
            (Self::Bpmn, bpmn_signature),
            (Self::Wavedrom, wavejson::signature),
            (Self::Excalidraw, excalidraw_signature),
            (Self::Wireviz, wireviz::signature),
            (Self::Nomnoml, nomnoml_signature),
            (Self::Dbml, dbml_signature),
            (Self::Pikchr, pikchr_signature),
            (Self::Lini, lini_signature),
            (Self::D2, d2_signature),
            // Explicit Ditaa color tokens disambiguate otherwise identical
            // square frames before the generic character drawing check.
            (Self::Ditaa, ditaa_signature),
            (Self::Svgbob, svgbob_signature),
            (Self::Goat, goat_signature),
            (Self::Bytefield, bytefield_signature),
            (Self::Erd, erd_signature),
            (Self::Plantuml, plantuml_signature),
            (Self::Drawio, drawio_signature),
            (Self::Structurizr, structurizr_signature),
            (Self::Tikz, tikz_signature),
            (Self::Umlet, umlet_signature),
        ];
        signatures
            .iter()
            .find_map(|(format, signature)| signature(source).then_some(*format))
            .or_else(|| vega_format(source))
            .or_else(|| blockdiag_format(source))
    }

    /// Returns the preferred source extension, excluding inline math.
    ///
    /// Generic extensions such as JSON5 require content classification on reopen.
    pub const fn source_extension(self) -> Option<&'static str> {
        match self {
            Self::Pikchr => Some("pikchr"),
            Self::Svgbob => Some("svgbob"),
            Self::Mermaid => Some("mermaid"),
            Self::Lini => Some("lini"),
            Self::Graphviz => Some("gv"),
            Self::D2 => Some("d2"),
            Self::Bpmn => Some("bpmn"),
            Self::Wavedrom => Some("json5"),
            Self::Excalidraw => Some("excalidraw"),
            Self::Wireviz => Some("wireviz"),
            Self::Nomnoml => Some("nomnoml"),
            Self::Dbml => Some("dbml"),
            Self::Goat => Some("goat"),
            Self::Bytefield => Some("bytefield"),
            Self::Erd => Some("er"),
            Self::Plantuml => Some("puml"),
            Self::Drawio => Some("drawio"),
            Self::Structurizr => Some("structurizr"),
            Self::Vega => Some("vega"),
            Self::VegaLite => Some("vegalite"),
            Self::Blockdiag => Some("blockdiag"),
            Self::Seqdiag => Some("seqdiag"),
            Self::Actdiag => Some("actdiag"),
            Self::Nwdiag => Some("nwdiag"),
            Self::Packetdiag => Some("packetdiag"),
            Self::Rackdiag => Some("rackdiag"),
            Self::Ditaa => Some("ditaa"),
            Self::Tikz => Some("tikz"),
            Self::Umlet => Some("uxf"),
            Self::Symbolator => Some("symbolator"),

            Self::Math | Self::MathInline => None,
        }
    }

    /// Returns the syntax's display name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Pikchr => "Pikchr",
            Self::Svgbob => "SvgBob",
            Self::Mermaid => "Mermaid",
            Self::Lini => "Lini",
            Self::Graphviz => "Graphviz",
            Self::D2 => "D2",
            Self::Bpmn => "BPMN",
            Self::Wavedrom => "WaveDrom",
            Self::Excalidraw => "Excalidraw",
            Self::Wireviz => "WireViz",
            Self::Nomnoml => "Nomnoml",
            Self::Dbml => "DBML",
            Self::Goat => "GoAT",
            Self::Bytefield => "Bytefield",
            Self::Erd => "Erd",
            Self::Plantuml => "PlantUML",
            Self::Drawio => "draw.io",
            Self::Structurizr => "Structurizr",
            Self::Vega => "Vega",
            Self::VegaLite => "Vega-Lite",
            Self::Blockdiag => "BlockDiag",
            Self::Seqdiag => "SeqDiag",
            Self::Actdiag => "ActDiag",
            Self::Nwdiag => "NwDiag",
            Self::Packetdiag => "PacketDiag",
            Self::Rackdiag => "RackDiag",
            Self::Ditaa => "Ditaa",
            Self::Tikz => "TikZ / PGF",
            Self::Umlet => "UMLet",
            Self::Symbolator => "Symbolator",

            Self::Math | Self::MathInline => "LaTeX math",
        }
    }
}

// PGF also names a binary image format. Only actual TeX text selects this editor.
fn tex_source(source: &str) -> bool {
    source
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('%'))
        .is_some_and(|line| line.starts_with('\\'))
}

fn tikz_signature(source: &str) -> bool {
    tex_source(source)
        && [r"\begin{tikzpicture}", r"\begin{pgfpicture}"]
            .iter()
            .any(|marker| source.contains(marker))
}

fn umlet_signature(source: &str) -> bool {
    xml_root_matches(source, None, &[b"diagram", b"umlet_diagram"])
        && source.contains("<element>")
        && source.contains("<panel_attributes>")
        && source.contains("<coordinates>")
}

#[cfg(test)]
#[test]
fn historical_umlet_xml_is_recognized_as_a_snippet() {
    let source = "<umlet_diagram><element><type>com.umlet.element.base.Class</type>\
        <coordinates><x>0</x><y>0</y><w>100</w><h>50</h></coordinates>\
        <panel_attributes>Person</panel_attributes></element></umlet_diagram>";
    assert_eq!(Format::from_snippet(source), Some(Format::Umlet));
}

fn blockdiag_format(source: &str) -> Option<Format> {
    let source = &source[..source.floor_char_boundary(source.len().min(32 * 1024))];
    let source = dot_trivia(source.trim_start_matches('\u{feff}'))?;
    let end = source.find(|c: char| !c.is_ascii_alphabetic())?;
    let format = match &source[..end] {
        "blockdiag" => Format::Blockdiag,
        "seqdiag" => Format::Seqdiag,
        "actdiag" => Format::Actdiag,
        "nwdiag" => Format::Nwdiag,
        "packetdiag" => Format::Packetdiag,
        "rackdiag" => Format::Rackdiag,
        _ => return None,
    };
    // Reuse the DOT header scanner for the same optional quoted/unquoted name
    // and comment rules; this remains a bounded hint, never a second parser.
    let header = format!("digraph{}", &source[end..]);
    dot_signature(&header).then_some(format)
}

// The tools in the blockdiag family also accept bare braces or a shared
// 'diagram' header. Only infer a dialect for .diag files, never for pasted
// text. An ordinary A -> B edge alone could be any of three languages.
fn anonymous_diag_file(source: &str) -> Option<Format> {
    use std::sync::LazyLock;
    static LITERALS: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r#"(?s)/\*.*?\*/|//[^\r\n]*|#[^\r\n]*|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'"#,
        )
        .expect("static diagram comment and string syntax")
    });
    static HINTS: LazyLock<Vec<(Format, regex::Regex)>> = LazyLock::new(|| {
        [
            (Format::Nwdiag, r"(?:^|[;{}])\s*network\b[^;{}=\[\]]*\{"),
            (Format::Actdiag, r"(?:^|[;{}])\s*lane\b[^;{}=\[\]]*\{"),
            (Format::Packetdiag, r"(?m)(?:^|[;{}])\s*\d+\s*-\s*\d+\s*:"),
            (
                Format::Rackdiag,
                r"(?:^|[;{}])\s*(?:rack\b[^;{}=]*\{|\*\s+\w|\d+\s*:\s*\w)",
            ),
            (
                Format::Seqdiag,
                r"\b(?:alt|loop|opt|par)\s*\{|=>|===|\b(?:leftnote|rightnote)\s*=|\[\s*activated\b",
            ),
            (
                Format::Blockdiag,
                r"\bgroup\b[^;{}=\[\]]*\{|->[^\n;{}]*->|>-|-<|\b(?:numbered|hstyle)\s*=",
            ),
        ]
        .into_iter()
        .map(|(format, hint)| {
            (
                format,
                regex::Regex::new(hint).expect("static diagram dialect hint"),
            )
        })
        .collect()
    });
    let prefix = &source[..source.floor_char_boundary(source.len().min(32 * 1024))];
    let text = dot_trivia(prefix.trim_start_matches('\u{feff}'))?;
    let rest = if text.starts_with('{') {
        text
    } else {
        let tail = text.strip_prefix("diagram")?;
        dot_signature(&format!("digraph{tail}")).then_some(tail)?
    };
    let tokens = LITERALS.replace_all(rest, " ");
    let (_, body) = tokens.split_once('{')?;
    HINTS
        .iter()
        .find_map(|(format, hint)| hint.is_match(body).then_some(*format))
}

fn vega_format(source: &str) -> Option<Format> {
    if source.len() > 256 * 1024 {
        return None;
    }
    let value: serde_json::Value =
        serde_json::from_str(source.trim_start_matches('\u{feff}')).ok()?;
    let object = value.as_object()?;
    if let Some(schema) = object.get("$schema").and_then(serde_json::Value::as_str) {
        let schema = schema
            .strip_prefix("https://")
            .or_else(|| schema.strip_prefix("http://"))?;
        return if schema.starts_with("vega.github.io/schema/vega-lite/") {
            Some(Format::VegaLite)
        } else if schema.starts_with("vega.github.io/schema/vega/") {
            Some(Format::Vega)
        } else {
            None
        };
    }
    if lite_shape(&value) {
        return Some(Format::VegaLite);
    }
    const MARKS: &[&str] = &[
        "arc", "area", "group", "image", "line", "path", "rect", "rule", "shape", "symbol", "text",
        "trail",
    ];
    object
        .get("marks")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|marks| {
            marks.iter().any(|mark| {
                mark.get("type")
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(|kind| MARKS.contains(&kind))
                    && mark.get("encode").is_some_and(serde_json::Value::is_object)
            })
        })
        .then_some(Format::Vega)
}

fn lite_shape(value: &serde_json::Value) -> bool {
    let encoding = value
        .get("encoding")
        .is_some_and(serde_json::Value::is_object);
    if encoding && value.get("mark").is_some_and(lite_mark) {
        return true;
    }
    // Classification is a bounded hint, not recursive schema validation.
    value
        .get("layer")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|layers| {
            layers.iter().any(|layer| {
                layer.get("mark").is_some_and(lite_mark)
                    && (encoding
                        || layer
                            .get("encoding")
                            .is_some_and(serde_json::Value::is_object))
            })
        })
}

fn lite_mark(value: &serde_json::Value) -> bool {
    const MARKS: &[&str] = &[
        "arc",
        "area",
        "bar",
        "boxplot",
        "circle",
        "errorband",
        "errorbar",
        "geoshape",
        "image",
        "line",
        "point",
        "rect",
        "rule",
        "square",
        "text",
        "tick",
        "trail",
    ];
    value
        .as_str()
        .or_else(|| value.get("type")?.as_str())
        .is_some_and(|kind| MARKS.contains(&kind))
}

fn structurizr_signature(source: &str) -> bool {
    static HEADER: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"(?s)^workspace(?:\s+"(?:\\.|[^"\\])*"){0,2}\s*\{"#)
            .expect("static Structurizr signature")
    });
    let Some(source) = dot_trivia(source.trim_start_matches('\u{feff}')) else {
        return false;
    };
    let Some(header) = HEADER.find(source) else {
        return false;
    };
    let Some(mut body) = dot_trivia(&source[header.end()..]) else {
        return false;
    };
    // A workspace may choose the identifier scope before declaring its model.
    if let Some(directive) = body.strip_prefix("!identifiers")
        && directive.starts_with(char::is_whitespace)
        && let Some((scope, rest)) = directive.split_once('\n')
        && matches!(scope.trim(), "hierarchical" | "flat")
    {
        body = dot_trivia(rest).unwrap_or_default();
    }
    ["model", "views"].iter().any(|keyword| {
        body.strip_prefix(keyword)
            .and_then(dot_trivia)
            .is_some_and(|body| body.starts_with('{'))
    })
}

fn excalidraw_signature(source: &str) -> bool {
    if source.len() > 32 * 1024 {
        return false;
    }
    serde_json::from_str::<serde_json::Value>(source.trim_start_matches('\u{feff}')).is_ok_and(
        |value| {
            value.get("type").and_then(serde_json::Value::as_str) == Some("excalidraw")
                && value
                    .get("elements")
                    .is_some_and(serde_json::Value::is_array)
        },
    )
}

fn dbml_signature(source: &str) -> bool {
    if source.len() > 32 * 1024 {
        return false;
    }
    // The document itself must start as DBML, not merely contain a table in a
    // Markdown fence or quoted example. Generic enum declarations remain text.
    let first = source
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with("//"));
    let starts_dbml = first.is_some_and(|line| {
        let keyword = line.split_whitespace().next().unwrap_or_default();
        matches!(
            keyword.to_ascii_lowercase().as_str(),
            "table" | "project" | "enum" | "tablegroup" | "tablepartial"
        ) && line.contains('{')
    });
    starts_dbml
        && source.lines().take(32).any(|line| {
            let Some((keyword, rest)) = line.trim_start().split_once(char::is_whitespace) else {
                return false;
            };
            keyword.eq_ignore_ascii_case("table") && rest.contains('{')
        })
}

fn nomnoml_signature(source: &str) -> bool {
    if source.len() > 32 * 1024 {
        return false;
    }
    // Skip only source comments and compact #key: directives, preserving
    // ordinary Markdown headings and fences as document framing.
    let first = source
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("//"))
        .find(|line| !line.starts_with('#') || line.starts_with("# ") || !line.contains(':'));
    first.is_some_and(|line| {
        line.starts_with('[')
            && (nomnoml_relation(line) || line.ends_with(']') || line.ends_with('|') || line == "[")
    }) && source.lines().any(nomnoml_relation)
}

fn nomnoml_relation(line: &str) -> bool {
    let Some((left, rest)) = line.split_once(']') else {
        return false;
    };
    if !left.trim_start().starts_with('[') {
        return false;
    }
    let Some((relation, right)) = rest.split_once('[') else {
        return false;
    };
    let relation = relation.trim();
    !relation.is_empty()
        && relation.contains('-')
        && relation.chars().all(|c| {
            matches!(
                c,
                '-' | '<' | '>' | ':' | 'o' | '+' | '_' | '(' | ')' | ' ' | '\t'
            )
        })
        && right.contains(']')
}

fn pikchr_signature(source: &str) -> bool {
    if pikchr_shape(source.lines().next().unwrap_or_default(), false) {
        return true;
    }
    // A named file or box alone could be a configuration key. Require
    // a connection statement as well before claiming that kind of snippet.
    let mut lines = dot_trivia(source).unwrap_or_default().lines();
    let Some((name, object)) = lines.next().and_then(|line| line.split_once(':')) else {
        return false;
    };
    name.starts_with(|c: char| c.is_ascii_uppercase())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && pikchr_shape(object.trim_start(), true)
        && lines
            .map(str::trim_start)
            .any(|line| line.starts_with("arrow from ") || line.starts_with("line from "))
}

fn pikchr_shape(first: &str, named: bool) -> bool {
    let (word, rest) = first.split_once(char::is_whitespace).unwrap_or((first, ""));
    (matches!(word, "box" | "circle" | "ellipse" | "oval" | "cylinder")
        || named && matches!(word, "file" | "diamond"))
        && rest.trim_start().starts_with('"')
}

fn lini_signature(source: &str) -> bool {
    (source.starts_with('|') || source.starts_with('{'))
        && source.lines().take(16).any(lini_declaration)
}

fn d2_signature(source: &str) -> bool {
    source
        .lines()
        .next()
        .unwrap_or_default()
        .strip_prefix("direction:")
        .is_some_and(|value| matches!(value.trim(), "right" | "left" | "up" | "down"))
        && source
            .lines()
            .skip(1)
            .any(|line| line.contains("->") || line.contains("shape:"))
}

fn plantuml_signature(source: &str) -> bool {
    if source.len() > 32 * 1024 {
        return false;
    }
    let Some(first) = source
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('\''))
    else {
        return false;
    };
    let start = first.split_whitespace().next().unwrap_or_default();
    let Some(kind) = start.strip_prefix("@start") else {
        return false;
    };
    matches!(
        kind,
        "uml"
            | "mindmap"
            | "wbs"
            | "gantt"
            | "json"
            | "yaml"
            | "salt"
            | "chen"
            | "ebnf"
            | "timing"
            | "chart"
            | "packet"
            | "hcl"
    ) && source
        .lines()
        .any(|line| line.trim() == format!("@end{kind}"))
}

fn erd_signature(source: &str) -> bool {
    // Bracket headings alone overlap INI and prose. A complete canonical
    // cardinality relationship provides a distinctive extensionless hint.
    source.len() <= 32 * 1024
        && source.contains("--")
        && erd::parse(source).is_ok_and(|document| !document.relations.is_empty())
}

fn bytefield_signature(source: &str) -> bool {
    if source.len() > 32 * 1024 {
        return false;
    }
    let source = source.trim_start_matches('\u{feff}').trim_start();
    let first = source
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with(';'));
    if !first.is_some_and(|line| line.starts_with('(')) {
        return false;
    }
    // Only actual list heads are hints. Mentions in strings, comments, prose,
    // Markdown or generic EDN maps must not claim a diagram preview.
    let (mut quoted, mut escaped, mut comment, mut drawing) = (false, false, false, false);
    let mut chars = source.chars().peekable();
    while let Some(c) = chars.next() {
        if comment {
            comment = c != '\n';
        } else if escaped {
            escaped = false;
        } else if quoted {
            match c {
                '\\' => escaped = true,
                '"' => quoted = false,
                _ => {}
            }
        } else {
            match c {
                ';' => comment = true,
                '"' => quoted = true,
                '(' => {
                    let name: String = chars
                        .by_ref()
                        .take_while(|c| !c.is_whitespace() && *c != ')')
                        .collect();
                    drawing |= matches!(
                        name.as_str(),
                        "draw-box"
                            | "draw-boxes"
                            | "draw-related-boxes"
                            | "draw-column-headers"
                            | "draw-gap"
                    );
                }
                _ => {}
            }
        }
    }
    drawing && !quoted
}

fn goat_signature(source: &str) -> bool {
    if source.len() > 32 * 1024 {
        return false;
    }
    // Shared square boxes retain the SvgBob hint. Closed rounded/Unicode
    // frames provide a conservative GoAT hint without claiming prose or fences.
    let lines = source
        .trim()
        .lines()
        .take(129)
        .map(str::trim)
        .collect::<Vec<_>>();
    if lines.len() < 3 || lines.len() > 128 {
        return false;
    }
    let top = lines[0];
    let bottom = lines[lines.len() - 1];
    let corners = (
        top.chars().next(),
        top.chars().last(),
        bottom.chars().next(),
        bottom.chars().last(),
    );
    let frame = match corners {
        (Some('.'), Some('.'), Some('\''), Some('\'')) => top.contains('-') && bottom.contains('-'),
        (Some('╭' | '┌'), Some('╮' | '┐'), Some('╰' | '└'), Some('╯' | '┘')) => {
            top.contains('─') && bottom.contains('─')
        }
        _ => false,
    };
    frame
        && lines
            .iter()
            .skip(1)
            .take(lines.len() - 2)
            .any(|line| line.contains('|') || line.contains('│'))
}

/// Named fill tokens offered by the Ditaa character drawing tools.
pub const DITAA_TINTS: [&str; 6] = ["cBLU", "cGRE", "cYEL", "cPNK", "cRED", "cBLK"];

fn ascii_border(line: &str) -> bool {
    line.starts_with('+')
        && line.ends_with('+')
        && line.bytes().all(|byte| matches!(byte, b'+' | b'-' | b' '))
        && line.contains("--")
}

fn ditaa_signature(source: &str) -> bool {
    if source.starts_with("@startditaa") {
        return source.lines().any(|line| line.trim() == "@endditaa");
    }
    let mut lines = source.lines();
    let Some(top) = lines.next().filter(|line| ascii_border(line)) else {
        return false;
    };
    // A vertical wire can add a junction to the lower border. Check
    // the width instead of requiring the two edge strings to be equal.
    let mut tinted = false;
    for line in lines.map(str::trim) {
        if line.len() == top.len() && ascii_border(line) {
            return tinted;
        }
        if line.starts_with('|') && line.ends_with('|') {
            tinted |= line
                .split('|')
                .flat_map(str::split_whitespace)
                .any(|token| DITAA_TINTS.contains(&token));
        }
    }
    false
}

fn svgbob_signature(source: &str) -> bool {
    let first = source.lines().next().unwrap_or_default();
    ascii_border(first)
        && source.lines().skip(1).any(|line| line.trim() == first)
        && source.lines().any(|line| line.trim().starts_with('|'))
}

// A .bob gallery or circuit often starts with whitespace, a wire or an arc
// instead of a rectangular frame. Keep the stricter clipboard signature.
fn svgbob_file(source: &str) -> bool {
    let source = &source[..source.floor_char_boundary(source.len().min(32 * 1024))];
    let lines = source.lines().take(128);
    if source.trim_start().starts_with("o->")
        && lines
            .clone()
            .skip(1)
            .filter(|line| {
                line.matches([
                    '-', '.', '|', '_', '/', '\\', '(', ')', '\'', '─', '│', '═', '║',
                ])
                .nth(3)
                .is_some()
            })
            .nth(1)
            .is_some()
    {
        return true;
    }
    svgbob_signature(source.trim_start())
        || (lines
            .clone()
            .filter(|line| line.contains("+--") || line.contains("--+"))
            .nth(1)
            .is_some()
            && lines
                .filter(|line| line.matches('|').nth(1).is_some())
                .nth(1)
                .is_some())
}

fn lini_declaration(line: &str) -> bool {
    let Some(rest) = line.trim_start().strip_prefix('|') else {
        return false;
    };
    let Some((component, label)) = rest.split_once('|') else {
        return false;
    };
    let kind = component.split(['#', ' ', '.']).next().unwrap_or_default();
    matches!(kind, "box" | "text" | "row" | "column" | "circle")
        && label.trim_start().starts_with('"')
}

// Generic XML is claimed only by its actual, namespace-resolved root. A bounded
// prefix avoids materializing the document or reading beyond the source buffer.
fn bpmn_signature(source: &str) -> bool {
    xml_root_matches(
        source,
        Some(b"http://www.omg.org/spec/BPMN/20100524/MODEL"),
        &[b"definitions"],
    )
}

fn drawio_signature(source: &str) -> bool {
    xml_root_matches(source, None, &[b"mxfile", b"mxGraphModel"])
}

// Check the first real root only; a quoted/nested diagram is ordinary XML.
fn xml_root_matches(source: &str, namespace: Option<&[u8]>, names: &[&[u8]]) -> bool {
    use quick_xml::{events::Event, name::ResolveResult};
    let source = &source[..source.floor_char_boundary(source.len().min(32 * 1024))];
    let mut reader = quick_xml::NsReader::from_str(source.trim_start_matches('\u{feff}'));
    loop {
        match reader.read_resolved_event() {
            Ok((resolved, Event::Start(tag) | Event::Empty(tag))) => {
                let namespace_matches = match (namespace, resolved) {
                    (Some(expected), ResolveResult::Bound(actual)) => actual.as_ref() == expected,
                    (None, ResolveResult::Unbound) => true,
                    _ => false,
                };
                return namespace_matches && names.contains(&tag.local_name().as_ref());
            }
            Ok((_, Event::Decl(_) | Event::Comment(_) | Event::PI(_))) => (),
            Ok((_, Event::Text(text))) if text.iter().all(u8::is_ascii_whitespace) => (),
            _ => return false,
        }
    }
}

// Classify only the DOT header, not a guessed filename or arbitrary prose.
fn dot_signature(source: &str) -> bool {
    let source = &source[..source.floor_char_boundary(source.len().min(64 * 1024))];
    let Some(mut rest) = dot_trivia(source.trim_start_matches('\u{feff}')) else {
        return false;
    };
    for expected in ["strict", "graph"] {
        let end = rest
            .find(|value: char| !value.is_ascii_alphabetic())
            .unwrap_or(rest.len());
        let word = &rest[..end];
        if expected == "strict" && !word.eq_ignore_ascii_case("strict") {
            continue;
        }
        if expected == "graph"
            && !word.eq_ignore_ascii_case("graph")
            && !word.eq_ignore_ascii_case("digraph")
        {
            return false;
        }
        if rest[end..].starts_with(|value: char| value.is_alphanumeric() || value == '_') {
            return false;
        }
        let Some(next) = dot_trivia(&rest[end..]) else {
            return false;
        };
        rest = next;
    }
    if rest.starts_with('{') {
        return true;
    }
    // Quoted graph names may contain braces and escaped quotes, or concatenate
    // quoted parts. An opening brace inside a name is not a graph body.
    if rest.starts_with('"') {
        loop {
            let mut escaped = false;
            let mut after = None;
            for (index, value) in rest[1..].char_indices() {
                if escaped {
                    escaped = false;
                } else if value == '\\' {
                    escaped = true;
                } else if value == '"' {
                    after = Some(&rest[index + 2..]);
                    break;
                }
            }
            let Some(next) = after.and_then(dot_trivia) else {
                return false;
            };
            rest = next;
            if !rest.starts_with('+') {
                break;
            }
            let Some(next) = dot_trivia(&rest[1..]) else {
                return false;
            };
            rest = next;
            if !rest.starts_with('"') {
                return false;
            }
        }
    } else {
        let end = rest
            .find(|value: char| value.is_whitespace() || matches!(value, '{' | '/' | '#'))
            .unwrap_or(rest.len());
        if end == 0
            || !rest[..end].chars().all(|value| {
                value.is_alphanumeric() || matches!(value, '_' | '-' | '.') || !value.is_ascii()
            })
        {
            return false;
        }
        let Some(next) = dot_trivia(&rest[end..]) else {
            return false;
        };
        rest = next;
    }
    rest.starts_with('{')
}

fn dot_trivia(mut source: &str) -> Option<&str> {
    loop {
        source = source.trim_start();
        if let Some(comment) = source.strip_prefix("/*") {
            source = &comment[comment.find("*/")? + 2..];
        } else if source.starts_with("//") || source.starts_with('#') {
            source = source.split_once('\n')?.1;
        } else {
            return Some(source);
        }
    }
}

fn mermaid_signature(source: &str) -> bool {
    let mut end = source.len().min(64 * 1024);
    while !source.is_char_boundary(end) {
        end -= 1;
    }
    let prefix = &source[..end];
    let metadata = crate::markdown_metadata::parse(prefix);
    let body = &prefix[metadata.as_ref().map_or(0, |m| m.body_start)..];
    let Some(mermaid::Header {
        family: word,
        arguments: rest,
        line,
    }) = mermaid::header(body, usize::MAX)
    else {
        return false;
    };
    match word {
        "json" | "json-beta" if rest.is_empty() => {
            body[line.end..].trim_start().starts_with(['{', '['])
        }
        "yaml" | "yaml-beta" if rest.is_empty() => mermaid::yaml_signature(&body[line.end..]),
        "graph" | "flowchart" => rest
            .split(|value: char| value.is_whitespace() || value == ';')
            .next()
            .is_some_and(|direction| matches!(direction, "LR" | "RL" | "TD" | "TB" | "BT")),
        "pie" => rest.is_empty() || rest.starts_with("title ") || rest.starts_with("showData"),
        "sequenceDiagram" | "classDiagram" | "stateDiagram" | "stateDiagram-v2" | "erDiagram"
        | "quadrantChart" | "C4Context" | "C4Container" | "C4Component" | "C4Dynamic"
        | "C4Deployment" | "gitGraph" => true,
        h if h.eq_ignore_ascii_case("requirementDiagram") => true,
        "gantt" | "timeline" | "journey" | "mindmap" | "kanban" | "xychart" | "xychart-beta"
        | "block-beta" | "block" | "packet-beta" | "packet" | "architecture-beta" | "gitGraph:"
        | "sankey" | "sankey-beta" | "radar-beta" | "radar-beta:" | "treemap-beta" | "treemap"
        | "zenuml" | "cynefin-beta" | "eventmodeling" | "ishikawa-beta" | "railroad-beta"
        | "railroad-abnf-beta" | "railroad-ebnf-beta" | "railroad-peg-beta" | "treeView-beta"
        | "usecase-beta" | "venn-beta" | "wardley-beta" | "agentflow-beta" | "swimlane-beta" => {
            rest.is_empty() || rest.starts_with(';')
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_and_fence_aliases_remain_distinct() {
        for fence in ["dot", "mmd", "bob", "diagramsnet"] {
            assert!(Format::from_language(fence).is_some());
            assert!(Format::from_extension(fence).is_none());
        }
        for (extension, expected) in [
            ("c4plantuml", Format::Plantuml),
            ("vega-lite", Format::VegaLite),
        ] {
            assert_eq!(Format::from_language(extension), Some(expected));
            assert_eq!(Format::from_extension(extension), Some(expected));
        }
        for extension in ["gv", "pu", "iuml", "dio"] {
            assert!(Format::from_extension(extension).is_some());
            assert!(Format::from_language(extension).is_none());
        }
        assert_eq!(Format::from_language("PUML theme"), Some(Format::Plantuml));
        assert_eq!(Format::from_extension("PUML"), Some(Format::Plantuml));
    }

    #[test]
    fn edits_share_offsets_and_reject_partial_or_overlapping_replacements() {
        let source = "A → B\r\n";
        assert_eq!(
            apply_edits(
                source,
                vec![(6..7, "C"), (2..2, "1"), (0..1, "First"), (2..2, "2")]
            )
            .unwrap(),
            "First 12→ C\r\n"
        );
        for span in [3..5, 0..4, 4..12, 5..99, 1..6] {
            assert!(apply_edits(source, vec![(0..2, ""), (span, "x")]).is_err());
        }
    }

    #[test]
    fn bob_files_recognize_indented_wiring_without_claiming_clipboard_text() {
        let circuit = "\n  +---o-----+\n  |         |\n  |   +-----+\n  |   |\n  +---+\n";
        let path = Path::new("circuit.bob");
        assert_eq!(
            Format::from_source_path(path, circuit),
            Some(Format::Svgbob)
        );
        assert_eq!(Format::from_snippet(circuit), None);
        assert_eq!(Format::from_source_path(path, "A | B\n--|--\nC | D"), None);
    }

    #[test]
    fn shared_headers_require_unambiguous_file_syntax() {
        for (source, kind) in [
            ("diagram {group {A -> B;}}", Format::Blockdiag),
            ("diagram \"A { B\" {lane Client {A;}}", Format::Actdiag),
            ("{ A -> B [rightnote = \"yes\"]; }", Format::Seqdiag),
            (
                "{ colwidth = 32\n0-7: Header\n8-9: Flags\n}",
                Format::Packetdiag,
            ),
            ("{ * server 1; * server 2; }", Format::Rackdiag),
            (
                "{ // lane Person {\n network lan { A; B; } }",
                Format::Nwdiag,
            ),
        ] {
            assert_eq!(Format::from_source_extension("diag", source), Some(kind));
            assert_eq!(Format::from_snippet(source), None);
        }
        for source in [
            "diagram { A -> B; }",
            r#"diagnostics { network home { A } }"#,
            r#"{A [label = "lane Guest { a }"]; /* -> -> */}"#,
            r#"{"name":"A => B", "contents":"0-7: test"}"#,
        ] {
            assert_eq!(Format::from_source_extension("diag", source), None);
        }
        let scoped = "workspace {\n  !identifiers hierarchical\n // Scope\n model { }\n}";
        assert_eq!(
            Format::from_source_extension("dsl", scoped),
            Some(Format::Structurizr)
        );
        let plot = "o->  Network\n .----.\n | OK |\n '----'";
        assert_eq!(
            Format::from_source_extension("bob", plot),
            Some(Format::Svgbob)
        );
        assert_eq!(
            Format::from_source_extension("bob", "o-> pointer\nordinary text"),
            None
        );
    }

    #[test]
    fn ambiguous_ascii_and_packet_suffixes_keep_unrelated_sources_as_text() {
        let ascii = "+--------+\n| Source |\n+--------+\n";
        assert_eq!(Format::from_path(Path::new("diagram.bob")), None);
        assert_eq!(
            Format::from_source_path(Path::new("diagram.bob"), ascii),
            Some(Format::Svgbob)
        );
        assert_eq!(
            Format::from_source_path(Path::new("scene.bob"), "sphere { radius 1 }"),
            None
        );
        assert_eq!(Format::from_path(Path::new("program.bf")), None);
        assert_eq!(
            Format::from_source_path(Path::new("program.bf"), "+++++[>+++++<-]>."),
            None
        );
        assert_eq!(
            Format::from_source_path(Path::new("packet.bf"), "(draw-column-headers) (draw-box 0)"),
            Some(Format::Bytefield)
        );
        assert_eq!(Format::from_path(Path::new("symbols.sym")), None);
        assert_eq!(
            Format::from_source_path(Path::new("symbols.sym"), "0001:00000000 PublicSymbol"),
            None
        );
    }

    #[test]
    fn extended_diagram_sources_share_fences_paths_and_conservative_hints() {
        for (language, name) in [
            ("blockdiag", "pipeline.blockdiag"),
            ("seqdiag", "request.seqdiag"),
            ("actdiag", "review.actdiag"),
            ("nwdiag", "service.nwdiag"),
            ("packetdiag", "header.packetdiag"),
            ("rackdiag", "server.rackdiag"),
            ("ditaa", "pipeline.ditaa"),
            ("tikz", "native-tikz.tikz"),
            ("pgf", "native-pgf.pgf"),
            ("pgfplots", "native-pgfplots.pgfplots"),
            ("umlet", "umlet/class-relations.uxf"),
            ("symbolator", "entity.symbolator.vhdl"),
        ] {
            let format = Format::from_language(language).unwrap();
            let source = std::fs::read_to_string(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../docs/examples/diagrams")
                    .join(name),
            )
            .unwrap();
            assert_eq!(
                Format::from_source_path(Path::new(name), &source),
                Some(format),
                "{name}"
            );
            assert_eq!(
                Format::from_language(format.source_extension().unwrap()),
                Some(format)
            );
        }
        assert_eq!(Format::from_path(Path::new("ordinary.vhdl")), None);
        assert_eq!(
            Format::from_source_path(Path::new("interface.symbolator.vhdl"), "broken"),
            Some(Format::Symbolator)
        );
        assert_eq!(
            Format::source_extension_hint(Path::new("interface.symbolator.vhdl")),
            Some("symbolator")
        );
        for language in [
            "blockdiag",
            "seqdiag",
            "actdiag",
            "nwdiag",
            "packetdiag",
            "rackdiag",
        ] {
            let source = format!("// diagram\n{language} named {{ a -> b; }}");
            let format = Format::from_language(language);
            assert_eq!(Format::from_snippet(&source), format);
            assert_eq!(Format::from_source_extension("diag", &source), format);
        }
        assert_eq!(
            Format::from_source_extension("diag", "System diagnostic log\nerror: packetdiag"),
            None
        );
        assert_eq!(
            Format::from_source_extension("pgf", "PGF binary image header"),
            None
        );
        assert_eq!(
            Format::from_source_path(Path::new("image.pgf"), "PGF binary image header"),
            None
        );
        assert_eq!(
            Format::from_source_extension(
                "tex",
                r"\documentclass{article}\begin{document}hello\end{document}"
            ),
            None
        );
        assert_eq!(
            Format::from_source_extension("xml", "<diagram><name>ordinary</name></diagram>"),
            None
        );
        assert_eq!(
            Format::from_snippet("a quoted `blockdiag { a -> b; }` example"),
            None
        );
        assert_eq!(
            Format::from_snippet("@startditaa\n+---+\n| a |\n+---+\n@endditaa"),
            Some(Format::Ditaa)
        );
    }

    #[test]
    fn chart_schemas_compound_names_and_distinctive_clipboard_specs_share_routes() {
        let vega = include_str!("../../../docs/examples/diagrams/native-vega.vega.json");
        let lite = include_str!("../../../docs/examples/diagrams/native-vega-lite.vl.json");
        for (source, format, names) in [
            (
                vega,
                Format::Vega,
                vec!["chart.vega", "chart.vg.json", "chart.vega.json"],
            ),
            (
                lite,
                Format::VegaLite,
                vec!["chart.vegalite", "chart.vl.json", "chart.vega-lite.json"],
            ),
        ] {
            assert_eq!(Format::from_source_extension("json", source), Some(format));
            assert_eq!(Format::from_snippet(source), Some(format));
            for name in names {
                let path = Path::new(name);
                assert_eq!(Format::from_path(path), Some(format));
                assert_eq!(Format::from_source_path(path, source), Some(format));
                assert_eq!(
                    Format::from_source_extension(
                        Format::source_extension_hint(path).unwrap(),
                        "{"
                    ),
                    Some(format),
                    "malformed explicit charts retain editor identity"
                );
            }
        }
        assert_eq!(Format::from_language("vega-lite"), Some(Format::VegaLite));
        let implicit = r#"{"mark":"bar","encoding":{"x":{"field":"name","type":"nominal"}}}"#;
        assert_eq!(Format::from_snippet(implicit), Some(Format::VegaLite));
        for ordinary in [
            r#"{"mark":"John","encoding":"utf8"}"#,
            r#"{"layer":[{"mark":"reviewed","encoding":{}}]}"#,
            r#"{"$schema":"https://json-schema.org/schema","mark":"bar","encoding":{}}"#,
            "{",
        ] {
            assert_eq!(
                Format::from_source_extension("json", ordinary),
                None,
                "{ordinary}"
            );
        }
    }

    #[test]
    fn architecture_dsl_uses_content_hints_without_claiming_unrelated_dsl_or_json() {
        let source = include_str!("../../../docs/examples/diagrams/architecture.structurizr");
        for name in ["architecture.structurizr", "architecture.dsl"] {
            assert_eq!(
                Format::from_source_path(Path::new(name), source),
                Some(Format::Structurizr)
            );
        }
        assert_eq!(
            Format::from_language("structurizr"),
            Some(Format::Structurizr)
        );
        assert_eq!(Format::from_snippet(source), Some(Format::Structurizr));
        assert_eq!(
            Format::from_snippet(&format!("/* authored */\n{source}")),
            Some(Format::Structurizr)
        );
        assert_eq!(Format::from_extension("dsl"), None);
        assert_eq!(
            Format::from_source_extension("dsl", "workspace { projects { alpha } }"),
            None
        );
        assert_eq!(
            Format::from_snippet("workspace { projects { alpha } }"),
            None
        );
        assert_eq!(
            Format::from_source_extension("json", r#"{"workspace": {"model": {}}}"#),
            None
        );
        assert_eq!(Format::Structurizr.source_extension(), Some("structurizr"));
        assert_eq!(Format::Structurizr.name(), "Structurizr");
    }

    #[test]
    fn drawio_routes_explicit_files_and_only_distinctive_xml_roots() {
        let source =
            include_str!("../../../vendor/document-svg-drawio/tests/fixtures/basic.drawio");
        for name in [
            "drawing.drawio",
            "drawing.dio",
            "drawing.DRAWIO.XML",
            "drawing.dio.xml",
        ] {
            let path = std::path::Path::new(name);
            assert_eq!(Format::from_source_path(path, source), Some(Format::Drawio));
            let hint = if name == "drawing.dio" {
                "dio"
            } else {
                "drawio"
            };
            assert_eq!(Format::source_extension_hint(path), Some(hint));
        }
        for language in ["drawio", "diagramsnet"] {
            assert_eq!(Format::from_language(language), Some(Format::Drawio));
        }
        for source in [
            source,
            "<?xml version=\"1.0\"?><!-- test --><mxGraphModel><root/></mxGraphModel>",
        ] {
            assert_eq!(
                Format::from_source_extension("xml", source),
                Some(Format::Drawio)
            );
            assert_eq!(Format::from_snippet(source), Some(Format::Drawio));
        }
        for source in [
            "<ordinary><mxfile/></ordinary>",
            "text <mxfile/>",
            "<mxlibrary/>",
            "<mxfile xmlns=\"urn:unrelated\"/>",
            "<svg/>",
        ] {
            assert_eq!(Format::from_source_extension("xml", source), None);
            assert_eq!(Format::from_source_extension("dio", source), None);
            assert_eq!(Format::from_snippet(source), None);
        }
    }

    #[test]
    fn plantuml_aliases_and_complete_clipboard_blocks_share_the_native_format() {
        for language in ["plantuml", "puml", "c4plantuml"] {
            assert_eq!(Format::from_language(language), Some(Format::Plantuml));
        }
        for extension in ["plantuml", "puml", "pu", "iuml"] {
            assert_eq!(Format::from_extension(extension), Some(Format::Plantuml));
        }
        for kind in ["uml", "json", "mindmap", "salt"] {
            let source = format!("@start{kind}\ncontent\n@end{kind}");
            assert_eq!(Format::from_snippet(&source), Some(Format::Plantuml));
            assert_eq!(
                Format::from_snippet(&format!("```plantuml\n{source}\n```")),
                None
            );
        }
        for source in [
            "@startuml\nAlice -> Bob",
            "Alice -> Bob",
            "A prose note mentions @startuml",
            "@startumlSuffix\n@endumlSuffix",
        ] {
            assert_eq!(Format::from_snippet(source), None, "{source}");
        }
    }

    #[test]
    fn erd_routes_canonical_schemas_and_keeps_er_master_xml_and_markdown_separate() {
        let schema = "[Person]\n*name\n[Place]\n*id\nPerson *--1 Place\n";
        assert_eq!(Format::from_snippet(schema), Some(Format::Erd));
        assert_eq!(Format::from_language("erd"), Some(Format::Erd));
        for extension in ["er", "erd"] {
            assert_eq!(
                Format::from_source_extension(extension, schema),
                Some(Format::Erd)
            );
            assert_eq!(
                Format::from_source_extension(extension, "<?xml version=\"1.0\"?><diagram/>"),
                None
            );
            assert_eq!(
                Format::from_source_path(Path::new(&format!("eclipse.{extension}")), "<diagram>"),
                None
            );
        }
        for source in [
            "[Person]\nname",
            "[Section]\nkey=value",
            "# Title\n```erd\n[Person]\n```",
            "[A]\nA 1--1 Missing",
        ] {
            assert_eq!(Format::from_snippet(source), None, "{source}");
        }
    }

    #[test]
    fn bytefield_signatures_disambiguate_clojure_data_without_claiming_quoted_examples() {
        assert_eq!(Format::from_extension("bytefield"), Some(Format::Bytefield));
        assert_eq!(Format::from_extension("edn"), None);
        assert_eq!(Format::from_source_extension("clj", "(draw-box 0)"), None);
        assert_eq!(Format::from_language("bytefield"), Some(Format::Bytefield));
        for source in [
            "(draw-box 0)",
            ";; packet\n(def boxes-per-row 4)\n(draw-column-headers)",
            "(doseq [v (range 4)] (draw-box v))",
        ] {
            assert_eq!(
                Format::from_snippet(source),
                Some(Format::Bytefield),
                "{source}"
            );
            assert_eq!(
                Format::from_source_extension("edn", source),
                Some(Format::Bytefield)
            );
            assert_eq!(
                Format::from_source_path(Path::new("packet.bytefield"), source),
                Some(Format::Bytefield)
            );
        }
        for source in [
            "{:message \"(draw-box 0)\"}",
            ";; (draw-box 0)",
            "(println \"(draw-box 0)\")",
            "(def x 42)",
            "# Packet\n```bytefield\n(draw-box 0)\n```",
        ] {
            assert_eq!(Format::from_snippet(source), None, "{source}");
            assert_eq!(
                Format::from_source_extension("edn", source),
                None,
                "{source}"
            );
        }
    }

    #[test]
    fn goat_signatures_use_complete_frames_without_stealing_square_boxes_or_markdown() {
        assert_eq!(Format::from_extension("GOAT"), Some(Format::Goat));
        assert_eq!(Format::from_language("goat"), Some(Format::Goat));
        assert_eq!(Format::Goat.source_extension(), Some("goat"));
        for source in [".----.\n| hi |\n'----'", "╭────╮\n│ hi │\n╰────╯"]
        {
            assert_eq!(Format::from_snippet(source), Some(Format::Goat));
            assert_eq!(
                Format::from_snippet(&format!("```goat\n{source}\n```")),
                None
            );
        }
        assert_eq!(
            Format::from_snippet("+----+\n| hi |\n+----+"),
            Some(Format::Svgbob)
        );
        for source in [".----.", "...\nwords\n'---'", "ordinary text"] {
            assert_eq!(Format::from_snippet(source), None);
        }
    }

    #[test]
    fn fenced_markdown_keeps_its_document_route_instead_of_a_raw_diagram_hint() {
        for (language, body) in [
            ("nomnoml", "[Source] -> [Preview]"),
            ("dbml", "Table users { id int [pk] }"),
        ] {
            for prefix in [
                "",
                "# Schema overview\n\n",
                "Here is the design.\n\n",
                "[Reference](https://example.com)\n\n",
                "---\ntitle: Schema\n---\n\n",
            ] {
                let source = format!("{prefix}```{language}\n{body}\n```\n");
                assert_eq!(Format::from_snippet(&source), None, "{source}");
                assert!(
                    matches!(crate::ClipItem::from_text(source.clone()).payload, crate::ClipPayload::Markdown(text) if text == source)
                );
            }
        }
    }

    #[test]
    fn dbml_files_fences_and_table_snippets_do_not_claim_generic_enum_source() {
        assert_eq!(Format::from_extension("DBML"), Some(Format::Dbml));
        assert_eq!(Format::from_language("dbml"), Some(Format::Dbml));
        assert_eq!(Format::Dbml.source_extension(), Some("dbml"));
        assert_eq!(
            Format::from_snippet(
                "// Schema\nProject sample { database_type: 'PostgreSQL' }\nTable users { id int }"
            ),
            Some(Format::Dbml)
        );

        let mapping = "\u{feff} <?xml version='1.0'?><Database xmlns='http://schemas.microsoft.com/linqtosql/dbml/2007'/>";
        assert_eq!(
            Format::from_source_path(Path::new("legacy.DBML"), mapping),
            None
        );
        assert_eq!(Format::from_source_extension("dbml", "<Database"), None);
        assert_eq!(crate::syntax::detect_language(mapping, Some("dbml")), "xml");
        assert_eq!(
            Format::from_source_path(Path::new("draft.dbml"), "Table broken {"),
            Some(Format::Dbml)
        );

        assert_eq!(
            Format::from_snippet("// schema\nTable users { id int [pk] }"),
            Some(Format::Dbml)
        );
        for text in [
            "enum Color { Red }",
            "Table of contents",
            "table users",
            "CREATE TABLE users (id int)",
        ] {
            assert_eq!(Format::from_snippet(text), None, "{text}");
        }
    }

    #[test]
    fn nomnoml_names_and_distinctive_relations_route_without_claiming_markdown_links() {
        for extension in ["nomnoml", "noml", "NOMNOML"] {
            assert_eq!(Format::from_extension(extension), Some(Format::Nomnoml));
            assert_eq!(Format::from_language(extension), Some(Format::Nomnoml));
        }
        assert_eq!(Format::Nomnoml.source_extension(), Some("nomnoml"));
        assert_eq!(
            Format::from_snippet("// Figure\n#direction: right\n[Source] -> [Preview]"),
            Some(Format::Nomnoml)
        );

        for source in [
            "[Source] -> [Preview]",
            "// example\n[<actor>User] -:> [System]",
        ] {
            assert_eq!(Format::from_snippet(source), Some(Format::Nomnoml));
        }
        for source in [
            "[text](url) -> [other](url)",
            "- [x] a task",
            "[single label]",
            "// [A] -> [B]",
            "#direction: right",
        ] {
            assert_eq!(Format::from_snippet(source), None, "{source}");
        }
    }

    #[test]
    fn drawing_signatures_do_not_claim_ordinary_json_or_incomplete_clipboard_data() {
        let source = r#"{"type":"excalidraw","version":2,"elements":[]}"#;
        assert_eq!(
            Format::from_source_extension("json", source),
            Some(Format::Excalidraw)
        );
        assert_eq!(Format::from_snippet(source), Some(Format::Excalidraw));
        for name in [
            "drawing.excalidraw",
            "drawing.excalidraw.json",
            "drawing.EXCALIDRAW.JSON",
        ] {
            let path = Path::new(name);
            assert_eq!(Format::source_extension_hint(path), Some("excalidraw"));
            assert_eq!(
                Format::from_source_path(path, "invalid draft"),
                Some(Format::Excalidraw)
            );
        }
        assert_eq!(
            Format::source_extension_hint(Path::new("plain.json")),
            Some("json")
        );
        assert_eq!(
            Format::source_extension_hint(Path::new("scope.wavejson")),
            Some("wavejson")
        );

        assert_eq!(
            Format::from_extension("excalidraw"),
            Some(Format::Excalidraw)
        );
        assert_eq!(
            Format::from_language("excalidraw"),
            Some(Format::Excalidraw)
        );
        for text in [
            r#"{"type":"excalidraw","elements":"ordinary value"}"#,
            r#"{"type":"excalidraw""#,
            r#"{"elements":[]}"#,
        ] {
            assert_eq!(Format::from_snippet(text), None);
        }
    }

    #[test]
    fn clipboard_recognizes_named_pikchr_and_colored_ditaa_examples_without_the_suffix() {
        for (source, format) in [
            (
                include_str!("../../../docs/examples/diagrams/batch.pikchr"),
                Format::Pikchr,
            ),
            (
                include_str!("../../../docs/examples/diagrams/pipeline.ditaa"),
                Format::Ditaa,
            ),
        ] {
            assert_eq!(Format::from_snippet(source), Some(format));
            let windows = source.replace('\n', "\r\n");
            assert_eq!(
                Format::from_snippet(&format!("\u{feff}{windows}")),
                Some(format)
            );
            assert_eq!(Format::from_snippet(&format!("```\n{source}\n```")), None);
        }
        for tint in DITAA_TINTS {
            let grid = format!("+------+\n|{tint} A|\n+------+");
            assert_eq!(Format::from_snippet(&grid), Some(Format::Ditaa));
            assert_eq!(
                Format::from_source_extension("bob", &grid),
                Some(Format::Svgbob)
            );
        }
        assert_eq!(
            Format::from_snippet("+------+\n|cREDit|\n+------+"),
            Some(Format::Svgbob)
        );
        for other in [
            "Title: file \"README\"",
            "# A heading\nbox \"Example\"",
            "read: box \"files\"\narrow from start to end",
            "+------+\n| cRED |",
            "+------+\n| data |\n+--+---+\n| cRED |",
            "module test(input a, output b); endmodule",
        ] {
            assert_eq!(Format::from_snippet(other), None, "{other}");
        }
    }

    #[test]
    fn clipboard_diagrams_use_distinctive_bounded_signatures() {
        for (source, format) in [
            ("flowchart LR\nA[Source] --> B[Preview]", Format::Mermaid),
            ("digraph { a -> b }", Format::Graphviz),
            (
                "<definitions xmlns='http://www.omg.org/spec/BPMN/20100524/MODEL'/>",
                Format::Bpmn,
            ),
            ("box \"Read\"; arrow; circle \"Think\"", Format::Pikchr),
            ("|box#read| \"Read\"\nread -> next", Format::Lini),
            ("direction: right\na -> b", Format::D2),
            ("+----+\n|Hi! |\n+----+", Format::Svgbob),
        ] {
            assert_eq!(Format::from_snippet(source), Some(format), "{source}");
            assert_eq!(
                Format::from_snippet(&format!("\u{feff}\n{source}\n")),
                Some(format)
            );
            assert_eq!(
                Format::from_extension(format.source_extension().unwrap()),
                Some(format)
            );
        }
        for source in [
            "a -> b",
            "A graph of the results.",
            "direction: right",
            "box(1, 2)",
            "| Name | Value |\n| --- | --- |\n| box | 3 |",
            "<definitions xmlns='urn:other'/>",
            "```mermaid\nflowchart LR\nA-->B\n```",
            "fn main() { println!(\"a -> b\"); }",
        ] {
            assert_eq!(Format::from_snippet(source), None, "{source}");
        }
        assert_eq!(Format::from_snippet(&"x".repeat(256 * 1024 + 1)), None);
        assert_eq!(Format::from_snippet("digraph { a -> b }\0"), None);
    }

    #[test]
    fn bpmn_xml_detection_requires_the_resolved_root_namespace() {
        let namespace = "http://www.omg.org/spec/BPMN/20100524/MODEL";
        for source in [
            format!("<definitions xmlns='{namespace}'/>"),
            format!("<?xml version='1.0'?><!-- hi --><p:definitions xmlns:p='{namespace}'/>"),
        ] {
            assert_eq!(
                Format::from_source_extension("xml", &source),
                Some(Format::Bpmn)
            );
        }
        for source in [
            "<definitions/>",
            "<definitions xmlns='urn:other'/>",
            "<root><definitions xmlns='http://www.omg.org/spec/BPMN/20100524/MODEL'/></root>",
            "<!DOCTYPE definitions><definitions/>",
        ] {
            assert_eq!(Format::from_source_extension("xml", source), None);
        }
        assert_eq!(Format::from_extension("bpmn2"), Some(Format::Bpmn));
        assert_eq!(Format::from_language("bpmn"), Some(Format::Bpmn));
    }

    #[test]
    fn dot_files_require_graph_headers_instead_of_claiming_word_templates() {
        for source in [
            "digraph { a -> b }",
            "GRAPH network { a -- b }",
            "\u{feff}/* note */ strict // note\ndigraph G { a -> b }",
            "# 1 \"graph.dot\"\ndigraph \"Name { brace }\" + \"More\" { a -> b }",
            "graph .25 { a -- b }",
        ] {
            assert_eq!(
                Format::from_source_path(Path::new("graph.dot"), source),
                Some(Format::Graphviz),
                "{source}"
            );
        }
        for source in [
            "Word template",
            "graph theory notes",
            "digraphical text {sample}",
            "digraph \"a { b\"",
            "/* unclosed",
            "graph name is ordinary prose { text }",
        ] {
            assert_eq!(
                Format::from_source_path(Path::new("template.dot"), source),
                None,
                "{source}"
            );
        }
        assert_eq!(Format::from_extension("dot"), None);
        assert_eq!(Format::from_extension("graphviz"), Some(Format::Graphviz));
    }
    #[test]
    fn diagram_header_skips_complete_directives_and_preserves_original_coordinates() {
        let intro = "\u{feff}---\r\ntitle: graph\r\n---\r\n%% comment\r\n%%{init: {\r\n 'theme': 'dark'\r\n}}%%\r\n";
        let line = "   gitGraph LR:\r\n";
        let s = format!("{intro}{line}  commit");
        let h = mermaid::header(&s, 80).unwrap();
        assert_eq!(h.family, "gitGraph");
        assert_eq!(h.arguments, "LR:");
        assert_eq!(h.line, intro.len()..intro.len() + line.len());
        assert!(mermaid::header(&s, 5).is_none());
    }

    #[test]
    fn mmd_files_need_diagram_headers_instead_of_extension_only_detection() {
        for source in [
            "json\n{\"order\": 12}",
            "json-beta\n[1, 2, 3]",
            "json\n{}",
            "yaml\nservice: api",
            "yaml-beta\n# routes\n- /orders",
            "eventmodeling\ntf 01 ui Shop",
            "treeView-beta\n  root",
            "railroad-ebnf-beta\n  version = core",
            "wardley-beta\ntitle Map",
            "venn-beta\n  set A:1",
            "ishikawa-beta\n  Cause",
            "gitGraph:\n  commit",
            "sankey\nFarms,Market,4",
            "radar-beta:\n  axis a,b,c",
            "treemap\n  \"Root\"\n    \"Leaf\": 1",
            "requirementdiagram\n    requirement Link {\n        id: R1\n    }",
            "flowchart LR; A-->B",
            "sequenceDiagram\nAlice->>Bob: Hi",
            "---\ntitle: Example\n---\n%% comment\nflowchart TD\nA-->B",
            "%%{init: {\n 'theme': 'dark'\n}}%%\npie title Shares\n\"A\" : 20",
        ] {
            assert_eq!(
                Format::from_source_path(Path::new("example.mmd"), source),
                Some(Format::Mermaid)
            );
        }
        for source in [
            "# Ordinary Markdown\n\nC4Container is a diagram type.",
            "pie recipes\n========",
            "sankey diagrams in Markdown\n========",
            "eventmodeling overview\n========",
            "%%{init: {\nflowchart LR\n",
            "json\nan essay about data",
            "yaml\nhttps://example.org",
            "{\"order\": 42}",
            "service: api",
            "graph theory introduction",
            "```mermaid\nflowchart LR\nA-->B\n```",
        ] {
            assert_eq!(
                Format::from_source_path(Path::new("example.mmd"), source),
                None
            );
        }
    }
}
