//! The drawing, hit targets and resize tools use the same normalized outline.
use super::*;

impl Bounds {
    pub fn center(self) -> [f64; 2] {
        [self.x + self.width / 2., self.y + self.height / 2.]
    }

    /// Excalidraw stores a label's box before rotation about its own center.
    /// Its center, including any off-center alignment, turns with the parent.
    pub(super) fn child_offset(self, pos: [f64; 2], size: [f64; 2]) -> [f64; 2] {
        let half = size.map(|v| v / 2.);
        let [x, y] = self.to_local([pos[0] + half[0], pos[1] + half[1]]);
        [x - half[0], y - half[1]]
    }
    pub(super) fn child_origin(self, offset: [f64; 2], size: [f64; 2]) -> [f64; 2] {
        let half = size.map(|v| v / 2.);
        let [x, y] = self.to_world([offset[0] + half[0], offset[1] + half[1]]);
        [x - half[0], y - half[1]]
    }
}

impl Item {
    /// Kinds with an editable outline in the element's own coordinate space.
    pub fn is_shape(&self) -> bool {
        matches!(self.kind, Kind::Rectangle | Kind::Diamond | Kind::Ellipse)
            && self.bounds.width > 0.
            && self.bounds.height > 0.
    }

    /// Paths have their own rotation center and point data. Only independent
    /// boxes and shapes can be turned with a single transform.
    pub fn can_rotate(&self) -> bool {
        !self.locked
            && !self.in_frame
            && self.group.is_none()
            && self.container.is_none()
            && (self.is_shape() || matches!(self.kind, Kind::Text | Kind::Image))
    }

    pub fn is_connector(&self) -> bool {
        matches!(self.kind, Kind::Arrow | Kind::Line)
    }

    fn radius(&self, radii: [f64; 2], delta: [f64; 2]) -> f64 {
        let x = delta[0].abs() / radii[0];
        let y = delta[1].abs() / radii[1];
        match self.kind {
            Kind::Diamond => x + y,
            Kind::Ellipse => x.hypot(y),
            _ => x.max(y),
        }
    }

    pub fn contains(&self, point: [f64; 2], tolerance: f64) -> bool {
        let b = self.bounds;
        let local = b.to_local(point);
        let half = [b.width / 2., b.height / 2.];
        let delta = [local[0] - half[0], local[1] - half[1]];
        self.radius(half.map(|n| (n + tolerance).max(1e-9)), delta) <= 1.
    }

    /// A centered connection exits the actual outline along the ray to
    /// the next vertex. Leave a small gap for the stroke and arrowhead.
    pub(super) fn anchor(&self, bounds: Bounds, toward: [f64; 2], gap: f64) -> [f64; 2] {
        let [cx, cy] = [bounds.width / 2., bounds.height / 2.];
        let [x, y] = bounds.to_local(toward);
        let delta = [x - cx, y - cy];
        let length = delta[0].hypot(delta[1]);
        if length < 1e-9 {
            return bounds.to_world([bounds.width + gap, cy]);
        }
        let r = self.radius([bounds.width / 2., bounds.height / 2.], delta);
        let k = 1. / r + gap / length;
        bounds.to_world([cx + delta[0] * k, cy + delta[1] * k])
    }

    pub(super) fn check_label(
        &self,
        bounds: Bounds,
        position: [f64; 2],
        size: [f64; 2],
    ) -> Result<(), Error> {
        if self.label_radius(bounds, position, size) > 1. + 1e-9 {
            return Err(invalid(
                "The label does not fit its container. Use Fit, enlarge the shape or shorten the label.",
            ));
        }
        Ok(())
    }
    pub(super) fn label_radius(&self, bounds: Bounds, position: [f64; 2], size: [f64; 2]) -> f64 {
        let position = bounds.child_offset(position, size);
        let [cx, cy] = [bounds.width / 2., bounds.height / 2.];
        let corner = [
            (position[0] + size[0] / 2. - cx).abs() + size[0] / 2.,
            (position[1] + size[1] / 2. - cy).abs() + size[1] / 2.,
        ];
        self.radius([bounds.width / 2., bounds.height / 2.], corner)
    }
}
