//! Shared, bundled SVG font families for metric-compatible diagrams.
pub(super) use little_clip_core::font_assets::svg_fonts as metric_fonts;

/// Mathra uses the same embedded faces in equations and in TikZ labels.
pub(super) static MATH_FALLBACKS: std::sync::LazyLock<Vec<mathra::font::FallbackFont>> =
    std::sync::LazyLock::new(|| {
        [
            little_clip_core::font_assets::CJK_FONT_BYTES,
            little_clip_core::font_assets::EMOJI_FONT_BYTES,
        ]
        .into_iter()
        .filter_map(|bytes| mathra::font::FallbackFont::load(bytes.to_vec()).ok())
        .collect()
    });

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn svg_font_family_names_resolve_to_the_metric_compatible_faces() {
        use resvg::usvg::fontdb::{Family, Query};
        let database = metric_fonts();
        for (requested, expected) in [
            ("Helvetica", "Arimo"),
            ("Times-Roman", "Tinos"),
            ("Courier", "Cousine"),
        ] {
            let id = database
                .query(&Query {
                    families: &[Family::Name(requested)],
                    ..Default::default()
                })
                .unwrap();
            assert!(
                database
                    .face(id)
                    .unwrap()
                    .families
                    .iter()
                    .any(|(name, _)| name == expected)
            );
        }
    }
}
