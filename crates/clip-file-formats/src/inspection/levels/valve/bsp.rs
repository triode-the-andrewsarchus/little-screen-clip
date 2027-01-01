//! Source and GoldSrc store positions in lump 3 and pairs of vertex indices
//! in lump 12. Read only the header and the specific uncompressed lumps used.
use super::*;
use std::io::{Read, Seek, SeekFrom};

struct Lump {
    offset: u64,
    size: usize,
    version: u32,
    compressed: bool,
}

fn u32_at(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

fn directory(data: &[u8], source: bool, length: u64) -> Result<Vec<Lump>, String> {
    let (base, step, count) = if source { (8, 16, 64) } else { (4, 8, 15) };
    let header_len = base + count * step + if source { 4 } else { 0 };
    if data.len() < header_len {
        return Err("Truncated BSP directory".into());
    }
    // Some v21 branches store the version before the offset and size.
    let swapped = source
        && u32_at(data, 4) == 21
        && u32_at(data, 8) < header_len as u32
        && u32_at(data, 12) >= header_len as u32;
    let mut lumps = Vec::new();
    for i in 0..count {
        let start = base + i * step;
        let p = start + if swapped { 4 } else { 0 };
        let offset = u64::from(u32_at(data, p));
        let size = u32_at(data, p + 4) as usize;
        if size != 0 && (offset < header_len as u64 || offset + size as u64 > length) {
            return Err(format!("BSP lump {i} outside file"));
        }
        let version = if source {
            u32_at(data, if swapped { start } else { start + 8 })
        } else {
            0
        };
        lumps.push(Lump {
            offset,
            size,
            version,
            compressed: source && u32_at(data, start + 12) != 0,
        });
    }
    Ok(lumps)
}

fn body(
    file: &mut File,
    lump: &Lump,
    limit: usize,
    c: &mut Catalog<'_>,
) -> Result<Vec<u8>, String> {
    c.check()?;
    if lump.compressed || lump.size > limit {
        c.report.limited = true;
        return Ok(Vec::new());
    }
    let mut bytes = vec![0; lump.size];
    file.seek(SeekFrom::Start(lump.offset))
        .and_then(|_| file.read_exact(&mut bytes))
        .map_err(|e| e.to_string())?;
    Ok(bytes)
}

fn geometry(vertices: &[u8], edges: &[u8], c: &mut Catalog<'_>) -> Result<Plan, String> {
    let mut map = Plan::new(0);
    let (verts, extra) = vertices.as_chunks::<12>();
    let (indices, tail) = edges.as_chunks::<4>();
    if !extra.is_empty() || !tail.is_empty() {
        return Err("Invalid BSP table size".into());
    }
    let point = |index: u16| -> Result<[f32; 2], String> {
        let vertex = verts
            .get(index as usize)
            .ok_or("BSP vertex out of bounds")?;
        Ok([
            f32::from_bits(u32_at(vertex, 0)),
            f32::from_bits(u32_at(vertex, 4)),
        ])
    };
    let stride = indices.len().div_ceil(32768).max(1);
    c.report.limited |= stride > 1;
    for &[a, b, x, y] in indices.iter().step_by(stride) {
        c.check()?;
        let p = point(u16::from_le_bytes([a, b]))?;
        let q = point(u16::from_le_bytes([x, y]))?;
        map.edge(p, q).ok_or("Invalid BSP coordinates")?;
    }
    Ok(map)
}

fn name(i: usize, source: bool) -> &'static str {
    const GOLD: [&str; 15] = [
        "Entities",
        "Planes",
        "Textures",
        "Vertices",
        "Visibility",
        "Nodes",
        "Texture info",
        "Faces",
        "Lighting",
        "Clip nodes",
        "Leaves",
        "Mark surfaces",
        "Edges",
        "Surface edges",
        "Models",
    ];
    if !source {
        return GOLD[i];
    }
    match i {
        2 => "Texture data",
        9 => "Occlusion",
        11 => "Face IDs",
        15 => "World lights",
        16 => "Leaf faces",
        17 => "Leaf brushes",
        18 => "Brushes",
        19 => "Brush sides",
        35 => "Game data",
        40 => "Pakfile",
        43 => "Texture strings",
        44 => "Texture offsets",
        _ => GOLD.get(i).copied().unwrap_or("Lump"),
    }
}

