//! Compare the records of the same inspection used by the strip and Canvas.
use super::{AtomicBool, Facts, File, Path, ReadCheck};
use crate::file_manager::reference::probe;
use clip_file_formats::inspection;
use little_clip_core::file_format::lowercase_extension;
use std::{collections::BTreeMap, os::unix::fs::FileExt};

fn matches_source(path: &Path, ext: &str, token: &AtomicBool, held: Option<&File>) -> bool {
    let playlist = matches!(ext, "m3u" | "m3u8");
    if !playlist && !matches!(ext, "key" | "mpd" | "img") {
        return matches!(ext, "msi" | "wpd" | "pages" | "dmg" | "m4s" | "insv");
    }
    let opened;
    let file = if let Some(f) = held {
        f
    } else {
        let Ok((f, _)) = ReadCheck::default().open(path, None, token) else {
            return false;
        };
        opened = f;
        &opened
    };
    if !playlist {
        return probe::recognize(file, path, token) == Some(ext);
    }
    let mut head = [0; 8192];
    let n = file.read_at(&mut head, 0).unwrap_or(0);
    head[..n].windows(8).any(|s| s == b"\n#EXT-X-")
}

pub(super) fn candidate(path: &Path, token: &AtomicBool) -> bool {
    lowercase_extension(path).is_some_and(|ext| matches_source(path, &ext, token, None))
}

pub(super) fn load(path: &Path, file: &mut File, token: &AtomicBool, facts: &mut Facts) -> bool {
    let Some(ext) = lowercase_extension(path) else {
        return false;
    };
    if !matches_source(path, &ext, token, Some(file)) {
        return false;
    }
    match inspection::read(file, &ext, token) {
        Ok(data) => add(facts, data.report),
        Err(e) => facts.add("Inspection unavailable", e),
    }
    true
}

fn add(facts: &mut Facts, report: inspection::Report) {
    facts.add("Document", report.title);
    facts.add("Summary", report.summary);
    if report.limited {
        facts.add("Inspection limit", "Partial records");
    }
    let mut numbers = BTreeMap::new();
    for row in &report.rows {
        // Facts reserves 512 bytes for a key. Keep room for the occurrence
        // and part even when multiple archive paths share a very long prefix.
        let name = &row.name[..row.name.floor_char_boundary(480)];
        let n = numbers.entry(name).or_insert(0usize);
        *n += 1;
        let value = if row.detail.is_empty() || row.detail == row.value {
            row.value.clone()
        } else {
            format!("{} · {}", row.value, row.detail)
        };
        let key = format!("{name} · {n:04}");
        if name.len() != row.name.len() {
            facts.add(&format!("{key} · name"), &row.name);
        }
        // Keep edits later in long document paragraphs visible in comparisons.
        let mut text = value.as_str();
        let mut part = 1;
        while text.len() > 4096 {
            let (chunk, tail) = text.split_at(text.floor_char_boundary(4096));
            facts.add(&format!("{key} · part {part:03}"), chunk);
            text = tail;
            part += 1;
        }
        facts.add(&key, text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn long_record_names_and_multibyte_paragraphs_retain_their_endings() {
        let mut report = inspection::Report::default();
        for suffix in ["A", "B"] {
            report.rows.push(inspection::Row {
                name: format!("{}{suffix}", "x".repeat(510)),
                value: "Page".into(),
                detail: format!("{}{suffix}", "界".repeat(2000)),
                span: None,
            });
        }
        let mut facts = Facts::default();
        add(&mut facts, report);
        for suffix in ["A", "B"] {
            assert!(
                facts
                    .0
                    .values()
                    .any(|s| s.ends_with(&format!("界{suffix}")))
            );
            assert!(facts.0.values().any(|s| s.ends_with(&format!("x{suffix}"))));
        }
    }

    #[test]
    fn only_hls_uses_decoded_fields_and_repeated_tags_are_compared_separately() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("Set.m3u8");
        let cancel = AtomicBool::new(false);
        std::fs::write(&path, "#EXTM3U\n#EXTINF:2,Local\nlocal.ogg").unwrap();
        assert!(!candidate(&path, &cancel));
        std::fs::write(&path,"#EXTM3U\n#EXT-X-MEDIA:LANGUAGE=\"en\"\n#EXT-X-MEDIA:LANGUAGE=\"nl\"\n#EXT-X-STREAM-INF:BANDWIDTH=100\nmaster.m3u8").unwrap();
        assert!(candidate(&path, &cancel));
        let mut facts = Facts::default();
        assert!(load(
            &path,
            &mut File::open(&path).unwrap(),
            &cancel,
            &mut facts
        ));
        assert_eq!(facts.0["MEDIA · 0002"], "LANGUAGE=\"nl\"");
        assert!(facts.0.values().any(|v| v.contains("master.m3u8")));
    }
}
