//! Local classification against the full Choose a License catalog. A similar
//! document is a comparison candidate, never evidence of the file's terms.
mod comparison;
pub use comparison::{Comparison, Fragment, Hunk, Side, compare};

use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    path::Path,
    sync::{Arc, LazyLock},
};

#[derive(Deserialize, Debug)]
pub struct License {
    pub title: String,
    pub id: &'static str,
    pub slug: &'static str,
    pub permissions: Vec<&'static str>,
    pub conditions: Vec<&'static str>,
    pub limitations: Vec<&'static str>,
    pub text: String,
    digest: &'static str,
    heading: Option<&'static str>,
    body: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quality {
    Exact,
    Formatting,
    Notice,
    /// Percentage of three-word phrase overlap, capped below 100.
    Similar(u8),
}

#[derive(Debug, Clone)]
pub struct Match {
    /// Original wording, including any terms appended to a changed copyright line.
    pub saved_notice: Option<Arc<str>>,
    pub template: &'static License,
    pub quality: Quality,
}

static CATALOG: LazyLock<Vec<License>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("license/catalog.json")).expect("generated license catalog")
});

fn candidate(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let name = name.to_ascii_lowercase();
    let stem = name.strip_suffix(".md").unwrap_or(&name);
    name.ends_with(".txt")
        || ["license", "licence", "copying"].iter().any(|p| {
            stem == *p
                || stem
                    .strip_prefix(p)
                    .is_some_and(|s| s.starts_with(['-', '.']))
        })
}

fn fingerprint(text: &str) -> String {
    let mut hash = Sha256::new();
    for (i, word) in text.split_whitespace().enumerate() {
        if i != 0 {
            hash.update(b" ");
        }
        hash.update(word.as_bytes());
    }
    format!("{:x}", hash.finalize())
}

fn notice(line: &str) -> bool {
    let holder = line.strip_prefix("copyright").unwrap_or(line).trim_start();
    let holder = holder
        .strip_prefix("(c)")
        .or_else(|| holder.strip_prefix('©'))
        .unwrap_or(holder)
        .trim_start();
    holder.starts_with("[year]")
        || (line != holder
            && holder
                .as_bytes()
                .get(..4)
                .is_some_and(|b| b.iter().all(u8::is_ascii_digit)))
}

/// Match the complete body only for templates with a replaceable notice.
/// Keep a distinct classification since the header may contain additional text.
fn changed_notice(lower: &str) -> Option<&'static License> {
    let mut lines = lower.lines().map(str::trim).filter(|l| !l.is_empty());
    let first = lines.next()?;
    let heading = if notice(first) {
        ""
    } else {
        if !notice(lines.next()?) {
            return None;
        }
        match first {
            "the mit license (mit)" | "the mit license" => "mit license",
            _ => first,
        }
    };
    let body = fingerprint(&lines.collect::<Vec<_>>().join(" "));
    CATALOG.iter().find(|entry| {
        entry.body == Some(body.as_str()) && (heading.is_empty() || entry.heading == Some(heading))
    })
}

/// Only the approximate stage uses phrase hashes. Keep multiplicity so a
/// repeated boilerplate sentence cannot account for the rest of a license.
fn phrases(lower: &str) -> Vec<u64> {
    let words: Vec<_> = lower.split_whitespace().collect();
    let mut hashes: Vec<_> = words
        .windows(3)
        .map(|group| {
            let mut h = DefaultHasher::new();
            group.hash(&mut h);
            h.finish()
        })
        .collect();
    hashes.sort_unstable();
    hashes
}

fn dice(left: &[u64], right: &[u64]) -> f32 {
    let mut right_iter = right.iter().peekable();
    let mut shared = 0;
    for phrase in left {
        while right_iter.next_if(|p| *p < phrase).is_some() {}
        if right_iter.next_if_eq(&phrase).is_some() {
            shared += 1;
        }
    }
    (2 * shared) as f32 / (left.len() + right.len()) as f32
}

fn nearest(lower: &str) -> Option<Match> {
    static INDEX: LazyLock<Vec<Vec<u64>>> = LazyLock::new(|| {
        CATALOG
            .iter()
            .map(|v| phrases(&v.text.to_lowercase()))
            .collect()
    });
    let input = phrases(lower);
    let mut ranked: Vec<_> = CATALOG
        .iter()
        .zip(INDEX.iter())
        .filter_map(|(template, reference)| {
            // A perfect match of the shorter text still has to be competitive.
            let total = reference.len() + input.len();
            if 2 * input.len().min(reference.len()) * 100 < 75 * total {
                return None;
            }
            Some((dice(&input, reference), template))
        })
        .collect();
    ranked.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
    let &(score, template) = ranked.first()?;
    // Withhold close calls between related licenses (e.g. BSD variants).
    if score < 0.80 || ranked.get(1).is_some_and(|(next, _)| score - next < 0.02) {
        return None;
    }
    Some(Match {
        saved_notice: None,
        template,
        quality: Quality::Similar((score * 100.).round().min(99.) as u8),
    })
}

/// Classify the complete saved document, never a truncated prefix. Only
/// byte-for-byte identity permits the UI to omit the comparison.
pub fn recognize(path: &Path, text: &str) -> Option<Match> {
    if !(300..=65536).contains(&text.len()) || !candidate(path) {
        return None;
    }
    let source = text
        .trim_start_matches('\u{feff}')
        .trim()
        .trim_start_matches('#')
        .trim_start();
    let lower = source.to_lowercase();
    let lower = lower.as_str();
    let hash = fingerprint(lower);
    if let Some(template) = CATALOG.iter().find(|entry| entry.digest == hash) {
        let quality = if template.text == text {
            Quality::Exact
        } else {
            Quality::Formatting
        };
        return Some(Match {
            template,
            quality,
            saved_notice: None,
        });
    }
    if let Some(template) = changed_notice(lower) {
        let saved_notice = source
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .take(2)
            .find(|line| notice(&line.to_lowercase()))
            .filter(|line| line.len() <= 512)
            .map(Arc::from);
        return Some(Match {
            saved_notice,
            template,
            quality: Quality::Notice,
        });
    }
    nearest(lower)
}

#[cfg(test)]
mod tests;
