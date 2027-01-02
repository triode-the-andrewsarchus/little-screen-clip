use super::{Catalog, Plan, texture};
use std::io::{Read, Seek, SeekFrom};

struct Lump {
    name: String,
    start: u64,
    size: usize,
    row: usize,
    image: Option<texture::Encoding>,
}
fn read_at(file: &mut (impl Read + Seek), start: u64, len: usize) -> Result<Vec<u8>, String> {
    file.seek(SeekFrom::Start(start))
        .map_err(|e| e.to_string())?;
    let mut bytes = vec![0; len];
    file.read_exact(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes)
}

pub(super) fn read(file: &mut (impl Read + Seek), c: &mut Catalog<'_>) -> Result<(), String> {
    let (_, lumps) = directory(file, c)?;
    let palette = lumps
        .iter()
        .find(|l| l.name == "PLAYPAL" && (768..=65536).contains(&l.size))
        .map(|l| read_at(file, l.start, l.size))
        .transpose()?;
    for (marker, _) in lumps
        .windows(2)
        .enumerate()
        .filter(|(_, p)| matches!(p[1].name.as_str(), "THINGS" | "TEXTMAP"))
    {
        c.check()?;
        c.map_files += 1;
        map(file, &lumps[marker..], c)?;
    }
    resources(file, c, &lumps, palette.as_deref())
}

