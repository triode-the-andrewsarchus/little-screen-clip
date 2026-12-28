//! Native linear elements use local points and reciprocal shape bindings.
//! Tools work in world coordinates. Moving a bend leaves untouched endpoint
//! records intact, including attributes from newer versions.
use super::edits::binding;
use super::*;

const ENDS: [&str; 2] = ["startBinding", "endBinding"];
const GAP: f64 = 4.;

/// One editable, open polyline with optional shape attachments.
#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    pub points: Vec<[f64; 2]>,
    pub targets: [Option<String>; 2],
    /// Imported anchors are kept at their original positions until detached.
    pub fixed: [bool; 2],
}

pub(super) fn midpoint(points: &[[f64; 2]]) -> [f64; 2] {
    let n = points.len();
    let [a, b] = [points[(n - 1) / 2], points[n / 2]];
    [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5]
}

/// Return the current caption box. The stored coordinates can be stale
/// on imported arrows, whose labels follow the middle segment or vertex.
pub fn caption_bounds(points: &[[f64; 2]], width: f64, height: f64) -> Option<Bounds> {
    if points.len() < 2 {
        return None;
    }
    let [x, y] = midpoint(points);
    Some(Bounds {
        x: x - width / 2.,
        y: y - height / 2.,
        width,
        height,
        angle: 0.,
    })
}

impl Route {
    /// Keep the point in place and remove just its binding.
    pub fn detach(&mut self, end: usize) {
        self.targets[end] = None;
        self.fixed[end] = false;
    }

    /// The source owns fixed-point metadata. A draft may release it, but
    /// changing the other end or a bend must never move or replace that pin.
    fn validate_pins(&self, old: &Self) -> Result<(), Error> {
        let ends = |r: &Route| [r.points.first().copied(), r.points.last().copied()];
        for (i, (before, after)) in ends(old).into_iter().zip(ends(self)).enumerate() {
            if !old.fixed[i] {
                if self.fixed[i] {
                    return Err(invalid("Cannot add a pin by changing the path."));
                }
                continue;
            }
            let detached = !self.fixed[i] && self.targets[i].is_none();
            let retained = self.fixed[i] && self.targets[i] == old.targets[i];
            if before != after || !(retained || detached) {
                return Err(invalid("Detach the fixed endpoint before moving it."));
            }
        }
        Ok(())
    }

    fn local(&self) -> Result<MovedPath, Error> {
        if !(2..=16384).contains(&self.points.len())
            || self
                .points
                .iter()
                .flatten()
                .any(|v| !v.is_finite() || v.abs() > MAX_COORDINATE)
        {
            return Err(invalid("Keep the connection within the drawing limits."));
        }
        if self.points.windows(2).any(|w| w[0] == w[1]) {
            return Err(invalid(
                "Separate consecutive points or remove the extra bend.",
            ));
        }
        let origin = self.points[0];
        let points = self
            .points
            .iter()
            .map(|p| [p[0] - origin[0], p[1] - origin[1]])
            .collect();
        Ok(MovedPath { origin, points })
    }

    pub(super) fn midpoint(&self) -> [f64; 2] {
        midpoint(&self.points)
    }

    fn write_targets(&self, shape: &mut Element, old: [Option<&str>; 2]) {
        for (i, key) in ENDS.into_iter().enumerate() {
            let target = self.targets[i].as_deref();
            if target == old[i] {
                continue;
            }
            let bound = target.map_or(Value::Null, |id| {
                let mut previous = shape
                    .as_object()
                    .get(key)
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                previous.insert("elementId".into(), json!(id));
                previous.insert("focus".into(), json!(0));
                previous.insert("gap".into(), json!(GAP));
                Value::Object(previous)
            });
            shape.set_raw(key, bound);
        }
    }

    fn validate_targets(&self, arrow: bool) -> Result<(), Error> {
        if !arrow && self.targets.iter().any(Option::is_some) {
            return Err(invalid("Only arrows can attach to shapes."));
        }
        if self.targets[0].is_some() && self.targets[0] == self.targets[1] && self.points.len() == 2
        {
            return Err(invalid("Drop on a different shape or add a bend first."));
        }
        Ok(())
    }
}

impl Scene {
    /// Returns the frontmost shape which can accept a connection here.
    pub fn target_at(&self, point: [f64; 2], tolerance: f64) -> Option<&Item> {
        self.items
            .iter()
            .rev()
            .find(|item| item.is_shape() && !item.locked && item.contains(point, tolerance))
    }

