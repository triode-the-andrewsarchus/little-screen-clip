//! Project the two ends of the authored link. Arrowheads and label boxes
//! may be separate SVG groups. Use the longest open line for the handles.
use super::{links::Handles, *};
use egui::Pos2;

impl MermaidEditor {
    pub(super) fn handles<'a>(
        &self,
        model: &'a Model,
        parts: &[Part<'_>],
        viewport: Rect,
    ) -> Option<Handles<'a>> {
        let target = self.selected.as_ref()?;
        let Target::Edge(id) = target else {
            return None;
        };
        if !model.editable.can_reconnect(id) || self.link.is_some() || self.placing {
            return None;
        }
        let edge = model.editable.edges.iter().find(|e| &e.id == id)?;
        let path = parts
            .iter()
            .filter(|p| p.target == target)
            .filter_map(|p| p.trace)
            .flat_map(|trace| &trace.strokes)
            .filter(|p| p.len() > 1)
            .max_by(|a, b| {
                let span = |p: &[Pos2]| p[0].distance_sq(p[p.len() - 1]);
                span(a).total_cmp(&span(b))
            })?;
        let map = |p: Pos2| self.camera.screen([p.x.into(), p.y.into()], viewport);
        let (mut a, mut b) = (map(path[0]), map(*path.last()?));
        if a.distance(b) < 26. {
            return None;
        }
        let inset = (a.distance(b) * 0.14).min(8.);
        a = toward(a, path.iter().copied().map(map), inset);
        b = toward(b, path.iter().rev().copied().map(map), inset);
        let from = Target::Node(edge.from.clone());
        if let Some(bounds) = picking::bounds(parts, &from) {
            let start = map(bounds.center());
            if start.distance_sq(a) > start.distance_sq(b) {
                std::mem::swap(&mut a, &mut b);
            }
        }
        Some(Handles { edge, a, b })
    }
}

/// Leave a small gap so a handle does not swallow the node or its arrowhead.
fn toward(end: Pos2, mut path: impl Iterator<Item = Pos2>, inset: f32) -> Pos2 {
    let point = path.find(|pt| pt.distance(end) >= inset).unwrap_or(end);
    end + (point - end).normalized() * inset
}
