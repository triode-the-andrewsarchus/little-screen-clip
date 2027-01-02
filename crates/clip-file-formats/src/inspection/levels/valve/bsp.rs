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
            title = entity.title().chars().take(128).collect();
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

impl Lump {
    fn count(&self, stride: usize) -> Option<usize> {
        (!self.compressed && self.size.is_multiple_of(stride)).then_some(self.size / stride)
    }
}

// GoldSrc dmodel_t has one drawing tree followed by three collision
// roots. Negative roots are terminal contents, not collision geometry.
fn hulls(file: &mut File, table: &[Lump], c: &mut Catalog<'_>) -> Result<Option<usize>, String> {
    let Some(count) = table[9].count(8) else {
        return Ok(None);
    };
    let lump = &table[14];
    if lump.count(64).is_none() || lump.size > 1 << 20 {
        return Ok(None);
    }
    let data = body(file, lump, 1 << 20, c)?;
    let mut hulls = 0;
    for model in data.as_chunks::<64>().0 {
        for i in [40, 44, 48] {
            let root = u32_at(model, i) as i32;
            if root >= 0 {
                if root as usize >= count {
                    return Ok(None);
                }
                hulls += 1;
            }
        }
    }
    Ok(Some(hulls))
}

// Source saves physics solids in per-model records. Skip the collision
// blobs and KeyValues, and never instantiate a physics engine.
fn physics_solids(
    file: &File,
    lump: &Lump,
    token: &std::sync::atomic::AtomicBool,
) -> Option<usize> {
    use std::os::unix::fs::FileExt;
    if lump.compressed {
        return None;
    }
    if lump.size == 0 {
        return Some(0);
    }
    let mut at = 0;
    let mut solids = 0usize;
    let mut h = [0u8; 16];
    for _ in 0..4096 {
        if at + 16 > lump.size || token.load(std::sync::atomic::Ordering::Relaxed) {
            return None;
        }
        file.read_exact_at(&mut h, lump.offset + at as u64).ok()?;
        if u32_at(&h, 0) == u32::MAX {
            return Some(solids);
        }
        let len = u32_at(&h, 4) as usize;
        let key_len = u32_at(&h, 8) as usize;
        let n = u32_at(&h, 12) as usize;
        if n > len {
            return None;
        }
        solids = solids.checked_add(n)?;
        at = at.checked_add(16)?.checked_add(len)?.checked_add(key_len)?;
    }
    None
}

fn map_details(
    file: &mut File,
    header: &[u8],
    table: &[Lump],
    c: &mut Catalog<'_>,
) -> Result<super::super::Properties, String> {
    let mut props = super::super::Properties::default();
    if header.starts_with(b"IBSP") {
        props.format = "id Tech BSP";
        props.engine = "id Tech 3".into();
        props.version = u32_at(header, 4).to_string();
        props.vertices = table[10].count(44);
        props.faces = table[13].count(104);
        props.map.brushes = table[8].count(12);
        props.map.baked = Some(table[14].size > 0);
    } else {
        let (name, source, version) = engine(header)?;
        props.engine = name.into();
        props.version = version.to_string();
        props.vertices = table[3].count(12);
        props.map.baked = Some(table[8].size > 0 || (source && table[53].size > 0));
        if source {
            props.format = "Source BSP";
            props.map.brushes = table[18].count(12);
            if version >= 19 && table[7].version <= 1 {
                props.faces = table[7].count(56);
            }
            props.map.solids = physics_solids(file, &table[29], c.token);
        } else {
            props.format = "GoldSrc BSP";
            props.faces = table[7].count(20);
            props.map.hulls = hulls(file, table, c)?;
        }
    }
    Ok(props)
}

pub(super) fn inventory(
    file: &mut File,
    token: &std::sync::atomic::AtomicBool,
) -> Result<super::super::Properties, String> {
    let (data, length) = header_data(file)?;
    let table = if data.starts_with(b"IBSP") {
        id_directory(&data, length)?
    } else {
        directory(&data, engine(&data)?.1, length)?
    };
    let mut c = super::super::catalog("bsp", token);
    let mut out = map_details(file, &data, &table, &mut c)?;
    let bytes = body(file, &table[0], 1 << 20, &mut c)?;
    if !c.report.limited
        && let Ok(records) = sections(String::from_utf8_lossy(&bytes).trim_end_matches('\0'))
    {
        out.entities = Some(records.len());
        out.title = records
            .iter()
            .find(|e| e.get("classname") == Some("worldspawn"))
            .map(Section::title)
            .unwrap_or_default()
            .into();
    }
    c.check()?;
    Ok(out)
}
