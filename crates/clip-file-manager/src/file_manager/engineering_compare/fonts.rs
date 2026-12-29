//! Use the viewer's decoded face and inspection records so compressed fonts,
//! legacy sources and bitmap strikes can be compared without reopening paths.
use super::{AtomicBool, Facts, File, Ordering, Path, Ui};
use crate::file_manager::{font_strip, reference, shelf::preview};
use clip_file_formats::inspection::{self, Visual, visual::Kind};
use little_clip_core::{
    ImageThumbnail,
    file_format::{inspection_extension, lowercase_extension},
};
use std::{io::Seek, sync::OnceLock};

#[derive(Default)]
pub(super) struct Font {
    sample: Option<ImageThumbnail>,
    texture: OnceLock<egui::TextureHandle>,
}

fn reference_kind(path: &Path) -> Option<std::borrow::Cow<'_, str>> {
    inspection_extension(path).filter(|ext| {
        matches!(
            ext.as_ref(),
            "afm" | "fon" | "bdf" | "pcf" | "pcf.gz" | "psf" | "psfu" | "psf.gz" | "psfu.gz"
        )
    })
}

fn ambiguous(path: &Path) -> bool {
    matches!(lowercase_extension(path).as_deref(), Some("pfm" | "fnt"))
}

pub(super) fn candidate(path: &Path, token: &AtomicBool) -> bool {
    font_strip::known(path)
        || reference_kind(path).is_some()
        || ambiguous(path)
            && super::ReadCheck::default()
                .open(path, None, token)
                .is_ok_and(|(file, _)| reference::probe::recognize(&file, path, token).is_some())
}

pub(super) fn load(
    path: &Path,
    file: &mut File,
    token: &AtomicBool,
    facts: &mut Facts,
) -> Option<Font> {
    let result = if font_strip::known(path) {
        file.rewind()
            .map_err(|e| e.to_string())
            .and_then(|()| outlines(path, file, token, facts))
    } else {
        let ext = reference_kind(path).or_else(|| {
            if !ambiguous(path) {
                return None;
            }
            reference::probe::recognize(file, path, token).map(Into::into)
        })?;
        inspection::read(file, &ext, token).map(|doc| {
            facts.add("Font", &doc.report.title);
            facts.add("Summary", &doc.report.summary);
            for row in &doc.report.rows {
                facts.add(&row.name, &row.value);
                if ext == "afm" && row.name.starts_with("Advance · ") {
                    facts.add(&format!("Metrics · {}", row.name), &row.detail);
                }
            }
            if let Visual::Asset(asset) = doc.report.visual
                && let Kind::Font(faces) = asset.kind
            {
                for (i, face) in faces.iter().enumerate() {
                    bitmap(facts, i, face, token);
                }
            }
            Font::default()
        })
    };
    Some(result.unwrap_or_else(|e| {
        facts.add("Font preview unavailable", e);
        Font::default()
    }))
}

fn bitmap(
    facts: &mut Facts,
    index: usize,
    face: &inspection::visual::BitmapFont,
    token: &AtomicBool,
) {
    use sha2::{Digest, Sha256};
    for (code, g) in &face.glyphs {
        if token.load(Ordering::Relaxed) || facts.0.len() >= 16384 {
            facts.add("Property limit", "Partial glyph map");
            break;
        }
        let mut hash = Sha256::new();
        for row in g.y..g.y + g.height {
            let x = row * face.width + g.x;
            hash.update(&face.mask[x..x + g.width]);
        }
        let digest = format!("{:x}", hash.finalize());
        facts.add(
            &format!("Strike {} · {code:04X}", index + 1),
            format!(
                "{} × {} · advance {} · left {} · top {} · pixels {}",
                g.width,
                g.height,
                g.advance,
                g.left,
                g.top,
                &digest[..16]
            ),
        );
    }
}

