//! Axis-aligned bounds from stored POSITION extrema and the default node
//! transforms. Work is linear in primitives plus nodes, including instances.
use super::{Accessor, Manifest, Mesh};
use glam::{DMat4, DQuat, DVec3};
use serde_json::Value;

#[derive(Clone, Copy)]
struct Bounds {
    min: DVec3,
    max: DVec3,
}
impl Bounds {
    fn empty() -> Self {
        Self {
            min: DVec3::splat(f64::INFINITY),
            max: DVec3::splat(f64::NEG_INFINITY),
        }
    }
    fn add(&mut self, p: DVec3) -> Option<()> {
        if !p.is_finite() {
            return None;
        }
        self.min = self.min.min(p);
        self.max = self.max.max(p);
        Some(())
    }
    fn from_mesh(m: &Mesh, accessors: &[Accessor]) -> Option<Self> {
        let mut b = Self::empty();
        for p in &m.primitives {
            let a = accessors.get(p.position()?)?;
            if a.normalized {
                return None;
            }
            let lo = DVec3::from_array(a.min.as_slice().try_into().ok()?);
            let hi = DVec3::from_array(a.max.as_slice().try_into().ok()?);
            if !lo.cmple(hi).all() {
                return None;
            }
            b.add(lo)?;
            b.add(hi)?;
        }
        Some(b)
    }
    fn include(&mut self, b: Self, matrix: DMat4) -> Option<()> {
        for x in [b.min.x, b.max.x] {
            for y in [b.min.y, b.max.y] {
                for z in [b.min.z, b.max.z] {
                    self.add(matrix.transform_point3(DVec3::new(x, y, z)))?;
                }
            }
        }
        Some(())
    }
}

fn numbers<const N: usize>(v: &Value, default: [f64; N]) -> Option<[f64; N]> {
    if v.is_null() {
        return Some(default);
    }
    let items = v.as_array()?;
    if items.len() != N {
        return None;
    }
    let mut out = [0.; N];
    for (n, x) in out.iter_mut().zip(items) {
        *n = x.as_f64()?;
    }
    Some(out)
}

fn local(node: &Value) -> Option<DMat4> {
    if !node["extensions"]["EXT_mesh_gpu_instancing"].is_null() {
        return None;
    }
    if let Some(m) = node.get("matrix") {
        let cols = numbers::<16>(m, [0.; 16])?;
        if [cols[3], cols[7], cols[11], cols[15]] != [0., 0., 0., 1.] {
            return None;
        }
        return Some(DMat4::from_cols_array(&cols));
    }
    let t = numbers(&node["translation"], [0.; 3])?;
    let s = numbers(&node["scale"], [1.; 3])?;
    let q = DQuat::from_array(numbers(&node["rotation"], [0., 0., 0., 1.])?);
    if !q.is_normalized() {
        return None;
    }
    Some(DMat4::from_scale_rotation_translation(
        s.into(),
        q,
        t.into(),
    ))
}
fn index(id: &Value) -> Option<usize> {
    id.as_u64()?.try_into().ok()
}

pub(super) fn dimensions(doc: &Manifest) -> Option<[f64; 3]> {
    let meshes = doc
        .meshes
        .iter()
        .map(|m| Bounds::from_mesh(m, &doc.accessors))
        .collect::<Vec<_>>();
    let mut all = Bounds::empty();
    if doc.nodes.is_empty() {
        for b in meshes {
            all.include(b?, DMat4::IDENTITY)?;
        }
    } else {
        all = scene_bounds(doc, &meshes)?;
    }
    let size = all.max - all.min;
    size.is_finite().then_some(size.to_array())
}

fn scene_bounds(doc: &Manifest, meshes: &[Option<Bounds>]) -> Option<Bounds> {
    let mut all = Bounds::empty();
    let roots = doc.scenes.get(doc.scene.unwrap_or(0))?["nodes"].as_array()?;
    let mut seen = vec![false; doc.nodes.len()];
    let mut todo = roots
        .iter()
        .map(|id| (id, DMat4::IDENTITY))
        .collect::<Vec<_>>();
    while let Some((id, parent)) = todo.pop() {
        let i = index(id)?;
        if std::mem::replace(seen.get_mut(i)?, true) {
            return None;
        }
        let node = &doc.nodes[i];
        let transform = parent * local(node)?;
        if let Some(mesh) = node.get("mesh") {
            all.include(meshes.get(index(mesh)?)?.to_owned()?, transform)?;
        }
        if let Some(children) = node.get("children") {
            todo.extend(children.as_array()?.iter().map(|id| (id, transform)));
        }
    }
    Some(all)
}
