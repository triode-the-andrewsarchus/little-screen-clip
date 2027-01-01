//! A bounded STEP display reader. Triangulate unambiguous planar shells or
//! trace the actual placed edges while the CAD worker builds the surfaces.
//! Unsupported layouts go directly to the isolated CAD converter.
mod index;
mod placement;
mod planar;
mod spline;
mod summary;
pub use summary::{Building, Part21, Topology, part21};
#[cfg(test)]
mod tests;

use super::{
    Mark, Model3d, ModelCache, ModelFormat, Triangle, Vec3, cad,
    import::{Geometry, Transform},
    pinned_revision,
};
use index::{Entity, Id, Index, refs};
use placement::{Instance, axis, vector};
use std::{
    collections::HashSet,
    f32::consts::TAU,
    fs::File,
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};

const MAX_INPUT: usize = 16 << 20;

impl Model3d {
    /// Whether this is an interim boundary drawing awaiting a surface mesh.
    pub fn is_step_outline(&self) -> bool {
        self.format.is_step() && self.triangles.is_empty() && !self.details.marks.is_empty()
    }

    /// Try the bounded STEP reader on a pinned ordinary file. An outline or
    /// no result means the caller must still request the full import. The
    /// completed-model cache never contains provisional geometry.
    ///
    /// # Errors
    /// Returns an error for a cancelled, unreadable or changing source.
    pub fn step_preview_input(
        path: &Path,
        input: &mut File,
        token: &AtomicBool,
    ) -> Result<Option<Arc<Self>>, String> {
        let Some(format) = ModelFormat::from_path(path).filter(|f| f.is_step()) else {
            return Ok(None);
        };
        crate::preview_cache::check_cancelled(token)?;
        let source = pinned_revision(input).ok_or("Invalid STEP file")?;
        let key = super::model_cache_identity(path, input, &source, MAX_INPUT);
        let cached = ModelCache::lookup(path, key.as_ref());
        let mut mesh = None;
        if cached.is_none() && source.len <= MAX_INPUT as u64 {
            let bytes = cad::source(path, input, MAX_INPUT)?;
            let bytes = if format == ModelFormat::StepZip {
                let Ok(payload) = cad::unpack(&bytes, &["step", "stp", "p21"], MAX_INPUT) else {
                    return Ok(None);
                };
                payload
            } else {
                bytes
            };
            mesh = display(&bytes, format, token)?;
            if let Some(model) = &mut mesh {
                Arc::make_mut(model).name = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("3D Model")
                    .into();
            }
        }
        crate::preview_cache::check_cancelled(token)?;
        if pinned_revision(input).as_ref() != Some(&source) {
            return Err("STEP file changed during import".into());
        }
        if let Some(model) = &mesh {
            ModelCache::remember(path, key, model);
        }
        Ok(cached.or(mesh))
    }
}

// Share parsing work across the first strip, the surface job and the studio.
// Remember unsupported layouts too, so fallback never repeats the traversal.
pub(super) fn display(
    bytes: &[u8],
    format: ModelFormat,
    token: &AtomicBool,
) -> Result<Option<Arc<Model3d>>, String> {
    static DISPLAYS: crate::preview_cache::Cache<(ModelFormat, usize), Option<Arc<Model3d>>> =
        crate::preview_cache::Cache::new(8 << 20);
    if bytes.len() > MAX_INPUT {
        return Ok(None);
    }
    let limit = super::preview_triangle_limit();
    let result = DISPLAYS.render(bytes, (format, limit), token, || {
        let Some(mut geometry) = project(bytes, token) else {
            return Ok((None, 1));
        };
        cad::step_header(bytes, &mut geometry.details)?;
        let method = if geometry.triangles.is_empty() {
            "Boundary curves"
        } else {
            "Planar STEP faces"
        };
        geometry.details.add("Tessellation", method);
        let mesh = Model3d::from_geometry(String::new(), format, geometry, limit)?;
        let cost = super::model_retained_bytes(&mesh);
        Ok((Some(Arc::new(mesh)), cost))
    })?;
    Ok(result.as_ref().clone())
}

