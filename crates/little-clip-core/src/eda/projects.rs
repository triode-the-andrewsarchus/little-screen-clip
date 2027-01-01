//! Passive EDA project inspection. Embedded circuit data stays in memory,
//! and referenced drawings, firmware, libraries and scripts are never opened.
use super::{MAX_BYTES, check_cancelled, drawing::Drawing};
use std::{
    collections::BTreeSet,
    io::{Cursor, Read},
    path::Path,
    sync::atomic::AtomicBool,
};
mod legacy;
pub(super) use legacy::{eagle_metrics, pad_metrics};
pub(super) use orcad::metrics as orcad_metrics;
pub(super) use workbench::metrics as ni_metrics;
mod orcad;
mod proteus;
mod sprint;
pub(super) use sprint::header as sprint_header;
mod workbench;

fn ext(path: &Path) -> String {
    path.extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}
fn multisim(s: &str) -> bool {
    matches!(s.as_bytes(), [b'm', b's', b'1', b'0'..=b'9'])
}
pub fn candidate(path: &Path) -> bool {
    let suffix = ext(path);
    multisim(&suffix)
        || matches!(
            suffix.as_str(),
            "pdsprj"
                | "dsn"
                | "olb"
                | "dbk"
                | "obk"
                | "ewprj"
                | "dip"
                | "dch"
                | "pcb"
                | "sch"
                | "lay6"
        )
}
fn contains(data: &[u8], needle: &[u8]) -> bool {
    data.windows(needle.len()).any(|s| s == needle)
}
pub fn detect(path: &Path, prefix: &[u8]) -> Option<&'static str> {
    let head = &prefix[..prefix.len().min(8192)];
    let suffix = ext(path);
    if matches!(suffix.as_str(), "dsn" | "olb" | "dbk" | "obk")
        && head.starts_with(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1")
    {
        return orcad::detect(&suffix, head);
    }
    if let Some(kind) = legacy::detect(&suffix, head) {
        return Some(kind);
    }
    Some(match suffix.as_str() {
        "pdsprj" if head.starts_with(b"PK\x03\x04") => "Proteus project",
        "dsn" if head.starts_with(proteus::MAGIC) => "Proteus ISIS",
        "dip" if head.starts_with(b"\x07DTBOARD") => "DipTrace PCB",
        "dch" if head.starts_with(b"\x07DTSCHEM") => "DipTrace schematic",
        "lay6" if head.starts_with(b"\x063\xaa\xff") => "Sprint Layout 6",
        "pcb" | "sch" if head.starts_with(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1") => {
            if contains(head, b"DesignSpark") {
                "DesignSpark"
            } else if contains(head, b"Easy-PC") {
                "Easy-PC"
            } else {
                return None;
            }
        }
        "ewprj" if head.starts_with(workbench::ULTI) => "NI Ultiboard",
        s if multisim(s) && head.starts_with(workbench::MSM) => "NI Multisim",
        _ => return None,
    })
}

pub fn read(path: &Path, bytes: &[u8], cancel: &AtomicBool) -> Result<Drawing, String> {
    check_cancelled(cancel, "Project cancelled")?;
    if bytes.len() > MAX_BYTES {
        return Err("Oversized EDA project".into());
    }
    let name = detect(path, bytes).ok_or("Unrecognized EDA project")?;
    let title = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let mut out = Drawing::new(name, title, "mm");
    inspect(&ext(path), bytes, &mut out, cancel)?;
    if out.is_empty() {
        project_list(&mut out);
    }
    if out.is_empty() {
        return Err("No supported project records".into());
    }
    Ok(out)
}

fn inspect(
    suffix: &str,
    bytes: &[u8],
    out: &mut Drawing,
    cancel: &AtomicBool,
) -> Result<(), String> {
    match suffix {
        "pdsprj" => proteus::project(bytes, out, cancel),
        "dsn" if bytes.starts_with(proteus::MAGIC) => proteus::sheet(bytes, out, cancel),
        "dsn" | "dbk" | "olb" | "obk" => orcad::read(bytes, out, cancel),
        "dip" | "dch" => inventory(bytes, true, out, cancel),
        "pcb" if bytes[0] == 0 => legacy::pads(bytes, out, cancel),
        "sch" if bytes[0] == 16 => legacy::eagle(bytes, out, cancel),
        "pcb" | "sch" => design(bytes, out, cancel),
        "lay6" => sprint::board(bytes, out, cancel),
        _ => workbench::project(bytes, out, cancel),
    }
}

fn project_list(out: &mut Drawing) {
    out.units = "rows";
    out.notes.push("Stored project information only. The list layout is generated and has no physical dimensions.".into());
    let rows = out
        .details
        .iter()
        .take(24)
        .map(|(key, value)| {
            format!("{key}   {value}")
                .chars()
                .take(64)
                .collect::<String>()
        })
        .collect::<Vec<_>>();
    if rows.len() < out.details.len() {
        out.notes.push(format!(
            "First {} of {} records shown. See Details for the complete index.",
            rows.len(),
            out.details.len()
        ));
    }
    for (i, row) in rows.iter().enumerate() {
        let y = -(i as f64);
        out.line("Separators", [-14., y - 0.5], [14., y - 0.5], 0.);
        out.label("Project", [0., y], row);
    }
}

