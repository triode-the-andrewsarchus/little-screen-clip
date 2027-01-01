//! Per-face fields shared by the specimen viewer and semantic comparison.
use std::collections::BTreeMap;
use ttf_parser::{Face, name_id::*, opentype_layout::LayoutTable};

pub(in crate::file_manager) type Fields = Vec<(String, String)>;

pub(in crate::file_manager) fn fields(face: &Face<'_>) -> Fields {
    let mut fields = Vec::new();
    for (key, id) in [
        ("Family", FAMILY),
        ("Subfamily", SUBFAMILY),
        ("Typographic family", TYPOGRAPHIC_FAMILY),
        ("Typographic subfamily", TYPOGRAPHIC_SUBFAMILY),
        ("Full name", FULL_NAME),
        ("PostScript name", POST_SCRIPT_NAME),
        ("Version", VERSION),
        ("Designer", DESIGNER),
        ("Designer URL", DESIGNER_URL),
        ("Manufacturer", MANUFACTURER),
        ("Vendor URL", VENDOR_URL),
        ("Description", DESCRIPTION),
        ("Copyright", COPYRIGHT_NOTICE),
        ("Trademark", TRADEMARK),
        ("License", LICENSE),
        ("License URL", LICENSE_URL),
    ] {
        if let Some(name) = name(face, id) {
            fields.push((key.into(), name));
        }
    }
    fields
}

pub(in crate::file_manager) fn name(face: &Face<'_>, id: u16) -> Option<String> {
    let record = face
        .names()
        .into_iter()
        .filter(|n| n.name_id == id && !n.name.is_empty())
        .filter(|n| {
            n.is_unicode()
                || n.platform_id == ttf_parser::PlatformId::Macintosh
                    && n.encoding_id == 0
                    && n.name.is_ascii()
        })
        .min_by_key(|n| (n.language_id != 0x409, !n.is_unicode()))?;
    let mut text = record
        .to_string()
        .or_else(|| std::str::from_utf8(record.name).ok().map(str::to_owned))?;
    text.retain(|c| !c.is_control() || matches!(c, '\n' | '\t'));
    let limit = if matches!(id, LICENSE | DESCRIPTION | COPYRIGHT_NOTICE) {
        16384
    } else {
        512
    };
    if text.len() > limit {
        text.truncate(text.floor_char_boundary(limit));
        text.push('…');
    }
    Some(text)
}

pub(in crate::file_manager) fn layout(face: &Face<'_>) -> Fields {
    let mut fields = Vec::new();
    for (key, table) in [("GSUB", face.tables().gsub), ("GPOS", face.tables().gpos)] {
        if let Some(table) = table {
            features(&mut fields, key, table);
        }
    }
    fields
}

fn features(out: &mut Fields, key: &str, table: LayoutTable<'_>) {
    let scripts = table
        .scripts
        .into_iter()
        .take(256)
        .map(|s| s.tag.to_string())
        .collect::<Vec<_>>();
    out.push((
        format!("{key} tables"),
        format!(
            "{} scripts · {} features · {} lookups",
            table.scripts.len(),
            table.features.len(),
            table.lookups.len()
        ),
    ));
    out.push((format!("{key} scripts"), scripts.join("  ")));
    // The same tag can occur in several language systems with different lookups.
    let mut groups = BTreeMap::new();
    let associations = feature_scripts(table);
    for index in 0..table.features.len().min(1024) {
        let Some(feature) = table.features.get(index) else {
            continue;
        };
        let indices = feature.lookup_indices;
        let mut list = indices
            .into_iter()
            .take(32)
            .map(|v| v.to_string())
            .collect::<Vec<_>>();
        if indices.len() > 32 {
            list.push("…".into());
        }
        let variants = groups.entry(feature.tag).or_insert_with(BTreeMap::new);
        let used_by = variants
            .entry(list.join(", "))
            .or_insert_with(std::collections::BTreeSet::new);
        if let Some(tags) = associations.get(&index) {
            used_by.extend(tags.iter().copied());
        }
    }
    for (tag, variants) in groups {
        let values = variants
            .into_iter()
            .map(|(lookups, tags)| {
                let labels = tags
                    .into_iter()
                    .map(|tag| tag.to_string())
                    .collect::<Vec<_>>();
                if labels.is_empty() {
                    lookups
                } else {
                    format!("{lookups}   ·   {}", labels.join("  "))
                }
            })
            .collect::<Vec<_>>();
        out.push((format!("{key} · {tag}"), values.join("\n")));
    }
    if table.scripts.len() > 256 || table.features.len() > 1024 {
        out.push((
            format!("{key} limit"),
            "Showing up to 256 scripts and 1024 features".into(),
        ));
    }
}

// Index the feature references once. Overlapping offsets can otherwise
// multiply a small language table into an unbounded amount of work.
fn feature_scripts(table: LayoutTable<'_>) -> BTreeMap<u16, Vec<ttf_parser::Tag>> {
    let mut map = BTreeMap::<_, Vec<_>>::new();
    let mut remaining = 16384;
    for script in table.scripts.into_iter().take(256) {
        for language in script
            .default_language
            .into_iter()
            .chain(script.languages)
            .take(128)
        {
            for feature in language
                .required_feature
                .into_iter()
                .chain(language.feature_indices)
            {
                if remaining == 0 {
                    return map;
                }
                remaining -= 1;
                let names = map.entry(feature).or_default();
                if names.last() != Some(&script.tag) {
                    names.push(script.tag);
                }
            }
        }
    }
    map
}
