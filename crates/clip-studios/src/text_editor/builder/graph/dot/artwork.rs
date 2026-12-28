//! Use the exact deployed Graphviz layout. Group numbers follow creation
//! order even when the SVG is painted in a different sequence. Custom IDs and a
//! stale worker frame must never turn into guessed edit targets.
use super::*;
use clip_ui::vectors::svg::{Geometry, Trace};
use egui::{Color32, CursorIcon, Key, Painter, Pos2, Response, emath::RectTransform};

struct Target<'a> {
    pick: Pick,
    bounds: Rect,
    path: Option<&'a Trace>,
}

impl Editor {
    pub(super) fn group(&self, name: &str) -> Option<Pick> {
        let key = name.strip_prefix("graph-0-")?;
        if let Some(value) = key.strip_prefix("clust") {
            let i: usize = value.parse().ok()?;
            let scope = self.scopes.get(i)?;
            return scope.heading.filter(|_| scope.cluster).map(Pick::from);
        }
        let number = |suffix: &str| suffix.parse::<usize>().ok()?.checked_sub(1);
        if let Some(value) = key.strip_prefix("node") {
            let i = number(value)?;
            return (i < self.places.len()).then_some(Pick::from(i));
        }
        let i = number(key.strip_prefix("edge")?)?;
        (i < self.segments.len()).then_some(Pick::Link(i))
    }

    fn targets<'a>(&self, geo: &'a Geometry) -> Vec<Target<'a>> {
        geo.groups
            .iter()
            .filter_map(|(name, &bounds)| {
                let pick = self.group(name)?;
                let path = geo.traces.get(name);
                Some(Target { pick, bounds, path })
            })
            .collect()
    }

    pub(super) fn artwork(
        &mut self,
        g: &mut Graph,
        ui: &mut Ui,
        view: &mut View,
        page: &drawing::plane::Page<'_>,
    ) -> Option<Gesture> {
        let (response, paint, frame) = drawing::plane::sheet_area(ui, view, page.frame)?;
        let rect = response.rect;
        view.update(ui, &response, frame.layout, 2.75);
        let image = view.image(frame.layout, rect);
        if let Some(message) = frame.paint(ui, rect, image, Default::default(), Color32::WHITE) {
            g.note = Some(message);
        }
        if !frame.fresh {
            self.drag = None;
            crate::diagram_preview::paint_updating_badge(
                &paint,
                ui,
                rect,
                true,
                "Updating graph…",
                "dot_updating",
                page.palette,
            );
            return None;
        }
        let Some(geo) = frame.geometry.as_deref() else {
            return self.fallback(g, view);
        };
        let targets = self.targets(geo);
        if !self.places.is_empty() && !targets.iter().any(|t| matches!(t.pick, Pick::Port(_))) {
            return self.fallback(g, view);
        }
        let map = RectTransform::from_to(Rect::from_min_size(Pos2::ZERO, geo.size), image);
        let sheet = Artwork {
            targets,
            map,
            paint,
            ink: clip_ui::ui_ext::trace_ink(
                Color32::WHITE,
                crate::hex_to_c32(&page.palette.harmonies.base),
            ),
            count: self.places.len(),
        };
        if std::mem::take(&mut g.board.reveal)
            && let Some(target) = sheet.target(g.board.selected)
        {
            view.reveal(target.bounds, rect);
        }
        if self.places.is_empty() {
            sheet.empty(rect, g);
        }
        let pointer = drawing::drag_position(ui, &response)
            .or_else(|| response.hover_pos())
            .filter(|p| rect.contains(*p));
        let hover = pointer.and_then(|p| sheet.hit(p));
        self.hover = hover;
        let event = self.gesture(g, ui, view, &sheet, &response, hover);
        sheet.feedback(ui, &g.board, self.drag, hover, pointer);
        event
    }

    fn fallback(&mut self, g: &mut Graph, view: &mut View) -> Option<Gesture> {
        self.cancel();
        self.custom_ids = true;
        g.note = Some("The native drawing has no reliable targets. Use Ports or Matrix.".into());
        view.schematic = true;
        view.reset();
        None
    }

    fn gesture(
        &mut self,
        g: &mut Graph,
        ui: &mut Ui,
        view: &mut View,
        paper: &Artwork<'_>,
        response: &Response,
        hover: Option<Pick>,
    ) -> Option<Gesture> {
        if let Some(key) = drawing::focus_key(ui, response, &[Key::Enter]) {
            if key == Key::Enter {
                self.rename_focus = true;
            } else {
                g.board.reveal = true;
                return Some(Gesture::Select(paper.neighbor(g.board.selected, key)));
            }
        }
        use egui::PointerButton::Primary;
        if let Some(at) = drawing::press(ui, response) {
            if response.drag_started_by(Primary) {
                self.drag = paper.regular(paper.hit(at));
                if let Some(port) = self.drag {
                    g.focus(Some(Pick::Port(port)));
                }
            } else if response.clicked() {
                return self.click(g, hover, response.double_clicked());
            }
        }
        if response.dragged_by(Primary) && self.drag.is_none() {
            view.pan(response.drag_delta());
        }
        if !response.drag_stopped_by(Primary) {
            return None;
        }
        let from = self.drag.take()?;
        let at = drawing::drag_position(ui, response).filter(|pt| response.rect.contains(*pt))?;
        g.board.cancel();
        if view.moving {
            return Some(Gesture::Move(from.node, Vec2::ZERO, paper.container(at)));
        }
        let to = paper.regular(hover)?;
        (from != to).then_some(Gesture::Join(from, to))
    }

    fn click(&mut self, g: &mut Graph, hover: Option<Pick>, double: bool) -> Option<Gesture> {
        if let (Some(from), Some(Pick::Port(to))) = (g.board.connect.take(), hover)
            && to.node < self.places.len()
            && from != to
        {
            return Some(Gesture::Join(from, to));
        }
        self.rename_focus = double && hover.is_some();
        self.name_focus = double && hover.is_none();
        Some(Gesture::Select(hover))
    }
}

