use super::*;

impl Paint {
    /// Mixed selections keep properties that have no visible effect on an
    /// element, including image strokes and text fill styles.
    fn applies_to(&self, value: &Value) -> bool {
        let kind = value["type"].as_str();
        match self {
            Self::Opacity(_) => true,
            Self::Stroke(_) => kind != Some("image"),
            Self::Head { .. } => matches!(kind, Some("arrow" | "line")),
            Self::Fill(_) | Self::Shading(_) => matches!(
                kind,
                Some("rectangle" | "ellipse" | "diamond" | "line" | "freedraw")
            ),
            _ => !value["containerId"].is_string() && !matches!(kind, Some("image" | "text")),
        }
    }
}
impl Scene {
    pub(super) fn create(
        &self,
        id: &str,
        kind: Kind,
        bounds: Bounds,
        points: Vec<[f64; 2]>,
        style: Style,
    ) -> Result<Element, Error> {
        let values = elements(&self.document)?;
        if values.len() >= MAX_ELEMENTS
            || id.is_empty()
            || id.len() > 128
            || values
                .iter()
                .any(|value| value.get("id").and_then(Value::as_str) == Some(id))
        {
            return Err(invalid(
                "A new element needs an unused identity and space in the scene",
            ));
        }
        if !bounds.valid() || !TOOLS.contains(&kind) {
            return Err(invalid("Unsupported creation tool or invalid geometry"));
        }
        let path = PATH_KINDS.contains(&kind);
        let mut shape = Element::new(kind, Profile::V0_18_1, id.into(), timestamp().into())?;
        set_bounds(&mut shape, bounds, None)?;
        style.apply(&mut shape)?;
        shape.set_raw(
            "seed",
            json!((uuid::Uuid::new_v4().as_u128() as u32) & 0x7fff_ffff),
        );
        if path {
            set_path(&mut shape, points)?;
        }
        Ok(shape)
    }

    pub(super) fn paint_items(
        &self,
        document: &mut Document,
        ids: &[String],
        paint: &Paint,
    ) -> Result<(), Error> {
        let values = elements(&self.document)?;
        for index in self.selection(ids)? {
            let value = &values[index];
            if !paint.applies_to(value) {
                continue;
            }
            edit(document, index, |shape| paint.apply(shape))?;
        }
        Ok(())
    }

    pub(super) fn move_items(
        &self,
        document: &mut Document,
        ids: &[String],
        by: [f64; 2],
    ) -> Result<(), Error> {
        let movement = self.movement(ids, by)?;
        self.apply_movement(document, &movement)
    }

    pub(super) fn apply_movement(
        &self,
        document: &mut Document,
        movement: &Movement,
    ) -> Result<(), Error> {
        for item in &self.items {
            if let Some(path) = movement.paths.get(&item.id) {
                edit(document, item.index, |shape| path.write(shape))?;
            } else if let Some(&[x, y]) = movement.offsets.get(&item.id)
                && [x, y] != [0., 0.]
            {
                let position = [item.bounds.x + x, item.bounds.y + y];
                edit(document, item.index, |shape| set_position(shape, position))?;
            }
        }
        Ok(())
    }

    /// Resolves a drag without changing source, versions, or editor history.
    ///
    /// # Errors
    ///
    /// Returns an error for locked dependents or unsupported path routing,
    /// exactly as committing the same move would.
    pub fn movement(&self, ids: &[String], by: [f64; 2]) -> Result<Movement, Error> {
        let mut movement = Movement::default();
        if !by
            .into_iter()
            .all(|v| v.is_finite() && v.abs() <= MAX_COORDINATE)
        {
            return Err(invalid("Invalid movement"));
        }
        if by == [0.0; 2] {
            return Ok(movement);
        }
        let selected = self.selection(ids)?;
        let original = elements(&self.document)?;
        for item in &self.items {
            if selected.contains(&item.index)
                && item.kind != Kind::Arrow
                && arrow_container(&original[item.index], &self.items).is_none()
            {
                movement.offsets.insert(item.id.clone(), by);
            }
        }
        self.route_arrows(&mut movement, &selected, by)?;
        Ok(movement)
    }

