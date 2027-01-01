//! Passive font specimens; outline rasterization stays on the visible-preview workers.
mod envelope;
pub(super) mod metadata;
mod raster;
pub(super) mod viewer;
use super::{filesystem::Entry, media::PreviewData, shelf::preview::Ready};
use crate::{icons::Icon, ui_appearance::WorkbenchColors};
use egui::{Rect, Ui, pos2, vec2};
use metadata::name;
pub(super) use raster::render;
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub(super) const SAMPLES: [&str; 3] = [
    "Sphinx of black quartz, judge my vow.",
    "0123456789  ! ? @ # $ % & * + − = / \\ |",
    "( ) [ ] { } < > : ; , . ' \" _ ~ ^ ` € £ ¥ © ® ° ± × ÷ → ←",
];
pub(super) struct Document {
    pub(super) bytes: Vec<u8>,
    pub(super) container: metadata::Fields,
    sample: String,
    start: u32,
    pub detail: String,
    pub description: String,
}
impl Document {
    pub(super) fn heap_bytes(&self) -> usize {
        self.bytes.capacity()
            + self.sample.capacity()
            + self
                .container
                .iter()
                .map(|(k, v)| k.capacity() + v.capacity() + size_of::<(String, String)>())
                .sum::<usize>()
            + self.detail.capacity()
            + self.description.capacity()
    }
}

pub(super) fn known(path: &Path) -> bool {
    super::document_format::Format::for_path(path) == Some(super::document_format::Format::Font)
}
pub(super) fn load(path: &Path, token: &AtomicBool) -> PreviewData {
    let mut data = PreviewData::new(String::new(), "Font".into(), Icon::Text);
    match inspect(path, token) {
        Ok(document) => {
            data.detail = document.detail.clone();
            data.image = raster::thumbnail(&document, token);
            data.payload = crate::file_manager::media::PreviewPayload::Font(document);
        }
        Err(error) => data.detail = error,
    }
    data
}
fn inspect(path: &Path, token: &AtomicBool) -> Result<Arc<Document>, String> {
    use little_clip_core::preview_cache::Cache;
    static OUTLINES: Cache<String, Document> = Cache::new(8 << 20);
    let (mut file, source) = crate::file_source::ReadCheck::default().open(path, None, token)?;
    let ext = little_clip_core::file_format::lowercase_extension(path).unwrap_or_default();
    // Keep normalized outlines for the slow legacy converters and compressed
    // web fonts. Raster size and color still belong to the visible request.
    let document = if matches!(ext.as_ref(), "pfa" | "pfb" | "sfd" | "woff" | "woff2") {
        OUTLINES.load(&source, ext.into_owned(), token, || {
            let doc = from_file(path, &mut file, token)?;
            source.check_file(&file)?;
            let cost = size_of::<Document>() + doc.heap_bytes();
            Ok((doc, cost))
        })?
    } else {
        Arc::new(from_file(path, &mut file, token)?)
    };
    source.check_file(&file)?;
    Ok(document)
}
fn normalize(
    path: &Path,
    file: &mut std::fs::File,
    token: &AtomicBool,
) -> Result<(Vec<u8>, metadata::Fields), String> {
    let ext = little_clip_core::file_format::lowercase_extension(path).unwrap_or_default();
    let bytes = clip_file_formats::inspection::outline_bytes(file, &ext, token)?;
    let (bytes, container) = envelope::unpack(bytes, &ext)?;
    let bytes = clip_file_formats::inspection::outline::decode(bytes, token)?;
    Ok((bytes, container))
}

pub(super) fn info(
    path: &Path,
    file: &mut std::fs::File,
    token: &AtomicBool,
) -> Result<clip_file_formats::inspection::visual::FontInfo, String> {
    let (bytes, _) = normalize(path, file, token)?;
    let face = ttf_parser::Face::parse(&bytes, 0).map_err(|e| format!("Invalid font: {e:?}"))?;
    let (family, style) = names(&face);
    Ok(clip_file_formats::inspection::visual::FontInfo {
        family: family.unwrap_or_default(),
        style,
        weight: Some(usize::from(face.weight().to_number())),
        glyphs: Some(usize::from(face.number_of_glyphs())),
        faces: Some(ttf_parser::fonts_in_collection(&bytes).unwrap_or(1) as usize),
        height: None,
    })
}

