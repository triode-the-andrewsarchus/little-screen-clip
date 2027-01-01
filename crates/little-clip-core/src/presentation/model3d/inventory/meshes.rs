use super::*;
use serde::{Deserialize, de::IgnoredAny};
use std::collections::BTreeSet;

/// Binary STL stores exactly one triangle per 50-byte record. For ASCII STL
/// and OBJ only count complete sources, never promote a prefix to a file total.
pub(super) fn lines(
    kind: Format,
    file: &mut File,
    size: u64,
    cancel: &AtomicBool,
    out: &mut Inventory,
) -> Result<()> {
    if kind == Format::Stl && size >= 84 {
        let mut bytes = [0; 4];
        file.read_exact_at(&mut bytes, 80).map_err(err)?;
        let faces = u64::from(u32::from_le_bytes(bytes));
        if size == 84 + 50 * faces {
            out.faces = Some(faces);
            out.vertices = Some(faces * 3);
            return Ok(());
        }
    }
    if size > 8 << 20 {
        return Ok(());
    }
    let (bytes, _) = read_held_snapshot(file, 8 << 20).map_err(err)?;
    let (mut v, mut f, mut o) = (0u64, 0u64, 0u64);
    for (i, line) in bytes.split(|b| *b == b'\n').enumerate() {
        if i % 4096 == 0 && cancel.load(Ordering::Relaxed) {
            return Err("Mesh count cancelled".into());
        }
        let tag = line
            .trim_ascii_start()
            .split(u8::is_ascii_whitespace)
            .next()
            .unwrap_or_default();
        match (kind, tag) {
            (Format::Obj, b"v") | (Format::Stl, b"vertex") => v += 1,
            (Format::Obj, b"f") | (Format::Stl, b"facet") => f += 1,
            (Format::Obj, b"o") | (Format::Stl, b"solid") => o += 1,
            _ => {}
        }
    }
    if v > 0 {
        out.vertices = Some(v);
        out.faces = Some(f);
        out.objects = (o > 0).then_some(o);
    }
    Ok(())
}

#[derive(Deserialize)]
struct Manifest {
    asset: Asset,
    #[serde(default)]
    accessors: Vec<Accessor>,
    #[serde(default)]
    meshes: Vec<Mesh>,
    #[serde(default)]
    materials: Vec<serde_json::Value>,
    #[serde(default)]
    cameras: Vec<IgnoredAny>,
}
#[derive(Deserialize)]
struct Asset {
    version: String,
}
#[derive(Deserialize)]
struct Accessor {
    count: u32,
}
#[derive(Deserialize)]
struct Mesh {
    primitives: Vec<Primitive>,
}
#[derive(Deserialize)]
struct Primitive {
    attributes: Attributes,
    indices: Option<usize>,
    mode: Option<u8>,
}
#[derive(Deserialize)]
struct Attributes {
    #[serde(rename = "POSITION")]
    position: usize,
}

fn manifest(file: &mut File, size: u64, out: &mut Inventory) -> Result<Manifest> {
    let mut header = [0; 20];
    file.read_exact_at(&mut header, 0).map_err(err)?;
    let json = if &header[..4] == b"glTF" {
        let word = |i| u32::from_le_bytes(header[i..i + 4].try_into().unwrap());
        let length = word(12) as usize;
        if word(4) != 2
            || u64::from(word(8)) != size
            || &header[16..] != b"JSON"
            || length > MAX_INDEX
        {
            return Err("Invalid or excessive glTF directory".into());
        }
        if out.format == "GLTF" {
            out.format = "GLB"
        }
        range(file, 20, length)?
    } else {
        read_held_snapshot(file, MAX_INDEX).map_err(err)?.0
    };
    serde_json::from_slice(&json).map_err(|e| e.to_string())
}

pub(super) fn gltf(file: &mut File, size: u64, out: &mut Inventory) -> Result<()> {
    let doc = manifest(file, size, out)?;
    let count = |id: usize| {
        doc.accessors
            .get(id)
            .map(|a| u64::from(a.count))
            .ok_or("Unknown glTF accessor")
    };
    let mut seen = BTreeSet::new();
    let (mut vertices, mut faces, mut points) = (0, 0, 0);
    for primitive in doc.meshes.iter().flat_map(|m| &m.primitives) {
        let position = primitive.attributes.position;
        let mode = primitive.mode.unwrap_or(4);
        let n = count(primitive.indices.unwrap_or(position))?;
        if seen.insert((position, mode == 0)) {
            if mode == 0 {
                points += count(position)?
            } else {
                vertices += count(position)?
            }
        }
        faces += match mode {
            0..=3 => 0,
            4 if n % 3 == 0 => n / 3,
            5 | 6 => n.saturating_sub(2),
            _ => return Err("Invalid glTF primitive".into()),
        };
    }
    out.version = doc.asset.version;
    out.vertices = (vertices > 0).then_some(vertices);
    out.points = (points > 0).then_some(points);
    out.faces = (vertices > 0).then_some(faces);
    out.objects = Some(doc.meshes.len() as u64);
    out.materials = Some(doc.materials.len() as u64);
    out.first_material = doc
        .materials
        .first()
        .filter(|v| v.is_object())
        .map(|m| Box::new(super::super::materials::Appearance::gltf(m)));
    out.cameras = (!doc.cameras.is_empty()).then_some(doc.cameras.len() as u64);
    Ok(())
}