    /// Arrange ungrouped shapes as a single gesture. Compute all offsets first
    /// so a connector shared by two moving boxes is stretched exactly once.
    pub(super) fn arrangement(
        &self,
        ids: &[String],
        vertical: bool,
        operation: Arrangement,
    ) -> Result<Movement, Error> {
        let selected = self.selection(ids)?;
        let values = elements(&self.document)?;
        let boxes = self.arrangeable(&selected, values, vertical)?;
        let mut movement = operation.position(boxes, vertical)?;
        for item in self.items.iter().filter(|i| selected.contains(&i.index)) {
            if let Some(id) = item.container.as_ref()
                && let Some(offset) = movement.offsets.get(id).copied()
            {
                movement.offsets.insert(item.id.clone(), offset);
            }
        }
        self.route_arrows(&mut movement, &selected, [0.; 2])?;
        Ok(movement)
    }

    fn arrangeable(
        &self,
        selected: &BTreeSet<usize>,
        values: &[Value],
        vertical: bool,
    ) -> Result<Vec<(&Item, f64, f64)>, Error> {
        let mut boxes = Vec::new();
        for item in self.items.iter().filter(|i| selected.contains(&i.index)) {
            let record = &values[item.index];
            if groups(record).next().is_some()
                || record["frameId"].is_string()
                || item.bounds.angle != 0.0
            {
                return Err(invalid(
                    "Arrange ungrouped, unrotated shapes outside frames",
                ));
            }
            if record["containerId"].is_string() || item.kind == Kind::Arrow {
                continue;
            }
            if !item.can_align() {
                return Err(invalid("Select shapes, images, or text to arrange."));
            }
            let b = item.bounds;
            boxes.push(if vertical {
                (item, b.y, b.height)
            } else {
                (item, b.x, b.width)
            });
        }
        Ok(boxes)
    }
    fn route_arrows(
        &self,
        movement: &mut Movement,
        selected: &BTreeSet<usize>,
        by: [f64; 2],
    ) -> Result<(), Error> {
        for arrow in self.items.iter().filter(|item| item.kind == Kind::Arrow) {
            self.move_arrow(movement, arrow, selected.contains(&arrow.index), by)?;
        }
        Ok(())
    }

    fn move_arrow(
        &self,
        movement: &mut Movement,
        arrow: &Item,
        moving: bool,
        by: [f64; 2],
    ) -> Result<(), Error> {
        let value = &elements(&self.document)?[arrow.index];
        let bindings = arrow.attachments.each_ref().map(Option::as_deref);
        let base = if moving { by } else { [0.; 2] };
        let endpoint_delta = bindings.map(|id| {
            id.map_or(base, |id| {
                movement.offsets.get(id).copied().unwrap_or_default()
            })
        });
        if !moving && endpoint_delta == [[0.; 2]; 2] {
            return Ok(());
        }
        if arrow.locked {
            return Err(invalid("A connected arrow is locked"));
        }
        if endpoint_delta == [base, base]
            || bindings.iter().all(Option::is_some) && endpoint_delta[0] == endpoint_delta[1]
        {
            let delta = endpoint_delta[0];
            if delta == [0.0; 2] {
                return Ok(());
            }
            movement.offsets.insert(arrow.id.clone(), delta);
            return self.move_arrow_labels(movement, arrow, delta);
        }
        self.stretch_arrow(movement, arrow, value, base, endpoint_delta)
    }

