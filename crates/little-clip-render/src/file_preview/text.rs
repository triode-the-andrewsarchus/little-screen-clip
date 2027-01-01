//! Source files, named project documents and local license matches.
use super::{Preview, Summary};
use clip_file_formats::license::{self, Quality};
use little_clip_core::kernel_interface;
use std::path::Path;

#[cfg(test)]
mod tests;

pub(super) fn load(path: &Path, extension: Option<&str>) -> Option<Preview> {
    let limit = if extension == Some("excalidraw") {
        little_clip_core::diagram::MAX_DRAWING_SOURCE_BYTES
    } else {
        1024 * 1024
    };
    let contents = kernel_interface::read_content_to_string_bounded(path, limit).ok()?;
    if contents.contains('\0') {
        return None;
    }
    let name = path.file_name()?.to_str().unwrap_or_default();
    if name.eq_ignore_ascii_case(".env")
        || extension.is_some_and(|ext| ext.eq_ignore_ascii_case("env"))
    {
        return Some(Preview::Summary(environment(&contents)));
    }
    if let Some(matched) = license::recognize(path, &contents) {
        return Some(Preview::Summary(license_card(matched)));
    }
    Some(Preview::Text {
        contents,
        extension: extension.map(str::to_owned),
    })
}

// Never echo values or run shell expansion. Stop at ambiguous lines rather
// than treating the second line of a quoted secret as another variable.
fn environment(text: &str) -> Summary {
    let mut card = Summary::new("Environment", "Values hidden");
    for line in text
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with('#'))
        .take(6)
    {
        let line = line
            .strip_prefix("export")
            .and_then(|v| v.strip_prefix(char::is_whitespace))
            .unwrap_or(line);
        let Some((key, value)) = line.split_once('=') else {
            break;
        };
        let key = key.trim();
        if !key.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            break;
        }
        card.row(key, "•••");
        let value = value.trim();
        if value.ends_with('\\') {
            break;
        }
        if let Some(quote @ ('\'' | '"' | '`')) = value.chars().next()
            && (value.len() == 1
                || !value.ends_with(quote)
                || value.ends_with(&format!("\\{quote}")))
        {
            break;
        }
    }
    card
}

fn license_card(matched: license::Match) -> Summary {
    let template = matched.template;
    let subtitle = match matched.quality {
        Quality::Exact => "Exact match",
        Quality::Formatting => "Formatting differs",
        Quality::Notice => "Notice differs",
        Quality::Similar(score) => {
            let mut card = Summary::new(
                "Similar license",
                format!("{} · {score}% overlap", template.id),
            );
            card.row("Compare saved terms in Files", "");
            return card;
        }
    };
    let mut card = Summary::new(format!("{} template", template.id), subtitle);
    for (label, values) in [
        ("Permissions", &template.permissions),
        ("Conditions", &template.conditions),
        ("Limitations", &template.limitations),
    ] {
        card.row(label, values.join(", "));
    }
    card
}