fn project(bytes: &[u8], token: &AtomicBool) -> Option<Geometry> {
    let db = Index::read(bytes, token)?;
    let instances = placement::instances(&db)?;
    if let Some(triangles) = planar::mesh(&db, &instances) {
        return Some(Geometry {
            triangles,
            ..Default::default()
        });
    }
    let mut marks = Vec::new();
    for instance in instances {
        let mut outline = Outline {
            db: &db,
            instance,
            seen: HashSet::new(),
            scratch: Vec::new(),
            marks: &mut marks,
        };
        outline.solid()?;
    }
    let mut result = Geometry::default();
    if marks.is_empty() {
        return None;
    }
    result.details.marks = marks;
    Some(result)
}

fn valid(p: Vec3) -> bool {
    [p.x, p.y, p.z]
        .into_iter()
        .all(|n| super::import::coordinate(n).is_ok())
}

impl<'a> Entity<'a> {
    fn shell_faces(self, db: &Index<'a>) -> Option<&'a str> {
        match self.kind {
            "ORIENTED_CLOSED_SHELL" => db.get(self.first()?)?.expect("CLOSED_SHELL"),
            "CLOSED_SHELL" | "OPEN_SHELL" => Some(self.args),
            _ => None,
        }
    }

    fn boundary(self, db: &Index<'a>) -> Option<Entity<'a>> {
        if !matches!(self.kind, "FACE_BOUND" | "FACE_OUTER_BOUND") {
            return None;
        }
        db.get(self.first()?)
    }
}

struct Outline<'db, 's> {
    db: &'db Index<'s>,
    instance: Instance,
    seen: HashSet<Id>,
    scratch: Vec<Vec3>,
    marks: &'db mut Vec<Mark>,
}

impl Outline<'_, '_> {
    fn solid(&mut self) -> Option<()> {
        let body = self.db.get(self.instance.solid)?;
        match body.kind {
            "MANIFOLD_SOLID_BREP"
            | "SHELL_BASED_SURFACE_MODEL"
            | "FACETED_BREP"
            | "BREP_WITH_VOIDS" => {}
            _ => return None,
        }
        for id in refs(body.args) {
            let shell = self.db.get(id)?.shell_faces(self.db)?;
            for id in refs(shell) {
                self.face(self.db.get(id)?)?;
            }
        }
        Some(())
    }

    fn face(&mut self, face: Entity<'_>) -> Option<()> {
        if !matches!(face.kind, "ADVANCED_FACE" | "FACE_SURFACE" | "FACE") {
            return None;
        }
        let mut bounds = refs(face.args).peekable();
        while let Some(bound) = bounds.next() {
            if bounds.peek().is_some() || face.kind == "FACE" {
                self.bound(bound)?;
            }
        }
        Some(())
    }

    fn bound(&mut self, id: Id) -> Option<()> {
        let boundary = self.db.get(id)?.boundary(self.db)?;
        match boundary.kind {
            "EDGE_LOOP" => self.edges(boundary)?,
            "POLY_LOOP" => self.polygon(boundary)?,
            "VERTEX_LOOP" => {}
            _ => return None,
        }
        Some(())
    }

    fn polygon(&mut self, boundary: Entity<'_>) -> Option<()> {
        let mut points = refs(boundary.args);
        let first = vector(self.db, points.next()?, "CARTESIAN_POINT")?;
        let mut previous = first;
        for id in points {
            let next = vector(self.db, id, "CARTESIAN_POINT")?;
            self.segment(previous, next)?;
            previous = next;
        }
        self.segment(previous, first)
    }

    fn edges(&mut self, boundary: Entity<'_>) -> Option<()> {
        for coedge in refs(boundary.args) {
            let edge = self.db.get(coedge)?;
            let id = refs(edge.expect("ORIENTED_EDGE")?).last()?;
            if self.seen.insert(id) {
                self.edge(self.db.get(id)?)?;
            }
        }
        Some(())
    }

    fn segment(&mut self, a: Vec3, b: Vec3) -> Option<()> {
        let convert = |p: Vec3| self.instance.placement.point(p.scale(self.instance.mm));
        let (a, b) = (convert(a), convert(b));
        if self.marks.len() >= 100_000 || !valid(a) || !valid(b) {
            return None;
        }
        if a != b {
            self.marks.push(Mark {
                start: a,
                end: Some(b),
                color: None,
            });
        }
        Some(())
    }

    fn edge(&mut self, edge: Entity<'_>) -> Option<()> {
        let Edge {
            mut a,
            mut b,
            curve,
            forward,
        } = Edge::read(self.db, edge)?;
        if !forward {
            std::mem::swap(&mut a, &mut b);
        }
        self.scratch.clear();
        match curve.kind {
            "LINE" => return self.segment(a, b),
            "CIRCLE" | "ELLIPSE" => arc(self.db, curve, a, b, &mut self.scratch)?,
            _ => {
                spline::sample(self.db, curve, &mut self.scratch)?;
                trim(&mut self.scratch, a, b)?;
            }
        }
        let mut previous = a;
        for i in 0..self.scratch.len() {
            let next = self.scratch[i];
            self.segment(previous, next)?;
            previous = next;
        }
        self.segment(previous, b)
    }
}

struct Edge<'a> {
    a: Vec3,
    b: Vec3,
    curve: Entity<'a>,
    forward: bool,
}

fn vertex(db: &Index<'_>, id: Id) -> Option<Vec3> {
    let p = refs(db.get(id)?.expect("VERTEX_POINT")?).next()?;
    vector(db, p, "CARTESIAN_POINT")
}

impl<'a> Edge<'a> {
    fn read(db: &Index<'a>, edge: Entity<'a>) -> Option<Self> {
        let mut ids = refs(edge.expect("EDGE_CURVE")?);
        let a = vertex(db, ids.next()?)?;
        let b = vertex(db, ids.next()?)?;
        let mut curve = db.get(ids.next()?)?;
        if matches!(curve.kind, "SURFACE_CURVE" | "SEAM_CURVE") {
            curve = db.get(curve.first()?)?;
        }
        Some(Self {
            a,
            b,
            curve,
            forward: edge.forward()?,
        })
    }

