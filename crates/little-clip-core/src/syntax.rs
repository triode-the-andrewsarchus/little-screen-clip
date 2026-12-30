//! Programming and markup language detection heuristics.
//!
//! Classifies plain text and code snippets into language tags (`rs`, `py`, `c`, `cpp`, `java`, `sh`, `json`, etc.)
//! using file extension hints, shebang lines, structural markers, and precomputed Bayesian token frequencies.

use std::path::Path;

#[path = "syntax/classifier.rs"]
mod classifier;
mod highlight;

pub use highlight::{
    SYNTAX_WITH_NEWLINES, SYNTAX_WITHOUT_NEWLINES, THEME_SET, build_syntax_set, highlight_syntax,
};

pub use classifier::classify_snippet;

/// Detects the programming or markup language from an optional file extension hint
/// and content heuristics, prioritizing common languages: Python, C/C++, Rust, Java, Bash, etc.
pub fn detect_language(content: &str, ext_hint: Option<&str>) -> &'static str {
    // 1. If explicit extension hint is provided, normalize and map it
    if let Some(lang) = check_extension_hint(ext_hint) {
        return if matches!(lang, "dbml" | "erd")
            && crate::diagram::Format::from_source_extension(lang, content).is_none()
        {
            "xml"
        } else {
            lang
        };
    }

    let trimmed = content.trim();
    if trimmed.is_empty() {
        return "txt";
    }

    // 2. Shebang line check (e.g. #!/usr/bin/env python3, #!/bin/bash)
    if let Some(lang) = check_shebang(trimmed) {
        return lang;
    }

    // 3. Fast structural checks
    if let Some(lang) = check_structural_format(trimmed) {
        return lang;
    }

    // 4. Prose check (detects natural language sentences, contractions, and prose words)
    if is_prose_text(trimmed) {
        return "txt";
    }

    // 5. Precomputed statistical classifier with popularity prior (trained on Linguist corpus)
    if let Some(lang) = classify_snippet(trimmed) {
        return lang;
    }

    // 6. Fallback heuristics for short snippets
    check_snippet_fallback(trimmed).unwrap_or("txt")
}

fn check_extension_hint(ext_hint: Option<&str>) -> Option<&'static str> {
    let ext = ext_hint?;
    map_extension_to_language(ext.trim().trim_start_matches('.'))
}

fn check_shebang(trimmed: &str) -> Option<&'static str> {
    if !trimmed.starts_with("#!") {
        return None;
    }
    let first_line = trimmed.lines().next()?.to_lowercase();
    if first_line.contains("python") {
        Some("py")
    } else if first_line.contains("bash")
        || first_line.contains("/sh")
        || first_line.contains("zsh")
    {
        Some("sh")
    } else if first_line.contains("node")
        || first_line.contains("deno")
        || first_line.contains("bun")
    {
        Some("js")
    } else if first_line.contains("ruby") {
        Some("rb")
    } else if first_line.contains("perl") {
        Some("pl")
    } else if first_line.contains("elixir") {
        Some("ex")
    } else if first_line.contains("julia") {
        Some("jl")
    } else if first_line.contains("pwsh") || first_line.contains("powershell") {
        Some("ps1")
    } else if first_line.contains("rscript") {
        Some("r")
    } else if first_line.contains("groovy") {
        Some("groovy")
    } else if first_line.contains("scala") {
        Some("scala")
    } else if first_line.contains("fish") {
        Some("fish")
    } else if first_line.contains("nu") {
        Some("nu")
    } else if first_line.contains("murex") {
        Some("sh")
    } else if first_line.contains("lua") {
        Some("lua")
    } else if first_line.contains("tcl") || first_line.contains("wish") {
        Some("tcl")
    } else if first_line.contains("awk") {
        Some("awk")
    } else {
        None
    }
}

const MAX_JSON_SNIFF_BYTES: usize = 2 * 1024 * 1024;

fn check_structural_format(trimmed: &str) -> Option<&'static str> {
    let bytes = trimmed.as_bytes();
    let json_container = matches!(
        (bytes.first(), bytes.last()),
        (Some(b'{'), Some(b'}')) | (Some(b'['), Some(b']'))
    );
    if json_container
        && bytes.len() <= MAX_JSON_SNIFF_BYTES
        && serde_json::from_str::<serde::de::IgnoredAny>(trimmed).is_ok()
    {
        return Some("json");
    }

    if trimmed.starts_with("<!DOCTYPE")
        || trimmed.starts_with("<html")
        || trimmed.starts_with("<?xml")
    {
        return Some("html");
    }

    if trimmed.starts_with("---") && trimmed.contains(": ") {
        return Some("yaml");
    }

    if (trimmed.starts_with("[package]")
        || trimmed.starts_with("[dependencies]")
        || trimmed.starts_with("[workspace]"))
        && trimmed.contains('=')
    {
        return Some("toml");
    }

    None
}

fn check_snippet_fallback(trimmed: &str) -> Option<&'static str> {
    if trimmed.contains("fn ") || trimmed.contains("println!") {
        Some("rs")
    } else if trimmed.contains("def ") || trimmed.contains("print(") {
        Some("py")
    } else if trimmed.contains("#include") || trimmed.contains("printf(") {
        Some("c")
    } else if trimmed.contains("echo ") || trimmed.contains("export ") {
        Some("sh")
    } else if trimmed.contains("public class") || trimmed.contains("System.out.") {
        Some("java")
    } else if trimmed.contains("Console.WriteLine") || trimmed.contains("using System;") {
        Some("cs")
    } else if trimmed.contains("Write-Host") || trimmed.contains("Get-Process") {
        Some("ps1")
    } else if trimmed.contains("@echo off") {
        Some("bat")
    } else if trimmed.contains("defmodule ") {
        Some("ex")
    } else if trimmed.contains("-module(") {
        Some("erl")
    } else if trimmed.contains("(defn ") || trimmed.contains("(ns ") {
        Some("clj")
    } else if trimmed.contains("putStrLn ") {
        Some("hs")
    } else if trimmed.contains("@import(\"std\")") {
        Some("zig")
    } else if trimmed.contains("import std.stdio;") {
        Some("d")
    } else if trimmed.contains("fun ") {
        Some("kt")
    } else {
        None
    }
}

