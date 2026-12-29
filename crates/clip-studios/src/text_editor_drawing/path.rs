//! Direct editing of straight and multi-segment lines and arrows.
use super::*;
use egui::{Stroke, vec2};
use little_clip_core::diagram::drawing::Route;

#[derive(Clone, Copy, PartialEq)]
enum Handle {
    Vertex(usize),
    Segment(usize),
}

impl Handle {
    fn index(self) -> usize {
        match self {
            Self::Vertex(i) | Self::Segment(i) => i,
        }
    }

    fn pinned(self, route: &Route) -> bool {
        match self {
            Self::Vertex(0) => route.fixed[0],
            Self::Vertex(i) if i + 1 == route.points.len() => route.fixed[1],
            _ => false,
        }
    }
}

impl RouteDrag {
    pub(super) fn new(start: [f64; 2]) -> Self {
        let route = Route {
            points: vec![start, start],
            targets: [None, None],
            fixed: [false; 2],
        };
        Self {
            original: route.clone(),
            route,
            id: None,
            start,
            arrow: true,
            handle: Handle::Vertex(1),
            grab: [0.; 2],
            changed: false,
        }
    }

    pub(super) fn update(&mut self, model: &Scene, p: [f64; 2], scale: f64, free: bool) {
        self.changed = !self.handle.pinned(&self.original) && distance(self.start, p) * scale >= 2.;
        self.route = self.original.clone();
        if !self.changed {
            return;
        }
        let p = [p[0] + self.grab[0], p[1] + self.grab[1]];
        let i = self.handle.index();
        if matches!(self.handle, Handle::Segment(_)) {
            self.route.points.insert(i, p);
            return;
        }
        self.route.points[i] = p;
        let last = self.route.points.len() - 1;
        if !self.arrow || i > 0 && i < last {
            return;
        }
        let target = |at| {
            if free {
                None
            } else {
                model.target_at(at, 9. / scale).map(|item| item.id.clone())
            }
        };
        let mut adjust = [false; 2];
        if self.id.is_none() {
            self.route.targets[0] = target(self.start);
            adjust[0] = true;
        }
        let end = usize::from(i == last);
        self.route.targets[end] = target(p);
        adjust[end] = true;
        model.snap_route(&mut self.route, adjust);
        if self.id.is_none() {
            model.separate_parallel(&mut self.route);
        }
    }

    fn bend(&self) -> Option<usize> {
        let i = self.handle.index();
        (i > 0
            && i + 1 < self.route.points.len()
            && (self.changed || matches!(self.handle, Handle::Vertex(_))))
        .then_some(i)
    }
}

#[derive(Clone)]
pub(super) struct RouteDrag {
    pub id: Option<String>,
    pub route: Route,
    original: Route,
    start: [f64; 2],
    arrow: bool,
    handle: Handle,
    grab: [f64; 2],
    pub changed: bool,
}

fn on_caption(bounds: Bounds, point: [f64; 2]) -> bool {
    (bounds.x..=bounds.x + bounds.width).contains(&point[0])
        && (bounds.y..=bounds.y + bounds.height).contains(&point[1])
}

fn handles(route: &Route, scale: f64) -> impl Iterator<Item = (Handle, [f64; 2])> + '_ {
    let points = route
        .points
        .iter()
        .enumerate()
        .map(|(i, p)| (Handle::Vertex(i), *p));
    let segments = route
        .points
        .windows(2)
        .enumerate()
        .filter_map(move |(i, w)| {
            (distance(w[0], w[1]) * scale > 40.).then_some((
                Handle::Segment(i + 1),
                [(w[0][0] + w[1][0]) / 2., (w[0][1] + w[1][1]) / 2.],
            ))
        });
    points.chain(segments)
}

impl DrawingEditor {
    fn selected_route(&self) -> Option<(&Item, Route)> {
        let item = self.single()?;
        if self.tool.is_some() || !item.is_connector() {
            return None;
        }
        let route = self.model.as_ref()?.route(&item.id).ok()?;
        Some((item, route))
    }

    fn label_handle(&self, route: &Route) -> Option<(Handle, Bounds)> {
        let owner = self.single()?;
        let label = self
            .model
            .as_ref()?
            .items
            .iter()
            .find(|i| i.container.as_deref() == Some(&owner.id))?;
        let n = route.points.len();
        let handle = if n.is_multiple_of(2) {
            Handle::Segment(n / 2)
        } else {
            Handle::Vertex(n / 2)
        };
        Some((
            handle,
            little_clip_core::diagram::drawing::caption_bounds(
                &route.points,
                label.bounds.width,
                label.bounds.height,
            )?,
        ))
    }

