//! Text edits keep authored anchors unless placement is explicitly changed.
//! Arrow labels use the middle route vertex or central segment.
use super::*;

impl TextStyle {
    pub fn centered(&mut self) {
        self.align = TextAlign::Center;
        self.vertical = VerticalAlign::Middle;
    }

    pub(in crate::diagram::drawing) fn anchor(&self) -> [f64; 2] {
        let x = match self.align {
            TextAlign::Center => 0.5,
            TextAlign::Right => 1.,
            _ => 0.,
        };
        let y = match self.vertical {
            VerticalAlign::Middle => 0.5,
            VerticalAlign::Bottom => 1.,
            _ => 0.,
        };
        [x, y]
    }

    pub(super) fn write(&self, shape: &mut Element, old: Option<&Self>) -> Result<(), Error> {
        if old.is_none_or(|v| v.size != self.size) {
            shape.set(element::FONT_SIZE, Number::from_f64(self.size)?)?;
        }
        if old.is_none_or(|v| v.family != self.family) {
            shape.set_raw("fontFamily", json!(self.family));
        }
        if old.is_none_or(|v| v.line_height != self.line_height) {
            shape.set(element::LINE_HEIGHT, Number::from_f64(self.line_height)?)?;
        }
        if old.is_none_or(|v| v.align != self.align) {
            shape.set(element::TEXT_ALIGN, self.align.clone())?;
        }
        if old.is_none_or(|v| v.vertical != self.vertical) {
            shape.set(element::VERTICAL_ALIGN, self.vertical.clone())?;
        }
        Ok(())
    }
}

impl Scene {
    pub(super) fn label_target(&self, container: &Item) -> Result<(), Error> {
        if container.kind == Kind::Arrow {
            self.route(&container.id)?;
        } else if !container.is_shape() {
            return Err(invalid("Choose a shape or an editable arrow for a label."));
        }
        Ok(())
    }

    pub(super) fn label_shape(&self, id: &str) -> Result<&Item, Error> {
        let item = self.editable_item(id)?;
        let owner = if item.kind == Kind::Text {
            self.text_container(item)?
        } else {
            Some(item)
        };
        owner
            .filter(|item| item.is_shape())
            .ok_or_else(|| invalid("Select a shape label."))
    }

    /// Compute the largest centered size no greater than the requested size.
    /// The caller must measure again at that size before committing.
    pub fn fit_label(&self, id: &str, size: [f64; 2], font: &mut TextStyle) -> Result<(), Error> {
        let container = self.label_shape(id)?;
        if !size.into_iter().all(|v| v > 0. && v.is_finite()) {
            return Err(invalid("Choose a shape and nonempty text to fit."));
        }
        let b = container.bounds;
        let radius = container.label_radius(b, center(b.center(), size), size);
        if radius > LABEL_FILL {
            font.size = (font.size * LABEL_FILL / radius * 10.).floor() / 10.;
            if font.size < 1. {
                return Err(invalid("Enlarge this shape before fitting its label."));
            }
        }
        font.centered();
        Ok(())
    }

    /// A new shape label uses its alignment inside the shape's actual outline.
    pub fn label_position(
        &self,
        id: &str,
        size: [f64; 2],
        font: &TextStyle,
    ) -> Result<[f64; 2], Error> {
        let item = self.editable_item(id)?;
        if item.kind == Kind::Arrow {
            return Ok(center(self.route(id)?.midpoint(), size));
        }
        self.label_target(item)?;
        let b = item.bounds;
        let [x, y] = font.anchor();
        let near_edge =
            |space: f64, factor: f64| space * 0.5 + (factor - 0.5) * (space - 12.).max(0.);
        let requested = [
            near_edge(b.width - size[0], x),
            near_edge(b.height - size[1], y),
        ];
        inside(item, b.child_origin(requested, size), size)
    }

    pub(super) fn replacement_position(
        &self,
        item: &Item,
        size: [f64; 2],
        old: &TextStyle,
        font: &TextStyle,
        recenter: bool,
    ) -> Result<[f64; 2], Error> {
        let b = item.bounds;
        let [fx, fy] = old.anchor();
        let origin = |bounds: Bounds| {
            bounds.child_origin([(b.width - size[0]) * fx, (b.height - size[1]) * fy], size)
        };
        let Some(container) = self.text_container(item)? else {
            return Ok(origin(b));
        };
        if container.kind == Kind::Arrow || recenter {
            return self.label_position(&container.id, size, font);
        }
        let parent = container.bounds;
        let pos = origin(Bounds {
            angle: parent.angle,
            ..b
        });
        if font.align != old.align || font.vertical != old.vertical {
            let mut offsets = parent.child_offset(pos, size);
            let aligned =
                parent.child_offset(self.label_position(&container.id, size, font)?, size);
            if font.align != old.align {
                offsets[0] = aligned[0];
            }
            if font.vertical != old.vertical {
                offsets[1] = aligned[1];
            }
            return inside(container, parent.child_origin(offsets, size), size);
        }
        container.check_label(container.bounds, pos, size)?;
        Ok(pos)
    }
}

pub(super) fn center(point: [f64; 2], size: [f64; 2]) -> [f64; 2] {
    [point[0] - size[0] / 2., point[1] - size[1] / 2.]
}

/// Move an edge alignment in towards the center on a diamond or ellipse.
/// Fail if the requested text does not fit even at the center.
fn inside(item: &Item, requested: [f64; 2], size: [f64; 2]) -> Result<[f64; 2], Error> {
    let bounds = item.bounds;
    let middle = center(bounds.center(), size);
    item.check_label(bounds, middle, size)?;
    if item.label_radius(bounds, requested, size) <= 1. {
        return Ok(requested);
    }
    let at = |t: f64| {
        [
            middle[0] + (requested[0] - middle[0]) * t,
            middle[1] + (requested[1] - middle[1]) * t,
        ]
    };
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..14 {
        let t = (lo + hi) * 0.5;
        if item.label_radius(bounds, at(t), size) > 1. {
            hi = t;
        } else {
            lo = t;
        }
    }
    Ok(at(lo * 0.94))
}