/// Returns true if the text exhibits clear prose structure without code characteristics.
pub fn is_prose_text(trimmed: &str) -> bool {
    // 1. Structural code symbols
    // Code almost universally uses braces, statement terminators, or code operators.
    const CODE_SYMBOLS: &[&str] = &[
        "{", "}", ";", "->", "=>", "::", "==", "!=", ":=", "+=", "-=", "*=", "/=", "&&", "||",
        "<<", ">>",
    ];
    if CODE_SYMBOLS.iter().any(|&s| trimmed.contains(s)) {
        return false;
    }

    // 2. Line-start code prefixes / keywords
    const CODE_LINE_PREFIXES: &[&str] = &[
        "fn ",
        "pub ",
        "def ",
        "class ",
        "import ",
        "from ",
        "#include",
        "include ",
        "package ",
        "func ",
        "var ",
        "val ",
        "let ",
        "const ",
        "struct ",
        "enum ",
        "type ",
        "interface ",
        "pragma ",
        "SELECT ",
        "INSERT ",
        "UPDATE ",
        "DELETE ",
        "CREATE ",
        "ALTER ",
        "DROP ",
        "echo ",
        "export ",
        "sub ",
        "public ",
        "private ",
        "protected ",
        "template ",
        "namespace ",
        "module ",
        "global ",
        "section ",
        "program ",
        "IDENTIFICATION DIVISION",
        "PROCEDURE DIVISION",
        "ENVIRONMENT DIVISION",
        "DATA DIVISION",
        "cmake_minimum_required",
        "\\documentclass",
        "\\begin",
        "terraform ",
        "syntax =",
        "contract ",
        "resource ",
    ];

    for line in trimmed.lines() {
        let l = line.trim();
        if CODE_LINE_PREFIXES.iter().any(|&p| l.starts_with(p)) {
            return false;
        }
        if l.starts_with("//") || l.starts_with("/*") || l.starts_with("(*") || l.starts_with("#!")
        {
            return false;
        }
    }

    // 3. Sentence endings, contractions, or Latin lorem ipsum vocabulary
    let has_sentence_end = trimmed.lines().any(|l| {
        let trimmed_line = l.trim_end();
        trimmed_line.ends_with('.')
            || trimmed_line.ends_with('?')
            || trimmed_line.ends_with('!')
            || trimmed_line.ends_with(".\"")
            || trimmed_line.ends_with("?\"")
            || trimmed_line.ends_with("!\"")
    });

    let has_contraction = trimmed.contains('\'') || trimmed.contains('’');

    const LOREM_WORDS: &[&str] = &[
        "lorem",
        "ipsum",
        "dolor",
        "sit",
        "amet",
        "consectetur",
        "adipiscing",
        "elit",
        "sed",
        "eiusmod",
        "tempor",
        "incididunt",
        "labore",
        "dolore",
        "magna",
        "aliqua",
    ];
    let lower = trimmed.to_ascii_lowercase();
    let has_lorem = LOREM_WORDS.iter().any(|&w| lower.contains(w));

    if has_sentence_end || has_contraction || has_lorem {
        return true;
    }

    // Plain text without any function call '(' or assignment '='
    let words_count = trimmed.split_whitespace().count();
    if words_count >= 1 && !trimmed.contains('(') && !trimmed.contains('=') {
        return true;
    }

    false
}

// Direct language identifiers and filename suffixes are separate input domains.
struct LanguageSpec {
    id: &'static str,
    name: &'static str,
    extensions: &'static [&'static str],
    fallback: &'static str,
    fallback_aliases: &'static [&'static str],
}

impl LanguageSpec {
    const fn new(
        id: &'static str,
        name: &'static str,
        extensions: &'static [&'static str],
        fallback: &'static str,
        fallback_aliases: &'static [&'static str],
    ) -> Self {
        Self {
            id,
            name,
            extensions,
            fallback,
            fallback_aliases,
        }
    }
}

