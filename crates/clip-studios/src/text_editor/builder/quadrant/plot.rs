use super::*;
use clip_ui::ui_appearance::WorkbenchColors;

struct Plane {
    bounds: Rect,
    plots: Vec<Pos2>,
    labels: Vec<Rect>,
    names: Vec<Rect>,
}

fn point(r: Rect, pos: [f64; 2]) -> Pos2 {
    pos2(
        r.left() + r.width() * pos[0] as f32,
        r.bottom() - r.height() * pos[1] as f32,
    )
}

fn coordinates(r: Rect, pt: Pos2, snap: bool) -> [f64; 2] {
    let unit = if snap { 20. } else { 100. };
    [
        (pt.x - r.left()) / r.width(),
        (r.bottom() - pt.y) / r.height(),
    ]
    .map(|v| f64::from((v.clamp(0., 1.) * unit).round()) / f64::from(unit))
}

impl Plane {
    fn new(rect: Rect, chart: &Chart) -> Self {
        let r = rect.shrink2(vec2(
            (rect.width() * 0.12).min(100.),
            (rect.height() * 0.15).min(42.),
        ));
        let plots = chart.points.iter().map(|pt| point(r, pt.pos)).collect();
        Self {
            bounds: r,
            plots,
            labels: Vec::new(),
            names: Vec::new(),
        }
    }
    fn hit(&self, pt: Pos2, chart: &Chart) -> Option<Pick> {
        if let Some((i, _)) = self
            .plots
            .iter()
            .enumerate()
            .filter(|&(i, p)| p.distance(pt) <= chart.points[i].radius.max(10.) + 3.)
            .min_by(|(_, a), (_, b)| a.distance_sq(pt).total_cmp(&b.distance_sq(pt)))
        {
            return Some(Pick::from(i));
        }
        self.labels
            .iter()
            .position(|r| r.contains(pt))
            .map(Pick::from)
            .or_else(|| {
                self.names
                    .iter()
                    .position(|r| r.contains(pt))
                    .map(Pick::Link)
            })
    }
    fn background(&self, ui: &Ui, p: &AppPalette, r: Rect) {
        let c = WorkbenchColors::from_palette(p);
        let paint = ui.painter_at(r);
        paint.rect_filled(r, 5., c.recessed);
        let rect = self.bounds;
        for (i, corner) in [
            rect.right_top(),
            rect.left_top(),
            rect.left_bottom(),
            rect.right_bottom(),
        ]
        .into_iter()
        .enumerate()
        {
            paint.rect_filled(
                Rect::from_two_pos(corner, rect.center()),
                0.,
                c.recessed.lerp_to_gamma(drawing::series(p, i), 0.13),
            );
        }
        for i in 0..=10 {
            let t = i as f32 / 10.;
            let ink = if i == 5 {
                c.text_muted
            } else {
                c.text_muted.gamma_multiply(0.25)
            };
            let stroke = Stroke::new(if i == 5 { 1.5 } else { 1. }, ink);
            let pt = point(rect, [t.into(), t.into()]);
            paint.hline(rect.x_range(), pt.y, stroke);
            paint.vline(pt.x, rect.y_range(), stroke);
        }
    }
    fn captions(&mut self, ui: &Ui, chart: &Chart, c: &WorkbenchColors) {
        let r = self.bounds;
        let captions = [
            (r.left_bottom() + vec2(0., 19.), Align2::LEFT_CENTER),
            (r.right_bottom() + vec2(0., 19.), Align2::RIGHT_CENTER),
            (r.left_bottom() - vec2(9., 6.), Align2::RIGHT_CENTER),
            (r.left_top() + vec2(-9., 6.), Align2::RIGHT_CENTER),
            (r.right_top() + vec2(-11., 15.), Align2::RIGHT_CENTER),
            (r.left_top() + vec2(11., 15.), Align2::LEFT_CENTER),
            (r.left_bottom() + vec2(11., -15.), Align2::LEFT_CENTER),
            (r.right_bottom() - vec2(11., 15.), Align2::RIGHT_CENTER),
        ];
        for (i, (position, align)) in captions.into_iter().enumerate() {
            let name = &chart.headings[i].text;
            let n = if i == 2 || i == 3 {
                11
            } else {
                (r.width() / 18.) as usize
            };
            let label = if name.is_empty() {
                CAPTIONS[i].to_string()
            } else {
                short(name, n)
            };
            let ink = if chart.selected == Some(Pick::Link(i)) {
                c.accent
            } else if name.is_empty() {
                c.text_muted
            } else {
                c.text_secondary
            };
            let bounds = ui
                .painter()
                .text(position, align, label, FontId::proportional(13.), ink);
            self.names.push(bounds.expand(3.));
        }
    }
    fn markers(&mut self, ui: &Ui, chart: &Chart, p: &AppPalette) {
        let c = WorkbenchColors::from_palette(p);
        let paint = ui.painter();
        let mut avoid = self.names.clone();
        for (&pt, n) in self.plots.iter().zip(&chart.points) {
            avoid.push(Rect::from_center_size(pt, Vec2::splat(n.radius * 2. + 5.)));
        }
        for (i, (pt, n)) in self.plots.iter().zip(&chart.points).enumerate() {
            let selected = chart.selected == Some(Pick::from(i));
            let ink = n
                .color
                .as_deref()
                .map_or_else(|| drawing::series(p, i), clip_ui::hex_to_c32);
            paint.circle(*pt, n.radius, ink, Stroke::new(1.5, c.recessed));
            if selected {
                paint.circle_stroke(*pt, n.radius + 4., Stroke::new(2., c.accent));
            }
            let text = short(&n.name, (self.bounds.width() / 26.).min(22.) as usize);
            let galley = paint.layout_no_wrap(text, FontId::proportional(13.), c.text_primary);
            let label = placement(
                *pt,
                n.radius,
                galley.size() + vec2(12., 6.),
                self.bounds,
                &avoid,
            );
            avoid.push(label.expand(3.));
            self.labels.push(label);
            paint.rect(
                label,
                4.,
                c.raised,
                Stroke::new(1., if selected { c.accent } else { c.border_subtle }),
                StrokeKind::Inside,
            );
            paint.galley(label.center() - galley.size() * 0.5, galley, c.text_primary);
        }
    }
}