    /// Fit only the requested endpoints. Imported points keep their exact
    /// positions when editing another part of a path.
    pub fn snap_route(&self, route: &mut Route, ends: [bool; 2]) {
        let n = route.points.len();
        if n < 2 {
            return;
        }
        let targets = route.targets.each_ref().map(|id| {
            let id = id.as_deref()?;
            self.items
                .iter()
                .find(|item| item.id == id && item.is_shape())
        });
        for (end, (i, adjacent)) in [(0, 1), (n - 1, n - 2)].into_iter().enumerate() {
            if let Some(t) = targets[end]
                && ends[end]
                && !route.fixed[end]
            {
                let toward = if n == 2 {
                    targets[1 - end].map_or(route.points[adjacent], |other| other.bounds.center())
                } else {
                    route.points[adjacent]
                };
                route.points[i] = t.anchor(t.bounds, toward, GAP);
            }
        }
    }

    /// Resolve an editable path without discarding fixed routing data.
    pub fn route(&self, id: &str) -> Result<Route, Error> {
        let item = self.editable_item(id)?;
        let value = &elements(&self.document)?[item.index];
        if !item.is_connector() || item.points.len() < 2 || item.points.first() != Some(&[0., 0.]) {
            return Err(invalid("Choose a line or arrow with a valid path."));
        }
        if item.bounds.angle != 0.0
            || groups(value).next().is_some()
            || value["elbowed"] == true
            || !value["fixedSegments"].is_null()
        {
            return Err(invalid(
                "Use Source for grouped, rotated, elbowed or fixed-segment paths.",
            ));
        }
        let [start, end] = ENDS.map(|key| target(value, key));
        let targets = [start?, end?];
        let fixed = ENDS.map(|key| !value[key]["fixedPoint"].is_null());
        let points = item
            .points
            .iter()
            .map(|p| [p[0] + item.bounds.x, p[1] + item.bounds.y])
            .collect();
        Ok(Route {
            points,
            targets,
            fixed,
        })
    }

    pub(super) fn connect(
        &self,
        document: &mut Document,
        id: &str,
        style: Style,
        route: &Route,
    ) -> Result<(), Error> {
        route.validate_targets(true)?;
        if route.fixed.contains(&true) {
            return Err(invalid("New arrows use adjustable attachment points."));
        }
        let p = route.local()?;
        // Element::set_path derives the width and height from signed points.
        let bounds = Bounds {
            x: p.origin[0],
            y: p.origin[1],
            width: 0.,
            height: 0.,
            angle: 0.,
        };
        let mut arrow = self.create(id, Kind::Arrow, bounds, p.points, style)?;
        self.rebind(document, id, [None, None], route)?;
        route.write_targets(&mut arrow, [None, None]);
        append(document, arrow)
    }

    /// Shared between live geometry regeneration and the worker transaction.
    pub fn route_motion(&self, id: &str, route: &Route) -> Result<Movement, Error> {
        let item = self.editable_item(id)?;
        let original = self.route(id)?;
        route.validate_targets(item.kind == Kind::Arrow)?;
        route.validate_pins(&original)?;
        let mut movement = Movement::default();
        movement.paths.insert(id.to_owned(), route.local()?);
        let [x, y] = route.midpoint();
        let [ox, oy] = original.midpoint();
        self.move_arrow_labels(&mut movement, item, [x - ox, y - oy])?;
        Ok(movement)
    }

    pub(super) fn reroute(
        &self,
        document: &mut Document,
        id: &str,
        route: &Route,
    ) -> Result<(), Error> {
        let original = self.route(id)?;
        if original == *route {
            return Ok(());
        }
        let item = self.editable_item(id)?;
        let mut movement = self.route_motion(id, route)?;
        let p = movement.paths.remove(id).unwrap();
        self.apply_movement(document, &movement)?;
        self.rebind(
            document,
            id,
            original.targets.each_ref().map(Option::as_deref),
            route,
        )?;
        edit(document, item.index, |shape| {
            p.write(shape)?;
            route.write_targets(shape, original.targets.each_ref().map(Option::as_deref));
            Ok(())
        })
    }

