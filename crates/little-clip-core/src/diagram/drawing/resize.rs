//! Single-element resize plans share the existing bound-path update mechanism.
use super::edits::{binding, path_values, points, set_bounds};
use super::*;

#[derive(Clone, Debug)]
pub struct ResizePlan {
    pub bounds: Bounds,
    pub movement: Movement,
    /// A bound label turns about its own center after its anchor follows
    /// the container. Keep the rotation and position in one document edit.
    pub label: Option<(String, Bounds)>,
    pub font_size: Option<f64>,
}

impl ResizePlan {
    /// Update only geometry that belongs to the selected element. Bound
    /// elements have their own versioned records in the same transaction.
    fn write(&self, shape: &mut Element, item: &Item, value: &Value) -> Result<(), Error> {
        set_bounds(shape, self.bounds, Some(item.bounds))?;
        if let Some(points) = resized_path(item, value, self.bounds)? {
            shape.set(element::POINTS, path_values(points)?)?;
        }
        if let Some(size) = self.font_size {
            shape.set(element::FONT_SIZE, Number::from_f64(size)?)?;
        }
        Ok(())
    }
}

impl Scene {
    /// Plans one resize without mutation; unsupported compositions fail atomically.
    pub fn resize(&self, id: &str, bounds: Bounds) -> Result<ResizePlan, Error> {
        let item = self.editable_item(id)?;
        let value = &elements(&self.document)?[item.index];
        validate_target(item, value, bounds)?;
        let scale = [
            bounds.width / item.bounds.width,
            bounds.height / item.bounds.height,
        ];
        let font_size = if item.kind == Kind::Text {
            self.text_info(id)?;
            if value.get("containerId").is_some_and(|v| !v.is_null())
                || (scale[0] - scale[1]).abs() > 1e-6
            {
                return Err(invalid(
                    "Resize unbound text proportionally; resize its container for a bound label",
                ));
            }
            let size = text::text_style(value)?.size * scale[0];
            if !(1.0..=512.0).contains(&size) {
                return Err(invalid("Resized text font exceeds native editing limits"));
            }
            (scale[0] != 1.).then_some(size)
        } else {
            None
        };
        if PATH_KINDS.contains(&item.kind) {
            validate_linear(item, value)?;
        }
        let mut movement = Movement::default();
        let label = self.resize_label(item, bounds)?;
        self.resize_connections(item, bounds, &mut movement)?;
        Ok(ResizePlan {
            bounds,
            movement,
            label,
            font_size,
        })
    }

    pub(super) fn resize_items(
        &self,
        document: &mut Document,
        id: &str,
        bounds: Bounds,
    ) -> Result<(), Error> {
        let plan = self.resize(id, bounds)?;
        let item = self.editable_item(id)?;
        if item.bounds == bounds {
            return Ok(());
        }
        let values = elements(&self.document)?;
        edit(document, item.index, |shape| {
            plan.write(shape, item, &values[item.index])
        })?;
        if let Some((id, next)) = plan.label {
            let label = self.editable_item(&id)?;
            edit(document, label.index, |shape| {
                set_bounds(shape, next, Some(label.bounds))
            })?;
        }
        self.apply_movement(document, &plan.movement)
    }

    fn resize_label(&self, item: &Item, bounds: Bounds) -> Result<Option<(String, Bounds)>, Error> {
        if !item.is_shape() {
            return Ok(None);
        }
        let Some(info) = self.text_info(&item.id)? else {
            return Ok(None);
        };
        let label = self.editable_item(&info.id)?.bounds;
        let size = [label.width, label.height];
        let old = item.bounds;
        let [x, y] = old.child_offset([label.x, label.y], size);
        let [fx, fy] = info.font.anchor();
        let position = bounds.child_origin(
            [
                x + (bounds.width - old.width) * fx,
                y + (bounds.height - old.height) * fy,
            ],
            size,
        );
        item.check_label(bounds, position, size)?;
        let next = Bounds {
            x: position[0],
            y: position[1],
            angle: bounds.angle,
            ..label
        };
        if !next.valid() {
            return Err(invalid(
                "The label would leave the canvas coordinate limits.",
            ));
        }
        Ok((next != label).then_some((info.id, next)))
    }

    fn resize_connections(
        &self,
        item: &Item,
        bounds: Bounds,
        movement: &mut Movement,
    ) -> Result<(), Error> {
        let values = elements(&self.document)?;
        for arrow in self.items.iter().filter(|item| item.kind == Kind::Arrow) {
            let value = &values[arrow.index];
            let keys = ["startBinding", "endBinding"];
            let attached = keys.map(|key| binding(value, key) == Some(item.id.as_str()));
            if !attached.into_iter().any(|bound| bound) {
                continue;
            }
            if !item.is_shape() || arrow.locked || arrow.bounds.angle != 0.0 {
                return Err(invalid(
                    "Choose a shape with unlocked, unrotated connections.",
                ));
            }
            let reciprocal = values[item.index]
                .get("boundElements")
                .and_then(Value::as_array)
                .is_some_and(|entries| {
                    entries.iter().any(|entry| {
                        entry.get("id").and_then(Value::as_str) == Some(&arrow.id)
                            && entry.get("type").and_then(Value::as_str) == Some("arrow")
                    })
                });
            if !reciprocal {
                return Err(invalid(
                    "Arrow/container bindings must agree before resizing",
                ));
            }
            let path = points(value)?;
            let at = |i: usize| [arrow.bounds.x + path[i][0], arrow.bounds.y + path[i][1]];
            let last = path.len() - 1;
            let mut delta = [[0.0; 2]; 2];
            for (end, (index, adjacent)) in [(0, 1), (last, last - 1)].into_iter().enumerate() {
                if !attached[end] {
                    continue;
                }
                let point = at(index);
                let target = item.resized_anchor(bounds, point, at(adjacent), &value[keys[end]])?;
                delta[end] = [target[0] - point[0], target[1] - point[1]];
            }
            self.stretch_arrow(movement, arrow, value, [0.0; 2], delta)?;
        }
        Ok(())
    }
}