fn placement(center: Pos2, radius: f32, size: Vec2, bounds: Rect, avoid: &[Rect]) -> Rect {
    let gap = radius + 8.;
    let pads = Vec2::splat(gap) + size * 0.5;
    let mut best = (usize::MAX, Rect::NOTHING);
    for delta in [
        vec2(pads.x, 0.),
        vec2(-pads.x, 0.),
        vec2(0., -pads.y),
        vec2(0., pads.y),
        pads,
        -pads,
        vec2(-pads.x, pads.y),
        vec2(pads.x, -pads.y),
    ] {
        let c = bounds.shrink2(size * 0.5).clamp(center + delta);
        let rect = Rect::from_center_size(c, size);
        let cost = avoid
            .iter()
            .filter(|other| rect.intersects(**other))
            .count();
        if cost < best.0 {
            best = (cost, rect)
        }
        if cost == 0 {
            break;
        }
    }
    best.1
}

impl Chart {
    pub(super) fn plot(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
    ) -> Option<String> {
        let (r, response) = ui.allocate_exact_size(
            vec2(ui.available_width().max(100.), drawing::height(ui, view)),
            Sense::click_and_drag(),
        );
        let mut plane = Plane::new(r, self);
        let c = WorkbenchColors::from_palette(p);
        let pt = response
            .interact_pointer_pos()
            .or_else(|| response.hover_pos());
        plane.background(ui, p, r);
        plane.captions(ui, self, &c);
        let snap = view.snap || ui.input(|i| i.modifiers.shift);
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.drag = None
        }
        if let (Some((i, start)), Some(pt)) = (self.drag, pt) {
            let original = plane.plots[i];
            let pos = coordinates(plane.bounds, original + (pt - start), snap);
            self.values = pos.map(|n| n.to_string());
            plane.plots[i] = point(plane.bounds, pos);
            let mark = plane.plots[i];
            let cross = Stroke::new(1., c.accent);
            ui.painter().vline(mark.x, plane.bounds.y_range(), cross);
            ui.painter().hline(plane.bounds.x_range(), mark.y, cross);
            if response.drag_stopped() {
                self.drag = None;
                view.focus = Some(i.to_string());
                return Some(self.points[i].move_to(s, pos));
            }
        }
        plane.markers(ui, self, p);
        self.pointer(ui, &plane, &response, s, view, snap)
    }

    fn pointer(
        &mut self,
        ui: &Ui,
        plane: &Plane,
        response: &egui::Response,
        s: &str,
        view: &mut View,
        snap: bool,
    ) -> Option<String> {
        let pt = response
            .interact_pointer_pos()
            .or_else(|| response.hover_pos())?;
        let hit = plane.hit(pt, self);
        if response.clicked() || response.drag_started() {
            response.request_focus();
        }
        if response.drag_started()
            && let Some(at) = ui.input(|i| i.pointer.press_origin())
            && let Some(pick @ Pick::Port(port)) = plane.hit(at, self)
        {
            self.select(Some(pick));
            self.drag = Some((port.node, at));
        }
        if response.clicked() {
            self.select(hit);
            if hit.is_none()
                && plane.bounds.contains(pt)
                && (plain(&self.name) || response.double_clicked() && self.name.is_empty())
            {
                view.focus = Some(self.points.len().to_string());
                return Some(self.append(s, coordinates(plane.bounds, pt, snap)));
            }
        }
        self.hover(response, hit, coordinates(plane.bounds, pt, snap));
        None
    }
    fn hover(&self, r: &egui::Response, hit: Option<Pick>, target: [f64; 2]) {
        use egui::CursorIcon;
        let (cursor, help) = match hit {
            Some(Pick::Port(port)) => {
                let n = &self.points[port.node];
                (
                    CursorIcon::Grab,
                    format!("{}   ({}, {})", n.name, n.pos[0], n.pos[1]),
                )
            }
            Some(Pick::Link(i)) => (
                CursorIcon::PointingHand,
                format!("Rename {}", CAPTIONS[i].to_lowercase()),
            ),
            None => (
                CursorIcon::Crosshair,
                format!("X {:.2}   Y {:.2}", target[0], target[1]),
            ),
        };
        r.clone().on_hover_cursor(cursor).on_hover_text(help);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grid_respects_bottom_origin_and_distinct_labels_at_a_shared_position() {
        let r = Rect::from_min_size(pos2(40., 60.), vec2(480., 340.));
        let pt = point(r, [0.12, 0.84]);
        assert_eq!(coordinates(r, pt, false), [0.12, 0.84]);
        assert_eq!(coordinates(r, pt, true), [0.1, 0.85]);
        assert_eq!(coordinates(r, r.right_top(), false), [1., 1.]);
        let center = r.center();
        let size = vec2(88., 24.);
        let first = placement(center, 7., size, r, &[]);
        let second = placement(center, 7., size, r, &[first]);
        assert!(r.contains_rect(first) && r.contains_rect(second));
        assert!(!first.intersects(second));
    }
}
