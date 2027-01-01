//! Read Assimp's private JSON export and emit the same bounded scene reply
//! as the specialist readers. The parent supplies only pinned assets to the
//! namespace. No project filename, library path or command comes from JSON.
#![forbid(unsafe_code)]

mod materials;
#[cfg(test)]
mod tests;

use crate::scene::{Material, Scene, read};
use nalgebra::{Matrix4, Vector4};
use serde::Deserialize;
use std::{io, path::Path, process::ExitCode};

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

pub(super) fn convert(path: &Path) -> Result<ExitCode, String> {
    let name = path.to_str().ok_or("Invalid asset name")?;
    let kind = name
        .strip_prefix("/asset/__preview__.")
        .ok_or("Invalid asset path")?;
    if !matches!(kind, "ifc" | "x3d" | "3ds" | "dae" | "blend") {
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

impl Scene {
    fn build(data: Document, name: &str, source: &[u8]) -> Result<Self, String> {
        let mut scene = Self::new(name, source)?;
        scene.header.detail("Meshes", data.meshes.len());
        scene.header.detail("Materials", data.materials.len());
        let materials = data
            .materials
            .into_iter()
            .map(|record| record.resolve(&mut scene.header, &mut scene.maps))
            .collect::<Result<Vec<_>, _>>()?;
        scene.visit(
            &data.rootnode,
            &data.meshes,
            &materials,
            &Matrix4::identity(),
            0,
        )?;
        Ok(scene)
    }

    fn visit(
        &mut self,
        node: &Node,
        meshes: &[Mesh],
        materials: &[Material],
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
            let material = materials
                .get(mesh.materialindex)
                .ok_or("Unknown Assimp material")?;
            self.emit(mesh, material, &matrix)?;
        }
        for child in &node.children {
            let node = serde_json::from_str(child.get())
                .map_err(|e| format!("Invalid Assimp node: {e}"))?;
            self.visit(&node, meshes, materials, &matrix, depth + 1)?;
        }
        self.header
            .group(&node.name, depth, start, self.faces.len());
        Ok(())
    }

    fn emit(
        &mut self,
        mesh: &Mesh,
        material: &Material,
        matrix: &Matrix4<f64>,
    ) -> Result<(), String> {
        self.begin_mesh()?;
        let (vertices, tail) = mesh.vertices.as_chunks::<3>();
        if !tail.is_empty() || vertices.len() > 2_000_000 {
            return Err("Invalid Assimp vertex count".into());
        }
        let cone = self.header.cones && inverted_cone(vertices);
        let mirror = matrix.fixed_view::<3, 3>(0, 0).determinant() < 0.;
        let uv = match (material.tile, mesh.texturecoords.first()) {
            (Some(_), Some(values)) if !vertices.is_empty() => {
                let stride = values.len() / vertices.len();
                if !(2..=3).contains(&stride) || stride * vertices.len() != values.len() {
                    return Err("Invalid Assimp texture coordinates".into());
                }
                Some((values, stride))
            }
            _ => None,
        };
        for face in &mesh.faces {
            let &[a, b, c] = face.as_slice() else {
                continue;
            };
            let indices = if mirror { [c, b, a] } else { [a, b, c] };
            let mut points = [[0.; 3]; 3];
            for (dst, i) in points.iter_mut().zip(indices) {
                let &[x, mut y, mut z] = vertices.get(i).ok_or("Invalid Assimp vertex index")?;
                if cone {
                    y = -y;
                    z = -z;
                }
                let p = matrix * Vector4::new(x, y, z, 1.);
                *dst = [p.x as f32, p.y as f32, p.z as f32];
            }
            // Vertex indices were checked against the same count as the UVs.
            let coords = uv.map(|(values, stride)| {
                indices.map(|i| [values[i * stride] as f32, values[i * stride + 1] as f32])
            });
            self.triangle(points, material, coords)?;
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
