//! Read Assimp's private JSON export and emit the same bounded scene reply
//! as the specialist readers. The parent supplies only pinned assets to the
//! namespace. No project filename, library path or command comes from JSON.
#![forbid(unsafe_code)]

mod materials;
mod metadata;
#[cfg(test)]
mod tests;

use materials::{Maps, Material};
use metadata::Header;
use nalgebra::{Matrix4, Vector4};
use serde::Deserialize;
use std::{
    io::{self, Read, Write},
    path::Path,
    process::ExitCode,
};

const MAX_BYTES: u64 = 96 << 20;
const MAX_FACES: usize = 1_000_000;

#[derive(Deserialize)]
struct Document<'a> {
    #[serde(borrow)]
    rootnode: Node<'a>,
    meshes: Vec<Mesh>,
    materials: Vec<materials::Record>,
}

#[derive(Deserialize)]
struct Node<'a> {
    #[serde(default)]
    name: String,
    transformation: [f64; 16],
    #[serde(default)]
    meshes: Vec<usize>,
    // An array and object per level can exhaust serde's recursion limit
    // on ordinary rigs. Read each child as its own bounded document.
    #[serde(default, borrow)]
    children: Vec<&'a serde_json::value::RawValue>,
}

#[derive(Deserialize)]
struct Mesh {
    vertices: Vec<f64>,
    materialindex: usize,
    faces: Vec<Vec<usize>>,
    #[serde(default)]
    texturecoords: Vec<Vec<f64>>,
}

struct Scene {
    header: Header,
    maps: Maps,
    materials: Vec<Material>,
    faces: Vec<[f32; 12]>,
    instances: usize,
}

pub(super) fn convert(path: &Path) -> Result<ExitCode, String> {
    let name = path.to_str().ok_or("Invalid asset name")?;
    let kind = name
        .strip_prefix("/asset/__preview__.")
        .ok_or("Invalid asset path")?;
    if !matches!(kind, "ifc" | "x3d" | "3ds" | "dae") {
        return Err("Unsupported Assimp input".into());
    }
    let source = if matches!(kind, "ifc" | "x3d") {
        read(std::fs::File::open(path).map_err(|e| e.to_string())?)?
    } else {
        Vec::new()
    };
    let bytes = read(io::stdin().lock())?;
    let data = serde_json::from_slice(&bytes).map_err(|e| format!("Invalid Assimp scene: {e}"))?;
    let scene = Scene::build(data, name, &source)?;
    drop(bytes);
    if scene.faces.is_empty() {
        // Only a valid, empty conversion can try the IFC specialist.
        return Ok(ExitCode::from(3));
    }
    scene
        .write(io::stdout().lock())
        .map_err(|e| e.to_string())?;
    Ok(ExitCode::SUCCESS)
}

fn read(reader: impl Read) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    reader
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("Assimp input exceeds the scene budget".into());
    }
    Ok(bytes)
}

impl Scene {
    fn build(data: Document, name: &str, source: &[u8]) -> Result<Self, String> {
        let mut header = Header::new(name, source)?;
        header.detail("Meshes", data.meshes.len());
        header.detail("Materials", data.materials.len());
        let mut maps = Maps::default();
        let materials = data
            .materials
            .into_iter()
            .map(|record| record.resolve(&mut header, &mut maps))
            .collect::<Result<_, _>>()?;
        let mut scene = Self {
            header,
            maps,
            materials,
            faces: Vec::new(),
            instances: 0,
        };
        scene.visit(&data.rootnode, &data.meshes, &Matrix4::identity(), 0)?;
        Ok(scene)
    }

