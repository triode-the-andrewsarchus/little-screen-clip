use super::*;
use egui::{CursorIcon, Key, PointerButton::Primary};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hit {
    Port(Socket),
    Body(usize),
    Link(usize),
}

impl Hit {
    fn pick(self) -> Pick {
        match self {
            Self::Port(pin) => pin.node.into(),
            Self::Body(i) => i.into(),
            Self::Link(i) => Pick::Link(i),
        }
    }
}

impl Topology {
    fn hit(&self, pt: Pos2, scale: f32) -> Option<Hit> {
        let reach = (12. / scale).clamp(8., 19.);
        for (i, r) in self.layout.frames.iter().enumerate() {
            if self.net.nodes[i].part.kind == Kind::Group || !r.expand(reach).contains(pt) {
                continue;
            }
            for side in SIDES {
                if side.on(*r).distance(pt) < reach {
                    return Some(Hit::Port(Socket { node: i, side }));
                }
            }
            if r.contains(pt) {
                return Some(Hit::Body(i));
            }
        }
        let mut best = 7. / scale;
        let mut found = None;
        for (i, route) in self.layout.routes.iter().enumerate() {
            if route.label.is_some_and(|r| r.contains(pt)) {
                return Some(Hit::Link(i));
            }
            for seg in route.points.windows(2) {
                let distance = clip_ui::ui_ext::segment_hit(pt, seg[0], seg[1]).1.sqrt();
                if distance < best {
                    best = distance;
                    found = Some(Hit::Link(i));
                }
            }
        }
        found.or_else(|| self.group_at(pt).map(Hit::Body))
    }

    pub(super) fn group_at(&self, pt: Pos2) -> Option<usize> {
        self.layout
            .groups
            .iter()
            .rev()
            .copied()
            .find(|&i| self.layout.frames[i].contains(pt))
    }

    fn start(&mut self, hit: Option<Hit>, dragging: bool) {
        let pin = match hit {
            Some(Hit::Port(p)) => p,
            _ => {
                self.select(hit.map(Hit::pick));
                if dragging && let Some(Hit::Body(i)) = hit {
                    self.drag = Some(Drag::Move(i));
                }
                return;
            }
        };
        if let Some((i, k)) = self.occupied(pin) {
            self.select(Some(Pick::Link(i)));
            self.drag = dragging.then_some(Drag::Reroute(i, k));
        } else {
            self.select(Some(pin.node.into()));
            if dragging {
                self.drag = Some(Drag::Join(pin));
            } else {
                self.armed = Some(pin);
            }
        }
    }

    fn occupied(&self, pin: Socket) -> Option<(usize, usize)> {
        let ids = self.net.sockets(pin);
        let i = match self.selected() {
            Some(Pick::Link(i)) if ids.contains(&i) => i,
            _ => *ids.first()?,
        };
        let k = usize::from(self.net.links[i].connection.ends[0] != pin);
        Some((i, k))
    }

    pub(super) fn joining(&self) -> Option<Drag> {
        self.drag.or_else(|| self.armed.map(Drag::Join))
    }

    pub(super) fn target(&self, hover: Option<Hit>, pt: Pos2) -> Option<Socket> {
        let ignore = match self.joining()? {
            Drag::Move(_) => return None,
            Drag::Join(_) => None,
            Drag::Reroute(i, _) => Some(i),
        };
        match hover? {
            Hit::Port(pin) => Some(pin),
            Hit::Body(node) if self.net.nodes[node].part.kind != Kind::Group => SIDES
                .into_iter()
                .map(|side| Socket { node, side })
                .filter(|p| self.net.free(*p, ignore))
                .min_by_key(|p| self.layout.socket(*p).distance(pt) as u32),
            _ => None,
        }
    }

    fn connect(&mut self, s: &str, view: &mut View, from: Socket, to: Socket) -> Option<String> {
        let link = Connection::new(from, to);
        self.note = self.net.link_problem(None, &link);
        if self.note.is_some() {
            return None;
        }
        view.field_focus = Some(self.net.links.len().into());
        Some(
            self.net
                .join(s, from, &self.net.nodes[to.node].part.id, to.side),
        )
    }

