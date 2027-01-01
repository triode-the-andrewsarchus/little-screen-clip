/// Bundled Sublime Syntax definition for configuration formats (TOML, INI, KDL, etc.).
pub const CONFIG_SUBLIME_SYNTAX: &str = include_str!("config.sublime-syntax");

/// Shared schema grammar for Cap'n Proto definitions.
pub const CAPNP_SUBLIME_SYNTAX: &str = include_str!("capnp.sublime-syntax");

/// Bundled Sublime Syntax definition for TypeScript and TSX formats.
pub const TYPESCRIPT_SUBLIME_SYNTAX: &str = include_str!("typescript.sublime-syntax");

/// Bundled Pikchr syntax for source and fenced-block editing.
pub const PIKCHR_SUBLIME_SYNTAX: &str = include_str!("pikchr.sublime-syntax");
/// Bundled ASCII diagram syntax for source and fenced-block editing.
pub const SVGBOB_SUBLIME_SYNTAX: &str = include_str!("svgbob.sublime-syntax");

/// Bundled Mermaid source grammar shared with native diagram editors.
pub const MERMAID_SUBLIME_SYNTAX: &str = include_str!("mermaid.sublime-syntax");

/// Bundled Lini source grammar shared with native diagram editors.
pub const LINI_SUBLIME_SYNTAX: &str = include_str!("lini.sublime-syntax");

/// Bundled DOT source grammar shared with native graph editors.
pub const GRAPHVIZ_SUBLIME_SYNTAX: &str = include_str!("graphviz.sublime-syntax");
/// Native D2 source highlighting, shared by document and standalone editors.
pub const D2_SUBLIME_SYNTAX: &str = include_str!("d2.sublime-syntax");

/// BPMN XML highlighting for native source/live-preview sessions.
pub const BPMN_SUBLIME_SYNTAX: &str = include_str!("bpmn.sublime-syntax");

/// YAML highlighting for native harness source/live-preview sessions.
pub const WIREVIZ_SUBLIME_SYNTAX: &str = include_str!("wireviz.sublime-syntax");

/// JSON5 highlighting shared by data files and WaveJSON source editing.
pub const JSON5_SUBLIME_SYNTAX: &str = include_str!("json5.sublime-syntax");

/// WaveJSON source highlighting, including JSON5 comments and single quotes.
pub const WAVEDROM_SUBLIME_SYNTAX: &str = include_str!("wavedrom.sublime-syntax");

/// JSON highlighting for native drawing sources.
pub const EXCALIDRAW_SUBLIME_SYNTAX: &str = include_str!("excalidraw.sublime-syntax");

/// Nomnoml classifiers, relations, comments and layout directives.
pub const NOMNOML_SUBLIME_SYNTAX: &str = include_str!("nomnoml.sublime-syntax");

/// Database schema declarations and inert SQL expressions.
pub const DBML_SUBLIME_SYNTAX: &str = include_str!("dbml.sublime-syntax");

/// Fixed-grid ASCII and Unicode diagram highlighting.
pub const GOAT_SUBLIME_SYNTAX: &str = include_str!("goat.sublime-syntax");

/// Bytefield's Clojure drawing forms and data literals.
pub const BYTEFIELD_SUBLIME_SYNTAX: &str = include_str!("bytefield.sublime-syntax");

/// Erd schema names, keys, options and participation syntax.
pub const ERD_SUBLIME_SYNTAX: &str = include_str!("erd.sublime-syntax");

/// PlantUML directives, entities, messages and preprocessing forms.
pub const PLANTUML_SUBLIME_SYNTAX: &str = include_str!("plantuml.sublime-syntax");

/// Native architecture DSL highlighting for source/live-preview sessions.
pub const STRUCTURIZR_SUBLIME_SYNTAX: &str = include_str!("structurizr.sublime-syntax");

/// XML highlighting for native mxGraph source/live-preview sessions.
pub const DRAWIO_SUBLIME_SYNTAX: &str = include_str!("drawio.sublime-syntax");

/// JSON highlighting for canonical visualization specifications.
pub const VEGA_SUBLIME_SYNTAX: &str = include_str!("vega.sublime-syntax");
/// JSON highlighting for high-level visualization specifications.
pub const VEGA_LITE_SUBLIME_SYNTAX: &str = include_str!("vegalite.sublime-syntax");

/// Shared native diagram grammars used by both screen and desktop source views.
pub const DIAGRAM_SYNTAX_DEFINITIONS: &[&str] = &[
    NOMNOML_SUBLIME_SYNTAX,
    DBML_SUBLIME_SYNTAX,
    GOAT_SUBLIME_SYNTAX,
    BYTEFIELD_SUBLIME_SYNTAX,
    ERD_SUBLIME_SYNTAX,
    PLANTUML_SUBLIME_SYNTAX,
    PIKCHR_SUBLIME_SYNTAX,
    SVGBOB_SUBLIME_SYNTAX,
    LINI_SUBLIME_SYNTAX,
    GRAPHVIZ_SUBLIME_SYNTAX,
    D2_SUBLIME_SYNTAX,
    BPMN_SUBLIME_SYNTAX,
    DRAWIO_SUBLIME_SYNTAX,
    STRUCTURIZR_SUBLIME_SYNTAX,
    VEGA_SUBLIME_SYNTAX,
    VEGA_LITE_SUBLIME_SYNTAX,
    include_str!("blockdiag.sublime-syntax"),
    include_str!("seqdiag.sublime-syntax"),
    include_str!("actdiag.sublime-syntax"),
    include_str!("nwdiag.sublime-syntax"),
    include_str!("packetdiag.sublime-syntax"),
    include_str!("rackdiag.sublime-syntax"),
    include_str!("ditaa.sublime-syntax"),
    include_str!("tikz.sublime-syntax"),
    include_str!("umlet.sublime-syntax"),
    include_str!("symbolator.sublime-syntax"),
    WIREVIZ_SUBLIME_SYNTAX,
    WAVEDROM_SUBLIME_SYNTAX,
    EXCALIDRAW_SUBLIME_SYNTAX,
    MERMAID_SUBLIME_SYNTAX,
];
