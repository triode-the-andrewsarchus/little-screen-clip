//! Saved entity coordinates are in world space. Missing numeric fields are zero.
use super::{CANCELLED, Drawing, check_cancelled};
use glam::{DQuat, DVec3};
use std::{collections::BTreeMap, f64::consts::TAU, sync::atomic::AtomicBool};

#[derive(Default)]
struct Entity {
    id: u32,
    kind: u32,
    position: DVec3,
    rotation: [f64; 4],
    radius: f64,
    points: [u32; 32],
    normal: u32,
    distance: u32,
    construction: bool,
    hidden: bool,
    extra: usize,
}

type Entities = BTreeMap<u32, Entity>;

impl Entity {
    fn field(&mut self, key: &str, value: &str) -> Option<()> {
        let handle = || u32::from_str_radix(value, 16).ok();
        let number = || value.parse().ok().filter(|v: &f64| v.is_finite());
        match key {
            "h.v" => self.id = handle()?,
            "type" => self.kind = value.parse().ok()?,
            "actNormal.w" => self.rotation[3] = number()?,
            "actDistance" => self.radius = number()?,
            "distance.v" => self.distance = handle()?,
            "normal.v" => self.normal = handle()?,
            "construction" => self.construction = value == "1",
            "actVisible" => self.hidden = value == "0",
            "extraPoints" => self.extra = value.parse().ok()?,
            _ => self.coordinate(key, value)?,
        }
        Some(())
    }

    fn coordinate(&mut self, key: &str, value: &str) -> Option<()> {
        let axis = || "xyz".find(key.chars().last()?);
        if key.starts_with("actPoint.") {
            self.position[axis()?] = value.parse().ok()?;
        } else if key.starts_with("actNormal.v") {
            self.rotation[axis()?] = value.parse().ok()?;
        } else if let Some(index) = key
            .strip_prefix("point[")
            .and_then(|s| s.strip_suffix("].v"))
        {
            *self.points.get_mut(index.parse::<usize>().ok()?)? =
                u32::from_str_radix(value, 16).ok()?;
        }
        Some(())
    }

    fn render(&self, drawing: &mut Drawing, entities: &Entities) -> Option<()> {
        let layer = if self.construction {
            "Construction"
        } else {
            "Sketch"
        };
        let point = |i: usize| Some(entities.get(&self.points[i])?.position);
        let first = point(0)?;
        match self.kind {
            11000 => drawing.line(layer, xy(first), xy(point(1)?), 0.),
            12000 | 12001 => {
                let periodic = self.kind == 12001;
                let count = self.extra.checked_add(if periodic { 3 } else { 4 })?;
                let knots: Vec<_> = self
                    .points
                    .get(..count)?
                    .iter()
                    .map(|id| Some(entities.get(id)?.position))
                    .collect::<Option<_>>()?;
                spline(drawing, layer, knots, periodic);
            }
            13000 | 14000 => self.round(drawing, layer, first, entities)?,
            _ => return None,
        }
        Some(())
    }

    fn round(
        &self,
        drawing: &mut Drawing,
        layer: &str,
        center: DVec3,
        entities: &Entities,
    ) -> Option<()> {
        let normal = DQuat::from_array(entities.get(&self.normal)?.rotation);
        if !normal.is_finite() || normal.length_squared() < 1e-12 {
            return None;
        }
        let normal = normal.normalize();
        let (radius, sweep) = if self.kind == 13000 {
            let r = entities.get(&self.distance)?.radius;
            (normal * DVec3::X * r, TAU)
        } else {
            let start = entities.get(&self.points[1])?.position - center;
            let end = entities.get(&self.points[2])?.position - center;
            let sine = start.cross(end).dot(normal * DVec3::Z);
            (start, sine.atan2(start.dot(end)).rem_euclid(TAU))
        };
        let tangent = (normal * DVec3::Z).cross(radius);
        curve(drawing, layer, |t| {
            center + radius * (t * sweep).cos() + tangent * (t * sweep).sin()
        });
        Some(())
    }
}

