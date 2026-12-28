//! Shared native graph interaction. The reader supplies only a mapping from
//! this revision's checked artwork IDs to its own nodes, fields and links.
//! Ports and Matrix use the same selection, tools and source-edit operations.
use super::*;
use canvas::{HandleGesture, Handles, View};
use clip_ui::buttons::toggle;
use clip_ui::vectors::svg::{Geometry, Trace};
use egui::{Color32, CursorIcon, Key, Painter, Pos2, Response, emath::RectTransform};

/// Fail closed when several source objects would address one SVG group.
#[derive(Default)]
pub(super) struct Names(std::collections::HashMap<String, Option<Pick>>);

impl Names {
    pub fn put(&mut self, name: String, target: Pick) {
        self.0
            .entry(name)
            .and_modify(|v| *v = None)
            .or_insert(Some(target));
    }

    pub fn pick(&self, name: &str) -> Option<Pick> {
        self.0.get(name).copied().flatten()
    }
}

#[derive(Default)]
pub(super) struct Input {
    pub hover: Option<Pick>,
    pub name_focus: bool,
    pub rename_focus: bool,
    pub remove: bool,
    pub changed: Option<(usize, usize, Port)>,
    pub handle: Option<usize>,
    pub drop_at: Option<Pos2>,
    drag: Option<Port>,
    unavailable: bool,
}
impl Input {
    pub fn cancel(&mut self) {
        *self = Self {
            unavailable: self.unavailable,
            ..Default::default()
        };
    }
}

struct Target<'a> {
    pick: Pick,
    bounds: Rect,
    path: Option<&'a Trace>,
    caption: Option<Rect>,
    container: bool,
}

impl Graph {
    pub(in crate::text_editor::builder) fn owns_escape(&self) -> bool {
        self.board.connect.is_some() || self.native.changed.is_some()
    }

