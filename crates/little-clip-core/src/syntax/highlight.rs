//! Bundled syntax construction shared by raster and interactive source views.
use std::sync::LazyLock;
use syntect::parsing::{SyntaxDefinition, SyntaxReference, SyntaxSet};

/// Highlighting themes used by cards, studio previews and text diffs.
pub static THEME_SET: LazyLock<syntect::highlighting::ThemeSet> =
    LazyLock::new(syntect::highlighting::ThemeSet::load_defaults);

/// Shared grammar inventory for callers that highlight lines with their terminators.
pub static SYNTAX_WITH_NEWLINES: LazyLock<SyntaxSet> = LazyLock::new(|| build_syntax_set(true));
/// Shared grammar inventory for callers that highlight lines without terminators.
pub static SYNTAX_WITHOUT_NEWLINES: LazyLock<SyntaxSet> = LazyLock::new(|| build_syntax_set(false));

/// Builds the shared syntax inventory with the caller's line-ending policy.
///
/// Raster cards tokenize lines without terminators; desktop source layouts retain
/// newlines. The inventory is identical so unsupported renders still show code.
pub fn build_syntax_set(newlines: bool) -> SyntaxSet {
    let defaults = if newlines {
        SyntaxSet::load_defaults_newlines()
    } else {
        SyntaxSet::load_defaults_nonewlines()
    };
    let mut builder = defaults.into_builder();
    for definition in [
        super::CONFIG_SUBLIME_SYNTAX,
        super::TYPESCRIPT_SUBLIME_SYNTAX,
        super::JSON5_SUBLIME_SYNTAX,
    ]
    .into_iter()
    .chain(super::DIAGRAM_SYNTAX_DEFINITIONS.iter().copied())
    {
        match SyntaxDefinition::load_from_str(definition, newlines, None) {
            Ok(syntax) => builder.add(syntax),
            Err(error) => tracing::warn!(%error, "Could not load bundled syntax definition"),
        }
    }
    builder.build()
}

fn explicit_syntax<'a>(set: &'a SyntaxSet, token: &str) -> Option<&'a SyntaxReference> {
    match token {
        "c" | "h" => set.find_syntax_by_name("C"),
        "cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx" | "c++" => set.find_syntax_by_name("C++"),
        "css" | "sass" | "scss" | "less" => set.find_syntax_by_name("CSS"),
        "asm" | "s" => set.find_syntax_by_name("C"),
        "re" | "res" | "resi" => set.find_syntax_by_name("OCaml"),
        "mm" => set.find_syntax_by_name("Objective-C++"),
        "objc" | "m" => set.find_syntax_by_name("Objective-C"),
        "bib" => set.find_syntax_by_name("BibTeX"),
        "lhs" => set.find_syntax_by_name("Literate Haskell"),
        "dockerfile" => set
            .find_syntax_by_token("Dockerfile")
            .or_else(|| set.find_syntax_by_name("Configuration")),
        _ => None,
    }
}

fn normalize_fence_token(token: &str) -> &str {
    match token {
        "shell" | "zsh" | "ksh" | "ash" => "sh",
        "golang" => "go",
        "csharp" | "c#" => "cs",
        "fsharp" | "f#" => "fs",
        "kotlin" => "kt",
        "elixir" => "ex",
        "powershell" | "pwsh" => "ps1",
        "terraform" => "tf",
        "objectivec" | "objective-c" => "objc",
        "rust" => "rs",
        "python" => "py",
        "javascript" => "js",
        "typescript" => "ts",
        "markdown" => "md",
        other => other,
    }
}

fn resolve_token<'a>(set: &'a SyntaxSet, token: &str) -> Option<&'a SyntaxReference> {
    if token.is_empty() {
        return None;
    }
    if let Some(syntax) = explicit_syntax(set, token) {
        return Some(syntax);
    }
    set.find_syntax_by_token(token)
        .or_else(|| {
            let mapped = super::map_extension_to_language(token)?;
            explicit_syntax(set, mapped).or_else(|| set.find_syntax_by_token(mapped))
        })
        .or_else(|| {
            let fallback = super::syntect_fallback(token);
            (fallback != "txt")
                .then(|| {
                    explicit_syntax(set, fallback).or_else(|| set.find_syntax_by_token(fallback))
                })
                .flatten()
        })
        .or_else(|| {
            let mapped = super::map_extension_to_language(token)?;
            let fallback = super::syntect_fallback(mapped);
            (fallback != "txt")
                .then(|| {
                    explicit_syntax(set, fallback).or_else(|| set.find_syntax_by_token(fallback))
                })
                .flatten()
        })
}

/// Selects the same language and fallback in both line-ending policies.
pub fn highlight_syntax(lang: &str, newlines: bool) -> &'static SyntaxReference {
    let set = if newlines {
        &*SYNTAX_WITH_NEWLINES
    } else {
        &*SYNTAX_WITHOUT_NEWLINES
    };
    let primary = lang
        .trim()
        .split(|ch: char| ch.is_ascii_whitespace() || ch == ',' || ch == '{')
        .next()
        .unwrap_or("")
        .trim_start_matches('.')
        .to_ascii_lowercase();
    if primary.is_empty() {
        return set.find_syntax_plain_text();
    }
    let normalized = normalize_fence_token(&primary);
    resolve_token(set, normalized)
        .or_else(|| set.find_syntax_by_token(lang.trim()))
        .unwrap_or_else(|| set.find_syntax_plain_text())
}