fn design(bytes: &[u8], out: &mut Drawing, cancel: &AtomicBool) -> Result<(), String> {
    let mut file = cfb::CompoundFile::open(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let mut kind = String::new();
    file.open_stream("\x05FileType")
        .map_err(|e| e.to_string())?
        .take(80)
        .read_to_string(&mut kind)
        .map_err(|e| e.to_string())?;
    if !kind.contains("Design") {
        return Err("Unknown PCB design stream".into());
    }
    out.details.push((
        "Document".into(),
        kind.trim_matches(|c: char| c.is_control() || c.is_whitespace())
            .into(),
    ));
    let mut data = Vec::new();
    file.open_stream("Contents")
        .map_err(|e| e.to_string())?
        .take(MAX_BYTES as u64)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    inventory(&data, false, out, cancel)
}

// Both formats store length-prefixed names. Limit recovery to printable
// names with a matching length, never infer connectivity from nearby strings.
fn inventory(
    data: &[u8],
    wide: bool,
    out: &mut Drawing,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let mut names = BTreeSet::new();
    let width = if wide { 2 } else { 1 };
    for (i, &n) in data.iter().enumerate() {
        if i.is_multiple_of(65536) {
            check_cancelled(cancel, "Project cancelled")?
        }
        if !(3..=80).contains(&n) {
            continue;
        }
        let Some(raw) = data.get(i + 1..i + 1 + width * usize::from(n)) else {
            continue;
        };
        if wide && raw[0] != 0 || !raw[width - 1].is_ascii_alphabetic() {
            continue;
        }
        if !raw
            .chunks_exact(width)
            .all(|p| (!wide || p[0] == 0) && matches!(p[width - 1], 32..=126))
        {
            continue;
        }
        let name: String = raw
            .chunks_exact(width)
            .map(|p| char::from(p[width - 1]))
            .collect();
        if names.insert(name.clone()) {
            out.details.push(("Stored text".into(), name));
            if names.len() >= 512 {
                break;
            }
        }
    }
    out.notes.push("Partial index of length-prefixed text. Component artwork, routing and connectivity are unavailable.".into());
    Ok(())
}

fn xml(bytes: &[u8]) -> Result<roxmltree::Document<'_>, String> {
    roxmltree::Document::parse_with_options(
        std::str::from_utf8(bytes).map_err(|e| e.to_string())?,
        roxmltree::ParsingOptions {
            nodes_limit: 150_000,
            ..Default::default()
        },
    )
    .map_err(|e| e.to_string())
}
fn take<'a>(src: &mut &'a [u8], n: usize) -> Result<&'a [u8], String> {
    let (data, rest) = src.split_at_checked(n).ok_or("Truncated project record")?;
    *src = rest;
    Ok(data)
}
fn count(src: &mut &[u8]) -> Result<usize, String> {
    Ok(u32::from_le_bytes(take(src, 4)?.try_into().unwrap()) as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn project_extensions_need_matching_contents() {
        for name in [
            "empty.sch",
            "x.pcb",
            "x.DSN",
            "x.pdsprj",
            "x.dch",
            "x.dip",
            "x.lay6",
            "x.ms14",
            "x.ewprj",
        ] {
            assert!(candidate(Path::new(name)));
            assert!(detect(Path::new(name), b"other").is_none());
        }
        assert!(detect(Path::new("x.dsn"), b"(pcb something)").is_none());
    }

    #[test]
    fn diptrace_lists_are_metadata_only() {
        let data = b"\x07DTSCHEM\x00\x05\x00S\x00h\x00e\x00e\x00t";
        let drawing = read(Path::new("circuit.dch"), data, &AtomicBool::new(false)).unwrap();
        assert_eq!(drawing.units, "rows");
        assert_eq!(drawing.details[0].1, "Sheet");
    }

    #[test]
    fn proteus_limits_paths_to_the_first_sheet() {
        let mut data = proteus::MAGIC.to_vec();
        for size in [100_000i32, 500_000] {
            data.extend_from_slice(b"ISIS CIRCUIT FILE\x1a\x00\x1d\x00\x00\x00");
            data.extend_from_slice(&[0; 18]);
            data.extend_from_slice(b"\x02\x7fWIRE\x00\x00\x00\x02\x00");
            data.extend_from_slice(&[0; 8]);
            data.extend_from_slice(&size.to_le_bytes());
            data.extend_from_slice(&size.to_le_bytes());
        }
        let sheet = read(Path::new("root.dsn"), &data, &AtomicBool::new(false))
            .unwrap()
            .finish(&data)
            .unwrap();
        assert_eq!(sheet.layers["Wires"], 1);
        assert_eq!(sheet.bounds, [0., -1., 1., 0.]);
    }

    #[test]
    fn truncated_and_oversized_projects_fail() {
        for n in [u64::MAX, 0, 1] {
            let mut data = workbench::MSM.to_vec();
            data.extend_from_slice(&n.to_le_bytes());
            data.extend_from_slice(&u32::MAX.to_le_bytes());
            data.extend_from_slice(&1u32.to_le_bytes());
            assert!(read(Path::new("circuit.ms13"), &data, &AtomicBool::new(false)).is_err());
        }
        assert!(
            read(
                Path::new("x.lay6"),
                b"\x063\xaa\xff",
                &AtomicBool::new(false)
            )
            .is_err()
        );
    }

    #[test]
    fn sprint_paths_follow_the_stored_copper_layer() {
        let mut data = b"\x063\xaa\xff\x01\x00\x00\x00".to_vec();
        data.resize(538, 0);
        data.extend_from_slice(&1u32.to_le_bytes());
        let mut header = [0; 77];
        header[0] = 6;
        header[22] = 3;
        data.extend_from_slice(&header);
        data.extend_from_slice(&[0; 12]);
        data.extend_from_slice(&2u32.to_le_bytes());
        for v in [0f32, 0., 10000., 20000.] {
            data.extend_from_slice(&v.to_le_bytes())
        }
        let board = read(Path::new("x.lay6"), &data, &AtomicBool::new(false))
            .unwrap()
            .finish(&data)
            .unwrap();
        assert_eq!(board.layers["Bottom copper"], 1);
        assert_eq!(board.bounds, [0., -2., 1., 0.]);
    }
}