    pub(super) fn stretch_arrow(
        &self,
        movement: &mut Movement,
        arrow: &Item,
        value: &Value,
        base: [f64; 2],
        endpoint_delta: [[f64; 2]; 2],
    ) -> Result<(), Error> {
        if arrow.bounds.angle != 0.0
            || value.get("elbowed").and_then(Value::as_bool) == Some(true)
            || value.get("fixedSegments").is_some_and(|v| !v.is_null())
        {
            // Rigid movement above is safe for every path. Stretching these
            // paths needs native routing; failure rolls back the whole gesture.
            return Err(invalid(
                "Connected rotated or elbowed arrows need source editing",
            ));
        }
        let old = points(value)?;
        let mut world: Vec<_> = old
            .iter()
            .map(|point| {
                [
                    arrow.bounds.x + point[0] + base[0],
                    arrow.bounds.y + point[1] + base[1],
                ]
            })
            .collect();
        let last = world.len() - 1;
        for (endpoint, index) in [0, last].into_iter().enumerate() {
            world[index] = [
                arrow.bounds.x + old[index][0] + endpoint_delta[endpoint][0],
                arrow.bounds.y + old[index][1] + endpoint_delta[endpoint][1],
            ];
        }
        let origin = world[0];
        let [x, y] = routing::midpoint(&world);
        let [ox, oy] = routing::midpoint(&old);
        let center_delta = [x - ox - arrow.bounds.x, y - oy - arrow.bounds.y];
        let local = world
            .into_iter()
            .map(|point| [point[0] - origin[0], point[1] - origin[1]])
            .collect();
        movement.paths.insert(
            arrow.id.clone(),
            MovedPath {
                origin,
                points: local,
            },
        );
        self.move_arrow_labels(movement, arrow, center_delta)
    }

    pub(super) fn move_arrow_labels(
        &self,
        movement: &mut Movement,
        arrow: &Item,
        delta: [f64; 2],
    ) -> Result<(), Error> {
        if delta == [0.0; 2] {
            return Ok(());
        }
        let original = elements(&self.document)?;
        for label in &self.items {
            if original[label.index]
                .get("containerId")
                .and_then(Value::as_str)
                == Some(&arrow.id)
            {
                if label.locked {
                    return Err(invalid("A connected label is locked"));
                }
                movement.offsets.insert(label.id.clone(), delta);
            }
        }
        Ok(())
    }

    pub(super) fn delete_items(
        &self,
        document: &mut Document,
        ids: &[String],
    ) -> Result<(), Error> {
        let selected = self.selection(ids)?;
        let original = elements(&self.document)?;
        let deleted: HashSet<_> = selected
            .iter()
            .filter_map(|i| original[*i].get("id").and_then(Value::as_str))
            .collect();
        for index in &selected {
            edit(document, *index, |shape| {
                shape.set_raw("isDeleted", json!(true));
                Ok(())
            })?;
        }
        for (index, value) in original.iter().enumerate() {
            if selected.contains(&index) || !value.is_object() {
                continue;
            }
            edit(document, index, |shape| {
                retain_links(shape, value, |id| !deleted.contains(id));
                Ok(())
            })?;
        }
        Ok(())
    }
}

/// A copy keeps links only within its selection. On deletion, surviving
/// records keep links only to objects outside the selection.
pub(super) fn retain_links(shape: &mut Element, value: &Value, keep: impl Fn(&str) -> bool) {
    for key in ["startBinding", "endBinding"] {
        if binding(value, key).is_some_and(|id| !keep(id)) {
            shape.set_raw(key, Value::Null);
        }
    }
    if let Some(bound) = value.get("boundElements").and_then(Value::as_array) {
        let kept: Vec<_> = bound
            .iter()
            .filter(|entry| entry.get("id").and_then(Value::as_str).is_none_or(&keep))
            .cloned()
            .collect();
        if kept.len() != bound.len() {
            shape.set_raw("boundElements", Value::Array(kept));
        }
    }
}

fn arrow_container<'a>(value: &Value, items: &'a [Item]) -> Option<&'a Item> {
    let id = value.get("containerId")?.as_str()?;
    items
        .iter()
        .find(|item| item.id == id && item.kind == Kind::Arrow)
}
impl MovedPath {
    pub(super) fn write(&self, shape: &mut Element) -> Result<(), Error> {
        set_position(shape, self.origin)?;
        set_path(shape, self.points.clone())
    }
}

