//! VPK directory entries and declarative VMT parameters. Never process proxies,
//! includes or referenced archives. The only decoded companion is a local VTF.
use super::{AtomicBool, File, Inspection, Ordering, Report, valve};
use crate::inspection::{self, graph};
use little_clip_core::{file_inventory::format_size, kernel_interface::DocumentResources};
use std::{
    collections::BTreeSet,
    io::{Read, Seek, SeekFrom},
};

type Result<T> = std::result::Result<T, String>;

fn take<const N: usize>(input: &mut impl Read) -> Result<[u8; N]> {
    let mut data = [0; N];
    input
        .read_exact(&mut data)
        .map_err(|_| "Truncated VPK".to_owned())?;
    Ok(data)
}

fn name<'a>(input: &mut &'a [u8]) -> Result<&'a str> {
    let end = input
        .iter()
        .take(513)
        .position(|b| *b == 0)
        .ok_or("Invalid VPK component")?;
    let (path, rest) = input.split_at(end);
    *input = &rest[1..];
    std::str::from_utf8(path).map_err(|e| e.to_string())
}

fn header(file: &mut File, report: &mut Report) -> Result<(Vec<u8>, u64, u32)> {
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    if u32::from_le_bytes(take(file)?) != 0x55aa1234 {
        return Err("Missing VPK signature".into());
    }
    let version = u32::from_le_bytes(take(file)?);
    let length = u32::from_le_bytes(take(file)?) as usize;
    if !matches!(version, 1 | 2) || length > 32 << 20 {
        return Err("Unsupported VPK header or tree size".into());
    }
    report.title = format!("Valve package · VPK {version}");
    let remaining = size
        .checked_sub(12 + length as u64)
        .ok_or("Short VPK directory")?;
    let (embedded, chunks) = if version == 2 {
        sections(file, report, remaining)?
    } else {
        (remaining, 0)
    };
    let mut tree = vec![0; length];
    file.read_exact(&mut tree).map_err(|e| e.to_string())?;
    if chunks > 0 {
        checksums(file, report, embedded, chunks)?;
    }
    Ok((tree, embedded, version))
}

fn sections(file: &mut File, report: &mut Report, remaining: u64) -> Result<(u64, u64)> {
    let mut sizes = [0u64; 4];
    for value in &mut sizes {
        *value = u32::from_le_bytes(take(file)?) as u64;
    }
    let [data, archives, other, signature] = sizes;
    if 16 + sizes.iter().sum::<u64>() > remaining || archives % 28 != 0 {
        return Err("Truncated VPK sections".into());
    }
    report.row("Integrity records",format!("{} archive chunks",archives/28),format!("Stored checksums · {other} bytes\nSignature section · {signature} bytes\nValues are reported as stored, without verification."));
    Ok((data, archives / 28))
}

fn checksums(file: &mut File, report: &mut Report, data: u64, chunks: u64) -> Result<()> {
    file.seek(SeekFrom::Current(data as i64))
        .map_err(|e| e.to_string())?;
    for _ in 0..chunks.min(64) {
        let part = u32::from_le_bytes(take(file)?);
        let offset = u32::from_le_bytes(take(file)?);
        let size = u32::from_le_bytes(take(file)?);
        let digest = take::<16>(file)?.map(|b| format!("{b:02x}")).concat();
        report.row(
            format!("Archive {part:03}"),
            format!("{} at {offset}", format_size(size as u64)),
            format!("Stored MD5 · {digest}"),
        );
    }
    report.limited = chunks > 64;
    Ok(())
}

#[derive(Default)]
struct Tree {
    directories: BTreeSet<String>,
    parts: BTreeSet<u16>,
    count: usize,
    attempts: usize,
    total: u64,
}
impl Tree {
    fn folders(&mut self, path: &str, report: &mut Report) {
        for (pos, _) in path.match_indices('/').take(32) {
            let dir = &path[..pos];
            if self.directories.insert(dir.to_owned())
                && !report.row(dir, "Directory", "VPK resource folder")
            {
                break;
            }
        }
    }
    fn file(
        &mut self,
        tree: &mut &[u8],
        path: String,
        embedded: u64,
        report: &mut Report,
    ) -> Result<()> {
        self.attempts += 1;
        let crc = u32::from_le_bytes(take(tree)?);
        let preload = u16::from_le_bytes(take(tree)?) as u64;
        let index = u16::from_le_bytes(take(tree)?);
        let offset = u32::from_le_bytes(take(tree)?) as u64;
        let length = u32::from_le_bytes(take(tree)?) as u64;
        if take::<2>(tree)? != [255; 2] {
            return Err("Invalid VPK entry terminator".into());
        }
        *tree = tree.get(preload as usize..).ok_or("Short preload area")?;
        let part = if index == 0x7fff {
            if length > 0 && offset + length > embedded {
                return Err("Short embedded VPK resource".into());
            }
            "Embedded".to_owned()
        } else {
            self.parts.insert(index);
            format!("External archive {index:03}")
        };
        self.folders(&path, report);
        if report.row(
            path,
            format_size(length + preload),
            format!("{part} · offset {offset}\n{preload} preload bytes · stored CRC32 {crc:08x}"),
        ) {
            self.count += 1;
            self.total += length + preload;
        }
        Ok(())
    }
    fn read(
        &mut self,
        mut input: &[u8],
        embedded: u64,
        report: &mut Report,
        cancel: &AtomicBool,
    ) -> Result<()> {
        loop {
            let ext = name(&mut input)?;
            if ext.is_empty() {
                return Ok(());
            }
            let suffix = if ext == " " {
                String::new()
            } else {
                format!(".{ext}")
            };
            loop {
                let dir = name(&mut input)?;
                if dir.is_empty() {
                    break;
                }
                let prefix = if dir == " " {
                    String::new()
                } else {
                    format!("{dir}/")
                };
                loop {
                    if cancel.load(Ordering::Relaxed) {
                        return Err("Inventory cancelled".into());
                    }
                    let stem = name(&mut input)?;
                    if stem.is_empty() {
                        break;
                    }
                    self.file(
                        &mut input,
                        format!("{prefix}{stem}{suffix}"),
                        embedded,
                        report,
                    )?;
                    if report.rows.len() >= inspection::MAX_ROWS
                        || report.text_bytes >= inspection::MAX_TEXT
                        || self.attempts >= 12000
                    {
                        report.limited = true;
                        return Ok(());
                    }
                }
            }
        }
    }
}