    fn straight(self, db: &Index<'_>, forward: bool) -> Option<(Vec3, Vec3)> {
        let mut line = refs(self.curve.expect("LINE")?);
        let origin = vector(db, line.next()?, "CARTESIAN_POINT")?;
        let direction = refs(db.get(line.next()?)?.expect("VECTOR")?).next()?;
        let d = vector(db, direction, "DIRECTION")?;
        let tolerance = 0.00001;
        if (d.length() - 1.).abs() > tolerance
            || (self.a - origin).cross(d).length() > tolerance
            || (self.b - origin).cross(d).length() > tolerance
        {
            return None;
        }
        Some(if forward {
            (self.a, self.b)
        } else {
            (self.b, self.a)
        })
    }
}

// An edge can trim either end of a basis curve. Keep the topological
// endpoints exact and omit the part of the sampled polyline outside them.
fn trim(points: &mut Vec<Vec3>, a: Vec3, b: Vec3) -> Option<()> {
    let nearest = |v: Vec3| {
        let distance = |p: Vec3| (p - v).dot(p - v);
        points
            .iter()
            .enumerate()
            .min_by(|(_, l), (_, r)| distance(**l).total_cmp(&distance(**r)))
            .map(|(i, _)| i)
    };
    let start = nearest(a)?;
    let end = if a == b {
        points.len() - 1
    } else {
        nearest(b)?
    };
    points.truncate(end);
    points.drain(..(start + 1).min(end));
    Some(())
}

fn arc(db: &Index<'_>, curve: Entity<'_>, a: Vec3, b: Vec3, points: &mut Vec<Vec3>) -> Option<()> {
    let [x, y, _, o] = axis(db, curve.first()?, 1.)?.0;
    let mut values = curve.args.rsplit(',');
    let ry = values.next()?.trim().parse::<f32>().ok()?;
    let rx = if curve.kind == "CIRCLE" {
        ry
    } else {
        values.next()?.trim().parse::<f32>().ok()?
    };
    if !rx.is_finite() || !ry.is_finite() || rx <= 0. || ry <= 0. {
        return None;
    }
    let angle = |p: Vec3| ((p - o).dot(y) / ry).atan2((p - o).dot(x) / rx);
    let first = angle(a);
    let sweep = if a == b {
        TAU
    } else {
        (angle(b) - first).rem_euclid(TAU)
    };
    let steps = (sweep * (32. / TAU)).ceil() as u32;
    for i in 1..steps {
        let (s, c) = (first + sweep * (i as f32 / steps as f32)).sin_cos();
        points.push(o + x.scale(rx * c) + y.scale(ry * s));
    }
    Some(())
}
