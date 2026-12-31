//! EasyEDA Standard documents and single-layout project containers.
use super::{MAX_BYTES, PREFIX};
use crate::zip_content;
use std::{io::Cursor, path::Path, sync::LazyLock};
use zip::ZipArchive;

pub(in crate::eda) fn easyeda_kind(prefix: &[u8]) -> Option<u8> {
    let prefix = &prefix[..prefix.len().min(PREFIX)];
    let head = prefix
        .strip_prefix(b"\xef\xbb\xbf")
        .unwrap_or(prefix)
        .trim_ascii_start();
    if !head.starts_with(b"{") {
        return None;
    }
    // Only inspect structural fields from the prefix. A final string in the
    // middle of a UTF-8 codepoint need not prevent detection.
    static KIND: LazyLock<regex::bytes::Regex> = LazyLock::new(|| {
        regex::bytes::Regex::new(r#""docType"\s*:\s*"?([0-9])"?\s*[,}]"#).unwrap()
    });
    let captures = KIND.captures(head)?;
    let text = String::from_utf8_lossy(head);
    let sheet_set = text.contains("\"schematics\"");
    let document =
        text.contains("\"head\"") && (text.contains("\"canvas\"") || text.contains("\"shape\""));
    (sheet_set || document).then_some(captures[1][0] - b'0')
}

fn standard_board(name: &str) -> bool {
    name.ends_with(".json") && (name.contains("-PCB_") || name.starts_with("PCB_"))
}

pub(super) fn archive_label(path: &Path, prefix: &[u8]) -> Option<&'static str> {
    if !prefix.starts_with(b"PK\x03\x04") {
        return None;
    }
    let name_length = u16::from_le_bytes(prefix.get(26..28)?.try_into().ok()?);
    let first = std::str::from_utf8(prefix.get(30..30 + usize::from(name_length))?).ok()?;
    if path.extension()?.eq_ignore_ascii_case("epro")
        || (first == "SHEET/"
            && prefix.windows(6).any(|w| w == b"PCB/PK")
            && prefix.windows(12).any(|w| w == b"FOOTPRINT/PK"))
    {
        return Some("EasyEDA Pro PCB");
    }
    let backup =
        path.file_name()?.to_str()?.starts_with("BackupProjects_") && first.ends_with(".zip");
    (backup || standard_board(first)).then_some("EasyEDA Standard PCB")
}

type Project<'a> = ZipArchive<Cursor<&'a [u8]>>;

pub(super) fn project(bytes: &[u8]) -> Result<(&'static str, Vec<u8>), String> {
    let mut archive = zip_content::archive(bytes)?;
    if archive.index_for_name("project.json").is_some() {
        // KiCad's interactive importer normally asks the user to choose a
        // board. The command-line importer has no chooser or board-ID flag.
        let metadata = zip_content::entry(&mut archive, "project.json", 2 << 20)?;
        let project: serde_json::Value = serde_json::from_slice(&metadata)
            .map_err(|_| "Invalid EasyEDA Pro project metadata")?;
        let boards = project["pcbs"]
            .as_object()
            .ok_or("Missing EasyEDA Pro board list")?;
        if boards.len() != 1 {
            return Err(format!(
                "EasyEDA Pro project contains {} boards. Export one layout for preview.",
                boards.len()
            ));
        }
        return Ok(("epro", bytes.to_vec()));
    }
    Ok(("json", standard_project(archive, MAX_BYTES)?))
}

pub(in crate::eda) fn standard_project(
    mut archive: Project<'_>,
    limit: usize,
) -> Result<Vec<u8>, String> {
    // Do not let the native importer recurse through arbitrary nested ZIPs.
    // A Standard backup may wrap one project ZIP containing one board JSON.
    let nested = archive
        .file_names()
        .flatten()
        .find(|n| n.ends_with(".zip"))
        .map(|s| s.into_owned());
    if let Some(name) = nested {
        if archive.len() != 1 {
            return Err("Export a single EasyEDA project for preview".into());
        }
        let data = zip_content::entry(&mut archive, &name, limit)?;
        standard_json(zip_content::archive(&data)?, limit)
    } else {
        standard_json(archive, limit)
    }
}

fn standard_json(mut archive: Project<'_>, limit: usize) -> Result<Vec<u8>, String> {
    let mut names = archive
        .file_names()
        .flatten()
        .filter(|name| standard_board(name));
    let name = names
        .next()
        .ok_or("No Standard PCB document in project")?
        .into_owned();
    if names.next().is_some() {
        return Err("EasyEDA archive contains multiple layouts. Export one for preview.".into());
    }
    drop(names);
    let bytes = zip_content::entry(&mut archive, &name, limit)?;
    if easyeda_kind(&bytes) != Some(3) {
        return Err("Expected an EasyEDA Standard board".into());
    }
    Ok(bytes)
}