    /// Update each reciprocal entry once, even when both ends move together.
    fn rebind(
        &self,
        document: &mut Document,
        id: &str,
        old: [Option<&str>; 2],
        route: &Route,
    ) -> Result<(), Error> {
        let new = route.targets.each_ref().map(Option::as_deref);
        let targets: BTreeSet<_> = old.into_iter().chain(new).flatten().collect();
        for target in targets {
            let add = new.contains(&Some(target));
            if add == old.contains(&Some(target)) {
                continue;
            }
            let item = self.editable_item(target)?;
            if add && !item.is_shape() {
                return Err(invalid("Attach to a rectangle, diamond or ellipse."));
            }
            edit(document, item.index, |shape| {
                update_reference(shape, id, add)
            })?;
        }
        Ok(())
    }
}

fn target(value: &Value, key: &str) -> Result<Option<String>, Error> {
    let endpoint = &value[key];
    if endpoint.is_null() {
        return Ok(None);
    }
    if (!endpoint["mode"].is_null() || !endpoint["fixedPoint"].is_null())
        && !supported_pin(endpoint)
    {
        return Err(invalid("Use Source for incomplete or custom bindings."));
    }
    Ok(Some(
        binding(value, key)
            .ok_or_else(|| invalid("Missing connection target."))?
            .to_owned(),
    ))
}

fn supported_pin(endpoint: &Value) -> bool {
    // Read the two native binding profiles without cloning arbitrary extension
    // objects on every canvas frame. No projection of the anchor is needed.
    if read_point(&endpoint["fixedPoint"]).is_none() {
        return false;
    }
    match endpoint.get("mode") {
        None => endpoint["focus"].is_number() && endpoint["gap"].is_number(),
        Some(mode) => {
            mode.as_str()
                .is_some_and(|m| excalidraw_document::BindMode::KNOWN.contains(&m))
                && endpoint.get("focus").is_none()
                && endpoint.get("gap").is_none()
        }
    }
}

fn update_reference(shape: &mut Element, id: &str, add: bool) -> Result<(), Error> {
    let mut bound = match shape.as_object().get("boundElements") {
        Some(Value::Array(a)) => a.clone(),
        Some(Value::Null) | None => vec![],
        _ => {
            return Err(invalid(
                "Malformed attachment list. Check the shape in Source.",
            ));
        }
    };
    let existing = bound.iter().position(|b| b["id"] == id);
    match (add, existing) {
        (true, None) => bound.push(json!({"id":id,"type":"arrow"})),
        (false, Some(i)) if bound[i]["type"] == "arrow" => {
            bound.remove(i);
        }
        _ => {
            return Err(invalid(
                "The shape and arrow bindings disagree. Check Source.",
            ));
        }
    }
    shape.set_raw("boundElements", Value::Array(bound));
    Ok(())
}

impl Scene {
    /// Only a newly drawn connection may choose another path automatically.
    /// Test both directions and project existing midpoints onto the same
    /// normal. A hand-placed bend can leave the straight route free again.
    pub fn separate_parallel(&self, route: &mut Route) {
        let [Some(a), Some(b)] = &route.targets else {
            return;
        };
        let [start, end] = route.points.as_slice() else {
            return;
        };
        let dx = end[0] - start[0];
        let dy = end[1] - start[1];
        let length = dx.hypot(dy);
        if length < 1. || a == b {
            return;
        }
        let mid = route.midpoint();
        let normal = [dy / length, -dx / length];
        let step = (length * 0.32).clamp(32., 72.);
        let offset = |p: [f64; 2]| {
            let d = [p[0] - mid[0], p[1] - mid[1]];
            ((d[0] * normal[0] + d[1] * normal[1]) / step).round() as i32
        };
        let Ok(values) = elements(&self.document) else {
            return;
        };
        let occupied: BTreeSet<_> = self
            .items
            .iter()
            .filter(|i| i.kind == Kind::Arrow)
            .filter_map(|item| {
                let pair = ENDS.map(|k| binding(&values[item.index], k));
                let ab = [Some(a.as_str()), Some(b.as_str())];
                if pair != ab && pair != [ab[1], ab[0]] {
                    return None;
                }
                let n = item.points.len();
                let p = item.points.get(n / 2)?;
                let q = item.points.get((n - 1) / 2)?;
                Some(offset(
                    item.bounds
                        .to_world([(p[0] + q[0]) / 2., (p[1] + q[1]) / 2.]),
                ))
            })
            .collect();
        if !occupied.contains(&0) {
            return;
        }
        if let Some(i) = (1..=32)
            .flat_map(|i| [i, -i])
            .find(|i| !occupied.contains(i))
        {
            let shift = step * f64::from(i);
            route
                .points
                .insert(1, [mid[0] + normal[0] * shift, mid[1] + normal[1] * shift]);
            self.snap_route(route, [true, true]);
        }
    }
}