pub(super) fn from_file(
    path: &Path,
    file: &mut std::fs::File,
    token: &AtomicBool,
) -> Result<Document, String> {
    let (bytes, container) = normalize(path, file, token)?;
    let face = ttf_parser::Face::parse(&bytes, 0)
        .map_err(|e| format!("Unsupported or invalid font: {e:?}"))?;
    let faces = ttf_parser::fonts_in_collection(&bytes).unwrap_or(1);
    let (detail, description) = describe(&face, faces, 0);
    let (sample, start) = specimen(&face, token)?;
    Ok(Document {
        container,
        sample,
        start,
        bytes,
        detail,
        description,
    })
}
// A Latin pangram can be completely blank for icon and single-script fonts.
fn specimen(face: &ttf_parser::Face<'_>, token: &AtomicBool) -> Result<(String, u32), String> {
    if SAMPLES[0]
        .chars()
        .filter(|&c| face.glyph_index(c).is_some())
        .count()
        >= 8
    {
        return Ok((SAMPLES.join("\n"), 0x20));
    }
    let mut sample = String::new();
    let mut count = 0;
    let mut start = 0x20;
    if let Some(table) = face
        .tables()
        .cmap
        .and_then(|c| c.subtables.into_iter().find(|t| t.is_unicode()))
    {
        for code in (0x21..=0xffff).chain(0x1d000..=0x1faff) {
            if code % 1024 == 0 && token.load(Ordering::Relaxed) {
                return Err("Font preview cancelled".into());
            }
            if let Some(ch) = char::from_u32(code)
                && !ch.is_control()
                && !ch.is_whitespace()
                && table.glyph_index(code).is_some()
            {
                if count == 0 {
                    start = code & !0x7f;
                } else if count % 16 == 0 {
                    sample.push('\n');
                }
                sample.push(ch);
                count += 1;
                if count == 48 {
                    break;
                }
            }
        }
    }
    Ok((sample, start))
}
fn names(face: &ttf_parser::Face<'_>) -> (Option<String>, String) {
    let family = name(face, ttf_parser::name_id::TYPOGRAPHIC_FAMILY)
        .or_else(|| name(face, ttf_parser::name_id::FAMILY));
    let style = name(face, ttf_parser::name_id::TYPOGRAPHIC_SUBFAMILY)
        .or_else(|| name(face, ttf_parser::name_id::SUBFAMILY))
        .unwrap_or_default();
    (family, style)
}

