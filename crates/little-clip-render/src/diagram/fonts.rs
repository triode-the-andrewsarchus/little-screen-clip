//! Shared, bundled SVG font families for metric-compatible diagrams.
pub(super) use little_clip_core::font_assets::svg_fonts as metric_fonts;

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