    fn release(
        &mut self,
        s: &str,
        view: &mut View,
        pt: Pos2,
        target: Option<Socket>,
    ) -> Option<String> {
        match self.drag.take()? {
            Drag::Join(from) => {
                let Some(to) = target else {
                    self.note = Some("Drop on another port, or click a port and add a service.");
                    return None;
                };
                self.connect(s, view, from, to)
            }
            Drag::Reroute(i, k) => {
                let to = target?;
                let mut link = self.net.links[i].connection.clone();
                link.ends[k] = to;
                link.boundary[k] &= self.net.nodes[to.node].part.parent.is_some();
                self.note = self.net.link_problem(Some(i), &link);
                if self.note.is_some() || link == self.net.links[i].connection {
                    return None;
                }
                view.field_focus = Some(i.into());
                Some(self.net.change_link(s, i, &link))
            }
            Drag::Move(i) => {
                let owner = self.group_at(pt);
                if owner == Some(i) || owner == self.net.nodes[i].part.parent {
                    return None;
                }
                let mut part = self.net.nodes[i].part.clone();
                part.parent = owner;
                self.note = self.net.part_problem(i, &part);
                if self.note.is_some() {
                    return None;
                }
                view.focus = Some(part.id.clone());
                Some(self.net.change_part(s, i, &part))
            }
        }
    }

    fn click(
        &mut self,
        s: &str,
        view: &mut View,
        pt: Pos2,
        hit: Option<Hit>,
        double: bool,
    ) -> Option<String> {
        if let Some(from) = self.armed.take()
            && let Some(Hit::Port(to)) = hit
        {
            if from == to {
                return None;
            }
            return self.connect(s, view, from, to);
        }
        self.start(hit, false);
        let owner = self.group_at(pt);
        if double && owner.map(Hit::Body) == hit && self.net.nodes.len() < MAX_PARTS {
            let part = self.net.fresh(Kind::Service, "server", owner);
            view.focus = Some(part.id.clone());
            return Some(self.net.add(s, &part, None));
        }
        self.focus_label = double && matches!(hit, Some(Hit::Body(_) | Hit::Link(_)));
        None
    }

