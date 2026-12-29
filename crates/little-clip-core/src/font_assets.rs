//! Bundled metric-compatible SVG text faces, without system-font discovery.
use std::sync::{Arc, LazyLock};

pub use clip_font_assets::{CJK_FONT_BYTES, EMOJI_FONT_BYTES, GRAPHVIZ_FONT_BYTES, LANGUAGE_FONTS};

/// Shared by SVG renderers and guarded readers. Only bundled data is loaded.
pub fn svg_fonts() -> &'static Arc<resvg::usvg::fontdb::Database> {
    static FONTS: LazyLock<Arc<resvg::usvg::fontdb::Database>> = LazyLock::new(|| {
        let mut database = resvg::usvg::fontdb::Database::new();
        for bytes in [CJK_FONT_BYTES, EMOJI_FONT_BYTES] {
            database.load_font_source(resvg::usvg::fontdb::Source::Binary(Arc::new(bytes)));
        }
        for bytes in GRAPHVIZ_FONT_BYTES {
            database.load_font_source(resvg::usvg::fontdb::Source::Binary(Arc::new(bytes)));
        }
        // The SVG names the metric families (Helvetica/Times/Courier), while
        // the bundled faces use their own family names. Keep both names on
        // each style/weight so explicit requests do not fall back to Tinos.
        let aliases: &[(&str, &[&str])] = &[
            ("Tinos", &["Times", "Times-Roman", "Times New Roman"]),
            ("Arimo", &["Helvetica", "Arial"]),
            ("Cousine", &["Courier", "Courier New"]),
        ];
        let faces: Vec<_> = database.faces().cloned().collect();
        for mut face in faces {
            let names = aliases
                .iter()
                .find(|(name, _)| face.families.iter().any(|(family, _)| family == name));
            if let Some((_, names)) = names {
                for name in *names {
                    face.families.push((
                        (*name).into(),
                        resvg::usvg::fontdb::Language::English_UnitedStates,
                    ));
                }
                database.remove_face(face.id);
                database.push_face_info(face);
            }
        }
        for bytes in clip_font_assets::SYMBOL_FONT_BYTES {
            database.load_font_source(resvg::usvg::fontdb::Source::Binary(Arc::new(bytes)));
        }
        database.set_serif_family("Tinos");
        database.set_sans_serif_family("Arimo");
        database.set_monospace_family("Cousine");
        Arc::new(database)
    });
    &FONTS
}
