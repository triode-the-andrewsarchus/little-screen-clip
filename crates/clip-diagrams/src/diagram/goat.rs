//! Faithful ASCII/UTF-8 rendering in the bundled, data-only upstream helper.

pub(super) fn svg(source: &str) -> Result<(String, Vec<String>), String> {
    let source = source.trim_start_matches('\u{feff}');
    // GoAT has separate frontends. Select box mode from actual box-drawing
    // characters; ordinary Unicode labels do not select that grammar.
    let box_mode = source
        .chars()
        .any(|c| ('\u{2500}'..='\u{257f}').contains(&c));
    let svg = super::companion::svg(
        "GoAT",
        source,
        env!("LITTLE_CLIP_GOAT_HELPER_NAME"),
        env!("LITTLE_CLIP_GOAT_HELPER_PATH"),
        super::companion::Launcher::Native(if box_mode { &["--utf8"] } else { &[] }),
    )?;
    super::compose_grid(svg)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ascii_and_unicode_modes_render_real_geometry_and_outlined_labels() {
        for source in [
            "    .------------.\no-->|Hello, world +--*\n    '------------'\n",
            "    ╭────────────┐\n○──►│Hello, world├─●\n    └────────────╯\n",
        ] {
            let (svg, warnings) = svg(source).unwrap();
            assert!(svg.contains("<path"));
            assert!(!svg.contains("<text"));
            assert!(!svg.contains("<script"));
            assert!(warnings.is_empty(), "{warnings:?}");
        }
    }
    #[test]
    fn input_errors_keep_actionable_diagnostics_and_no_partial_artifact() {
        for (source, text) in [
            ("", "empty"),
            ("a\tb", "tab"),
            (&"x".repeat(257), "columns"),
            (&"x\n".repeat(129), "rows"),
        ] {
            assert!(svg(source).unwrap_err().to_lowercase().contains(text));
        }
    }
}