pub(super) fn inventory(
    file: &mut std::fs::File,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<super::Properties, String> {
    let mut c = super::catalog("wad", cancel);
    let (format, lumps) = directory(file, &mut c)?;
    if c.report.limited {
        return Err("WAD index is incomplete".into());
    }
    let maps = lumps
        .windows(2)
        .filter(|pair| matches!(pair[1].name.as_str(), "THINGS" | "TEXTMAP"))
        .count();
    let size = lumps.iter().map(|v| v.size as u64).sum();
    Ok(super::Properties {
        format,
        graphics: Some(c.textures),
        sounds: Some(c.sounds),
        resources: Some(lumps.len()),
        maps: Some(maps),
        unpacked: Some(size),
        ..Default::default()
    })
}
fn resources(
    file: &mut (impl Read + Seek),
    c: &mut Catalog<'_>,
    lumps: &[Lump],
    palette: Option<&[u8]>,
) -> Result<(), String> {
    for lump in lumps {
        c.check()?;
        if let Some(kind) = lump.image
            && c.reserve(lump.size, false)
        {
            texture::add(
                c,
                lump.row,
                &read_at(file, lump.start, lump.size)?,
                kind,
                palette,
            );
        }
    }
    Ok(())
}

// Use the same namespace and name rules for the viewer and for counts.
// Marker lumps are not themselves graphics, even inside a namespace.
fn image_kind(
    namespace: &mut Option<texture::Encoding>,
    name: &str,
    size: usize,
    c: &mut Catalog<'_>,
) -> Option<texture::Encoding> {
    use texture::Encoding::{Flat, Patch};
    match name {
        "FF_START" | "F_START" => *namespace = Some(Flat),
        "SS_START" | "S_START" | "PP_START" | "P_START" | "TX_START" => *namespace = Some(Patch),
        n if n.ends_with("_END") => *namespace = None,
        _ if size == 0 => (),
        _ if namespace.is_some() => {
            c.textures += 1;
            return *namespace;
        }
        "TITLEPIC" | "INTERPIC" | "CREDIT" | "HELP" | "HELP1" | "HELP2" => {
            c.textures += 1;
            return Some(Patch);
        }
        n if n.starts_with("DS") || n.starts_with("DP") || n.starts_with("D_") => c.sounds += 1,
        _ => (),
    }
    None
}

fn directory(
    file: &mut (impl Read + Seek),
    c: &mut Catalog<'_>,
) -> Result<(&'static str, Vec<Lump>), String> {
    let len = file.seek(SeekFrom::End(0)).map_err(|e| e.to_string())?;
    file.rewind().map_err(|e| e.to_string())?;
    let mut header = [0; 12];
    file.read_exact(&mut header).map_err(|e| e.to_string())?;
    let [magic, count, offset] = *header.as_chunks::<4>().0.first_chunk::<3>().unwrap();
    let count = u32::from_le_bytes(count) as usize;
    let offset = u32::from_le_bytes(offset) as u64;
    if !matches!(&magic, b"IWAD" | b"PWAD")
        || count > super::super::MAX_ROWS
        || offset + 16 * count as u64 > len
    {
        return Err("Invalid or oversized WAD directory".into());
    }
    let directory = read_at(file, offset, 16 * count)?;
    let mut lumps = Vec::new();
    let mut namespace = None;
    for entry in directory.as_chunks::<16>().0 {
        c.check()?;
        let start = u32::from_le_bytes(entry[..4].try_into().unwrap()) as u64;
        let size = u32::from_le_bytes(entry[4..8].try_into().unwrap()) as usize;
        if size > 0 && start + size as u64 > len {
            return Err("WAD resource points outside the archive".into());
        }
        let name =
            String::from_utf8_lossy(entry[8..].split(|&b| b == 0).next().unwrap_or_default())
                .to_ascii_uppercase();
        let row = c.report.rows.len();
        if !c.report.row(
            &name,
            format!("{size} bytes"),
            format!("Lump {} · offset {start} · {size} bytes", lumps.len()),
        ) {
            break;
        }
        lumps.push(Lump {
            image: image_kind(&mut namespace, &name, size, c),
            name,
            start,
            size,
            row,
        });
    }
    Ok((if &magic == b"IWAD" { "IWAD" } else { "PWAD" }, lumps))
}

fn map(file: &mut (impl Read + Seek), lumps: &[Lump], c: &mut Catalog<'_>) -> Result<(), String> {
    let row = lumps[0].row;
    let first = &lumps[1];
    if first.name == "TEXTMAP" {
        if c.reserve(first.size, true) {
            let bytes = read_at(file, first.start, first.size)?;
            if let Some(plan) = super::mesh::textmap(row, &bytes, c.token) {
                c.plan(row, "UDMF", plan)
            }
        }
        return Ok(());
    }
    if lumps.get(2).is_none_or(|l| l.name != "LINEDEFS") {
        return Ok(());
    }
    let lines = &lumps[2];
    let Some(vertices) = lumps.get(4).filter(|l| l.name == "VERTEXES") else {
        return Ok(());
    };
    if !c.reserve(lines.size + vertices.size, true) {
        return Ok(());
    }
    let hexen = lumps.get(11).is_some_and(|l| l.name == "BEHAVIOR");
    let plan = binary(
        row,
        hexen,
        &read_at(file, vertices.start, vertices.size)?,
        &read_at(file, lines.start, lines.size)?,
    )?;
    c.plan(row, if hexen { "Hexen" } else { "Doom" }, plan);
    Ok(())
}

fn binary(row: usize, hexen: bool, points: &[u8], line_data: &[u8]) -> Result<Plan, String> {
    let mut plan = Plan::new(row);
    let stride = if hexen { 16 } else { 14 };
    if !line_data.len().is_multiple_of(stride) || !points.len().is_multiple_of(4) {
        return Err("Incomplete binary map table".into());
    }
    for line in line_data.chunks_exact(stride).take(32768) {
        let vertex = |a, b| -> Result<_, String> {
            let i = u16::from_le_bytes([a, b]) as usize;
            let &[x, y, u, v] = points
                .as_chunks::<4>()
                .0
                .get(i)
                .ok_or("Unknown linedef vertex")?;
            Ok([
                i16::from_le_bytes([x, y]) as f32,
                i16::from_le_bytes([u, v]) as f32,
            ])
        };
        plan.edge(vertex(line[0], line[1])?, vertex(line[2], line[3])?);
    }
    Ok(plan)
}