/// Solve the uniform C² interpolation equations for Bézier handle offsets.
/// On open curves two saved handles fix the endpoint slopes. The interior
/// equation has diagonal 4 and two unit neighbors, so each Jacobi iteration
/// halves the maximum error even when the spline is periodic.
fn spline(drawing: &mut Drawing, layer: &str, mut knots: Vec<DVec3>, periodic: bool) {
    let mut offsets = [DVec3::ZERO; 32];
    if !periodic {
        let last = knots.len() - 1;
        offsets[last - 2] = knots[last] - knots.remove(last - 1);
        offsets[0] = knots.remove(1) - knots[0];
    }
    let n = knots.len();
    let margin = usize::from(!periodic);
    if n > 2 {
        for _ in 0..36 {
            let prev = offsets;
            for (i, offset) in offsets.iter_mut().enumerate().take(n - margin).skip(margin) {
                let l = (i + n - 1) % n;
                let r = (i + 1) % n;
                *offset = (knots[r] - knots[l] - prev[l] - prev[r]) * 0.25;
            }
        }
    }
    for i in 0..n - margin {
        let j = (i + 1) % n;
        let a = knots[i];
        let b = a + offsets[i];
        let d = knots[j];
        let c = d - offsets[j];
        curve(drawing, layer, |t| {
            let u = 1. - t;
            a * (u * u * u) + b * (3. * u * u * t) + c * (3. * u * t * t) + d * (t * t * t)
        });
    }
}

fn xy(p: DVec3) -> [f64; 2] {
    [p.x, p.y]
}
fn curve(drawing: &mut Drawing, layer: &str, at: impl Fn(f64) -> DVec3) {
    let mut last = xy(at(0.));
    for i in 1..=72 {
        let point = xy(at(f64::from(i) / 72.));
        drawing.line(layer, last, point, 0.);
        last = point;
    }
}

pub(super) fn draw(drawing: &mut Drawing, bytes: &[u8], cancel: &AtomicBool) -> Result<(), String> {
    let text = String::from_utf8_lossy(bytes);
    let mut entities = Entities::new();
    let mut next = Entity::default();
    let mut constraints = 0;
    for (idx, line) in text.lines().enumerate() {
        if idx % 2048 == 0 {
            check_cancelled(cancel, CANCELLED)?;
        }
        if let Some((key, value)) = line
            .strip_prefix("Entity.")
            .and_then(|row| row.split_once('='))
        {
            next.field(key, value);
        } else if line == "AddEntity" {
            if entities.len() >= 120_000 {
                return Err("Too many SolveSpace entities".into());
            }
            if next.id != 0 {
                entities.insert(next.id, next);
            }
            next = Entity::default();
        } else if line == "AddConstraint" {
            constraints += 1;
        }
    }
    let mut shown = 0;
    let mut remaining = 150_000usize;
    for entity in entities.values().filter(|e| !e.hidden && e.kind > 10000) {
        check_cancelled(cancel, CANCELLED)?;
        let cost = match entity.kind {
            12000 | 12001 => 72 * entity.extra.min(32).saturating_add(3),
            13000 | 14000 => 72,
            _ => 1,
        };
        let Some(left) = remaining.checked_sub(cost) else {
            drawing
                .notes
                .push("Partial preview. Curve sampling limit reached.".into());
            break;
        };
        remaining = left;
        if entity.render(drawing, &entities).is_some() {
            shown += 1;
        }
    }
    drawing.details.extend([
        ("Saved entities".into(), entities.len().to_string()),
        ("Sketch curves".into(), shown.to_string()),
        ("Constraints".into(), constraints.to_string()),
    ]);
    drawing.notes.push("XY projection of saved line segments, circles, arcs and open and periodic cubic curves. Constraints, linked objects and solid operations are not recomputed.".into());
    Ok(())
}