    fn key(&mut self, ui: &Ui, s: &str) -> Option<String> {
        let key = ui.input(|input| {
            [
                Key::Escape,
                Key::Delete,
                Key::ArrowLeft,
                Key::ArrowRight,
                Key::ArrowUp,
                Key::ArrowDown,
            ]
            .into_iter()
            .find(|key| input.modifiers.is_none() && input.key_pressed(*key))
        })?;
        if key == Key::Escape {
            self.cancel();
            return None;
        }
        if key == Key::Delete {
            let out = self.net.remove(s, self.selected()?);
            if out.is_none() {
                self.note = Some("Remove links, members and alignment references before deleting.");
            }
            return out;
        }
        let step = match key {
            Key::ArrowLeft => -Vec2::X,
            Key::ArrowRight => Vec2::X,
            Key::ArrowDown => Vec2::Y,
            _ => -Vec2::Y,
        };
        let center = self.selected().map_or(self.layout.bounds.center(), |pick| {
            self.layout.focus(pick).center()
        });
        let next = self
            .layout
            .frames
            .iter()
            .enumerate()
            .filter_map(|(i, r)| {
                let d = r.center() - center;
                let along = d.dot(step);
                (along > 0.).then_some((i, along + 2. * d.dot(step.rot90()).abs()))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((i, _)) = next {
            self.select(Some(i.into()));
            self.reveal = true;
        }
        None
    }

    pub(super) fn workspace(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
    ) -> Option<String> {
        let (r, response) = drawing::canvas(ui, view);
        view.update_rect(ui, &response, self.layout.bounds);
        if std::mem::take(&mut self.reveal)
            && let Some(pick) = self.selected()
        {
            view.reveal(self.layout.focus(pick), r);
        }
        let edit = self.gesture(ui, s, p, view, &response);
        let sc = view.scene(ui, r, p);
        let cursor = response
            .hover_pos()
            .or_else(|| response.interact_pointer_pos())
            .filter(|pt| r.contains(*pt));
        let point = cursor.map(|pt| view.world(pt, r));
        let hit = point.and_then(|pt| self.hit(pt, sc.scale()));
        let target = point.and_then(|pt| self.target(hit, pt));
        self.paint(&sc, p, hit, point, target);
        if let Some(item) = hit
            && self.drag.is_none()
        {
            let icon = if matches!(item, Hit::Body(_)) {
                CursorIcon::Grab
            } else {
                CursorIcon::PointingHand
            };
            response
                .on_hover_cursor(icon)
                .on_hover_text(self.tooltip(item));
        }
        if self.drag.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }
        if self.joining().is_none()
            && self.note.is_none()
            && let Some(check) = &self.output
            && check.has_collision()
        {
            return check.notice(ui, &self.net, s, view).or(edit);
        }
        self.hint(ui, target, point);
        edit
    }

    fn gesture(
        &mut self,
        ui: &Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
        response: &egui::Response,
    ) -> Option<String> {
        let r = response.rect;
        let scale = view.scene(ui, r, p).scale();
        if (response.clicked() || response.drag_started_by(Primary))
            && let Some(origin) = drawing::press(ui, response)
        {
            let pt = view.world(origin, r);
            let hit = self.hit(pt, scale);
            if response.clicked() {
                return self.click(s, view, pt, hit, response.double_clicked());
            }
            self.start(hit, true);
        }
        if response.drag_stopped_by(Primary) {
            let Some(pt) =
                clip_ui::ui_ext::drag_position(ui, response).filter(|pt| r.contains(*pt))
            else {
                self.cancel();
                return None;
            };
            let pt = view.world(pt, r);
            return self.release(s, view, pt, self.target(self.hit(pt, scale), pt));
        }
        if response.dragged_by(Primary) && self.drag.is_none() {
            view.pan(response.drag_delta());
        }
        if response.has_focus() && self.drag.is_none() {
            return self.key(ui, s);
        }
        None
    }

    fn tooltip(&self, hit: Hit) -> String {
        match hit {
            Hit::Port(pin) => {
                let action = if self.net.free(pin, None) {
                    "Drag or click to connect"
                } else {
                    "Drag to move this endpoint"
                };
                format!(
                    "{} · {} · {action}",
                    self.net.nodes[pin.node].part.id,
                    pin.side.name()
                )
            }
            Hit::Body(i) => {
                let part = &self.net.nodes[i].part;
                let extra = if part.kind == Kind::Group {
                    "Double-click to add a server"
                } else {
                    "Drag into or out of a group"
                };
                format!("{} · {} · {extra}", part.caption(), part.id)
            }
            Hit::Link(i) => {
                let c = &self.net.links[i].connection;
                let [a, b] = c
                    .ends
                    .map(|pin| format!("{}:{}", self.net.nodes[pin.node].part.id, pin.side.code()));
                format!(
                    "{a}  ·  {}  ·  {b}",
                    if c.title.is_empty() {
                        "Connection"
                    } else {
                        &c.title
                    }
                )
            }
        }
    }

    pub(super) fn valid_target(&self, drag: Drag, to: Socket) -> bool {
        let (start, ignore) = match drag {
            Drag::Join(pin) => (pin, None),
            Drag::Reroute(i, k) => (self.net.links[i].connection.ends[1 - k], Some(i)),
            Drag::Move(_) => return false,
        };
        start.node != to.node && self.net.free(to, ignore)
    }
    fn connection_hint(&self, drag: Drag, to: Socket) -> String {
        let name = short(&self.net.nodes[to.node].part.id, 24);
        if !self.valid_target(drag, to) {
            return "Choose a free port on another service or junction".into();
        }
        format!("{} port of {name}   ·   Escape cancels", to.side.name())
    }

    fn hint(&self, ui: &mut Ui, target: Option<Socket>, point: Option<Pos2>) {
        if let Some(note) = self.note {
            ui.colored_label(ui.visuals().warn_fg_color, note);
            return;
        }
        let hint = match (self.joining(), target) {
            (Some(Drag::Move(i)), _) => {
                let part = &self.net.nodes[i].part;
                let name = short(part.caption(), 16);
                let group = point.and_then(|pt| self.group_at(pt));
                if group == part.parent || group == Some(i) {
                    "Drag into another group or drop outside the group".to_owned()
                } else if let Some(g) = group {
                    format!(
                        "Move {name} into {}   ·   Escape cancels",
                        short(self.net.nodes[g].part.caption(), 20)
                    )
                } else {
                    format!("Move {name} out of its group   ·   Escape cancels")
                }
            }
            (Some(d), Some(to)) => self.connection_hint(d, to),
            (Some(Drag::Join(from)), None) => format!(
                "From {}:{}   ·   Choose another port or add a service   ·   Escape cancels",
                short(&self.net.nodes[from.node].part.id, 24),
                from.side.code()
            ),
            (Some(Drag::Reroute(..)), None) => {
                "Drop on a free port to rewire · Escape cancels".into()
            }
            (None, _) => {
                let group = self.container().map_or_else(
                    || "diagram".into(),
                    |i| short(self.net.nodes[i].part.caption(), 20),
                );
                format!(
                    "Add to {group}   ·   Drag between ports to connect   ·   Drag a card into a group"
                )
            }
        };
        ui.small(hint);
    }
}
