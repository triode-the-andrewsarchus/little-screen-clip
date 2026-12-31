//! Generate the same area-weighted normals as the general reader. An OBJ
//! position splits at group boundaries, material changes and UV seams.
use super::{Block, Libraries, MAX_VERTICES, Source, Triangle, Vec3, Vertex};
use scenix_math::Vec3 as Point;
use scenix_mesh::Geometry;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

type Tint = Option<[f32; 4]>;

impl Source<'_> {
    pub(super) fn generated(
        &self,
        resources: &Libraries,
        token: &AtomicBool,
    ) -> Option<Vec<Triangle>> {
        let mut mesh = Indexed::new(&self.positions);
        mesh.geometry.indices.reserve(self.faces * 3);
        for part in &self.parts {
            if token.load(Ordering::Relaxed) {
                return None;
            }
            mesh.extend(part, resources)?;
        }
        mesh.finish(token)
    }
}

#[derive(Default, Clone, Copy)]
struct Slot {
    group: u32,
    uv: u32,
    next: u32,
}

struct Indexed<'a> {
    geometry: Geometry,
    // One slot per output vertex. Group zero marks an unused position.
    slots: Vec<Slot>,
    overflow: HashMap<(u32, Vertex), u32>,
    group: u32,
    material: Option<&'a str>,
    tints: Vec<(usize, Tint)>,
}

impl<'a> Indexed<'a> {
    fn new(positions: &[Vec3]) -> Self {
        let points = positions
            .iter()
            .map(|p| Point::new(p.x, p.y, p.z))
            .collect();
        Self {
            geometry: Geometry::with_positions(points),
            slots: vec![Slot::default(); positions.len()],
            overflow: HashMap::new(),
            group: 1,
            material: None,
            tints: Vec::new(),
        }
    }

    fn extend(&mut self, part: &Block<'a>, resources: &Libraries) -> Option<()> {
        let mut objects = part.objects.iter().copied().peekable();
        let mut changes = part.materials.iter().peekable();
        for (i, corners) in part.faces.iter().enumerate() {
            if objects.next_if_eq(&i).is_some() {
                self.group += 1;
            }
            while let Some(&(_, name)) = changes.next_if(|(first, _)| *first == i) {
                self.use_material(name, resources);
            }
            let [a, b, c] = corners.map(|v| self.slot(v));
            self.geometry.indices.extend_from_slice(&[a, b, c]);
        }
        if objects.next().is_some() {
            self.group += 1;
        }
        for &(_, name) in changes {
            self.use_material(name, resources);
        }
        (self.geometry.vertex_count() <= MAX_VERTICES).then_some(())
    }

    fn use_material(&mut self, name: &'a str, resources: &Libraries) {
        let tint = resources.colors.get(name).copied();
        let next = tint.map(|_| name);
        if self.material != next {
            self.group += 1;
            self.material = next;
            self.tints.push((self.geometry.indices.len() / 3, tint));
        }
    }

    fn slot(&mut self, vertex: Vertex) -> u32 {
        let points = &mut self.geometry.positions;
        let mut index = vertex.position;
        // The common case has a single position and at most a few UV seams.
        // Cap each walk to keep high-valence vertices linear in the input.
        for hop in 0..4 {
            let slot = &mut self.slots[index as usize];
            if slot.group == 0 {
                slot.group = self.group;
                slot.uv = vertex.attribute;
                return index;
            }
            if slot.group == self.group && slot.uv == vertex.attribute {
                return index;
            }
            if hop == 3 {
                break;
            }
            if slot.next == 0 {
                let next = points.len() as u32;
                slot.next = next;
                self.slots.push(Slot {
                    group: self.group,
                    uv: vertex.attribute,
                    next: 0,
                });
                points.push(points[vertex.position as usize]);
                return next;
            }
            index = slot.next;
        }
        *self
            .overflow
            .entry((self.group, vertex))
            .or_insert_with(|| {
                let next = points.len() as u32;
                self.slots.push(Slot::default());
                points.push(points[vertex.position as usize]);
                next
            })
    }

    fn finish(mut self, token: &AtomicBool) -> Option<Vec<Triangle>> {
        self.geometry.compute_normals();
        if token.load(Ordering::Relaxed) {
            return None;
        }
        if let [(0, tint)] = self.tints.as_slice() {
            return Some(super::super::geometry_to_triangles(&self.geometry, *tint));
        }
        let mut faces = super::super::geometry_to_triangles(&self.geometry, None);
        let mut end = faces.len();
        for (start, tint) in self.tints.into_iter().rev() {
            for t in &mut faces[start..end] {
                t.color = tint;
            }
            end = start;
        }
        Some(faces)
    }
}