pub(super) fn inventory(file: &mut File, cancel: &AtomicBool) -> Result<super::Properties> {
    let mut report = Report::default();
    let (dir, embedded, version) = header(file, &mut report)?;
    let mut tree = Tree::default();
    tree.read(&dir, embedded, &mut report, cancel)?;
    Ok(super::Properties {
        format: "VPK",
        version: version.to_string(),
        resources: (!report.limited).then_some(tree.count),
        ..Default::default()
    })
}

pub(in crate::inspection) fn read_vpk(file: &mut File, cancel: &AtomicBool) -> Result<Inspection> {
    let mut report = Report::default();
    let (bytes, embedded, _) = header(file, &mut report)?;
    let first = report.rows.len();
    let mut tree = Tree::default();
    tree.read(&bytes, embedded, &mut report, cancel)?;
    if tree.count == 0 {
        return Err("Empty VPK directory".into());
    }
    if let Ok(source) = little_clip_core::file_source::FileSource::capture_file(file)
        && let Some(stem) = source
            .path()
            .file_stem()
            .and_then(|s| s.to_str())
            .and_then(|s| s.strip_suffix("_dir"))
    {
        for part in tree.parts.iter().take(64) {
            let name = format!("{stem}_{part:03}.vpk");
            report.media_reference(&name);
            report.row(name, "External archive", "Separate VPK volume");
        }
    }
    report.summary = format!(
        "{} resources · {} listed · {} external archives",
        tree.count,
        format_size(tree.total),
        tree.parts.len()
    );
    graph::file_tree(&mut report, first);
    Ok(Inspection {
        report,
        image: None,
    })
}

fn base_texture(
    root: &DocumentResources,
    reference: &str,
    token: &AtomicBool,
) -> Result<Inspection> {
    let mut name = reference.replace('\\', "/");
    if !name.to_ascii_lowercase().ends_with(".vtf") {
        name.push_str(".vtf");
    }
    let mut file = root.open_reference(&name).map_err(|e| e.to_string())?;
    inspection::read(&mut file, "vtf", token)
}

pub(in crate::inspection) fn material(
    file: &mut File,
    dir: Option<&DocumentResources>,
    token: &AtomicBool,
) -> Result<Inspection> {
    let bytes = inspection::bytes(file, 1 << 20)?;
    let text = String::from_utf8_lossy(&bytes);
    let tokens = valve::tokens(text.trim_start_matches('\u{feff}'))?;
    let [shader, "{", body @ .., "}"] = tokens.as_slice() else {
        return Err("Invalid material definition".into());
    };
    let mut report = Report::new(format!("Valve material · {shader}"));
    let mut base = None;
    let mut depth = 0usize;
    let mut words = body.iter().copied();
    while let Some(key) = words.next() {
        if key == "}" {
            depth = depth
                .checked_sub(1)
                .ok_or("Unbalanced material definition")?;
            continue;
        }
        let value = words.next().ok_or("Missing material property")?;
        if value == "{" {
            depth += 1;
            continue;
        }
        if key.eq_ignore_ascii_case("$basetexture") {
            base = Some(value);
        }
        if !report.row(key, value, format!("Shader · {shader}\n{key} = {value}")) {
            break;
        }
    }
    report.summary = format!("{} parameters · passive material", report.rows.len());
    let mut image = None;
    if let (Some(root), Some(name)) = (dir, base) {
        match base_texture(root, name, token) {
            Ok(texture) => {
                report.summary += &format!(" · {}", texture.report.summary);
                report.visual = texture.report.visual;
                // The material rows describe shader parameters, not texture levels.
                if let inspection::Visual::Asset(asset) = &mut report.visual
                    && let inspection::visual::Kind::Texture(base) = &mut asset.kind
                {
                    base.mip_rows = false;
                }
                report.limited |= texture.report.limited;
                image = texture.image;
            }
            Err(reason) => report.summary += &format!(" · Base texture unavailable ({reason})"),
        }
    }
    Ok(Inspection { report, image })
}
