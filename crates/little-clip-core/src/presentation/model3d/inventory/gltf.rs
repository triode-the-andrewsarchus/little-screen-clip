//! Saved glTF directories, without importing buffers or resolving external URIs.
mod bounds;
mod textures;
use super::*;
use serde::{Deserialize, de::IgnoredAny};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    asset: Asset,
    scene: Option<usize>,
    #[serde(default)]
    scenes: Vec<Value>,
    #[serde(default)]
    meshes: Vec<Mesh>,
    #[serde(default)]
    nodes: Vec<Value>,
    #[serde(default)]
    skins: Vec<Skin>,
    #[serde(default)]
    materials: Vec<Value>,
    #[serde(default)]
    cameras: Vec<IgnoredAny>,
    #[serde(default)]
    images: Vec<Value>,
    #[serde(default)]
    textures: Vec<IgnoredAny>,
    #[serde(default)]
    buffer_views: Vec<View>,
    #[serde(default)]
    animations: Vec<Animation>,
    #[serde(default)]
    accessors: Vec<Accessor>,
    #[serde(skip)]
    binary: Option<(u64, u64)>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct View {
    buffer: usize,
    #[serde(default)]
    byte_offset: u64,
    byte_length: u64,
}
#[derive(Deserialize)]
struct Asset {
    version: String,
}
#[derive(Deserialize)]
struct Mesh {
    primitives: Vec<Primitive>,
}
#[derive(Deserialize)]
struct Skin {
    joints: Vec<usize>,
}
#[derive(Deserialize)]
struct Accessor {
    count: u32,
    #[serde(default)]
    min: Vec<f64>,
    #[serde(default)]
    max: Vec<f64>,
    #[serde(default)]
    normalized: bool,
}
#[derive(Deserialize)]
struct Animation {
    samplers: Vec<Sampler>,
}
#[derive(Deserialize)]
struct Sampler {
    input: usize,
}
#[derive(Deserialize)]
struct Primitive {
    #[serde(default)]
    extensions: Value,
    attributes: BTreeMap<String, usize>,
    indices: Option<usize>,
    mode: Option<u8>,
    #[serde(default)]
    targets: Vec<IgnoredAny>,
}
impl Primitive {
    fn position(&self) -> Option<usize> {
        self.attributes.get("POSITION").copied()
    }
}

fn manifest(file: &mut File, size: u64, out: &mut Inventory) -> Result<Manifest> {
    let mut header = [0; 20];
    file.read_exact_at(&mut header, 0).map_err(err)?;
    let mut binary = None;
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
        binary = textures::chunk(file, 20 + length as u64, size);
        range(file, 20, length)?
    } else {
        read_held_snapshot(file, MAX_INDEX).map_err(err)?.0
    };
    let mut doc: Manifest = serde_json::from_slice(&json).map_err(|e| e.to_string())?;
    doc.binary = binary;
    Ok(doc)
}

fn clips(doc: &Manifest) -> Option<u64> {
    let mut seconds = 0.;
    for a in &doc.animations {
        let mut end = None;
        for s in &a.samplers {
            let [t] = doc.accessors.get(s.input)?.max.as_slice() else {
                return None;
            };
            if *t < 0. {
                return None;
            }
            end = Some(t.max(end.unwrap_or(0.)));
        }
        seconds += end?;
    }
    let ms = seconds * 1000.;
    (!doc.animations.is_empty() && ms < u64::MAX as f64).then(|| ms.round() as u64)
}

fn mesh_fields(doc: &Manifest, out: &mut Inventory) -> Result<()> {
    let count = |id: usize| {
        doc.accessors
            .get(id)
            .map(|a| u64::from(a.count))
            .ok_or("Unknown glTF accessor")
    };
    let mut seen = BTreeSet::new();
    let mut uv = BTreeSet::new();
    let (mut vertices, mut faces, mut points) = (0, 0, 0);
    let mut colors = false;
    let mut tangents = false;
    for primitive in doc.meshes.iter().flat_map(|m| &m.primitives) {
        let position = primitive.position().ok_or("Missing glTF position")?;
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
        for key in primitive.attributes.keys() {
            colors |= key.starts_with("COLOR_");
            tangents |= key == "TANGENT";
            if key.starts_with("TEXCOORD_") {
                uv.insert(key);
            }
        }
    }
    out.vertices = (vertices > 0).then_some(vertices);
    out.points = (points > 0).then_some(points);
    out.faces = (vertices > 0).then_some(faces);
    out.triangles = out.faces;
    if faces > 0 {
        out.topology = "Triangles";
    }
    if !seen.is_empty() {
        out.colors = Some(colors);
        out.tangents = Some(tangents);
        out.uv_sets = Some(uv.len() as u64);
    }
    Ok(())
}

pub(super) fn read(
    file: &mut File,
    size: u64,
    cancel: &AtomicBool,
    out: &mut Inventory,
) -> Result<()> {
    let doc = manifest(file, size, out)?;
    mesh_fields(&doc, out)?;
    out.dimensions = bounds::dimensions(&doc);
    for p in doc
        .meshes
        .iter()
        .flat_map(|m| &m.primitives)
        .filter(|p| p.extensions["KHR_gaussian_splatting"].is_object())
    {
        out.splat_packed = Some(false);
        out.sh_degree = p
            .attributes
            .keys()
            .filter_map(|key| {
                key.strip_prefix("KHR_gaussian_splatting:SH_DEGREE_")?
                    .split_once("_COEF_")?
                    .0
                    .parse::<u8>()
                    .ok()
            })
            .chain(out.sh_degree)
            .max();
    }
    out.units = "m".into();
    out.up = "Y";
    out.handed = "Right";
    out.nodes = Some(doc.nodes.len() as u64);
    out.rigged = Some(doc.skins.iter().any(|s| !s.joints.is_empty()));
    if !doc.skins.is_empty() {
        out.joints = Some(
            doc.skins
                .iter()
                .flat_map(|s| &s.joints)
                .collect::<BTreeSet<_>>()
                .len() as u64,
        );
    }
    out.lod = doc
        .nodes
        .iter()
        .chain(doc.materials.iter())
        .filter_map(|v| v["extensions"]["MSFT_lod"]["ids"].as_array())
        .map(|ids| ids.len() as u64 + 1)
        .max();
    out.clips = Some(doc.animations.len() as u64);
    out.duration_ms = clips(&doc);
    out.morphs = Some(
        doc.meshes
            .iter()
            .filter_map(|m| m.primitives.iter().map(|p| p.targets.len() as u64).max())
            .sum(),
    );
    out.textures = Some(doc.textures.len() as u64);
    out.texture_bytes = textures::rgba(file, &doc, cancel);
    out.version = doc.asset.version;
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
