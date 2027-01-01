//! Use the same first face, outline normalization, and localized names as the viewer.
use super::*;
use crate::file_manager::font_strip::{self, metadata::name};
use std::collections::BTreeSet;
use ttf_parser::{Face, name_id};

pub(super) fn read(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    let path = &input.entry.path;
    let ext = little_clip_core::file_format::inspection_extension(path);
    let tag = ext.as_deref().unwrap_or(input.ext);
    out.text(Field::MediaFormat, tag.to_ascii_uppercase());
    let font = match input.ext {
        "ttf" | "ttc" | "otf" | "otc" | "eot" | "woff" | "woff2" => {
            let (bytes, _) = font_strip::normalize(path, input.file, input.cancel)?;
            return outline(&bytes, input.ext, out);
        }
        "sfd" | "pfa" | "pfb" | "afm" | "bdf" => {
            let bytes = prefix(input.file, 256 << 10)?;
            visual::font_info(&bytes, input.ext, input.cancel)?
        }
        _ => visual::font_info(&snapshot(input.file, 16 << 20)?, tag, input.cancel)?,
    };
    out.text(Field::FontFamily, font.family);
    out.text(Field::Style, font.style);
    out.text(Field::PostScript, font.post_script);
    out.text(Field::Vendor, font.foundry);
    out.text(Field::Version, font.version);
    for (field, n) in [
        (Field::Weight, font.weight),
        (Field::Glyphs, font.glyphs),
        (Field::Faces, font.faces),
        (Field::Height, font.height),
    ] {
        if let Some(v) = n {
            out.number(field, v)
        }
    }
    Ok(())
}

fn outline(bytes: &[u8], ext: &str, out: &mut Summary) -> Result<(), String> {
    let face = Face::parse(bytes, 0).map_err(|e| format!("Invalid font: {e:?}"))?;
    let (family, style) = font_strip::names(&face);
    if let Some(family) = family {
        out.text(Field::FontFamily, family)
    }
    out.text(Field::Style, style);
    out.number(Field::Weight, face.weight().to_number());
    out.number(Field::Glyphs, face.number_of_glyphs());
    out.number(
        Field::Faces,
        ttf_parser::fonts_in_collection(bytes).unwrap_or(1),
    );
    let width = face.width().to_number();
    let label = [
        "",
        "Ultra-condensed",
        "Extra-condensed",
        "Condensed",
        "Semi-condensed",
        "Normal",
        "Semi-expanded",
        "Expanded",
        "Extra-expanded",
        "Ultra-expanded",
    ];
    out.amount(
        Field::FontWidth,
        width.into(),
        label[usize::from(width)].into(),
    );
    let table = face.tables();
    let outlines = if table.glyf.is_some() {
        "TrueType"
    } else if table.cff.is_some() {
        "CFF"
    } else if table.cff2.is_some() {
        "CFF2"
    } else {
        "Bitmap"
    };
    out.text(
        Field::MediaFormat,
        format!("{} · {outlines}", ext.to_ascii_uppercase()),
    );
    for (field, id) in [
        (Field::PostScript, name_id::POST_SCRIPT_NAME),
        (Field::Version, name_id::VERSION),
        (Field::Designer, name_id::DESIGNER),
        (Field::Vendor, name_id::MANUFACTURER),
        (Field::License, name_id::LICENSE),
        (Field::LicenseUrl, name_id::LICENSE_URL),
    ] {
        if let Some(text) = name(&face, id) {
            out.text(field, text)
        }
    }
    layout(&face, out);
    Ok(())
}

fn layout(face: &Face<'_>, out: &mut Summary) {
    let axes = face.variation_axes();
    out.flag(Field::IsVariable, face.is_variable());
    out.number(Field::AxisCount, axes.len());
    let axes = axes
        .into_iter()
        .take(32)
        .map(|a| match name(face, a.name_id) {
            Some(label) => format!("{} ({})", a.tag, label),
            None => a.tag.to_string(),
        })
        .collect::<Vec<_>>();
    out.text(Field::AxisNames, axes.join(", "));
    let mut features = BTreeSet::new();
    let mut scripts = BTreeSet::new();
    for table in [face.tables().gsub, face.tables().gpos]
        .into_iter()
        .flatten()
    {
        features.extend(table.features.into_iter().map(|f| f.tag));
        scripts.extend(
            table
                .scripts
                .into_iter()
                .take(256)
                .map(|s| s.tag.to_string()),
        );
    }
    out.number(Field::LayoutFeatures, features.len());
    out.text(
        Field::FeatureTags,
        features
            .iter()
            .take(80)
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", "),
    );
    out.text(
        Field::LayoutScripts,
        scripts.into_iter().collect::<Vec<_>>().join(", "),
    );
    // Coverage is independent of shaping tables. Require a mapped glyph
    // for a representative character rather than trusting the OS/2 range flags.
    let mut sets = Vec::new();
    for (script, chars) in [
        ("Latin", "AaÉ"),
        ("Cyrillic", "ЖяД"),
        ("Greek", "ΩδΣ"),
        ("CJK", "人中日"),
        ("Kana", "あカ"),
        ("Hangul", "한글"),
        ("Arabic", "شب"),
        ("Hebrew", "אב"),
        ("Devanagari", "हअ"),
        ("Bengali", "অব"),
        ("Thai", "กท"),
        ("Tamil", "அக"),
        ("Georgian", "აბ"),
        ("Armenian", "Աբ"),
        ("Ethiopic", "ሀለ"),
        ("Khmer", "កខ"),
        ("Math", "∫∑"),
        ("Emoji", "😃🚀"),
    ] {
        if chars
            .chars()
            .any(|c| face.glyph_index(c).is_some_and(|id| id.0 != 0))
        {
            sets.push(script)
        }
    }
    out.text(Field::Coverage, sets.join(", "));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distinguishes_variation_axes_names_and_mapped_scripts() {
        let fonts = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../little-clip-render/assets/fonts");
        for (file, variable, script) in [
            ("KodeMono[ROND,wdth,wght].ttf", true, "Latin"),
            ("NotoSansArabic-Regular.ttf", false, "Arabic"),
        ] {
            let mut out = Summary::default();
            outline(&std::fs::read(fonts.join(file)).unwrap(), "ttf", &mut out).unwrap();
            assert_eq!(
                out.cell(Field::IsVariable),
                if variable { "Yes" } else { "No" }
            );
            assert!(out.cell(Field::Coverage).contains(script));
            assert!(!out.cell(Field::PostScript).is_empty());
            assert!(out.count(Field::LayoutFeatures).unwrap() > 0);
            if variable {
                assert!(out.cell(Field::AxisNames).contains("wght"));
                assert!(out.count(Field::AxisCount).unwrap() >= 1);
            }
        }
    }
}
