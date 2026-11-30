//! Bundled syntax construction shared by raster and interactive source views.
use std::sync::LazyLock;
use syntect::parsing::{SyntaxDefinition, SyntaxReference, SyntaxSet};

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

/// Selects the same language and fallback in both line-ending policies.
pub fn highlight_syntax(lang: &str, newlines: bool) -> &'static SyntaxReference {
    let set = if newlines {
        &*SYNTAX_WITH_NEWLINES
    } else {
        &*SYNTAX_WITHOUT_NEWLINES
    };
    let by_hint = |hint| {
        set.find_syntax_by_token(hint)
            .or_else(|| set.find_syntax_by_extension(hint))
    };
    by_hint(lang)
        .or_else(|| by_hint(super::syntect_fallback(lang)))
        .unwrap_or_else(|| set.find_syntax_plain_text())
}