pub(super) fn set_position(shape: &mut Element, position: [f64; 2]) -> Result<(), Error> {
    for (key, value) in [(element::X, position[0]), (element::Y, position[1])] {
        if !value.is_finite() || value.abs() > MAX_COORDINATE {
            return Err(invalid("Element exceeds the canvas coordinate limits"));
        }
        shape.set(key, Number::from_f64(value)?)?;
    }
    Ok(())
}

/// Patching an existing box must leave the spelling of unchanged coordinates
/// alone, including missing defaults and integer-valued positions.
pub(super) fn set_bounds(
    shape: &mut Element,
    bounds: Bounds,
    old: Option<Bounds>,
) -> Result<(), Error> {
    let fields = |b: Bounds| [b.x, b.y, b.width, b.height, b.angle];
    let prior = old.map(fields);
    let keys = [
        element::X,
        element::Y,
        element::WIDTH,
        element::HEIGHT,
        element::ANGLE,
    ];
    for (i, (key, value)) in keys.into_iter().zip(fields(bounds)).enumerate() {
        if prior.is_none_or(|v| v[i] != value) {
            shape.set(key, Number::from_f64(value)?)?;
        }
    }
    Ok(())
}
pub(super) fn binding<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key)?.get("elementId")?.as_str()
}
pub(super) fn points(value: &Value) -> Result<Vec<[f64; 2]>, Error> {
    let points = value
        .get("points")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("Arrow has no usable points"))?;
    if !(2..=16_384).contains(&points.len()) {
        return Err(invalid("Arrow path exceeds the canvas limits"));
    }
    points
        .iter()
        .map(|value| read_point(value).ok_or_else(|| invalid("Invalid arrow point")))
        .collect()
}
pub(super) fn set_path(shape: &mut Element, points: Vec<[f64; 2]>) -> Result<(), Error> {
    shape.set_path(path_values(points)?)
}
pub(super) fn path_values(points: Vec<[f64; 2]>) -> Result<Vec<[Number; 2]>, Error> {
    if !(2..=16_384).contains(&points.len())
        || points
            .iter()
            .flatten()
            .any(|v| !v.is_finite() || v.abs() > MAX_COORDINATE)
    {
        return Err(invalid("Stroke exceeds the canvas limits"));
    }
    points
        .into_iter()
        .map(|[x, y]| Ok([Number::from_f64(x)?, Number::from_f64(y)?]))
        .collect()
}

impl Arrangement {
    fn position(
        self,
        mut boxes: Vec<(&Item, f64, f64)>,
        vertical: bool,
    ) -> Result<Movement, Error> {
        let count = boxes.len();
        if count < 2 || (count < 3 && matches!(self, Arrangement::Space)) {
            return Err(invalid("Select two shapes to align or three to space"));
        }
        boxes.sort_by(|a, b| a.1.total_cmp(&b.1));
        let start = boxes[0].1;
        let end = boxes.iter().map(|(_, x, w)| x + w).fold(start, f64::max);
        let gap = (end - start - boxes.iter().map(|(_, _, w)| w).sum::<f64>()) / (count - 1) as f64;
        if gap < 0. && matches!(self, Arrangement::Space) {
            return Err(invalid(
                "Spread the selection further apart before spacing it",
            ));
        }
        let mut movement = Movement::default();
        let mut next = start;
        for (item, x, w) in boxes {
            let target = match self {
                Arrangement::Start => start,
                Arrangement::End => end - w,
                Arrangement::Center => (start + end - w) / 2.,
                Arrangement::Space => next,
            };
            next += w + gap;
            let mut offset = [0.; 2];
            offset[usize::from(vertical)] = target - x;
            movement.offsets.insert(item.id.clone(), offset);
        }
        Ok(movement)
    }
}
