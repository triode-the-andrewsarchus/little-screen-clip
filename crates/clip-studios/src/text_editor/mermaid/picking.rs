//! Project the current native SVG into a selectable node and link map.
//! Use painted paths for links, never an entire diagonal bounding box.
use super::*;
use clip_ui::vectors::svg::{Geometry, Trace};
use egui::{Painter, Pos2};

pub(super) struct Part<'a> {
    pub(super) target: &'a Target,
    bounds: Rect,
    label: bool,
    pub(super) trace: Option<&'a Trace>,
}

impl<'a> Part<'a> {
    pub(super) fn read(model: &'a Model, geometry: &'a Geometry) -> Vec<Self> {
        geometry
            .groups
            .iter()
            .filter_map(|(id, &bounds)| {
                let base = id.strip_prefix("graph-0-")?.rsplit_once("-part-")?.0;
                let target = model.selections.get(base)?;
                let label = base.starts_with("clip-mermaid-edge-label-");
                let trace = if label { None } else { geometry.traces.get(id) };
                Some(Self {
                    target,
                    bounds,
                    label,
                    trace,
                })
            })
            .collect()
    }

    fn rank(&self, point: Pos2, tolerance: f32) -> Option<(u8, f32)> {
        if !self.bounds.expand(tolerance).contains(point) {
            return None;
        }
        if self.label || matches!(self.target, Target::Node(_)) {
            let inside = self.bounds.contains(point)
                && self
                    .trace
                    .and_then(|shape| shape.encloses(self.bounds, point))
                    .unwrap_or(true);
            return inside.then_some((u8::from(self.label), self.bounds.area()));
        }
        let distance = match self.trace {
            Some(line) => line.distance(point),
            None if self.bounds.width().min(self.bounds.height()) <= 2. * tolerance => {
                self.bounds.distance_sq_to_pos(point).sqrt()
            }
            None => return None,
        };
        (distance <= tolerance).then_some((2, distance))
    }

    fn mark(
        &self,
        paint: &Painter,
        camera: &Camera,
        rect: Rect,
        stroke: Stroke,
        caption: Option<Rect>,
    ) {
        if let Some(line) = self.trace
            && !line.strokes.is_empty()
        {
            let project = |p: Pos2| camera.screen([p.x.into(), p.y.into()], rect);
            if let Some(avoid) = caption {
                // The label already exists in the native artwork. Leave it
                // untouched, even when the underlying curve goes through it.
                let (above, rest) = rect.split_top_bottom_at_y(avoid.top());
                let (middle, below) = rest.split_top_bottom_at_y(avoid.bottom());
                let (left, rest) = middle.split_left_right_at_x(avoid.left());
                let right = rest.split_left_right_at_x(avoid.right()).1;
                for clip in [above, below, left, right] {
                    if clip.is_positive() {
                        line.highlight(&paint.with_clip_rect(clip), stroke, project);
                    }
                }
            } else {
                line.highlight(paint, stroke, project);
            }
            return;
        }
        let screen = camera.screen_rect(self.bounds, rect);
        if self.label
            || matches!(self.target, Target::Node(_))
            || screen.width().min(screen.height()) < 13.
        {
            let stroke = if self.label {
                Stroke::new(1.4, stroke.color)
            } else {
                stroke
            };
            paint.rect_stroke(screen.expand(2.5), 3., stroke, egui::StrokeKind::Outside);
        }
    }
}

pub(super) fn hit(hits: &[Part<'_>], point: Pos2, tolerance: f32) -> Option<Target> {
    hits.iter()
        .filter_map(|item| item.rank(point, tolerance).map(|rank| (rank, item.target)))
        .min_by(|((left, ld), _), ((right, rd), _)| left.cmp(right).then_with(|| ld.total_cmp(rd)))
        .map(|(_, target)| target.clone())
}

pub(super) fn bounds(hits: &[Part<'_>], target: &Target) -> Option<Rect> {
    hits.iter()
        .filter(|part| part.target == target)
        .map(|item| item.bounds)
        .reduce(Rect::union)
}

impl MermaidEditor {
    pub(super) fn highlight(
        &self,
        paint: &Painter,
        viewport: Rect,
        color: Color32,
        hover: Option<&Target>,
        parts: &[Part<'_>],
    ) {
        let selected = self.selected.as_ref();
        let targets = [selected, hover.filter(|p| Some(*p) != selected)];
        for target in targets.into_iter().flatten() {
            let matching = parts.iter().filter(|p| p.target == target);
            let caption = matching
                .clone()
                .find(|p| p.label)
                .map(|p| self.camera.screen_rect(p.bounds, viewport).expand(2.5));
            let stroke = Stroke::new(if Some(target) == selected { 2.6 } else { 1.6 }, color);
            for part in matching {
                part.mark(paint, &self.camera, viewport, stroke, caption);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    #[test]
    fn a_decision_node_leaves_the_corners_of_its_bounding_box_free() {
        let mut trace = Trace::default();
        trace.strokes.push(vec![
            pos2(5., 0.),
            pos2(10., 5.),
            pos2(5., 10.),
            pos2(0., 5.),
            pos2(5., 0.),
        ]);
        let target = Target::Node("choice".into());
        let parts = [Part {
            target: &target,
            bounds: Rect::from_min_max(Pos2::ZERO, pos2(10., 10.)),
            label: false,
            trace: Some(&trace),
        }];
        assert_eq!(hit(&parts, pos2(1., 1.), 2.), None);
        assert_eq!(hit(&parts, pos2(5., 2.), 2.), Some(target.clone()));
        assert_eq!(hit(&parts, pos2(8., 7.), 2.), Some(target));
    }

    #[test]
    fn rendered_curves_are_selectable_only_near_their_strokes() {
        let mut line = Trace::default();
        line.strokes.push(vec![
            pos2(0., 0.),
            pos2(38., 15.),
            pos2(50., 50.),
            pos2(100., 100.),
        ]);
        let node = Target::Node("A".into());
        let edge = Target::Edge("e".into());
        let mut parts = vec![
            Part {
                target: &edge,
                bounds: Rect::from_min_max(pos2(0., 0.), pos2(100., 100.)),
                label: false,
                trace: Some(&line),
            },
            Part {
                target: &node,
                bounds: Rect::from_min_max(pos2(40., 40.), pos2(60., 60.)),
                label: false,
                trace: None,
            },
        ];
        assert_eq!(hit(&parts, pos2(50., 50.), 4.), Some(node.clone()));
        assert_eq!(hit(&parts, pos2(20., 80.), 4.), None);
        assert_eq!(hit(&parts, pos2(36., 16.), 4.), Some(edge.clone()));
        parts[0].trace = None;
        assert_eq!(hit(&parts, pos2(36., 16.), 4.), None);
        parts[0].bounds = Rect::from_min_max(pos2(15., 75.), pos2(25., 85.));
        parts[0].label = true;
        assert_eq!(hit(&parts, pos2(20., 80.), 4.), Some(edge.clone()));
    }
}