pub(super) fn describe(face: &ttf_parser::Face<'_>, faces: u32, selected: u32) -> (String, String) {
    let (family, style) = names(face);
    let mut parts = vec![
        family.unwrap_or_else(|| "Unnamed font".into()),
        style,
        format!("{} glyphs", face.number_of_glyphs()),
        format!("weight {}", face.weight().to_number()),
    ];
    if face.is_monospaced() {
        parts.push("Monospace".into());
    }
    if face.is_variable() {
        parts.push("Variable".into());
    }
    if faces > 1 {
        parts.push(format!("{faces} faces (showing {})", selected + 1));
    }
    parts.retain(|s| !s.is_empty());
    let detail = parts.join(" · ");
    let missing = SAMPLES
        .concat()
        .chars()
        .filter(|c| !c.is_whitespace() && face.glyph_index(*c).is_none())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect::<String>();
    let axes = face
        .variation_axes()
        .into_iter()
        .take(32)
        .map(|a| {
            format!(
                "{}: {}–{} (default {})",
                a.tag, a.min_value, a.max_value, a.def_value
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let description = format!(
        "{detail}\n{} units/em{}{}",
        face.units_per_em(),
        if axes.is_empty() {
            String::new()
        } else {
            format!("\n{axes}")
        },
        if missing.is_empty() {
            String::new()
        } else {
            format!("\nUnavailable sample glyphs: {missing}")
        }
    );
    (detail, description)
}

/// A capped sample may use less than the full width on large displays.
/// Keep both axes at the same scale so circles stay round.
pub(super) fn sample_rect(area: Rect, width: u32, height: u32) -> Rect {
    let size = vec2(width as f32, height as f32);
    let scale = (area.size() / size).min_elem().max(0.);
    egui::Align2::LEFT_CENTER.align_size_within_rect(size * scale, area)
}

pub(super) fn show(
    ui: &mut Ui,
    row: Rect,
    entry: &Entry,
    columns: Option<super::ui::ListColumns>,
    ready: Option<&Ready>,
    colors: WorkbenchColors,
) -> Rect {
    let body = super::ui::information_strip(
        ui,
        row,
        entry,
        ready.map_or("Loading font…", |r| r.data.detail.as_str()),
        columns,
        colors,
    );
    let thumbnail = Rect::from_min_size(body.min, vec2(body.height(), body.height()));
    ui.painter().rect_filled(thumbnail, 3.0, colors.recessed);
    if let Some(texture) = ready.and_then(|r| r.texture.as_ref()) {
        ui.painter().image(
            texture.id(),
            thumbnail,
            Rect::from_min_max(egui::Pos2::ZERO, pos2(1.0, 1.0)),
            colors.text_primary,
        );
    } else {
        ui.painter().text(
            thumbnail.center(),
            egui::Align2::CENTER_CENTER,
            "Aa",
            egui::FontId::proportional(30.0),
            colors.text_secondary,
        );
    }
    let strip = Rect::from_min_max(pos2(thumbnail.right() + 12.0, body.top()), body.max);
    if let Some(document) = ready.and_then(|r| r.data.font()) {
        if super::ui::preview_hovered(ui, body) {
            egui::Tooltip::always_open(
                ui.ctx().clone(),
                ui.layer_id(),
                egui::Id::unique(("font-info", &entry.path)),
                egui::PopupAnchor::Pointer,
            )
            .show(|ui| {
                ui.label(&document.description);
            });
        }
    } else {
        ui.painter().text(
            strip.left_center(),
            egui::Align2::LEFT_CENTER,
            ready.map_or("Loading font…", |r| r.data.detail.as_str()),
            egui::FontId::proportional(13.0),
            colors.text_secondary,
        );
    }
    strip
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capped_font_samples_are_never_stretched_into_the_strip() {
        for (area, w, h) in [
            (vec2(3714., 66.), 2048, 66),
            (vec2(1100., 95.), 2200, 128),
            (vec2(560.5, 60.5), 561, 61),
        ] {
            let outer = Rect::from_min_size(pos2(3., 4.), area);
            let sample = sample_rect(outer, w, h);
            assert_eq!(sample.left(), outer.left());
            assert!(sample.width() <= area.x + 0.01 && sample.height() <= area.y + 0.01);
            assert!((sample.width() / w as f32 - sample.height() / h as f32).abs() < 0.00001);
        }
    }

    #[test]
    fn web_font_rows_reuse_normalized_outlines_until_source_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("latin.woff2");
        let original =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fonts/latin.woff2");
        std::fs::copy(original, &path).unwrap();
        let first = inspect(&path, &false.into()).unwrap();
        let second = inspect(&path, &false.into()).unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        assert!(inspect(&path, &true.into()).is_err());
        let replacement = dir.path().join("other");
        std::fs::write(&replacement, b"invalid").unwrap();
        std::fs::rename(replacement, &path).unwrap();
        assert!(inspect(&path, &false.into()).is_err());
    }

    #[test]
    #[ignore = "Requires bubblewrap and Python fontTools"]
    fn fontforge_foreground_components_are_translated_and_cycles_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.sfd");
        let source = "SplineFontDB: 3.0\nFontName: Pier\nFamilyName: Pier\nAscent: 800\nDescent: 200\nBeginChars: 256 2\n\
        StartChar: A\nEncoding: 65 65 0\nWidth: 400\nFore\nSplineSet\n0 0 m 1\n100 500 l 1\n200 0 l 1\n0 0 l 1\nEndSplineSet\nEndChar\n\
        StartChar: B\nEncoding: 66 66 1\nWidth: 520\nFore\nRefer: 0 65 N 1 0 0 1 100 0 2\nEndChar\nEndChars\nEndSplineFont\n";
        std::fs::write(&path, source).unwrap();
        let token = AtomicBool::new(false);
        let doc = inspect(&path, &token).unwrap();
        assert!(Arc::ptr_eq(&doc, &inspect(&path, &token).unwrap()));
        assert!(inspect(&path, &true.into()).is_err());
        let face = ttf_parser::Face::parse(&doc.bytes, 0).unwrap();
        let b = face.glyph_index('B').unwrap();
        assert_eq!(face.glyph_hor_advance(b), Some(520));
        assert_eq!(face.glyph_bounding_box(b).unwrap().x_min, 100);
        std::fs::write(&path, source.replace("Refer: 0 65", "Refer: 1 66")).unwrap();
        assert!(inspect(&path, &token).err().unwrap().contains("Circular"));
    }
}