static LANGUAGES: &[LanguageSpec] = &[
    LanguageSpec::new("actdiag", "ActDiag", &["actdiag"], "txt", &[]),
    LanguageSpec::new("agda", "Agda", &["agda"], "hs", &[]),
    LanguageSpec::new("ahk", "AutoHotkey", &["ahk", "ah2"], "bat", &[]),
    LanguageSpec::new("apl", "APL", &["apl"], "txt", &[]),
    LanguageSpec::new("asm", "Assembly", &["asm", "s"], "c", &[]),
    LanguageSpec::new("awk", "AWK", &["awk"], "c", &[]),
    LanguageSpec::new("bat", "Batch", &["bat", "cmd"], "txt", &[]),
    LanguageSpec::new("bazel", "Bazel", &["bzl", "bazel"], "py", &["bzl"]),
    LanguageSpec::new("bf", "Brainfuck", &["bf"], "txt", &[]),
    LanguageSpec::new("blockdiag", "BlockDiag", &["blockdiag"], "txt", &[]),
    LanguageSpec::new("bpmn", "BPMN", &["bpmn", "bpmn2"], "xml", &["bpmn2"]),
    LanguageSpec::new("bytefield", "Bytefield", &["bytefield"], "txt", &[]),
    LanguageSpec::new("c", "C", &["c", "h"], "txt", &[]),
    LanguageSpec::new(
        "clj",
        "Clojure",
        &["clj", "cljs", "cljc", "edn"],
        "txt",
        &[],
    ),
    LanguageSpec::new("cmake", "CMake", &["cmake"], "make", &[]),
    LanguageSpec::new("cobol", "COBOL", &["cob", "cbl"], "txt", &[]),
    LanguageSpec::new("coffee", "CoffeeScript", &["coffee"], "js", &[]),
    LanguageSpec::new(
        "cpp",
        "C++",
        &["cpp", "cc", "cxx", "hpp", "hxx", "c++"],
        "txt",
        &[],
    ),
    LanguageSpec::new("cr", "Crystal", &["cr"], "rb", &[]),
    LanguageSpec::new("cs", "C#", &["cs", "csx"], "cs", &["csx"]),
    LanguageSpec::new("csh", "C Shell", &["tcsh", "csh"], "sh", &["tcsh"]),
    LanguageSpec::new("css", "CSS", &["css", "scss", "sass", "less"], "txt", &[]),
    LanguageSpec::new("cy", "Cyber", &["cy"], "py", &[]),
    LanguageSpec::new("d", "D", &["d", "di"], "d", &[]),
    LanguageSpec::new("d2", "D2", &["d2"], "txt", &[]),
    LanguageSpec::new("dart", "Dart", &["dart"], "java", &[]),
    LanguageSpec::new("dbml", "DBML", &["dbml"], "txt", &[]),
    LanguageSpec::new("diff", "Diff", &["diff", "patch"], "txt", &[]),
    LanguageSpec::new("ditaa", "Ditaa", &["ditaa"], "txt", &[]),
    LanguageSpec::new("elm", "Elm", &["elm"], "hs", &[]),
    LanguageSpec::new("elv", "Elvish", &["elv"], "sh", &[]),
    LanguageSpec::new("erd", "Erd", &["er", "erd"], "txt", &[]),
    LanguageSpec::new("erl", "Erlang", &["erl", "hrl"], "txt", &[]),
    LanguageSpec::new("ex", "Elixir", &["ex", "exs"], "rb", &["exs"]),
    LanguageSpec::new("excalidraw", "Excalidraw", &["excalidraw"], "json", &[]),
    LanguageSpec::new("fish", "Fish", &["fish"], "sh", &[]),
    LanguageSpec::new("forth", "Forth", &["fth", "4th"], "txt", &[]),
    LanguageSpec::new(
        "fortran",
        "Fortran",
        &["f", "for", "f90", "f95"],
        "pas",
        &["f", "for", "f90", "f95"],
    ),
    LanguageSpec::new("fs", "F#", &["fs", "fsi", "fsx"], "ml", &["fsi", "fsx"]),
    LanguageSpec::new("futhark", "Futhark", &["fut"], "hs", &[]),
    LanguageSpec::new(
        "glsl",
        "GLSL",
        &["glsl", "vert", "frag", "geom", "comp"],
        "cpp",
        &["vert", "frag"],
    ),
    LanguageSpec::new("go", "Go", &["go"], "txt", &[]),
    LanguageSpec::new("goat", "GoAT", &["goat"], "txt", &[]),
    LanguageSpec::new("graphql", "GraphQL", &["graphql", "gql"], "js", &["gql"]),
    LanguageSpec::new(
        "graphviz",
        "Graphviz",
        &["dot", "gv", "graphviz"],
        "txt",
        &[],
    ),
    LanguageSpec::new("groovy", "Groovy", &["groovy", "gvy", "gradle"], "txt", &[]),
    LanguageSpec::new("hack", "Hack", &["hack"], "java", &[]),
    LanguageSpec::new("hlsl", "HLSL", &["hlsl", "fx", "fxh"], "cpp", &[]),
    LanguageSpec::new("hs", "Haskell", &["hs", "lhs"], "txt", &[]),
    LanguageSpec::new("html", "HTML", &["html", "htm", "xhtml"], "txt", &[]),
    LanguageSpec::new("hx", "Haxe", &["hx"], "java", &[]),
    LanguageSpec::new("idr", "Idris", &["idr"], "hs", &[]),
    LanguageSpec::new(
        "ini",
        "Configuration",
        &[
            "ini",
            "cfg",
            "conf",
            "env",
            "service",
            "timer",
            "mount",
            "target",
            "path",
            "socket",
            "rules",
            "desktop",
            "properties",
            "editorconfig",
            "gitconfig",
            "gitmodules",
        ],
        "yaml",
        &["cfg", "conf", "env"],
    ),
    LanguageSpec::new("janet", "Janet", &["janet"], "lisp", &[]),
    LanguageSpec::new("java", "Java", &["java"], "txt", &[]),
    LanguageSpec::new("jl", "Julia", &["jl"], "py", &[]),
    LanguageSpec::new("js", "JavaScript", &["js", "mjs", "cjs", "jsx"], "txt", &[]),
    LanguageSpec::new("json", "JSON", &["json"], "txt", &[]),
    LanguageSpec::new("json5", "JSON5", &["json5"], "json", &[]),
    LanguageSpec::new("kdl", "KDL", &["kdl"], "yaml", &[]),
    LanguageSpec::new("koka", "Koka", &["kk"], "hs", &[]),
    LanguageSpec::new("kt", "Kotlin", &["kt", "kts"], "java", &["kts"]),
    LanguageSpec::new("lean", "Lean", &["lean"], "hs", &[]),
    LanguageSpec::new("lini", "Lini", &["lini"], "txt", &[]),
    LanguageSpec::new("lisp", "Lisp", &["lisp", "lsp", "cl", "el"], "lisp", &[]),
    LanguageSpec::new("llvm", "LLVM IR", &["ll"], "c", &[]),
    LanguageSpec::new("lua", "Lua", &["lua"], "txt", &[]),
    LanguageSpec::new("matlab", "MATLAB", &["matlab"], "txt", &[]),
    LanguageSpec::new("md", "Markdown", &["md", "markdown", "mmd"], "txt", &[]),
    LanguageSpec::new("mermaid", "Mermaid", &["mermaid"], "txt", &[]),
    LanguageSpec::new("metal", "Metal", &["metal"], "cpp", &[]),
    LanguageSpec::new("ml", "OCaml", &["ml", "mli"], "txt", &[]),
    LanguageSpec::new("moon", "MoonScript", &["moon"], "rb", &[]),
    LanguageSpec::new("move", "Move", &["move"], "cpp", &[]),
    LanguageSpec::new("nim", "Nim", &["nim"], "py", &[]),
    LanguageSpec::new("nix", "Nix", &["nix"], "yaml", &[]),
    LanguageSpec::new("nomnoml", "Nomnoml", &["nomnoml", "noml"], "txt", &[]),
    LanguageSpec::new("noul", "Noulith", &["noul"], "py", &[]),
    LanguageSpec::new("nu", "Nushell", &["nu"], "sh", &[]),
    LanguageSpec::new("nwdiag", "NwDiag", &["nwdiag"], "txt", &[]),
    LanguageSpec::new("objc", "Objective-C", &["m", "mm"], "m", &["mm"]),
    LanguageSpec::new("odin", "Odin", &["odin"], "c", &[]),
    LanguageSpec::new("packetdiag", "PacketDiag", &["packetdiag"], "txt", &[]),
    LanguageSpec::new("pascal", "Pascal", &["pas", "pp", "p", "dpr"], "pas", &[]),
    LanguageSpec::new("php", "PHP", &["php"], "txt", &[]),
    LanguageSpec::new("pikchr", "Pikchr", &["pikchr"], "txt", &[]),
    LanguageSpec::new("pl", "Perl", &["pl", "pm", "t"], "txt", &[]),
    LanguageSpec::new(
        "plantuml",
        "PlantUML",
        &["plantuml", "puml", "pu", "iuml", "c4plantuml"],
        "txt",
        &[],
    ),
    LanguageSpec::new("proto", "Protobuf", &["proto"], "cpp", &[]),
    LanguageSpec::new("ps1", "PowerShell", &["ps1", "psm1"], "sh", &["psm1"]),
    LanguageSpec::new("purs", "PureScript", &["purs"], "hs", &[]),
    LanguageSpec::new("py", "Python", &["py", "pyw", "python"], "txt", &[]),
    LanguageSpec::new("r", "R", &["r", "rprofile"], "txt", &[]),
    LanguageSpec::new("rackdiag", "RackDiag", &["rackdiag"], "txt", &[]),
    LanguageSpec::new("raku", "Raku", &["raku", "rakumod"], "pl", &[]),
    LanguageSpec::new("rb", "Ruby", &["rb", "ruby"], "txt", &[]),
    LanguageSpec::new("re", "ReScript", &["re", "rei"], "ml", &[]),
    LanguageSpec::new("red", "Red", &["red", "reds"], "rb", &[]),
    LanguageSpec::new("roc", "Roc", &["roc"], "hs", &[]),
    LanguageSpec::new("rs", "Rust", &["rs"], "txt", &[]),
    LanguageSpec::new("scala", "Scala", &["scala", "sc", "sbt"], "txt", &[]),
    LanguageSpec::new("scallop", "Scallop", &["scallop"], "c", &[]),
    LanguageSpec::new(
        "scm",
        "Scheme",
        &["rkt", "scm", "ss"],
        "lisp",
        &["rkt", "ss"],
    ),
    LanguageSpec::new("seqdiag", "SeqDiag", &["seqdiag"], "txt", &[]),
    LanguageSpec::new("sh", "Bash", &["sh", "bash", "zsh", "ksh"], "txt", &[]),
    LanguageSpec::new("sol", "Solidity", &["sol"], "cpp", &[]),
    LanguageSpec::new("sql", "SQL", &["sql"], "txt", &[]),
    LanguageSpec::new("structurizr", "Structurizr", &["structurizr"], "txt", &[]),
    LanguageSpec::new("svgbob", "SvgBob", &["svgbob"], "txt", &[]),
    LanguageSpec::new("swift", "Swift", &["swift"], "rs", &[]),
    LanguageSpec::new("symbolator", "Symbolator", &["symbolator"], "txt", &[]),
    LanguageSpec::new("tcl", "Tcl", &["tcl"], "tcl", &[]),
    LanguageSpec::new(
        "tex",
        "TeX / LaTeX",
        &["tex", "ltx", "sty", "cls", "bib"],
        "tex",
        &[],
    ),
    LanguageSpec::new(
        "tf",
        "Terraform / HCL",
        &["tf", "hcl", "tfvars"],
        "yaml",
        &["hcl"],
    ),
    LanguageSpec::new("thrift", "Thrift", &["thrift"], "cpp", &[]),
    LanguageSpec::new(
        "tikz",
        "TikZ / PGF",
        &["tikz", "pgf", "pgfplots"],
        "txt",
        &[],
    ),
    LanguageSpec::new("toml", "TOML", &["toml"], "yaml", &[]),
    LanguageSpec::new(
        "ts",
        "TypeScript",
        &["ts", "tsx", "mts", "cts"],
        "js",
        &["tsx", "mts", "cts"],
    ),
    LanguageSpec::new(
        "txt",
        "Text",
        &["txt", "text", "log", "dsl", "diag", "bob"],
        "txt",
        &[],
    ),
    LanguageSpec::new("umlet", "UMLet", &["umlet", "uxf"], "txt", &[]),
    LanguageSpec::new("unison", "Unison", &["u"], "hs", &[]),
    LanguageSpec::new(
        "vb",
        "Visual Basic",
        &["bas", "bi", "vb", "vbs"],
        "pas",
        &["vbs"],
    ),
    LanguageSpec::new("vega", "Vega", &["vega"], "txt", &[]),
    LanguageSpec::new(
        "vegalite",
        "Vega-Lite",
        &["vegalite", "vega-lite"],
        "txt",
        &[],
    ),
    LanguageSpec::new("verilog", "Verilog", &["v"], "c", &[]),
    LanguageSpec::new("vhdl", "VHDL", &["vhd", "vhdl"], "c", &["vhd"]),
    LanguageSpec::new("vim", "Vim script", &["vim", "vimrc"], "txt", &[]),
    LanguageSpec::new("vult", "Vult", &["vult"], "c", &[]),
    LanguageSpec::new("wat", "WebAssembly", &["wat", "wasm"], "lisp", &[]),
    LanguageSpec::new("wavedrom", "WaveDrom", &[], "json", &[]),
    LanguageSpec::new(
        "wavejson",
        "WaveDrom",
        &["wavejson", "wavedrom"],
        "json",
        &[],
    ),
    LanguageSpec::new("wireviz", "WireViz", &["wireviz"], "yaml", &[]),
    LanguageSpec::new("wolfram", "Wolfram", &["wl", "wls"], "txt", &[]),
    LanguageSpec::new("wren", "Wren", &["wren"], "py", &[]),
    LanguageSpec::new(
        "xml",
        "XML",
        &["xml", "svg", "xsd", "drawio", "dio", "diagramsnet"],
        "txt",
        &[],
    ),
    LanguageSpec::new("xsh", "Xonsh", &["xsh"], "sh", &[]),
    LanguageSpec::new("yaml", "YAML", &["yaml", "yml"], "txt", &[]),
    LanguageSpec::new("zig", "Zig", &["zig"], "c", &[]),
];