    pub(super) fn native_modes(
        &mut self,
        ui: &mut Ui,
        view: &mut View,
        page: &drawing::plane::Page<'_>,
        custom_ids: bool,
        groups: bool,
    ) -> Option<String> {
        let reveal = view.manual;
        self.pending_focus(view, reveal);
        let enabled = !custom_ids && !self.native.unavailable;
        if !enabled && !view.matrix {
            view.schematic = true;
        }
        ui.add_space(5.);
        let layout = match self.format {
            Format::Actdiag => "Lanes",
            Format::Blockdiag => "Structure",
            _ => "Ports",
        };
        let old = (view.schematic, view.matrix);
        let mut mode = old;
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 5.;
            ui.add_enabled_ui(enabled, |ui| {
                ui.selectable_value(&mut mode, (false, false), "Artwork")
                    .on_hover_text("Edit directly on the native layout")
                    .on_disabled_hover_text(format!(
                        "Use {layout} or Matrix when artwork targets are ambiguous."
                    ));
            });
            ui.selectable_value(&mut mode, (true, false), layout)
                .on_hover_text("Inspect source structure and work with empty groups");
            ui.selectable_value(&mut mode, (false, true), "Matrix")
                .on_hover_text("Inspect and create links cell by cell");
            if !mode.1 {
                edit = self.flow_controls(ui, page.source, view);
                ui.separator();
                if groups {
                    toggle(ui, &mut view.moving, "Assign")
                        .on_hover_text("Drag a node into another group or lane");
                } else {
                    view.moving = false;
                }
                view.controls(ui, page.palette);
                if !mode.0
                    && let Some(regions) = &mut self.regions
                    && let Some(next) = regions.layout_menu(ui, page.palette, page.source)
                {
                    view.reset();
                    edit = Some(next);
                }
            }
        });
        if old != mode {
            (view.schematic, view.matrix) = mode;
            view.reset();
            self.board.cancel();
            self.native.cancel();
        }
        self.board.moving = !view.matrix && view.moving;
        edit
    }

    fn targets<'a>(
        &self,
        geo: &'a Geometry,
        count: usize,
        group: impl Fn(&Graph, &str) -> Option<Pick>,
    ) -> Vec<Target<'a>> {
        geo.groups
            .iter()
            .filter_map(|(name, &bounds)| {
                let pick = group(self, name)?;
                let path = geo.traces.get(name);
                let container = match pick {
                    Pick::Port(Port { node, row: None }) => {
                        node >= count || self.d2.groups.get(node) == Some(&true)
                    }
                    _ => false,
                };
                let mut target = Target {
                    pick,
                    bounds,
                    path,
                    caption: None,
                    container,
                };
                if self.regions.is_some() {
                    target.include_labels(geo, name);
                }
                Some(target)
            })
            .collect()
    }

    pub(super) fn native_event(
        &mut self,
        ui: &mut Ui,
        view: &mut View,
        page: &drawing::plane::Page<'_>,
        count: usize,
        group: impl Fn(&Graph, &str) -> Option<Pick>,
    ) -> Option<Gesture> {
        ui.add_space(4.);
        if view.matrix || view.schematic {
            return self
                .board
                .graph(ui, view, drawing::height(ui, view), page.palette);
        }
        let (response, paint, frame) = drawing::plane::sheet_area(ui, view, page.frame)?;
        let rect = response.rect;
        // Fit the content, retaining the full unmodified native page for
        // painting and hit testing. Custom page margins are honored.
        let mut fit = frame.layout;
        for axis in 0..2 {
            let inset = self.d2.fit_inset.min(0.4 * fit.size[axis]);
            fit.origin[axis] += inset;
            fit.size[axis] -= 2. * inset;
        }
        view.update(ui, &response, fit, 2.75);
        let image = view.image(frame.layout, rect);
        if let Some(message) = frame.paint(ui, rect, image, Default::default(), Color32::WHITE) {
            self.note = Some(message);
        }
        if !frame.fresh {
            self.native.cancel();
            self.board.cancel();
            crate::diagram_preview::paint_updating_badge(
                &paint,
                ui,
                rect,
                true,
                "Updating graph…",
                "graph_updating",
                page.palette,
            );
            return None;
        }
        let Some(geo) = frame.geometry.as_deref() else {
            return self.fallback(view);
        };
        let targets = self.targets(geo, count, group);
        if count > 0 && !targets.iter().any(|t| matches!(t.pick, Pick::Port(_))) {
            return self.fallback(view);
        }
        let map = RectTransform::from_to(Rect::from_min_size(Pos2::ZERO, geo.size), image);
        let sheet = Artwork {
            masked_labels: self.format == Format::D2,
            targets,
            map,
            paint,
            ink: clip_ui::ui_ext::trace_ink(
                Color32::WHITE,
                crate::hex_to_c32(&page.palette.harmonies.base),
            ),
            count,
        };
        if std::mem::take(&mut self.board.reveal)
            && let Some(target) = sheet.target(self.board.selected)
        {
            self.board.reveal_target(view, target.bounds, rect);
        }
        if count == 0 {
            sheet.empty(rect, self);
        }
        let pointer = drawing::drag_position(ui, &response)
            .or_else(|| response.hover_pos())
            .filter(|p| rect.contains(*p));
        let hover = pointer.and_then(|p| sheet.hit(p));
        self.native.hover = hover;
        let handles = self.handles(&sheet);
        let event = if self.retarget(ui, &response, &sheet, handles, hover) {
            None
        } else {
            self.gesture(ui, view, &sheet, &response, hover)
        };
        sheet.feedback(ui, self, page.palette, pointer);
        if let Some(handles) = handles {
            handles.paint(
                &sheet.paint,
                sheet.ink,
                Color32::WHITE,
                pointer,
                self.native.handle,
            );
        }
        event
    }

    fn handles(&self, sheet: &Artwork<'_>) -> Option<Handles> {
        if self.board.moving || self.board.connect.is_some() {
            return None;
        }
        let Pick::Link(edge) = self.board.selected? else {
            return None;
        };
        let path = sheet.target(self.board.selected)?.path?;
        if self.regions.is_some() {
            return self.block_handles(sheet, edge, path);
        }
        if self.format == Format::Graphviz {
            return self.dot_handles(sheet, edge, path);
        }
        if self.format != Format::D2 {
            return None;
        }
        // Native D2 emits the authored order even for a reverse arrow.
        // Multi-stroke sketch paths can be disjoint. Offer the inspector there.
        let [line] = path.strokes.as_slice() else {
            return None;
        };
        let ends = [sheet.map * *line.first()?, sheet.map * *line.last()?];
        (ends[0].distance(ends[1]) > 20.).then(|| Handles {
            edge,
            ends,
            enabled: self.editable_ends(edge),
        })
    }

    fn dot_handles(&self, sheet: &Artwork<'_>, edge: usize, trace: &Trace) -> Option<Handles> {
        let enabled = self.board.editable_ends;
        if !enabled.contains(&true) {
            return None;
        }
        let link = &self.links[edge];
        // Graphviz may route a backward link in either stroke order.
        // A self-loop has no distinct centers, so keep SVG order.
        let start = sheet.target(Some(Pick::from(link.from)))?;
        let first = (link.from != link.to).then(|| sheet.map * start.bounds.center());
        let ends = Trace::connection_handles([trace], |p| sheet.map * p, first)?;
        Some(Handles {
            edge,
            ends,
            enabled,
        })
    }

    fn block_handles(&self, sheet: &Artwork<'_>, edge: usize, trace: &Trace) -> Option<Handles> {
        let link = &self.links[edge];
        link.line.as_ref()?;
        let (left, right) = link.arrow.endpoints(link.from, link.to);
        // The BlockDiag crossing filter splits routes into several pieces
        // and can reverse individual segments. Pick the stroke point closest
        // to each authored endpoint instead of trusting SVG command order.
        let endpoint = |node: usize| {
            let center = sheet.target(Some(Pick::from(node)))?.bounds.center();
            trace
                .strokes
                .iter()
                .flatten()
                .min_by(|a, b| a.distance_sq(center).total_cmp(&b.distance_sq(center)))
                .map(|p| sheet.map * *p)
        };
        let ends = [endpoint(left)?, endpoint(right)?];
        (ends[0].distance(ends[1]) > 20.).then_some(Handles {
            edge,
            ends,
            enabled: [true; 2],
        })
    }

    fn retarget(
        &mut self,
        ui: &Ui,
        response: &Response,
        sheet: &Artwork<'_>,
        handles: Option<Handles>,
        hover: Option<Pick>,
    ) -> bool {
        let Some(handles) = handles else {
            self.native.handle = None;
            return false;
        };
        match handles.interact(ui, response, &mut self.native.handle) {
            None => return false,
            Some(HandleGesture::Released(side)) => {
                self.native.changed = sheet.regular(hover).map(|to| (handles.edge, side, to));
                self.native.drop_at = drawing::drag_position(ui, response);
            }
            Some(HandleGesture::Active) => {}
        }
        true
    }

    fn fallback(&mut self, view: &mut View) -> Option<Gesture> {
        self.cancel();
        self.native.unavailable = true;
        self.note =
            Some("This drawing has no reliable targets. Showing source structure instead.".into());
        view.schematic = true;
        view.reset();
        None
    }

    fn gesture(
        &mut self,
        ui: &mut Ui,
        view: &mut View,
        paper: &Artwork<'_>,
        response: &Response,
        hover: Option<Pick>,
    ) -> Option<Gesture> {
        let extra = if self.format == Format::D2 || self.regions.is_some() {
            &[Key::F2, Key::Enter, Key::C, Key::Home, Key::Delete][..]
        } else {
            &[Key::F2, Key::Enter, Key::Home][..]
        };
        if let Some(key) = drawing::focus_key(ui, response, extra) {
            return self.key_gesture(view, paper, key);
        }
        use egui::PointerButton::Primary;
        if let Some(at) = drawing::press(ui, response) {
            if response.drag_started_by(Primary) {
                self.native.drag = paper.regular(paper.hit(at));
                if let Some(port) = self.native.drag {
                    self.focus(Some(Pick::Port(port)));
                }
            } else if response.clicked() {
                return self.click(paper, hover, response.double_clicked());
            }
        }
        if response.dragged_by(Primary) && self.native.drag.is_none() {
            view.pan(response.drag_delta());
        }
        if !response.drag_stopped_by(Primary) {
            return None;
        }
        let from = self.native.drag.take()?;
        let at = drawing::drag_position(ui, response).filter(|pt| response.rect.contains(*pt))?;
        self.board.cancel();
        if let Some(area) = paper.assignment(at, hover, view.moving) {
            return Some(Gesture::Move(from.node, Vec2::ZERO, area));
        }
        let to = paper.regular(hover)?;
        (from != to).then_some(Gesture::Join(from, to))
    }

    fn key_gesture(&mut self, view: &mut View, paper: &Artwork, key: Key) -> Option<Gesture> {
        let selected = self.board.selected;
        match key {
            Key::Home => view.reset(),
            Key::Delete => self.native.remove = true,
            Key::C => self.board.connect = paper.regular(selected),
            Key::Enter if self.board.connect.is_some() => {
                return self.click(paper, selected, false);
            }
            Key::Enter | Key::F2 => {
                self.native.rename_focus = selected.is_some();
                self.native.name_focus = selected.is_none();
            }
            _ => {
                self.board.reveal = true;
                let to = paper.neighbor(selected, key);
                if let Some(armed) = self.board.connect {
                    self.focus(to);
                    self.board.connect = Some(armed);
                } else {
                    return Some(Gesture::Select(to));
                }
            }
        }
        None
    }

    fn click(&mut self, paper: &Artwork, hover: Option<Pick>, double: bool) -> Option<Gesture> {
        if let (Some(from), Some(Pick::Port(to))) = (self.board.connect.take(), hover)
            && to.node < paper.count
            && from != to
        {
            return Some(Gesture::Join(from, to));
        }
        self.native.rename_focus = double && hover.is_some();
        self.native.name_focus = double && hover.is_none();
        Some(Gesture::Select(hover))
    }
}

