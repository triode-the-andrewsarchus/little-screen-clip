//! Map each geometry-bearing representation into assembly space in millimetres.
use super::{
    Transform, Vec3,
    index::{Entity, Id, Index, refs},
};
use std::collections::{HashMap, HashSet};

fn scale(db: &Index<'_>, unit: Entity<'_>, depth: u8) -> Option<f32> {
    if let Some(si) = unit.field("SI_UNIT") {
        return metric(si);
    }
    if depth == 0 {
        return None;
    }
    let measure = db.get(refs(unit.field("CONVERSION_BASED_UNIT")?).next()?)?;
    let (value, _) = measure
        .expect("LENGTH_MEASURE_WITH_UNIT")?
        .split_once(',')?;
    let factor = value
        .strip_prefix("LENGTH_MEASURE(")?
        .strip_suffix(')')?
        .trim()
        .parse::<f32>()
        .ok()?;
    Some(factor * scale(db, db.get(measure.first()?)?, depth - 1)?)
}

fn length_unit(db: &Index<'_>, context: Id) -> Option<f32> {
    let units = db.get(context)?.field("GLOBAL_UNIT_ASSIGNED_CONTEXT")?;
    for id in refs(units) {
        let item = db.get(id)?;
        if item.field("LENGTH_UNIT").is_some() {
            let mm = scale(db, item, 4)?;
            return ((1e-9..=1e9).contains(&mm)).then_some(mm);
        }
    }
    None
}

pub(super) fn vector(db: &Index<'_>, id: Id, kind: &str) -> Option<Vec3> {
    let body = db.get(id)?.expect(kind)?;
    let mut values = body.rsplit_once('(')?.1.strip_suffix(')')?.split(',');
    let mut number = || super::super::import::number(values.next()?).ok();
    let v = Vec3::new(number()?, number()?, number()?);
    values.next().is_none().then_some(v)
}

fn unit(v: Vec3) -> Option<Vec3> {
    let len = v.length();
    (len.is_finite() && len > 1e-7).then(|| v.scale(len.recip()))
}

pub(super) fn axis(db: &Index<'_>, id: Id, scale: f32) -> Option<Transform> {
    let mut coordinates = refs(db.get(id)?.expect("AXIS2_PLACEMENT_3D")?);
    let t = vector(db, coordinates.next()?, "CARTESIAN_POINT")?.scale(scale);
    let (mut x, z) = match (coordinates.next(), coordinates.next()) {
        (Some(z), Some(x)) => (
            vector(db, x, "DIRECTION")?,
            unit(vector(db, z, "DIRECTION")?)?,
        ),
        (None, None) => (Vec3::new(1., 0., 0.), Vec3::new(0., 0., 1.)),
        _ => return None,
    };
    let y = unit(z.cross(x))?;
    x = y.cross(z);
    Some(Transform([x, y, z, t]))
}

struct Shape {
    mm: f32,
    items: Vec<Id>,
    children: Vec<(Id, Transform)>,
}

fn link(db: &Index<'_>, shapes: &HashMap<Id, Shape>, id: Id) -> Option<(Id, Id, Transform)> {
    let rel = db.get(id)?;
    if rel.kind == "SHAPE_REPRESENTATION_RELATIONSHIP" {
        return simple_link(db, rel);
    }
    let mut pair = refs(rel.field("REPRESENTATION_RELATIONSHIP")?);
    let (child, parent) = (pair.next()?, pair.next()?);
    let (source, target) = transformation(db, rel)?;
    let from = shapes.get(&child)?.basis(db, source)?;
    let to = shapes.get(&parent)?.basis(db, target)?;
    Some((parent, child, to.compose(from.rigid_inverse())))
}

pub(super) struct Instance {
    pub solid: Id,
    pub placement: Transform,
    pub mm: f32,
}

pub(super) fn instances(db: &Index<'_>) -> Option<Vec<Instance>> {
    let (shapes, children) = graph(db)?;
    let mut stack: Vec<_> = db
        .shapes
        .iter()
        .rev()
        .filter(|id| !children.contains(id))
        .map(|&id| (id, Transform::IDENTITY, 0))
        .collect();
    let mut instances = Vec::new();
    let mut seen = HashSet::new();
    let mut work = 4096usize;
    while let Some((id, placement, depth)) = stack.pop() {
        if depth > 32 {
            return None;
        }
        let shape = shapes.get(&id)?;
        work = work.checked_sub(shape.children.len() + shape.items.len() + 1)?;
        seen.insert(id);
        for &solid in &shape.items {
            if db.get(solid)?.kind != "AXIS2_PLACEMENT_3D" {
                instances.push(Instance {
                    solid,
                    placement,
                    mm: shape.mm,
                });
            }
        }
        for (child, local) in shape.children.iter().rev() {
            stack.push((*child, placement.compose(*local), depth + 1));
        }
    }
    (seen.len() == shapes.len()).then_some(instances)
}

fn metric(si: &str) -> Option<f32> {
    let (prefix, unit) = si.split_once(',')?;
    if unit.trim() != ".METRE." {
        return None;
    }
    match prefix.trim() {
        ".MILLI." => Some(1.),
        ".CENTI." => Some(10.),
        ".DECI." => Some(100.),
        "$" => Some(1000.),
        ".MICRO." => Some(0.001),
        ".NANO." => Some(1e-6),
        _ => None,
    }
}

fn simple_link(db: &Index<'_>, rel: Entity<'_>) -> Option<(Id, Id, Transform)> {
    let mut pair = refs(rel.args);
    let (a, b) = (pair.next()?, pair.next()?);
    // A product's placement and its boundary geometry can be separate
    // representations. The simple relationship carries no transformation.
    match (db.get(a)?.kind, db.get(b)?.kind) {
        ("SHAPE_REPRESENTATION", _) => Some((a, b, Transform::IDENTITY)),
        (_, "SHAPE_REPRESENTATION") => Some((b, a, Transform::IDENTITY)),
        _ => None,
    }
}

fn graph(db: &Index<'_>) -> Option<(HashMap<Id, Shape>, HashSet<Id>)> {
    let mut shapes = HashMap::new();
    let mut children = HashSet::new();
    for &id in &db.shapes {
        let mut items: Vec<_> = refs(db.get(id)?.args).take(4098).collect();
        if items.len() > 4097 {
            return None;
        }
        let mm = length_unit(db, items.pop()?)?;
        shapes.insert(
            id,
            Shape {
                mm,
                items,
                children: vec![],
            },
        );
    }
    for &id in &db.links {
        let (parent, child, placement) = link(db, &shapes, id)?;
        children.insert(child);
        shapes.get_mut(&parent)?.children.push((child, placement));
    }

    Some((shapes, children))
}

impl Shape {
    fn basis(&self, db: &Index<'_>, id: Id) -> Option<Transform> {
        if !self.items.contains(&id) {
            return None;
        }
        axis(db, id, self.mm)
    }
}

fn transformation(db: &Index<'_>, rel: Entity<'_>) -> Option<(Id, Id)> {
    let operator = refs(rel.field("REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION")?).next()?;
    let mut bases = refs(db.get(operator)?.expect("ITEM_DEFINED_TRANSFORMATION")?);
    Some((bases.next()?, bases.next()?))
}