/// Maps standard file extensions to syntect language identifiers.
pub fn map_extension_to_language(ext: &str) -> Option<&'static str> {
    LANGUAGES
        .iter()
        .find(|spec| {
            spec.extensions
                .iter()
                .any(|suffix| suffix.eq_ignore_ascii_case(ext))
        })
        .map(|spec| spec.id)
}

/// Returns a human-friendly display name for a language identifier.
pub fn language_display_name(lang: &str) -> &'static str {
    LANGUAGES
        .iter()
        .find(|spec| spec.id == lang)
        .map_or("Text", |spec| spec.name)
}

/// Bundled Sublime Syntax definition for configuration formats (TOML, INI, KDL, etc.).
pub const CONFIG_SUBLIME_SYNTAX: &str = include_str!("syntax/config.sublime-syntax");

/// Bundled Sublime Syntax definition for TypeScript and TSX formats.
pub const TYPESCRIPT_SUBLIME_SYNTAX: &str = include_str!("syntax/typescript.sublime-syntax");

/// Bundled Pikchr syntax for source and fenced-block editing.
pub const PIKCHR_SUBLIME_SYNTAX: &str = include_str!("syntax/pikchr.sublime-syntax");
/// Bundled ASCII diagram syntax for source and fenced-block editing.
pub const SVGBOB_SUBLIME_SYNTAX: &str = include_str!("syntax/svgbob.sublime-syntax");

/// Bundled Mermaid source grammar shared with native diagram editors.
pub const MERMAID_SUBLIME_SYNTAX: &str = include_str!("syntax/mermaid.sublime-syntax");

/// Bundled Lini source grammar shared with native diagram editors.
pub const LINI_SUBLIME_SYNTAX: &str = include_str!("syntax/lini.sublime-syntax");

/// Bundled DOT source grammar shared with native graph editors.
pub const GRAPHVIZ_SUBLIME_SYNTAX: &str = include_str!("syntax/graphviz.sublime-syntax");
/// Native D2 source highlighting, shared by document and standalone editors.
pub const D2_SUBLIME_SYNTAX: &str = include_str!("syntax/d2.sublime-syntax");

/// BPMN XML highlighting for native source/live-preview sessions.
pub const BPMN_SUBLIME_SYNTAX: &str = include_str!("syntax/bpmn.sublime-syntax");

/// YAML highlighting for native harness source/live-preview sessions.
pub const WIREVIZ_SUBLIME_SYNTAX: &str = include_str!("syntax/wireviz.sublime-syntax");

/// JSON5 highlighting shared by data files and WaveJSON source editing.
pub const JSON5_SUBLIME_SYNTAX: &str = include_str!("syntax/json5.sublime-syntax");

/// WaveJSON source highlighting, including JSON5 comments and single quotes.
pub const WAVEDROM_SUBLIME_SYNTAX: &str = include_str!("syntax/wavedrom.sublime-syntax");

/// JSON highlighting for native drawing sources.
pub const EXCALIDRAW_SUBLIME_SYNTAX: &str = include_str!("syntax/excalidraw.sublime-syntax");

/// Nomnoml classifiers, relations, comments and layout directives.
pub const NOMNOML_SUBLIME_SYNTAX: &str = include_str!("syntax/nomnoml.sublime-syntax");