    fn visit(
        &mut self,
        node: &Node,
        meshes: &[Mesh],
        parent: &Matrix4<f64>,
        depth: usize,
    ) -> Result<(), String> {
        if depth >= 128 {
            return Err("Assimp hierarchy exceeds 128 levels".into());
        }
        let matrix = parent * Matrix4::from_row_slice(&node.transformation);
        self.header.node(&node.name, depth);
        let start = self.faces.len();
        for &index in &node.meshes {
            let mesh = meshes.get(index).ok_or("Unknown Assimp mesh")?;
            self.emit(mesh, &matrix)?;
        }
        for child in &node.children {
            let node = serde_json::from_str(child.get())
                .map_err(|e| format!("Invalid Assimp node: {e}"))?;
            self.visit(&node, meshes, &matrix, depth + 1)?;
        }
        self.header
            .group(&node.name, depth, start, self.faces.len());
        Ok(())
    }

    fn emit(&mut self, mesh: &Mesh, matrix: &Matrix4<f64>) -> Result<(), String> {
        self.instances += 1;
        if self.instances > 32_768 {
            return Err("Scene exceeds the mesh instance budget".into());
        }
        let (vertices, tail) = mesh.vertices.as_chunks::<3>();
        if !tail.is_empty() || vertices.len() > 2_000_000 {
            return Err("Invalid Assimp vertex count".into());
        }
        let material = self
            .materials
            .get(mesh.materialindex)
            .ok_or("Unknown Assimp material")?;
        let cone = self.header.cones && inverted_cone(vertices);
        let mirror = matrix.fixed_view::<3, 3>(0, 0).determinant() < 0.;
        let uv = mesh.texturecoords.first().map(Vec::as_slice);
        for face in &mesh.faces {
            let &[a, b, c] = face.as_slice() else {
                continue;
            };
            if self.faces.len() >= MAX_FACES {
                return Err("Scene exceeds the triangle budget".into());
            }
            let indices = if mirror { [c, b, a] } else { [a, b, c] };
            let mut out = [0.; 12];
            for (dst, i) in out[..9].as_chunks_mut::<3>().0.iter_mut().zip(indices) {
                let &[x, mut y, mut z] = vertices.get(i).ok_or("Invalid Assimp vertex index")?;
                if cone {
                    y = -y;
                    z = -z;
                }
                let p = matrix * Vector4::new(x, y, z, 1.);
                *dst = [p.x as f32, p.y as f32, p.z as f32];
            }
            let color = self.maps.color(material, uv, vertices.len(), indices)?;
            out[9..].copy_from_slice(&color);
            self.faces.push(out);
        }
        Ok(())
    }

    fn write(&self, mut out: impl Write) -> io::Result<()> {
        self.header
            .write(&mut out, self.faces.len(), self.maps.image.is_some())?;
        write_floats(&mut out, &self.faces)?;
        if let Some(image) = &self.maps.image {
            out.write_all(image)?;
            write_floats(&mut out, &self.maps.coords)?;
        }
        out.flush()
    }
}

fn write_floats<const N: usize>(out: &mut impl Write, data: &[[f32; N]]) -> io::Result<()> {
    #[cfg(target_endian = "little")]
    {
        out.write_all(bytemuck::cast_slice(data.as_flattened()))
    }
    #[cfg(target_endian = "big")]
    {
        for n in data.as_flattened() {
            out.write_all(&n.to_le_bytes())?;
        }
        Ok(())
    }
}

// Assimp collapses the bottom ring of some X3D cones. Rotate about local
// X only when the negative cap is a repeated on-axis tip opposite a rim.
fn inverted_cone(vertices: &[[f64; 3]]) -> bool {
    if vertices.len() < 12 {
        return false;
    }
    let half = vertices[0][1].abs();
    let mut tip = 0;
    let mut rim = 0;
    let mut radius = None;
    for &[x, y, z] in vertices {
        if half == 0. || y.abs() != half {
            return false;
        }
        let r = x.hypot(z);
        if y < 0. {
            if r != 0. {
                return false;
            }
            tip += 1;
        } else if r > 0. {
            let first = *radius.get_or_insert(r);
            if (r - first).abs() > 2e-5 * first {
                return false;
            }
            rim += 1;
        }
    }
    tip >= 3 && rim >= 3
}
