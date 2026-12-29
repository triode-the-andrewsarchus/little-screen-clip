//! Project the two ends of the authored link. Arrowheads and label boxes
//! may be separate SVG groups. Use the longest open line for the handles.
use super::{links::Handles, *};
use clip_ui::vectors::svg::Trace;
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
        let paths = parts
            .iter()
            .filter(|p| p.target == target)
            .filter_map(|p| p.trace);
        let screen = |p: Pos2| self.camera.screen([p.x.into(), p.y.into()], viewport);
        let from = Target::Node(edge.from.clone());
        let start = picking::bounds(parts, &from).map(|r| screen(r.center()));
        let [a, b] = Trace::connection_handles(paths, screen, start)?;
        Some(Handles { edge, a, b })
    }
}