/// Database schema declarations and inert SQL expressions.
pub const DBML_SUBLIME_SYNTAX: &str = include_str!("syntax/dbml.sublime-syntax");

/// Fixed-grid ASCII and Unicode diagram highlighting.
pub const GOAT_SUBLIME_SYNTAX: &str = include_str!("syntax/goat.sublime-syntax");

/// Bytefield's Clojure drawing forms and data literals.
pub const BYTEFIELD_SUBLIME_SYNTAX: &str = include_str!("syntax/bytefield.sublime-syntax");

/// Erd schema names, keys, options and participation syntax.
pub const ERD_SUBLIME_SYNTAX: &str = include_str!("syntax/erd.sublime-syntax");

/// PlantUML directives, entities, messages and preprocessing forms.
pub const PLANTUML_SUBLIME_SYNTAX: &str = include_str!("syntax/plantuml.sublime-syntax");

/// Native architecture DSL highlighting for source/live-preview sessions.
pub const STRUCTURIZR_SUBLIME_SYNTAX: &str = include_str!("syntax/structurizr.sublime-syntax");

/// XML highlighting for native mxGraph source/live-preview sessions.
pub const DRAWIO_SUBLIME_SYNTAX: &str = include_str!("syntax/drawio.sublime-syntax");

/// JSON highlighting for canonical visualization specifications.
pub const VEGA_SUBLIME_SYNTAX: &str = include_str!("syntax/vega.sublime-syntax");
/// JSON highlighting for high-level visualization specifications.
pub const VEGA_LITE_SUBLIME_SYNTAX: &str = include_str!("syntax/vegalite.sublime-syntax");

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
    include_str!("syntax/blockdiag.sublime-syntax"),
    include_str!("syntax/seqdiag.sublime-syntax"),
    include_str!("syntax/actdiag.sublime-syntax"),
    include_str!("syntax/nwdiag.sublime-syntax"),
    include_str!("syntax/packetdiag.sublime-syntax"),
    include_str!("syntax/rackdiag.sublime-syntax"),
    include_str!("syntax/ditaa.sublime-syntax"),
    include_str!("syntax/tikz.sublime-syntax"),
    include_str!("syntax/umlet.sublime-syntax"),
    include_str!("syntax/symbolator.sublime-syntax"),
    WIREVIZ_SUBLIME_SYNTAX,
    WAVEDROM_SUBLIME_SYNTAX,
    EXCALIDRAW_SUBLIME_SYNTAX,
    MERMAID_SUBLIME_SYNTAX,
];

/// Maps a language identifier to a compatible fallback language in syntect's default syntax set.
pub fn syntect_fallback(lang: &str) -> &'static str {
    LANGUAGES
        .iter()
        .find(|spec| spec.id == lang || spec.fallback_aliases.contains(&lang))
        .map_or("txt", |spec| spec.fallback)
}

/// Checks if a file path has an extension associated with plain text, code, or markup.
pub fn is_code_file(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .and_then(map_extension_to_language)
        .is_some()
}

const CODE_PREFIXES: &[&str] = &[
    "#include",
    "#define",
    "#pragma",
    "#ifdef",
    "#ifndef",
    "import ",
    "from ",
    "package ",
    "use std::",
    "pub fn ",
    "int main(",
    "void main(",
];

fn is_code_indicator(l: &str) -> bool {
    if CODE_PREFIXES.iter().any(|p| l.starts_with(p)) {
        return true;
    }
    if l.starts_with("def ") && l.ends_with(':') {
        return true;
    }
    if l.starts_with("class ") && (l.ends_with(':') || l.ends_with('{')) {
        return true;
    }
    if l.starts_with("fn ") && l.contains('(') {
        return true;
    }
    false
}

fn is_heading_line(l: &str) -> bool {
    let offset = if l.starts_with("### ") {
        Some(4)
    } else if l.starts_with("## ") {
        Some(3)
    } else if l.starts_with("# ") {
        Some(2)
    } else {
        None
    };

    offset
        .and_then(|idx| l.chars().nth(idx))
        .map(|c| c.is_alphanumeric())
        .unwrap_or(false)
}

fn is_list_line(l: &str) -> bool {
    l.len() > 3 && (l.starts_with("- ") || l.starts_with("* ") || l.starts_with("+ "))
}

fn is_link_line(l: &str) -> bool {
    l.contains("](") && l.contains('[') && l.contains(')')
}

fn is_quote_line(l: &str) -> bool {
    l == ">" || l.starts_with("> ")
}

fn is_table_pipe_line(l: &str) -> bool {
    (l.contains('|') && l.trim_matches('|').contains('|'))
        || (l.starts_with('|') && l.ends_with('|') && l.len() >= 2)
}

fn is_table_separator_line(l: &str) -> bool {
    if !l.contains('|') || !l.contains('-') {
        return false;
    }
    let cells: Vec<&str> = l.trim_matches('|').split('|').collect();
    !cells.is_empty()
        && cells.iter().all(|cell| {
            let trimmed = cell.trim();
            let dashes = trimmed.trim_start_matches(':').trim_end_matches(':');
            !dashes.is_empty()
                && dashes.bytes().all(|b| b == b'-')
                && (dashes.len() >= 2 || cells.len() >= 2)
        })
}

#[derive(Default)]
struct MarkdownSignalCounter {
    fence_count: usize,
    heading_count: usize,
    list_count: usize,
    link_count: usize,
    quote_count: usize,
    table_pipe_count: usize,
    table_sep_count: usize,
}

impl MarkdownSignalCounter {
    fn is_markdown(&self) -> bool {
        if self.fence_count >= 2 {
            return true;
        }
        if self.table_sep_count >= 1 && self.table_pipe_count >= 2 {
            return true;
        }
        if self.heading_count >= 1
            && (self.list_count >= 1
                || self.link_count >= 1
                || self.fence_count >= 1
                || self.quote_count >= 1
                || self.table_sep_count >= 1)
        {
            return true;
        }
        self.heading_count >= 2 && self.list_count >= 1
    }

    fn record_line(&mut self, line: &str) {
        if is_heading_line(line) {
            self.heading_count += 1;
        } else if is_list_line(line) {
            self.list_count += 1;
        } else if is_quote_line(line) {
            self.quote_count += 1;
        } else if is_table_separator_line(line) {
            self.table_sep_count += 1;
            self.table_pipe_count += 1;
        } else if is_table_pipe_line(line) {
            self.table_pipe_count += 1;
        } else if is_link_line(line) {
            self.link_count += 1;
        }
    }
}