fn header_data(file: &mut File) -> Result<(Vec<u8>, u64), String> {
    let length = file.metadata().map_err(|e| e.to_string())?.len();
    let mut header = Vec::new();
    file.take(1036)
        .read_to_end(&mut header)
        .map_err(|e| e.to_string())?;
    if header.len() < 8 {
        return Err("Truncated BSP".into());
    }
    Ok((header, length))
}
fn engine(header: &[u8]) -> Result<(&'static str, bool, u32), String> {
    let source = header.starts_with(b"VBSP");
    let version = u32_at(header, if source { 4 } else { 0 });
    let engine = match (source, version) {
        (true, 17..=21) => "Source",
        (false, 30) => "GoldSrc",
        _ => return Err("Unsupported BSP version".into()),
    };
    Ok((engine, source, version))
}
pub(super) fn read(file: &mut File, c: &mut Catalog<'_>) -> Result<(), String> {
    let (header, length) = header_data(file)?;
    if header.starts_with(b"IBSP") {
        return id_tech(file, c);
    }
    let (engine, source, version) = engine(&header)?;
    let lumps = directory(&header, source, length)?;
    c.report.title = format!("{engine} BSP · v{version}");
    c.report.row("Map", engine, c.report.title.clone());
    let (title, entities) = entities(file, &lumps[0], c)?;
    let vertices = body(file, &lumps[3], 16 << 20, c)?;
    let edges = body(file, &lumps[12], 8 << 20, c)?;
    if !vertices.is_empty() && !edges.is_empty() {
        let map = geometry(&vertices, &edges, c)?;
        c.plan(0, engine, map);
    }
    c.report.summary = format!(
        "{engine} v{version} · {} lumps · {} entities",
        lumps.len(),
        entities
    );
    if !title.is_empty() {
        c.report.summary += &format!(" · {title}");
    }
    describe_lumps(c, &lumps, source);
    Ok(())
}

fn describe_lumps(c: &mut Catalog<'_>, lumps: &[Lump], source: bool) {
    for (i, lump) in lumps.iter().enumerate() {
        let compression = if lump.compressed {
            " · compressed"
        } else {
            ""
        };
        c.report.row(
            format!("{i:02} · {}", name(i, source)),
            format!("{} bytes{compression}", lump.size),
            format!(
                "Offset {} · version {}{compression}",
                lump.offset, lump.version
            ),
        );
    }
}

fn entities(file: &mut File, lump: &Lump, c: &mut Catalog<'_>) -> Result<(String, usize), String> {
    let entities = body(file, lump, 8 << 20, c)?;
    let text = String::from_utf8_lossy(&entities);
    let text = text.trim_end_matches('\0');
    if !text.is_empty() {
        c.report
            .row("Entity string", format!("{} bytes", entities.len()), text);
    }
    let records = sections(text)?;
    let mut title = String::new();
    for entity in &records {
        c.check()?;
        if entity.get("classname") == Some("worldspawn") {
            title = entity
                .get("message")
                .or_else(|| entity.get("chaptertitle"))
                .unwrap_or_default()
                .chars()
                .take(128)
                .collect();
        }
        entity.entity(c);
    }
    Ok((title, records.len()))
}

fn id_tech(file: &mut File, c: &mut Catalog<'_>) -> Result<(), String> {
    file.rewind().map_err(|e| e.to_string())?;
    let bytes = crate::inspection::bytes(file, 32 << 20)?;
    let map = super::super::mesh::bsp(0, &bytes, c.token).ok_or("Invalid id Tech BSP")?;
    c.report
        .row("id Tech BSP", "Mesh faces", "Projected mesh edges");
    c.plan(0, "IBSP", map);
    Ok(())
}

fn id_directory(data: &[u8], length: u64) -> Result<Vec<Lump>, String> {
    if data.len() < 144 || !matches!(u32_at(data, 4), 46 | 47) {
        return Err("Unsupported id Tech map".into());
    }
    let mut out = Vec::new();
    for b in data[8..144].as_chunks::<8>().0 {
        let offset = u64::from(u32_at(b, 0));
        let size = u32_at(b, 4) as usize;
        if offset + size as u64 > length {
            return Err("Truncated id Tech map".into());
        }
        out.push(Lump {
            offset,
            size,
            version: 0,
            compressed: false,
        });
    }
    Ok(out)
}

pub(super) fn inventory(file: &mut File) -> Result<super::super::Properties, String> {
    let (data, length) = header_data(file)?;
    let (format, table, index, size) = if data.starts_with(b"IBSP") {
        ("id Tech BSP", id_directory(&data, length)?, 10, 44)
    } else {
        let (_, source, _) = engine(&data)?;
        (
            if source { "Source BSP" } else { "GoldSrc BSP" },
            directory(&data, source, length)?,
            3,
            12,
        )
    };
    let count = |index: usize, size: usize| {
        (!table[index].compressed && table[index].size.is_multiple_of(size))
            .then_some(table[index].size / size)
    };
    let mut out = super::super::Properties {
        format,
        vertices: count(index, size),
        faces: (index == 10).then(|| count(13, 104)).flatten(),
        ..Default::default()
    };
    let items = &table[0];
    if !items.compressed && items.size <= 1 << 20 {
        let mut bytes = vec![0; items.size];
        file.seek(SeekFrom::Start(items.offset))
            .and_then(|_| file.read_exact(&mut bytes))
            .map_err(|e| e.to_string())?;
        let text = String::from_utf8_lossy(&bytes);
        if let Ok(records) = sections(text.trim_end_matches('\0')) {
            out.entities = Some(records.len());
            out.title = records
                .iter()
                .find(|e| e.get("classname") == Some("worldspawn"))
                .and_then(|e| e.get("message"))
                .unwrap_or_default()
                .to_owned()
        }
    }
    Ok(out)
}
