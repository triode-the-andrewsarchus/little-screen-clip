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
    fn technical_grid_symbols_have_real_glyphs_and_render_outlines() {
        let database = metric_fonts();
        for symbol in "⇜⇝⊛⊜⋮⋰⋱⌃⌄⎔⎛⎜⎝⎡⎢⎣⎧⎨⎩⎲⎳⏣◟◠◡⛶✩✶✹➤⟿⬣⬬⬮⬳⭘⮜⮝⮞⯀𝟏𝟐𝟑🞏🠇🠋🠗🠧".chars()
        {
            assert!(
                database.faces().any(|face| {
                    database
                        .with_face_data(face.id, |data, index| {
                            ttf_parser::Face::parse(data, index)
                                .ok()?
                                .glyph_index(symbol)
                        })
                        .flatten()
                        .is_some()
                }),
                "missing {symbol}"
            );
            let svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24"><text x="2" y="18" font-family="monospace">{symbol}</text></svg>"#
            );
            let (outlined, _) = super::super::compose_grid(svg).unwrap();
            assert!(outlined.contains("<path"), "not painted {symbol}");
        }
    }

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