fn resized_path(
    item: &Item,
    value: &Value,
    bounds: Bounds,
) -> Result<Option<Vec<[f64; 2]>>, Error> {
    if !PATH_KINDS.contains(&item.kind) {
        return Ok(None);
    }
    Ok(Some(
        points(value)?
            .into_iter()
            .map(|[x, y]| {
                [
                    x * bounds.width / item.bounds.width,
                    y * bounds.height / item.bounds.height,
                ]
            })
            .collect(),
    ))
}

fn validate_target(item: &Item, value: &Value, bounds: Bounds) -> Result<(), Error> {
    if !bounds.valid()
        || bounds.width < 1.0
        || bounds.height < 1.0
        || item.bounds.width < 1.0
        || item.bounds.height < 1.0
    {
        return Err(invalid(
            "Resize requires finite, positive bounds. Degenerate paths need source editing.",
        ));
    }
    if (bounds.angle != 0. || item.bounds.angle != 0.) && !item.can_rotate() {
        return Err(invalid(
            "Rotate a single shape, image or standalone text outside groups and frames.",
        ));
    }
    if value
        .get("groupIds")
        .is_some_and(|groups| !groups.is_array())
    {
        return Err(invalid("Malformed group membership needs source editing"));
    }
    if !matches!(
        item.kind,
        Kind::Rectangle
            | Kind::Ellipse
            | Kind::Diamond
            | Kind::Image
            | Kind::Line
            | Kind::Arrow
            | Kind::Freedraw
            | Kind::Text
    ) || groups(value).next().is_some()
    {
        return Err(invalid(
            "Groups, frames and unsupported element kinds need source editing for resize",
        ));
    }
    Ok(())
}
fn validate_linear(item: &Item, value: &Value) -> Result<(), Error> {
    if ["startBinding", "endBinding", "fixedSegments"]
        .iter()
        .any(|key| value.get(key).is_some_and(|v| !v.is_null()))
        || value.get("elbowed").and_then(Value::as_bool) == Some(true)
    {
        return Err(invalid(
            "Bound, fixed-segment or elbowed path resize needs source editing",
        ));
    }
    let points = points(value)?;
    if points
        .iter()
        .any(|p| p[0] < 0.0 || p[1] < 0.0 || p[0] > item.bounds.width || p[1] > item.bounds.height)
    {
        return Err(invalid(
            "Paths outside their declared box need source editing for resize",
        ));
    }
    Ok(())
}
fn rectangle_attachment(old: Bounds, new: Bounds, point: [f64; 2]) -> [f64; 2] {
    let local = old.to_local(point);
    let clamped = [
        local[0].clamp(0.0, old.width),
        local[1].clamp(0.0, old.height),
    ];
    new.to_world([
        clamped[0] / old.width * new.width + local[0] - clamped[0],
        clamped[1] / old.height * new.height + local[1] - clamped[1],
    ])
}

impl Item {
    fn resized_anchor(
        &self,
        bounds: Bounds,
        point: [f64; 2],
        adjacent: [f64; 2],
        binding: &Value,
    ) -> Result<[f64; 2], Error> {
        if binding.get("mode").is_some()
            || binding
                .get("fixedPoint")
                .is_some_and(|point| !point.is_null())
        {
            return Err(invalid(
                "Fixed-point/snapshot bindings need source editing during resize",
            ));
        }
        let old = self.bounds;
        let gap = binding.get("gap").and_then(Value::as_f64).unwrap_or(0.);
        // A centered binding stays on the side facing the adjacent bend.
        // Rotating its old contact instead can run the arrow through the box.
        let centered = binding.get("focus").and_then(Value::as_f64) == Some(0.);
        let target = if (old.angle != 0. || bounds.angle != 0.) && centered {
            self.anchor(bounds, adjacent, gap)
        } else if old.width == bounds.width && old.height == bounds.height {
            // Retain the authored offset of off-center attachments.
            bounds.to_world(old.to_local(point))
        } else if self.kind == Kind::Rectangle {
            rectangle_attachment(old, bounds, point)
        } else {
            let [x, y] = old.to_local(point);
            let toward =
                bounds.to_world([x * bounds.width / old.width, y * bounds.height / old.height]);
            self.anchor(bounds, toward, gap)
        };

        Ok(target)
    }
}