struct Artwork<'a> {
    targets: Vec<Target<'a>>,
    map: RectTransform,
    paint: Painter,
    ink: Color32,
    count: usize,
}

impl Artwork<'_> {
    fn regular(&self, pick: Option<Pick>) -> Option<Port> {
        match pick {
            Some(Pick::Port(port)) if port.node < self.count => Some(port),
            _ => None,
        }
    }

    fn target(&self, pick: Option<Pick>) -> Option<&Target<'_>> {
        let item = match pick? {
            Pick::Port(p) => Pick::from(p.node),
            link => link,
        };
        self.targets.iter().find(|t| t.pick == item)
    }

    fn container(&self, at: Pos2) -> Option<usize> {
        let point = self.map.inverse() * at;
        self.targets
            .iter()
            .filter_map(|t| match t.pick {
                Pick::Port(p) if p.node >= self.count && t.bounds.contains(point) => {
                    Some((p.node, t.bounds.area()))
                }
                _ => None,
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(id, _)| id)
    }

    fn hit(&self, at: Pos2) -> Option<Pick> {
        let point = self.map.inverse() * at;
        let scale = self.map.scale().x;
        let mut closest = 7.;
        let mut best = None;
        for t in &self.targets {
            if !t.bounds.expand(7. / scale).contains(point) {
                continue;
            }
            if self.regular(Some(t.pick)).is_some() && t.bounds.expand(1.5 / scale).contains(point)
            {
                return Some(t.pick);
            }
            if let Some(path) = t.path {
                let d = path.distance(point) * scale;
                if d < closest {
                    closest = d;
                    best = Some(t.pick);
                }
            }
        }
        best.or_else(|| self.container(at).map(Pick::from))
    }

    fn neighbor(&self, from: Option<Pick>, key: Key) -> Option<Pick> {
        let d = match key {
            Key::ArrowUp => -Vec2::Y,
            Key::ArrowDown => Vec2::Y,
            Key::ArrowLeft => -Vec2::X,
            _ => Vec2::X,
        };
        let origin = self.target(from).map(|t| t.bounds.center());
        self.targets
            .iter()
            .filter(|t| self.regular(Some(t.pick)).is_some())
            .filter_map(|t| {
                let delta = t.bounds.center() - origin.unwrap_or(Pos2::ZERO);
                let forward = d.dot(delta);
                if origin.is_some() && forward <= 0. {
                    return None;
                }
                let cost = delta.length() + 2. * d.rot90().dot(delta).abs();
                Some((t.pick, cost))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(pick, _)| pick)
            .or(from)
    }

    fn empty(&self, rect: Rect, g: &Graph) {
        let text = if let Some(i) = g.selected_node {
            format!(
                "Enter a name and choose Add inside\nto place the first node in {}",
                short(&g.nodes[i].name, 24)
            )
        } else if g.nodes.is_empty() {
            "Add a node to start the graph".into()
        } else {
            "Select a cluster in the outline and add a node".into()
        };
        self.paint.text(
            rect.center(),
            Align2::CENTER_CENTER,
            text,
            FontId::proportional(16.),
            Color32::DARK_GRAY,
        );
    }

    fn mark(&self, target: &Target<'_>, active: bool) {
        let stroke = Stroke::new(if active { 2.2 } else { 1.4 }, self.ink);
        if let Some(path) = target.path {
            path.highlight(&self.paint, stroke, |p| self.map * p);
        } else {
            let fill = self.ink.gamma_multiply(if active { 0.085 } else { 0.035 });
            let bounds = self.map.transform_rect(target.bounds);
            self.paint
                .rect(bounds.expand(3.), 5., fill, stroke, StrokeKind::Outside);
        }
    }

    fn feedback(
        &self,
        ui: &Ui,
        board: &Board,
        drag: Option<Port>,
        hover: Option<Pick>,
        pointer: Option<Pos2>,
    ) {
        if let Some(target) = self.target(board.selected) {
            self.mark(target, true);
        }
        let Some(pt) = pointer else { return };
        let drop = if board.moving && drag.is_some() {
            self.container(pt).map(Pick::from)
        } else {
            hover
        };
        if let Some(target) = self.target(drop)
            && drop != board.selected
        {
            self.mark(target, false);
        }
        let mut cursor = if hover.is_some() {
            CursorIcon::PointingHand
        } else {
            CursorIcon::Grab
        };
        if let Some(p) = drag.or(board.connect)
            && let Some(start) = self.target(Some(Pick::Port(p)))
        {
            cursor = CursorIcon::Crosshair;
            let origin = self.map * start.bounds.center();
            if origin.distance(pt) > 1. {
                drag_arrow(&self.paint, origin, pt, Stroke::new(1.9, self.ink));
            }
        }
        ui.ctx().set_cursor_icon(cursor);
    }
}