fn outlines(
    path: &Path,
    file: &mut File,
    token: &AtomicBool,
    facts: &mut Facts,
) -> Result<Font, String> {
    let doc = font_strip::from_file(path, file, token)?;
    for (key, value) in &doc.container {
        facts.add(key, value);
    }
    let count = ttf_parser::fonts_in_collection(&doc.bytes).unwrap_or(1);
    facts.add("Faces", count);
    for i in 0..count.min(16) {
        if token.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let face = ttf_parser::Face::parse(&doc.bytes, i)
            .map_err(|_| format!("Unreadable face {}", i + 1))?;
        let key = format!("Face {}", i + 1);
        let (_, description) = font_strip::describe(&face, count, i);
        facts.add(&key, description);
        let fields = font_strip::metadata::fields(&face)
            .into_iter()
            .chain(font_strip::metadata::layout(&face));
        for (field, value) in fields {
            facts.add(&format!("{key} · {field}"), value);
        }
        for record in face.raw_face().table_records.into_iter().take(128) {
            // 'head' contains a write timestamp for freshly converted faces.
            if record.tag == ttf_parser::Tag::from_bytes(b"head") {
                continue;
            }
            facts.add(
                &format!("{key} · {} table", record.tag),
                format!(
                    "{} bytes · declared checksum {:08X}",
                    record.length, record.check_sum
                ),
            );
        }
        advances(&face, &key, facts, token);
    }
    if count > 16 {
        facts.add("Face limit", "First 16 faces");
    }
    Ok(Font {
        sample: font_strip::render(&doc, 768, 120, [255; 3], token),
        ..Default::default()
    })
}

fn advances(face: &ttf_parser::Face<'_>, key: &str, facts: &mut Facts, token: &AtomicBool) {
    if let Some(table) = face
        .tables()
        .cmap
        .and_then(|c| c.subtables.into_iter().find(|t| t.is_unicode()))
    {
        for code in (0x20..0x300).chain(0x370..0x530).chain(0x2000..0x2070) {
            if token.load(Ordering::Relaxed) {
                break;
            }
            if let Some(glyph) = table.glyph_index(code)
                && let Some(width) = face.glyph_hor_advance(glyph)
            {
                facts.add(&format!("{key} · U+{code:04X}"), format!("advance {width}"));
            }
        }
    }
}

pub(super) fn samples(ui: &mut Ui, pair: [&Font; 2]) {
    if pair.iter().any(|font| font.sample.is_none()) {
        return;
    }
    ui.columns(2, |columns| {
        for (ui, font) in columns.iter_mut().zip(pair) {
            if let Some(sample) = &font.sample {
                let tex = font.texture.get_or_init(|| {
                    preview::upload_texture(
                        ui.ctx(),
                        "compared font",
                        sample,
                        egui::TextureOptions::LINEAR,
                    )
                });
                ui.add(
                    egui::Image::new(tex)
                        .max_width(ui.available_width())
                        .tint(ui.visuals().text_color()),
                );
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::super::{Mode, Viewer};
    use super::*;

    #[test]
    fn outline_pair_compares_names_layout_and_specimens() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let paths = vec![
            dir.join("../little-clip-render/assets/fonts/FiraSans-Regular.ttf"),
            dir.join("tests/fixtures/fonts/latin.woff2"),
        ];
        let viewer = Viewer::load(paths, &AtomicBool::new(false)).unwrap();
        assert!(viewer.mode == Mode::Fields);
        assert!(
            viewer
                .sources
                .iter()
                .all(|i| i.font.as_ref().unwrap().sample.is_some())
        );
        assert!(viewer.keys.iter().any(|key| key == "Face 1 · Family"));
        let fields = &viewer.sources[0].facts.0;
        for field in [
            "Version",
            "License",
            "GSUB scripts",
            "GPOS scripts",
            "U+0041",
        ] {
            assert!(fields.contains_key(&format!("Face 1 · {field}")), "{field}");
        }
        assert!(fields.keys().any(|key| key.contains("GSUB · ")));
    }

    #[test]
    fn changed_companion_metrics_have_named_fields() {
        let dir = tempfile::tempdir().unwrap();
        let paths=[500,600].map(|w|{
            let path=dir.path().join(format!("{w}.AFM"));
            std::fs::write(&path,format!("StartFontMetrics 4.1\nStartCharMetrics 1\nC 65 ; WX {w} ; N A ;\nEndCharMetrics\nKPX A V -{w}\nEndFontMetrics")).unwrap();
            path
        });
        let viewer = Viewer::load(paths.to_vec(), &AtomicBool::new(false)).unwrap();
        assert!(viewer.mode == Mode::Fields);
        assert!(viewer.keys.iter().any(|k| k == "Advance · A"));
        assert!(viewer.keys.iter().any(|k| k == "KPX · A V"));
    }
}