    pub(super) fn handle_drag(&self, point: [f64; 2]) -> Option<RouteDrag> {
        let (item, route) = self.selected_route()?;
        let nearest = handles(&route, self.camera.scale)
            .map(|(h, p)| (h, distance(point, p) * self.camera.scale))
            .filter(|(_, d)| *d <= 9.)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|v| v.0);
        let (handle, grab) = match self.label_handle(&route) {
            Some((h, b)) if on_caption(b, point) && nearest.is_none_or(|other| other == h) => {
                let [x, y] = b.center();
                (h, [x - point[0], y - point[1]])
            }
            _ => (nearest?, [0.; 2]),
        };
        Some(RouteDrag {
            id: Some(item.id.clone()),
            arrow: item.kind == Kind::Arrow,
            handle,
            grab,
            start: point,
            original: route.clone(),
            route,
            changed: false,
        })
    }

    pub(super) fn commit_path(&mut self, drag: RouteDrag) {
        self.bend = drag.bend();
        self.edit_error = None;
        if !drag.changed {
            self.ghost = None;
            return;
        }
        if let Some(id) = drag.id {
            self.queue(Change::Reroute {
                id,
                route: drag.route,
            });
        } else {
            let id = uuid::Uuid::new_v4().to_string();
            self.selected = vec![id.clone()];
            self.tool = None;
            self.queue(Change::Connect {
                id,
                style: self.style.clone(),
                route: drag.route,
            });
        }
    }

    pub(super) fn remove_bend(&mut self) -> bool {
        let Some(i) = self.bend.take() else {
            return false;
        };
        let Some((item, mut route)) = self.selected_route() else {
            return false;
        };
        if i == 0 || i + 1 >= route.points.len() {
            return false;
        }
        route.points.remove(i);
        self.queue(Change::Reroute {
            id: item.id.clone(),
            route,
        });
        true
    }

    pub(super) fn path_controls(&mut self, ui: &mut egui::Ui, palette: &AppPalette) {
        use clip_ui::buttons::ButtonRole;
        let Some((item, mut route)) = self.selected_route() else {
            return;
        };
        let id = item.id.clone();
        let arrow = item.kind == Kind::Arrow;
        crate::ui_ext::section_header(ui, if arrow { "Arrow" } else { "Line" }, palette);
        let bends = route.points.len() - 2;
        if arrow {
            ui.horizontal_wrapped(|ui| {
                for (i, title) in ["Start", "End"].into_iter().enumerate() {
                    let bound = route.targets[i].is_some();
                    let label = if bound {
                        format!("Detach {}", title.to_lowercase())
                    } else {
                        format!("{title} free")
                    };
                    if ui
                        .add_enabled(
                            bound,
                            ButtonRole::Secondary.button(&label, palette).compact(),
                        )
                        .on_hover_text("Keep this endpoint in place and detach it from its shape")
                        .clicked()
                    {
                        route.detach(i);
                        self.queue(Change::Reroute {
                            id: id.clone(),
                            route: route.clone(),
                        });
                    }
                }
            });
        }
        if bends > 0 {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add(
                        ButtonRole::Secondary
                            .button("Straighten", palette)
                            .compact(),
                    )
                    .clicked()
                {
                    route.points.drain(1..route.points.len() - 1);
                    self.bend = None;
                    self.queue(Change::Reroute {
                        id: id.clone(),
                        route: route.clone(),
                    });
                }
                if self.bend.is_some()
                    && ui
                        .add(
                            ButtonRole::Secondary
                                .button("Remove bend", palette)
                                .compact(),
                        )
                        .clicked()
                {
                    self.remove_bend();
                }
            });
        }
        if self.can_label()
            && ui
                .add(ButtonRole::Secondary.button("Add label", palette).compact())
                .on_hover_text("Center text on this arrow")
                .clicked()
        {
            self.new_text([0.; 2], Some(id));
        }
        if route.fixed.contains(&true) {
            ui.weak("Square ends are pinned. Detach one to move it.");
        } else if self.label_handle(&route).is_some() {
            ui.weak("Drag the label to bend its arrow.");
        } else {
            ui.weak("Drag an end to move it. Drag a midpoint to add a bend.");
        }
    }
}

