use super::*;
mod keys;
use egui::{CursorIcon, Key, PointerButton, Response};
pub(super) use keys::Prompt;
use link::Bend;

pub(super) struct Tools {
    pub notice: Option<&'static str>,
    pub prompt: Option<Prompt>,
    pub search: String,
    pub reveal: bool,
    pub target: Option<usize>,
    pub group: usize,
    pub snap: bool,
    pub step: f32,
    pub place: Option<Kind>,
    pub connect: Option<usize>,
    pub drag: Option<Drag>,
    pub origin: Option<Pos2>,
    pub label: String,
    pub member: String,
    pub method: bool,
    pub bend: Option<usize>,
    pub bounds: Rect,
}

impl Default for Tools {
    fn default() -> Self {
        Self {
            notice: None,
            prompt: None,
            search: String::new(),
            reveal: false,
            target: None,
            group: 0,
            snap: true,
            step: 10.,
            place: None,
            connect: None,
            drag: None,
            origin: None,
            label: String::new(),
            member: String::new(),
            method: false,
            bend: None,
            bounds: Rect::NOTHING,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Drag {
    Move(usize, Rect),
    Resize(usize, Rect),
    Join(usize),
    Reattach(usize, usize),
    Route(usize, usize, Bend),
    Pan,
}

impl Tools {
    pub fn moving(&self) -> Option<(usize, Rect)> {
        match self.drag {
            Some(Drag::Move(i, r) | Drag::Resize(i, r)) => Some((i, r)),
            _ => None,
        }
    }

    pub fn initial_size(&self, kind: Kind) -> Vec2 {
        (kind.size() * (self.step / 10.)).round()
    }

    pub fn grid(&self, pt: Pos2) -> Pos2 {
        if self.snap {
            (pt / self.step).round() * self.step
        } else {
            pt.round()
        }
    }
}

impl Layout {
    pub(super) fn select(&mut self, pick: Option<Pick>) {
        self.selected = pick.filter(|p| match p {
            Pick::Port(port) => port.node < self.shapes.len(),
            Pick::Link(i) => *i < self.links.len(),
        });
        self.focus = None;
        self.tools.prompt = None;
        self.tools.notice = None;
        self.tools.target = None;
        self.tools.connect = None;
        self.tools.bend = None;
        self.tools.member.clear();
        self.tools.label = self
            .selected
            .map(|p| self.label(p).value.clone())
            .unwrap_or_default();
        if let Some(Pick::Port(port)) = self.selected {
            self.tools.bounds = self.shapes[port.node].rect()
        }
    }

    pub(super) fn label_rect(&self, link: &Link, path: &[Pos2]) -> Option<Rect> {
        let rect = canvas::link_label(&link.caption.value, path)?;
        match &link.label_box {
            Some(geo) => Some(Rect::from_center_size(geo.rect.center(), rect.size())),
            None => Some(rect.translate(vec2(0., -18.))),
        }
    }

    pub(super) fn hit(&self, pt: Pos2, k: f32) -> Option<Pick> {
        if let Some(i) = self.shape_at(pt) {
            return Some(Pick::Port(i.into()));
        }
        let (mut best, mut hit) = ((8. / k).powi(2), None);
        for (i, link) in self.links.iter().enumerate() {
            let path = link.project(&self.shapes, None, link.base.clone());
            if self.label_rect(link, &path).is_some_and(|r| r.contains(pt)) {
                return Some(Pick::Link(i));
            }
            for ab in path.windows(2) {
                let d = clip_ui::ui_ext::segment_hit(pt, ab[0], ab[1]).1;
                if d < best {
                    best = d;
                    hit = Some(Pick::Link(i));
                }
            }
        }
        hit.or_else(|| {
            self.shapes
                .iter()
                .rposition(|v| v.frame_hit(pt, k))
                .map(|i| Pick::Port(i.into()))
        })
    }

    pub(super) fn shape_at(&self, pt: Pos2) -> Option<usize> {
        self.shapes.iter().rposition(|shape| {
            if shape.frame.is_some() {
                return false;
            }
            let r = shape.rect();
            if matches!(shape.kind, Kind::Electrical(_))
                && let Some(place) = &shape.placement
            {
                return place.style.contains(
                    [r.left(), r.top(), r.width(), r.height()].map(f64::from),
                    (pt.x.into(), pt.y.into()),
                );
            }
            r.contains(pt)
        })
    }

    pub(super) fn pin(&self, i: usize, k: f32) -> Pos2 {
        self.shapes[i].rect().right_center() + vec2(12. / k, 0.)
    }

    fn handle(&self, pt: Pos2, k: f32) -> Option<Drag> {
        let near = |a: Pos2| pt.distance(a) * k < 9.;
        match self.selected? {
            Pick::Port(port) => {
                let i = port.node;
                let shape = &self.shapes[i];
                if self.can_start(i) && near(self.pin(i, k)) {
                    Some(Drag::Join(i))
                } else if shape.movable() && near(shape.rect().right_bottom()) {
                    Some(Drag::Resize(i, shape.rect()))
                } else {
                    None
                }
            }
            Pick::Link(i) => {
                let link = &self.links[i];
                if link.reattachable() {
                    let path = link.project(&self.shapes, None, link.base.clone());
                    let ends = [path[0], path[path.len() - 1]];
                    if let Some(side) = ends.into_iter().position(near) {
                        return Some(Drag::Reattach(i, side));
                    }
                }
                for j in 1..link.base.len() - 1 {
                    let at = link.base[j];
                    if near(at) {
                        return Some(Drag::Route(i, j, Bend::Move(at)));
                    }
                }
                None
            }
        }
    }

    fn start(&mut self, origin: Pos2, k: f32) -> Option<Drag> {
        if let Some(drag) = self.handle(origin, k) {
            return Some(drag);
        }
        if let Some(start) = self.tools.connect {
            return Some(Drag::Join(start));
        }
        let pick = self.hit(origin, k);
        self.select(pick);
        match pick {
            Some(Pick::Port(p)) if self.shapes[p.node].movable() => {
                Some(Drag::Move(p.node, self.shapes[p.node].rect()))
            }
            Some(Pick::Link(i)) => {
                let path = self.links[i].project(&self.shapes, None, self.links[i].base.clone());
                let nearest = path
                    .windows(2)
                    .enumerate()
                    .min_by(|(_, a), (_, b)| {
                        let d = |v: &[Pos2]| clip_ui::ui_ext::segment_hit(origin, v[0], v[1]).1;
                        d(a).total_cmp(&d(b))
                    })?
                    .0;
                let index = (nearest + 1).min(self.links[i].base.len() - 1);
                Some(Drag::Route(i, index, Bend::Add(origin)))
            }
            _ => Some(Drag::Pan),
        }
    }

    pub(super) fn place_at(&mut self, s: &str, kind: Kind, pt: Pos2) -> Option<String> {
        self.tools.place = None;
        let corner = self.tools.grid(pt - self.tools.initial_size(kind) * 0.5);
        let Some(result) = self.create(s, kind, corner) else {
            self.tools.notice = Some("Place the whole shape in one available lane or pool.");
            return None;
        };
        self.focus = Some(Pick::Port(self.shapes.len().into()));
        Some(result)
    }

    fn join(&mut self, s: &str, from: usize, to: Option<usize>) -> Option<String> {
        self.tools.connect = None;
        self.tools.target = None;
        let Some(next) = to.and_then(|i| self.connect(s, from, i)) else {
            self.tools.notice = Some(
                "Choose another compatible shape without an existing connection in this direction.",
            );
            return None;
        };
        self.focus = Some(Pick::Link(self.links.len()));
        Some(next)
    }

    pub(super) fn move_checked(&mut self, s: &str, i: usize, bounds: Rect) -> Option<String> {
        if bounds == self.shapes[i].rect() {
            return None;
        }
        let result = self.move_shape(s, i, bounds);
        self.tools.notice=result.is_none().then_some(if self.shapes[i].kind==Kind::Pool {
            "Keep pools separate and enclose all activities. Only aligned horizontal lanes resize together."
        }else{
            "Keep the shape inside a single lane of the original pool. Fixed ports move with their parent."
        });
        result
    }

    pub(super) fn candidate(&self, index: usize, side: usize, target: usize) -> Option<[usize; 2]> {
        let mut ends = self.links[index].endpoints()?;
        ends[side] = target;
        self.can_change_ends(index, ends).then_some(ends)
    }

    fn reconnect(&mut self, s: &str, i: usize, side: usize, pt: Pos2) -> Option<String> {
        if let Some(path) = self.free_path(i, side, pt) {
            let mut edits = vec![];
            self.links[i].changed_points(&mut edits, &path);
            return Some(patches(s, edits));
        }
        let target = self.shape_at(pt)?;
        let Some(ends) = self.candidate(i, side, target) else {
            self.tools.notice =
                Some("Choose a different compatible shape. A flow keeps its type and process.");
            return None;
        };
        self.reroute(s, i, ends, false)
    }

    fn click(&mut self, s: &str, pt: Pos2, k: f32) -> Option<String> {
        if let Some(kind) = self.tools.place {
            return self.place_at(s, kind, pt);
        }
        if let Some(start) = self.tools.connect {
            return self.join(s, start, self.shape_at(pt));
        }
        match self.handle(pt, k) {
            Some(Drag::Join(i)) => self.tools.connect = Some(i),
            Some(Drag::Route(_, i, _)) => self.tools.bend = Some(i),
            _ => self.select(self.hit(pt, k)),
        }
        None
    }

    fn update_drag(&mut self, origin: Pos2, pt: Pos2) {
        let delta = self.tools.grid((pt - origin).to_pos2()).to_vec2();
        let at = self.tools.grid(pt);
        match &mut self.tools.drag {
            Some(Drag::Move(i, r)) => *r = self.shapes[*i].rect().translate(delta),
            Some(Drag::Resize(i, r)) => {
                let shape = &self.shapes[*i];
                let mut size =
                    (shape.rect().size() + delta).clamp(Vec2::splat(20.), Vec2::splat(8192.));
                if shape.kind.fixed_ratio() {
                    size = Vec2::splat(size.max_elem())
                }
                *r = Rect::from_min_size(shape.rect().min, size);
            }
            Some(Drag::Route(_, _, Bend::Add(p) | Bend::Move(p))) => *p = at,
            _ => {}
        }
    }

    fn release(&mut self, s: &str, pt: Pos2) -> Option<String> {
        match self.tools.drag.take()? {
            Drag::Move(i, r) | Drag::Resize(i, r) => self.move_checked(s, i, r),
            Drag::Reattach(i, side) => self.reconnect(s, i, side, pt),
            Drag::Route(i, j, op) => self.links[i].bend(s, j, op),
            Drag::Join(i) => self.join(s, i, self.shape_at(pt)),
            Drag::Pan => None,
        }
    }

    pub(super) fn gesture(
        &mut self,
        ui: &Ui,
        view: &mut View,
        r: &Response,
        s: &str,
        k: f32,
    ) -> Option<String> {
        if ui.input(|i| i.key_pressed(Key::Escape)) || r.secondary_clicked() {
            self.cancel();
            return None;
        }
        if self.tools.prompt.is_some() {
            return None;
        }
        if let Some(press) = drawing::press(ui, r) {
            self.tools.notice = None;
            self.tools.origin = Some(view.world(press, r.rect));
        }
        let pt = clip_ui::ui_ext::drag_position(ui, r).map(|p| view.world(p, r.rect));
        if r.clicked() {
            let edit = self.click(s, pt?, k);
            if edit.is_none() && r.double_clicked() {
                if let Some((row, value)) = self.row_at(pt?) {
                    self.tools.prompt = Some(Prompt::row(row, value));
                } else {
                    self.rename_prompt();
                }
            }
            return edit;
        }
        if r.dragged_by(PointerButton::Primary) || r.drag_stopped_by(PointerButton::Primary) {
            return self.dragging(view, r, s, k, pt);
        } else if !r.dragged() {
            self.tools.drag = None
        }
        self.cursor(ui, view, r, k);
        None
    }

    fn dragging(
        &mut self,
        view: &mut View,
        r: &Response,
        s: &str,
        k: f32,
        pt: Option<Pos2>,
    ) -> Option<String> {
        let origin = self.tools.origin;
        if r.drag_started()
            && let Some(a) = origin
        {
            self.tools.drag = self.start(a, k);
        }
        if matches!(self.tools.drag, Some(Drag::Pan)) {
            view.pan(r.drag_delta())
        } else if let (Some(a), Some(b)) = (origin, pt) {
            self.update_drag(a, b);
        }
        if r.drag_stopped() {
            return self.release(s, pt?);
        }
        None
    }

    fn cursor(&self, ui: &Ui, view: &View, r: &Response, k: f32) {
        if r.hovered()
            && let Some(pt) = r.hover_pos().map(|p| view.world(p, r.rect))
        {
            let cur = match self.handle(pt, k) {
                Some(Drag::Resize(..)) => CursorIcon::ResizeNwSe,
                Some(Drag::Join(_) | Drag::Reattach(..)) => CursorIcon::Crosshair,
                _ if self.tools.connect.is_some() || self.tools.place.is_some() => {
                    CursorIcon::Crosshair
                }
                _ if self.hit(pt, k).is_some() => CursorIcon::Move,
                _ => CursorIcon::Grab,
            };
            ui.ctx().set_cursor_icon(cur);
        }
    }
}