impl Target<'_> {
    fn include_labels(&mut self, geo: &Geometry, name: &str) {
        if let Some(id) = name.strip_prefix("graph-0-bd-edge-") {
            self.caption = geo.groups.get(&format!("graph-0-bd-caption-{id}")).copied();
            if let Some(box_) = self.caption {
                self.bounds = self.bounds.union(box_);
            }
        } else if self.container {
            if let Some(frame) = geo.groups.get("graph-0-bd-frame") {
                self.caption = Some(self.bounds);
                self.bounds.max.y = frame.max.y;
            } else if let Some(id) = name.strip_prefix("graph-0-bd-area-")
                && let Some(title) = geo.groups.get(&format!("graph-0-bd-title-{id}"))
            {
                self.caption = Some(*title);
                self.bounds = self.bounds.union(*title);
            }
        }
    }
}

struct Artwork<'a> {
    masked_labels: bool,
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
        if let Some(exact) = self.targets.iter().find(|target| Some(target.pick) == pick) {
            return Some(exact);
        }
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
                Pick::Port(p) if t.container && t.bounds.contains(point) => {
                    Some((p.node, t.bounds.area()))
                }
                _ => None,
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(id, _)| id)
    }

    /// A drop on a named lane or group heading is explicit. Dropping into
    /// the body, or outside to ungroup, requires Assign so a missed link
    /// can't accidentally move a node.
    fn assignment(&self, at: Pos2, hover: Option<Pick>, moving: bool) -> Option<Option<usize>> {
        if moving {
            return Some(self.container(at));
        }
        let Pick::Port(port) = hover? else {
            return None;
        };
        if port.node < self.count {
            return None;
        }
        let title = self.target(hover)?.caption?;
        title
            .contains(self.map.inverse() * at)
            .then_some(Some(port.node))
    }

    fn hit(&self, at: Pos2) -> Option<Pick> {
        let point = self.map.inverse() * at;
        let scale = self.map.scale().x;
        let candidates = self
            .targets
            .iter()
            .filter(|t| t.bounds.expand(7. / scale).contains(point));
        let port = candidates
            .clone()
            .filter(|t| {
                matches!(t.pick, Pick::Port(_))
                    && !t.container
                    && t.bounds.expand(1.5 / scale).contains(point)
            })
            .min_by(|a, b| a.bounds.area().total_cmp(&b.bounds.area()));
        if let Some(t) = port {
            return Some(t.pick);
        }
        let wire = candidates
            .filter_map(|t| {
                if t.caption.is_some_and(|r| r.contains(point)) {
                    return Some((t.pick, 0.));
                }
                let distance = t.path?.distance(point) * scale;
                (distance < 7.).then_some((t.pick, distance))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        wire.map(|(pick, _)| pick)
            .or_else(|| self.container(at).map(Pick::from))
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
            let caption = match path.fills.as_slice() {
                [gap] if self.masked_labels => Some(*gap),
                _ => target.caption,
            }
            .map(|gap| self.map.transform_rect(gap).expand(1.));
            path.highlight_avoiding(&self.paint, stroke, |p| self.map * p, caption);
        } else {
            let fill = self.ink.gamma_multiply(if active { 0.085 } else { 0.035 });
            let bounds = self.map.transform_rect(target.bounds);
            self.paint
                .rect(bounds.expand(3.), 5., fill, stroke, StrokeKind::Outside);
        }
    }

    fn feedback(&self, ui: &Ui, g: &Graph, p: &AppPalette, pointer: Option<Pos2>) {
        if let Some(target) = self.target(g.board.selected) {
            self.mark(target, true);
        }
        let Some(pt) = pointer else { return };
        let hover = g.native.hover;
        if let Some(from) = g.native.drag
            && let Some(area) = self.assignment(pt, hover, g.board.moving)
        {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            self.drop_badge(g, p, from, area, pt);
            return;
        }
        if let Some(target) = self.target(hover)
            && hover != g.board.selected
        {
            self.mark(target, false);
        }
        let cursor = if let Some(port) = g.native.drag.or(g.board.connect) {
            self.pending_arrow(port, hover, pt);
            CursorIcon::Crosshair
        } else if hover.is_some() {
            CursorIcon::PointingHand
        } else {
            CursorIcon::Grab
        };
        ui.ctx().set_cursor_icon(cursor);
    }

    fn pending_arrow(&self, from: Port, hover: Option<Pick>, pt: Pos2) {
        let Some(start) = self.target(Some(Pick::Port(from))) else {
            return;
        };
        let source = self.map.transform_rect(start.bounds);
        let mut origin = source.center();
        let mut end = pt;
        if let Some(port) = self.regular(hover)
            && let Some(target) = self.target(Some(Pick::Port(port)))
            && port != from
        {
            let dest = self.map.transform_rect(target.bounds);
            if !dest.intersects(source) {
                let direction = (dest.center() - origin).normalized();
                end = dest.intersects_ray_from_center(-direction);
            }
        }
        if !source.contains(end) {
            origin = source.intersects_ray_from_center((end - origin).normalized());
        } else if !start.container {
            return;
        }
        if origin.distance(end) > 1. {
            drag_arrow(&self.paint, origin, end, Stroke::new(1.9, self.ink));
        }
    }

    fn drop_badge(&self, g: &Graph, p: &AppPalette, from: Port, area: Option<usize>, pt: Pos2) {
        if let Some(target) = self.target(area.map(Pick::from)) {
            self.mark(target, true);
        }
        let Some(node) = g.nodes.get(from.node) else {
            return;
        };
        let root = match g.format {
            Format::Actdiag => "Automatic",
            Format::Blockdiag => "Ungrouped",
            _ => "Root",
        };
        let title = area
            .and_then(|id| {
                g.nodes
                    .get(id)
                    .map(|n| n.name.as_str())
                    .or_else(|| g.regions.as_ref()?.target_name(id))
            })
            .unwrap_or(root);
        clip_ui::ui_ext::CanvasBadge {
            heading: &format!("Move {}", short(&node.name, 28)),
            value: Some(&short(title, 28)),
            accent: Some(self.ink),
        }
        .paint(
            &self.paint,
            pt + egui::vec2(13., -13.),
            egui::Align2::LEFT_BOTTOM,
            self.paint.clip_rect(),
            256.,
            p,
        );
    }
}
