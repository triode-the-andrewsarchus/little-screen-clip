//! Compare the records of the same inspection used by the strip and Canvas.
use super::{AtomicBool, Facts, File, Path, ReadCheck};
use crate::file_manager::reference::probe;
use clip_file_formats::inspection;
use little_clip_core::file_format::{inspection_extension, lowercase_extension};
use std::{collections::BTreeMap, os::unix::fs::FileExt};

fn matches_source(path: &Path, ext: &str, token: &AtomicBool, held: Option<&File>) -> bool {
    let playlist = matches!(ext, "m3u" | "m3u8");
    if !playlist
        && !matches!(
            ext,
            "key" | "mpd" | "img" | "hex" | "map" | "bit" | "sof" | "svf" | "dts"
        )
    {
        return matches!(
            ext,
            "bpg"
                | "jxr"
                | "wdp"
                | "deb"
                | "rpm"
                | "pkg.tar.zst"
                | "pkg.tar.xz"
                | "jar"
                | "ear"
                | "war"
                | "apk"
                | "appimage"
                | "iso"
                | "sqfs"
                | "squashfs"
                | "crx"
                | "xpi"
                | "msi"
                | "wpd"
                | "pages"
                | "dmg"
                | "m4s"
                | "insv"
                | "appx"
                | "msix"
                | "cab"
                | "ova"
                | "ovf"
                | "vbox"
                | "vdi"
                | "vmdk"
                | "qcow2"
                | "chd"
                | "torrent"
                | "srec"
                | "s19"
                | "s28"
                | "s37"
                | "uf2"
                | "dtsi"
                | "dtb"
                | "svd"
        );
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

fn comparison_extension(path: &Path) -> Option<std::borrow::Cow<'_, str>> {
    inspection_extension(path).or_else(|| lowercase_extension(path))
}

fn special_tag(path: &Path, file: &File, token: &AtomicBool) -> Option<&'static str> {
    if !probe::specialized(path) {
        return None;
    }
    probe::recognize(file, path, token).filter(|s| {
        s.starts_with("boot-")
            || s.starts_with("capture-")
            || *s == "pgm"
            || probe::source_ext(path) == Some(*s)
    })
}

pub(super) fn candidate(path: &Path, token: &AtomicBool) -> bool {
    if probe::specialized(path)
        && let Ok((file, _)) = ReadCheck::default().open(path, None, token)
        && special_tag(path, &file, token).is_some()
    {
        return true;
    }
    comparison_extension(path).is_some_and(|ext| matches_source(path, &ext, token, None))
}

#[derive(Default)]
pub(super) struct Indexes {
    pub boot: Option<Box<inspection::boot::Index>>,
    pub profile: Option<Box<inspection::profile::Profile>>,
    pub limited: bool,
}

pub(super) fn load(
    path: &Path,
    file: &mut File,
    token: &AtomicBool,
    facts: &mut Facts,
    allow_raw: bool,
    already_decoded: bool,
) -> Result<(bool, Indexes), String> {
    // A verified loader takes precedence over a generic .bin inspection.
    let ext = if let Some(tag) = special_tag(path, file, token) {
        std::borrow::Cow::Borrowed(tag)
    } else if allow_raw && super::super::binary_strip::raw(path) {
        add(
            facts,
            super::super::binary_strip::inspect_held(file, token)?.into_report(),
        );
        return Ok((true, Indexes::default()));
    } else if already_decoded {
        return Ok((true, Indexes::default()));
    } else if let Some(ext) =
        comparison_extension(path).filter(|ext| matches_source(path, ext, token, Some(file)))
    {
        ext
    } else {
        return Ok((false, Indexes::default()));
    };
    let index = match inspection::read(file, &ext, token) {
        Ok(mut data) => {
            let indexes = Indexes {
                boot: data.report.boot.take(),
                profile: data.report.profile.take(),
                limited: data.report.limited,
            };
            if indexes.profile.is_some() && data.report.rows.len() > 512 {
                data.report.rows.truncate(512);
                facts.add(
                    "Decoded fields",
                    "First 512 rows. Hotspots use the complete inspected capture.",
                );
            }
            if inspection::linux_config::candidate(&ext) {
                inspection::linux_config::comparison_rows(&mut data.report);
            }
            add(facts, data.report);
            indexes
        }
        Err(e) => {
            facts.add("Inspection unavailable", e);
            Indexes::default()
        }
    };
    Ok((true, index))
}

pub(super) fn add(facts: &mut Facts, report: inspection::Report) {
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
    fn decoded_facts(path: &Path, cancel: &AtomicBool) -> Facts {
        let mut facts = Facts::default();
        let (decoded, indexes) = load(
            path,
            &mut File::open(path).unwrap(),
            cancel,
            &mut facts,
            true,
            false,
        )
        .unwrap();
        assert!(decoded && indexes.boot.is_none());
        assert!(indexes.profile.is_none());
        facts
    }

    #[test]
    fn storage_candidates_use_the_same_torrent_records_as_the_viewer() {
        let cancel = AtomicBool::new(false);
        for ext in [
            "ova",
            "ovf",
            "vbox",
            "vdi",
            "vmdk",
            "qcow2",
            "chd",
            "appx",
            "msix",
            "cab",
            "pkg.tar.zst",
        ] {
            let name = format!("Survey.{ext}");
            assert!(candidate(Path::new(&name), &cancel), "{ext}");
        }
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("Survey.TORRENT");
        std::fs::write(
            &path,
            b"d4:infod6:lengthi4e4:name4:data12:piece lengthi4e6:pieces20:01234567890123456789ee",
        )
        .unwrap();
        let facts = decoded_facts(&path, &cancel);
        assert!(facts.0["data · 0001"].contains("pieces 0–0"));
    }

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
        let facts = decoded_facts(&path, &cancel);
        assert_eq!(facts.0["MEDIA · 0002"], "LANGUAGE=\"nl\"");
        assert!(facts.0.values().any(|v| v.contains("master.m3u8")));
    }
}