impl DrawingEditor {
    pub(super) fn path_feedback(&self, p: &egui::Painter, rect: Rect, accent: Color32) {
        let screen = |pt| self.camera.screen(pt, rect);
        let gesture = self.gesture.as_ref().or(self.ghost.as_ref());
        let drag = match gesture {
            Some(Gesture::Path(d)) => Some(d.as_ref()),
            _ => None,
        };
        let selected;
        let route = if let Some(d) = drag {
            if !d.changed && d.id.is_none() {
                return;
            }
            &d.route
        } else {
            let Some((_, r)) = self.selected_route() else {
                return;
            };
            selected = r;
            &selected
        };
        if let Some(d) = drag.filter(|d| d.changed) {
            if d.id.is_none() {
                self.preview_arrow(p, rect, route);
            }
            if let Some(model) = &self.model {
                for target in route.targets.iter().flatten() {
                    if let Some(item) = model.items.iter().find(|i| &i.id == target) {
                        let corners = resize::corners(item.bounds);
                        highlight(
                            p,
                            item,
                            Rect::from_two_pos(screen(corners[0]), screen(corners[2])),
                            accent,
                        );
                    }
                }
            }
        }
        let active = drag.and_then(RouteDrag::bend).or(self.bend);
        self.paint_handles(p, rect, route, active, accent);
    }

    fn preview_arrow(&self, p: &egui::Painter, rect: Rect, route: &Route) {
        let stroke = Stroke::new(
            (self.style.width * self.camera.scale).max(1.) as f32,
            crate::hex_to_c32(&self.style.stroke),
        );
        let mut line: Vec<_> = route
            .points
            .iter()
            .map(|pt| self.camera.screen(*pt, rect))
            .collect();
        let end = line.pop().unwrap();
        let start = *line.last().unwrap();
        line.push(end);
        let ends = [(line[0], line[1]), (end, start)];
        p.add(egui::Shape::line(line, stroke));
        for ((tip, other), h) in ends.into_iter().zip(&self.style.heads) {
            if let Some(h) = h
                && tip != other
            {
                samples::head(
                    p,
                    tip,
                    (tip - other).normalized(),
                    stroke.color,
                    h,
                    (18. * self.camera.scale as f32)
                        .clamp(7., 35.)
                        .min(tip.distance(other)),
                );
            }
        }
    }

    fn paint_handles(
        &self,
        p: &egui::Painter,
        rect: Rect,
        route: &Route,
        active: Option<usize>,
        accent: Color32,
    ) {
        let screen = |pt| self.camera.screen(pt, rect);
        let caption = self.label_handle(route);
        if let Some((h, b)) = caption {
            let area =
                Rect::from_two_pos(screen([b.x, b.y]), screen([b.x + b.width, b.y + b.height]))
                    .expand(2.);
            let weight = if active == Some(h.index()) { 2. } else { 1. };
            p.rect_stroke(
                area,
                4.,
                Stroke::new(weight, accent),
                egui::StrokeKind::Outside,
            );
        }
        for (h, pt) in handles(route, self.camera.scale) {
            if caption.is_some_and(|(handle, _)| h == handle) {
                continue;
            }
            let at = screen(pt);
            if !p.clip_rect().expand(12.).contains(at) {
                continue;
            }
            match h {
                Handle::Vertex(_) if h.pinned(route) => {
                    let pin = Rect::from_center_size(at, vec2(11., 11.));
                    p.rect_filled(pin, 2., accent);
                    p.rect_stroke(
                        pin.shrink(2.),
                        1.,
                        Stroke::new(1., Color32::WHITE),
                        egui::StrokeKind::Inside,
                    );
                }
                Handle::Segment(_) => {
                    p.circle(at, 4., Color32::WHITE, Stroke::new(1.4, accent));
                    p.line_segment(
                        [at - vec2(2., 0.), at + vec2(2., 0.)],
                        Stroke::new(1., accent),
                    );
                    p.line_segment(
                        [at - vec2(0., 2.), at + vec2(0., 2.)],
                        Stroke::new(1., accent),
                    );
                }
                Handle::Vertex(i) => {
                    let first = i == 0;
                    let end = i + 1 == route.points.len();
                    let attached = (first || end) && route.targets[usize::from(end)].is_some();
                    let fill = if Some(i) == active || attached {
                        accent
                    } else {
                        Color32::WHITE
                    };
                    p.circle(at, 5., fill, Stroke::new(1.5, accent));
                    if attached {
                        p.circle_stroke(at, 3.5, Stroke::new(1., Color32::WHITE));
                    }
                }
            }
        }
    }
}

fn highlight(p: &egui::Painter, item: &Item, r: Rect, accent: Color32) {
    let line = Stroke::new(2., accent);
    let fill = accent.gamma_multiply(0.09);
    match item.kind {
        Kind::Ellipse => {
            p.add(egui::Shape::ellipse_filled(r.center(), r.size() / 2., fill));
            p.add(egui::Shape::ellipse_stroke(r.center(), r.size() / 2., line));
        }
        Kind::Diamond => {
            p.add(egui::Shape::convex_polygon(
                vec![
                    r.center_top(),
                    r.right_center(),
                    r.center_bottom(),
                    r.left_center(),
                ],
                fill,
                line,
            ));
        }
        _ => {
            p.rect(r, 6., fill, line, egui::StrokeKind::Middle);
        }
    }
}
