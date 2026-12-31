//! A closed shell of convex planar loops needs no surface approximation.
//! Require a single boundary on each face and two opposite uses of each edge.
//! Holes, concavity, curved faces and ambiguous topology stay with Open CASCADE.
use super::{Edge, Entity, Id, Index, Instance, Triangle, Vec3, axis, refs};
use std::collections::HashMap;

pub(super) fn mesh(db: &Index<'_>, instances: &[Instance]) -> Option<Vec<Triangle>> {
    let mut out = Vec::new();
    let mut uses = HashMap::new();
    for instance in instances {
        uses.clear();
        let faces = closed_faces(db, instance.solid)?;
        let mut count = 0;
        for id in refs(faces) {
            emit_face(db, instance, id, &mut uses, &mut out)?;
            count += 1;
        }
        // A pair of coincident quads can produce four triangles, but it
        // cannot enclose a volume. Count actual faces before triangulation.
        if count < 4 || uses.values().any(|used| *used != 3) {
            return None;
        }
    }
    (!out.is_empty()).then_some(out)
}

fn emit_face(
    db: &Index<'_>,
    instance: &Instance,
    id: Id,
    uses: &mut HashMap<Id, u8>,
    out: &mut Vec<Triangle>,
) -> Option<()> {
    let (boundary, normal, origin) = plane(db, db.get(id)?)?;
    let vertices = polygon(db, boundary, uses)?;
    emit(out, instance, &vertices, normal, origin)
}

fn closed_faces<'a>(db: &Index<'a>, id: Id) -> Option<&'a str> {
    let body = db.get(id)?;
    let mut shells = refs(body.expect("MANIFOLD_SOLID_BREP")?);
    let shell = db.get(shells.next()?)?;
    if shells.next().is_some() {
        return None;
    }
    shell.expect("CLOSED_SHELL")
}

fn plane<'a>(db: &Index<'a>, face: Entity<'a>) -> Option<(Entity<'a>, Vec3, Vec3)> {
    let mut fields = refs(face.expect("ADVANCED_FACE")?);
    let bound = db.get(fields.next()?)?;
    let surface = db.get(fields.next()?)?;
    if fields.next().is_some() || surface.kind != "PLANE" {
        return None;
    }
    let [_, _, z, origin] = axis(db, surface.first()?, 1.)?.0;
    let normal = if face.forward()? { z } else { z.scale(-1.) };
    Some((bound, normal, origin))
}

fn polygon(db: &Index<'_>, bound: Entity<'_>, uses: &mut HashMap<Id, u8>) -> Option<Vec<Vec3>> {
    let outer = bound.forward()?;
    let edges = bound.boundary(db)?;
    let mut points = Vec::new();
    let mut end = None;
    for reference in refs(edges.expect("EDGE_LOOP")?) {
        let (a, b) = side(db, reference, outer, uses)?;
        if end.is_some_and(|p| p != a) || points.len() >= 64 {
            return None;
        }
        points.push(a);
        end = Some(b);
    }
    if points.len() < 3 || end != points.first().copied() {
        return None;
    }
    if !outer {
        points.reverse();
    }
    Some(points)
}

fn emit(
    out: &mut Vec<Triangle>,
    instance: &Instance,
    vertices: &[Vec3],
    normal: Vec3,
    origin: Vec3,
) -> Option<()> {
    if out.len() + vertices.len() > 100_000 {
        return None;
    }
    for i in 0..vertices.len() {
        let a = vertices[i];
        let b = vertices[(i + 1) % vertices.len()];
        if ((a - origin).dot(normal) * instance.mm).abs() > 0.0001 {
            return None;
        }
        // Every other vertex must be strictly on the inside of this edge.
        // Also rejects self-intersecting loops with consistent local turns.
        let side = normal.cross(b - a);
        for (j, &p) in vertices.iter().enumerate() {
            if j != i && j != (i + 1) % vertices.len() && side.dot(p - a) <= 0. {
                return None;
            }
        }
    }
    let point = |v: Vec3| instance.placement.point(v.scale(instance.mm));
    if !vertices.iter().all(|&v| super::valid(point(v))) {
        return None;
    }
    let normal = instance.placement.direction(normal);
    let a = point(vertices[0]);
    for side in vertices[1..].windows(2) {
        out.push(Triangle::new(normal, a, point(side[0]), point(side[1])));
    }
    Some(())
}

fn side(
    db: &Index<'_>,
    reference: Id,
    outer: bool,
    uses: &mut HashMap<Id, u8>,
) -> Option<(Vec3, Vec3)> {
    let oriented = db.get(reference)?;
    let id = refs(oriented.expect("ORIENTED_EDGE")?).next()?;
    let forward = oriented.forward()?;
    let bit = if forward == outer { 1 } else { 2 };
    let entry = uses.entry(id).or_default();
    if *entry & bit != 0 {
        return None;
    }
    *entry |= bit;
    Edge::read(db, db.get(id)?)?.straight(db, forward)
}