/// Returns true if the text exhibits strong Markdown structural signals and is not code.
pub fn detect_markdown_text(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.starts_with("#!") {
        return false;
    }

    let mut in_fence = false;
    let mut signals = MarkdownSignalCounter::default();

    for line in trimmed.lines() {
        let l = line.trim();
        if l.starts_with("```") {
            in_fence = !in_fence;
            signals.fence_count += 1;
            continue;
        }

        if in_fence {
            continue;
        }

        if is_code_indicator(l) {
            return false;
        }

        signals.record_line(l);
    }

    signals.is_markdown()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn erd_extension_hints_preserve_er_master_xml_highlighting() {
        assert_eq!(detect_language("[Person]\nname", Some("er")), "erd");
        assert_eq!(detect_language("<diagram/>", Some("erd")), "xml");
    }

    #[test]
    fn test_extension_mapping() {
        assert_eq!(detect_language("", Some("rs")), "rs");
        assert_eq!(detect_language("", Some(".py")), "py");
        assert_eq!(detect_language("", Some("cpp")), "cpp");
        assert_eq!(detect_language("", Some("java")), "java");
        assert_eq!(detect_language("", Some("sh")), "sh");
        assert_eq!(detect_language("", Some("json")), "json");
        assert_eq!(detect_language("fn main() {}", Some(".TXT")), "txt");
        assert_eq!(detect_language("fn main() {}", Some("text")), "txt");
        assert!(is_code_file(Path::new("notes.txt")));
        assert!(is_code_file(Path::new("notes.TXT")));
        assert!(is_code_file(Path::new("notes.text")));
        assert!(!is_code_file(Path::new("photo.png")));
    }

    #[test]
    fn file_strip_guide_covers_registered_language_extensions() {
        let names: std::collections::HashSet<_> =
            include_str!("../../../docs/File Manager/file-strips-user.md")
                .lines()
                .filter(|line| line.starts_with('|'))
                .filter_map(|line| line.split('|').nth(2))
                .flat_map(str::split_whitespace)
                .filter_map(|name| name.strip_prefix('.'))
                .collect();
        for spec in LANGUAGES {
            for extension in spec.extensions {
                assert!(
                    names.contains(extension),
                    "missing .{extension} in the strip guide"
                );
            }
        }
    }

    #[test]
    fn syntax_catalog_preserves_extension_and_fallback_aliases() {
        let mut extensions = std::collections::HashSet::new();
        for spec in LANGUAGES {
            assert_eq!(language_display_name(spec.id), spec.name);
            assert_eq!(syntect_fallback(spec.id), spec.fallback);
            for extension in spec.extensions {
                assert!(
                    extensions.insert(*extension),
                    "duplicate extension {extension}"
                );
                assert_eq!(
                    map_extension_to_language(&extension.to_ascii_uppercase()),
                    Some(spec.id)
                );
            }
        }

        assert_eq!(map_extension_to_language("el"), Some("lisp"));
        assert_eq!(syntect_fallback("el"), "txt");
        assert_eq!(syntect_fallback("tsx"), "js");
        assert_eq!(language_display_name("wavedrom"), "WaveDrom");
        assert_eq!(map_extension_to_language("wavedrom"), Some("wavejson"));
    }

    #[test]
    fn json_sniff_checks_complete_objects_within_the_byte_limit() {
        assert_eq!(
            check_structural_format(r#"{"nested":[null,true,{"number":1}]}"#),
            Some("json")
        );
        assert_eq!(check_structural_format(r#"{"first":1} {"second":2}"#), None);
        assert_eq!(check_structural_format(r#"[1,]"#), None);
        let oversized = format!(r#"["{}"]"#, "x".repeat(MAX_JSON_SNIFF_BYTES));
        assert_eq!(check_structural_format(&oversized), None);
        assert_eq!(detect_language(&oversized, Some(".JSON")), "json");
    }

    #[test]
    fn test_shebang_detection() {
        assert_eq!(
            detect_language("#!/usr/bin/env python3\nprint('hello')", None),
            "py"
        );
        assert_eq!(detect_language("#!/bin/bash\necho hello", None), "sh");
        assert_eq!(
            detect_language("#!/usr/bin/env node\nconsole.log(1)", None),
            "js"
        );
    }

    #[test]
    fn test_rust_heuristic() {
        let code = "pub fn calculate_sum(a: i32, b: i32) -> i32 {\n    let mut x = a;\n    println!(\"{}\", x);\n    x + b\n}";
        assert_eq!(detect_language(code, None), "rs");
    }

    #[test]
    fn test_python_heuristic() {
        let code = "def fetch_records(client, query):\n    results = client.execute(query)\n    for r in results:\n        print(r)\n    return results";
        assert_eq!(detect_language(code, None), "py");
    }

    #[test]
    fn test_c_heuristic() {
        let code = "#include <stdio.h>\n\nint main(int argc, char** argv) {\n    printf(\"Hello, %s\\n\", argv[1]);\n    return 0;\n}";
        assert_eq!(detect_language(code, None), "c");
    }

    #[test]
    fn test_cpp_heuristic() {
        let code = "#include <iostream>\n#include <vector>\n\nint main() {\n    std::vector<int> nums = {1, 2, 3};\n    std::cout << nums.size() << std::endl;\n    return 0;\n}";
        assert_eq!(detect_language(code, None), "cpp");
    }

    #[test]
    fn test_java_heuristic() {
        let code = "package com.example;\n\npublic class Application {\n    public static void main(String[] args) {\n        System.out.println(\"Running...\");\n    }\n}";
        assert_eq!(detect_language(code, None), "java");
    }

    #[test]
    fn test_bash_heuristic() {
        let code = "export APP_ENV=production\nif [ -f /tmp/lock ]; then\n    echo \"Locked\"\n    exit 1\nfi\necho \"Starting...\"\nchmod +x ./bin/run";
        assert_eq!(detect_language(code, None), "sh");
    }

    #[test]
    fn test_json_and_structural() {
        assert_eq!(
            detect_language("{\"name\": \"test\", \"version\": 1}", None),
            "json"
        );
        assert_eq!(
            detect_language(
                "<!DOCTYPE html><html><body><h1>Hello</h1></body></html>",
                None
            ),
            "html"
        );
    }

    #[test]
    fn test_phase1_languages() {
        // Extension tests
        assert_eq!(detect_language("", Some("cs")), "cs");
        assert_eq!(detect_language("", Some("kt")), "kt");
        assert_eq!(detect_language("", Some("dart")), "dart");
        assert_eq!(detect_language("", Some("scala")), "scala");
        assert_eq!(detect_language("", Some("pl")), "pl");
        assert_eq!(detect_language("", Some("r")), "r");
        assert_eq!(detect_language("", Some("jl")), "jl");
        assert_eq!(detect_language("", Some("ps1")), "ps1");
        assert_eq!(detect_language("", Some("bat")), "bat");
        assert_eq!(detect_language("", Some("ex")), "ex");
        assert_eq!(detect_language("", Some("erl")), "erl");
        assert_eq!(detect_language("", Some("clj")), "clj");
        assert_eq!(detect_language("", Some("hs")), "hs");
        assert_eq!(detect_language("", Some("zig")), "zig");
        assert_eq!(detect_language("", Some("groovy")), "groovy");
        assert_eq!(detect_language("", Some("d")), "d");

        // Shebang tests
        assert_eq!(
            detect_language("#!/usr/bin/env perl\nuse strict;", None),
            "pl"
        );
        assert_eq!(
            detect_language("#!/usr/bin/env elixir\nIO.puts(1)", None),
            "ex"
        );
        assert_eq!(
            detect_language("#!/usr/bin/env julia\nprintln(1)", None),
            "jl"
        );
        assert_eq!(
            detect_language("#!/usr/bin/pwsh\nWrite-Host 1", None),
            "ps1"
        );

        // Snippet / Heuristic tests
        assert_eq!(
            detect_language(
                "using System;\nnamespace App {\n    class Program {\n        static void Main() { Console.WriteLine(\"hi\"); }\n    }\n}",
                None
            ),
            "cs"
        );
        assert_eq!(
            detect_language(
                "fun main() {\n    val message = \"hello\"\n    println(message)\n}",
                None
            ),
            "kt"
        );
        assert_eq!(
            detect_language(
                "import 'package:flutter/material.dart';\nclass MyWidget extends StatelessWidget {\n    Widget build(BuildContext context) {}\n}",
                None
            ),
            "dart"
        );
        assert_eq!(
            detect_language(
                "defmodule Sample.Math do\n  def sum(a, b) do\n    a + b\n  end\nend",
                None
            ),
            "ex"
        );
        assert_eq!(
            detect_language(
                "-module(hello_world).\n-export([start/0]).\nstart() -> io:format(\"Hello\").",
                None
            ),
            "erl"
        );
        assert_eq!(
            detect_language(
                "(ns my.project\n  (:require [clojure.string :as str]))\n(defn greet [name]\n  (println name))",
                None
            ),
            "clj"
        );
        assert_eq!(
            detect_language(
                "module Main where\nimport qualified Data.Map as Map\nmain :: IO ()\nmain = putStrLn \"hello\"",
                None
            ),
            "hs"
        );
        assert_eq!(
            detect_language(
                "const std = @import(\"std\");\npub fn main() !void {\n    std.debug.print(\"hello\\n\", .{});\n}",
                None
            ),
            "zig"
        );
        assert_eq!(
            detect_language(
                "@echo off\nsetlocal enabledelayedexpansion\necho Running script...\ngoto :end\n:end",
                None
            ),
            "bat"
        );
        assert_eq!(
            detect_language(
                "import std.stdio;\nvoid main() {\n    writeln(\"Hello, D!\");\n}",
                None
            ),
            "d"
        );

        // Popularity preference: ambiguous simple snippets prefer Python/JS over obscure languages
        assert_eq!(detect_language("print(\"hello world\")", None), "py");
    }

    #[test]
    fn test_additional_phases_languages() {
        // Extension tests
        assert_eq!(detect_language("", Some("sol")), "sol");
        assert_eq!(detect_language("", Some("glsl")), "glsl");
        assert_eq!(detect_language("", Some("cmake")), "cmake");
        assert_eq!(detect_language("", Some("proto")), "proto");
        assert_eq!(detect_language("", Some("graphql")), "graphql");
        assert_eq!(detect_language("", Some("tf")), "tf");
        assert_eq!(detect_language("", Some("nix")), "nix");
        assert_eq!(detect_language("", Some("tex")), "tex");
        assert_eq!(detect_language("", Some("coffee")), "coffee");
        assert_eq!(detect_language("", Some("asm")), "asm");
        assert_eq!(detect_language("", Some("f90")), "fortran");
        assert_eq!(detect_language("", Some("pas")), "pascal");
        assert_eq!(detect_language("", Some("ml")), "ml");
        assert_eq!(detect_language("", Some("fs")), "fs");
        assert_eq!(detect_language("", Some("scm")), "scm");
        assert_eq!(detect_language("", Some("nim")), "nim");
        assert_eq!(detect_language("", Some("odin")), "odin");
        assert_eq!(detect_language("", Some("cr")), "cr");
        assert_eq!(detect_language("", Some("cbl")), "cobol");
        assert_eq!(detect_language("", Some("fth")), "forth");
        assert_eq!(detect_language("", Some("vb")), "vb");
        assert_eq!(detect_language("", Some("m")), "objc");
        assert_eq!(detect_language("", Some("matlab")), "matlab");
        assert_eq!(detect_language("", Some("bf")), "bf");
        assert_eq!(detect_language("", Some("wat")), "wat");
        assert_eq!(detect_language("", Some("elm")), "elm");
        assert_eq!(detect_language("", Some("purs")), "purs");
        assert_eq!(detect_language("", Some("re")), "re");
        assert_eq!(detect_language("", Some("hx")), "hx");
        assert_eq!(detect_language("", Some("raku")), "raku");
        assert_eq!(detect_language("", Some("red")), "red");
        assert_eq!(detect_language("", Some("vhd")), "vhdl");
        assert_eq!(detect_language("", Some("v")), "verilog");
        assert_eq!(detect_language("", Some("apl")), "apl");
        assert_eq!(detect_language("", Some("ahk")), "ahk");
        assert_eq!(detect_language("", Some("moon")), "moon");
        assert_eq!(detect_language("", Some("wren")), "wren");
        assert_eq!(detect_language("", Some("nu")), "nu");
        assert_eq!(detect_language("", Some("fish")), "fish");

        // Snippet classification tests
        assert_eq!(
            detect_language(
                "pragma solidity ^0.8.0;\ncontract MyToken { mapping(address => uint256) public balances; }",
                None
            ),
            "sol"
        );
        assert_eq!(
            detect_language(
                "cmake_minimum_required(VERSION 3.10)\nproject(MyProject)\nadd_executable(app main.cpp)",
                None
            ),
            "cmake"
        );
        assert_eq!(
            detect_language(
                "syntax = \"proto3\";\nmessage UserRequest { string id = 1; int32 count = 2; }",
                None
            ),
            "proto"
        );
        assert_eq!(
            detect_language(
                "terraform {\n  required_providers {\n    aws = {}\n  }\n}\nresource \"aws_s3_bucket\" \"b\" {}",
                None
            ),
            "tf"
        );
        assert_eq!(
            detect_language(
                "\\documentclass{article}\n\\begin{document}\nHello LaTeX\n\\end{document}",
                None
            ),
            "tex"
        );
        assert_eq!(
            detect_language(
                "section .data\nmsg db 'Hello', 0\nsection .text\nglobal _start\n_start:\n  mov eax, 1\n  ret",
                None
            ),
            "asm"
        );
        assert_eq!(
            detect_language(
                "program Hello\n  implicit none\n  print *, 'Hello, Fortran!'\nend program Hello",
                None
            ),
            "fortran"
        );
        assert_eq!(
            detect_language(
                "program HelloWorld;\nbegin\n  writeln('Hello, Pascal!');\nend.",
                None
            ),
            "pascal"
        );
        assert_eq!(
            detect_language(
                "IDENTIFICATION DIVISION.\nPROGRAM-ID. HELLO.\nPROCEDURE DIVISION.\n    DISPLAY 'Hello, COBOL!'.\n    STOP RUN.",
                None
            ),
            "cobol"
        );

        // Plain text without code structures should stay txt
        assert_eq!(detect_language("Plain notes.\n", None), "txt");
        assert_eq!(
            detect_language("A walk through the garden.\nAnother lovely day.\n", None),
            "txt"
        );
    }

    #[test]
    fn test_user_snippet() {
        let text_unicode = "And maybe that’s possible still, maybe over the course of a decade OpGuides will still end up as that. But I don’t think that’s even what I want anymore. I don’t want this to be Vega’s Opinionated Big Ass Book To Give You An All-In-One Education, both because VegaOpBABTGYAAIOEdu is far less catchy, and because I don’t even think it’s possible. The more I write on this the more I value input of others and other resources I find, and the more happy I am that I called this project Opinionated Guides.";
        assert_eq!(detect_language(text_unicode, None), "txt");

        let text_ascii = "And maybe that's possible still, maybe over the course of a decade OpGuides will still end up as that. But I don't think that's even what I want anymore. I don't want this to be Vega's Opinionated Big Ass Book To Give You An All-In-One Education, both because VegaOpBABTGYAAIOEdu is far less catchy, and because I don't even think it's possible. The more I write on this the more I value input of others and other resources I find, and the more happy I am that I called this project Opinionated Guides.";
        assert_eq!(detect_language(text_ascii, None), "txt");
    }

    #[test]
    fn test_plain_prose_and_lorem_ipsum_stay_plain_text() {
        let cases = [
            "Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua.",
            "Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua. Ut enim ad minim veniam, quis nostrud exercitation ullamco laboris nisi ut aliquip ex ea commodo consequat. Duis aute irure dolor in reprehenderit in voluptate velit esse cillum dolore eu fugiat nulla pariatur. Excepteur sint occaecat cupidatat non proident, sunt in culpa qui officia deserunt mollit anim id est laborum.",
            "Lorem ipsum dolor sit amet, but it's placeholder text.",
            "Here's some text with an apostrophe and quotes: 'lorem ipsum'.",
            "'Lorem ipsum dolor sit amet'",
            "Sed ut perspiciatis unde omnis iste natus error sit voluptatem accusantium doloremque laudantium, totam rem aperiam, eaque ipsa quae ab illo inventore veritatis et quasi architecto beatae vitae dicta sunt explicabo.",
            "That's one small step for man, one giant leap for mankind.",
            "Yes, let's do this.",
            "This is a test note, it's plain text.",
            "Just a quick note, don't forget milk.",
            "Don't worry, be happy.",
            "It's raining outside today.",
            "User's manual and reference guide.",
            "What's the meaning of life?",
            "Let's write some plain English text with an apostrophe.",
            "There's no place like home.",
            "Plain notes.\n",
            "A walk through the garden.\nAnother lovely day.\n",
        ];

        for text in cases {
            assert_eq!(
                detect_language(text, None),
                "txt",
                "Text should be classified as plain text ('txt'), but got: {}",
                detect_language(text, None)
            );
        }
    }

    #[test]
    fn test_syntect_fallback_and_bundled_syntax() {
        assert!(!CONFIG_SUBLIME_SYNTAX.is_empty());
        assert!(!TYPESCRIPT_SUBLIME_SYNTAX.is_empty());

        assert_eq!(syntect_fallback("ts"), "js");
        assert_eq!(syntect_fallback("tsx"), "js");
        assert_eq!(syntect_fallback("toml"), "yaml");
        assert_eq!(syntect_fallback("ini"), "yaml");
        assert_eq!(syntect_fallback("objc"), "m");
        assert_eq!(syntect_fallback("swift"), "rs");
        assert_eq!(syntect_fallback("bazel"), "py");
        assert_eq!(syntect_fallback("kt"), "java");
        assert_eq!(syntect_fallback("zig"), "c");
    }

    #[test]
    fn highlight_syntax_disambiguates_shadowed_extensions_and_fences() {
        for newlines in [false, true] {
            assert_eq!(highlight_syntax("c", newlines).name, "C");
            assert_eq!(highlight_syntax("h", newlines).name, "C");
            assert_eq!(highlight_syntax("cpp", newlines).name, "C++");
            assert_eq!(highlight_syntax("hpp", newlines).name, "C++");
            assert_eq!(highlight_syntax("rs", newlines).name, "Rust");
            assert_eq!(highlight_syntax("py", newlines).name, "Python");
            assert_eq!(highlight_syntax("js", newlines).name, "JavaScript");
            assert_eq!(highlight_syntax("jsx", newlines).name, "JavaScript");
            assert_eq!(highlight_syntax("mjs", newlines).name, "JavaScript");
            assert_eq!(highlight_syntax("ts", newlines).name, "TypeScript");
            assert_eq!(
                highlight_syntax("sh", newlines).name,
                "Bourne Again Shell (bash)"
            );
            assert_eq!(
                highlight_syntax("shell", newlines).name,
                "Bourne Again Shell (bash)"
            );
            assert_eq!(
                highlight_syntax("ksh", newlines).name,
                "Bourne Again Shell (bash)"
            );
            assert_eq!(highlight_syntax("json", newlines).name, "JSON");
            assert_eq!(highlight_syntax("toml", newlines).name, "Configuration");
            assert_eq!(highlight_syntax("yaml", newlines).name, "YAML");
            assert_eq!(highlight_syntax("md", newlines).name, "Markdown");
            assert_eq!(highlight_syntax("css", newlines).name, "CSS");
            assert_eq!(highlight_syntax("sass", newlines).name, "CSS");
            assert_eq!(highlight_syntax("scss", newlines).name, "CSS");
            assert_eq!(highlight_syntax("less", newlines).name, "CSS");
            assert_eq!(highlight_syntax("s", newlines).name, "C");
            assert_eq!(highlight_syntax("asm", newlines).name, "C");
            assert_eq!(highlight_syntax("re", newlines).name, "OCaml");
            assert_eq!(highlight_syntax("objc", newlines).name, "Objective-C");
            assert_eq!(highlight_syntax("mm", newlines).name, "Objective-C++");
            assert_eq!(highlight_syntax("golang", newlines).name, "Go");
            assert_eq!(highlight_syntax("csharp", newlines).name, "C#");
            assert_eq!(highlight_syntax("rust,no_run", newlines).name, "Rust");
            assert_eq!(highlight_syntax("c title=\"foo.c\"", newlines).name, "C");
        }

        for spec in LANGUAGES {
            if spec.id != "txt" && spec.fallback != "txt" {
                let with_nl = highlight_syntax(spec.id, true);
                let without_nl = highlight_syntax(spec.id, false);
                assert_ne!(
                    with_nl.name, "Plain Text",
                    "language '{}' fell back to Plain Text",
                    spec.id
                );
                assert_eq!(
                    with_nl.name, without_nl.name,
                    "language '{}' resolved differently by newline policy",
                    spec.id
                );
            }
        }
    }

    #[test]
    fn detect_markdown_recognizes_tables_and_quotes() {
        assert!(detect_markdown_text(
            "| Name | Score |\n| :--- | ---: |\n| Alice | 10 |"
        ));
        assert!(detect_markdown_text("# Summary\n\n> Quoted paragraph"));
        assert!(!detect_markdown_text("a | b\nc | d"));
    }
}
