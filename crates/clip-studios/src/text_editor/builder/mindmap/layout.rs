use super::*;
use canvas::Scene;
use egui::{Color32, Shape, epaint::CubicBezierShape};

impl Topic {
    fn underline(&self) -> bool {
        self.form as i32 == NODE_TYPE_DEFAULT && self.parent.is_some()
    }
    fn anchor(&self, r: Rect, left: bool) -> Pos2 {
        let x = if left { r.left() } else { r.right() };
        pos2(
            x,
            if self.underline() {
                r.bottom() - 3.
            } else {
                r.center().y
            },
        )
    }
    fn size(&self) -> Vec2 {
        let width = (self.name.chars().take(21).count() as f32 * 8. + 27.).max(80.);
        match self.form as i32 {
            NODE_TYPE_CIRCLE => Vec2::splat(width.clamp(88., 128.)),
            NODE_TYPE_HEXAGON | NODE_TYPE_BANG | NODE_TYPE_CLOUD => vec2(width + 30., 68.),
            _ => vec2(width, 46.),
        }
    }
}

struct Plan {
    rects: Vec<Rect>,
    ink: Vec<usize>,
    bounds: Rect,
}

impl Plan {
    fn new(nodes: &[Topic]) -> Self {
        let mut height = Vec::from_iter(nodes.iter().map(|n| n.size().y + 20.));
        for (i, node) in nodes.iter().enumerate().rev() {
            if !node.folded {
                height[i] = height[i].max(node.children.iter().map(|&c| height[c]).sum());
            }
        }
        let mut rects = vec![Rect::NOTHING; nodes.len()];
        let mut ink = vec![0; nodes.len()];
        rects[0] = Rect::from_center_size(Pos2::ZERO, nodes[0].size());
        let mut wings = [0.; 2];
        let mut left = vec![false; nodes.len()];
        for (index, &child) in nodes[0].children.iter().enumerate() {
            left[child] = wings[1] < wings[0];
            wings[usize::from(left[child])] += height[child];
            ink[child] = index + 1;
        }
        for (i, node) in nodes.iter().enumerate() {
            if node.folded || !rects[i].is_finite() {
                continue;
            }
            let parent = rects[i];
            let mut tops = if i == 0 {
                wings.map(|sum| sum * -0.5)
            } else {
                [parent.center().y - height[i] * 0.5; 2]
            };
            for &child in &node.children {
                if i != 0 {
                    ink[child] = ink[i];
                    left[child] = left[i];
                }
                let top = &mut tops[usize::from(left[child])];
                let size = nodes[child].size();
                let gap = 54. + size.x * 0.5;
                let x = if left[child] {
                    parent.left() - gap
                } else {
                    parent.right() + gap
                };
                let center = pos2(x, *top + height[child] * 0.5);
                rects[child] = Rect::from_center_size(center, size);
                *top += height[child];
            }
        }
        let bounds = rects
            .iter()
            .copied()
            .fold(Rect::NOTHING, Rect::union)
            .expand(24.);
        Self { rects, ink, bounds }
    }
    fn hit(&self, pt: Pos2) -> Option<usize> {
        self.rects.iter().position(|r| r.expand(4.).contains(pt))
    }
    fn routes(&self, scene: &Scene<'_>, topics: &[Topic], p: &AppPalette) {
        for (i, node) in topics.iter().enumerate().skip(1) {
            let b = self.rects[i];
            if !b.is_finite() {
                continue;
            }
            let parent = node.parent.unwrap();
            let a = self.rects[parent];
            let left = b.left() < a.left();
            let start = topics[parent].anchor(a, left);
            let end = node.anchor(b, !left);
            let color = drawing::series(p, self.ink[i]);
            let factor = if parent == 0 { 3.8 } else { 2. };
            curve(scene, scene.xy(start), scene.xy(end), color, factor);
        }
    }
}

fn curve(scene: &Scene<'_>, a: Pos2, b: Pos2, color: Color32, width: f32) {
    let x = (a.x + b.x) * 0.5;
    scene.paint.add(CubicBezierShape::from_points_stroke(
        [a, pos2(x, a.y), pos2(x, b.y), b],
        false,
        Color32::TRANSPARENT,
        Stroke::new((width * scene.scale()).max(1.), color),
    ));
}

impl Plan {
    fn draw(
        &self,
        scene: &Scene<'_>,
        tree: &Tree,
        p: &AppPalette,
        response: &egui::Response,
        point: Option<Pos2>,
        hover: Option<usize>,
    ) {
        scene.background();
        self.routes(scene, &tree.topics, p);
        for (i, item) in tree.topics.iter().enumerate() {
            if self.rects[i].is_finite() {
                let color = drawing::series(p, self.ink[i]);
                item.paint(
                    scene,
                    self.rects[i],
                    color,
                    tree.selected == i,
                    hover == Some(i),
                );
            }
        }
        if let Some(i) = hover {
            response
                .clone()
                .on_hover_cursor(egui::CursorIcon::Grab)
                .on_hover_text(tree.topics[i].name.clone());
        }
        if let (Some(from), Some(pt)) = (tree.drag, point) {
            let allowed = hover.is_some_and(|to| tree.target(from, to).is_ok());
            let ink = if allowed {
                scene.colors.success
            } else {
                scene.colors.text_muted
            };
            curve(scene, scene.xy(self.rects[from].center()), pt, ink, 3.);
            if let Some(to) = hover.filter(|_| allowed) {
                scene.paint.rect_stroke(
                    scene.rect(self.rects[to]).expand(7.),
                    6.,
                    Stroke::new(2., ink),
                    StrokeKind::Outside,
                );
            }
        }
    }
}

impl Tree {
    pub(super) fn canvas(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
    ) -> Option<String> {
        let plan = Plan::new(&self.topics);
        let (r, response) = ui.allocate_exact_size(
            vec2(ui.available_width().max(1.), drawing::height(ui, view)),
            Sense::click_and_drag(),
        );
        view.update_rect(ui, &response, plan.bounds);
        if std::mem::take(&mut self.reveal) {
            let selected = view.scene(ui, r, p).rect(plan.rects[self.selected]);
            if !r.contains_rect(selected) {
                view.pan(r.center() - selected.center());
            }
        }
        let point = response
            .interact_pointer_pos()
            .or_else(|| response.hover_pos());
        let hit = |pt| plan.hit(view.world(pt, r));
        let hover = point.filter(|&pt| r.contains(pt)).and_then(hit);
        if response.clicked() || response.drag_started() {
            response.request_focus();
        }
        if response.drag_started() {
            self.drag = ui.input(|i| i.pointer.press_origin()).and_then(hit);
        }
        if let Some(i) = hover.filter(|_| response.clicked()) {
            self.select(i);
            if response.double_clicked() {
                self.fold(i);
                view.reset();
            }
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.drag = None
        }
        if response.dragged() && self.drag.is_none() {
            view.pan(response.drag_delta());
        }
        let scene = view.scene(ui, r, p);
        plan.draw(&scene, self, p, &response, point, hover);
        if response.drag_stopped() {
            let from = self.drag.take()?;
            return self.move_to(s, from, hover?, view);
        }
        None
    }
}

impl Topic {
    fn paint(&self, scene: &Scene<'_>, rect: Rect, ink: Color32, selected: bool, hover: bool) {
        let r = scene.rect(rect);
        if !scene.r.intersects(r) {
            return;
        }
        let fill = scene
            .colors
            .recessed
            .lerp_to_gamma(ink, if selected { 0.25 } else { 0.115 });
        let stroke = Stroke::new(if selected || hover { 2.5 } else { 1.25 }, ink);
        let color = scene.colors.text_primary;
        let form = self.form as i32;
        match form {
            NODE_TYPE_CIRCLE => {
                scene
                    .paint
                    .circle(r.center(), r.width() * 0.5, fill, stroke);
            }
            NODE_TYPE_HEXAGON => {
                let v = vec2(r.height() * 0.28, 0.);
                scene.paint.add(Shape::convex_polygon(
                    vec![
                        r.left_center(),
                        r.left_top() + v,
                        r.right_top() - v,
                        r.right_center(),
                        r.right_bottom() - v,
                        r.left_bottom() + v,
                    ],
                    fill,
                    stroke,
                ));
            }
            NODE_TYPE_CLOUD | NODE_TYPE_BANG => self.outline(scene, r, stroke, fill),
            NODE_TYPE_DEFAULT if self.underline() => {
                if selected || hover {
                    scene.paint.rect_filled(r, 5., fill);
                }
                scene
                    .paint
                    .hline(r.x_range(), r.bottom() - 3. * scene.scale(), stroke);
            }
            _ => {
                let radius = if form == NODE_TYPE_RECT { 2. } else { 12. };
                scene
                    .paint
                    .rect(r, radius, fill, stroke, StrokeKind::Inside);
            }
        }
        if selected && form == NODE_TYPE_CIRCLE {
            scene
                .paint
                .circle_stroke(r.center(), r.width() * 0.5 + 4., Stroke::new(1., ink));
        }
        if scene.scale() > 0.26 {
            scene.fitted_text(
                r.center(),
                short(&self.name, 21),
                color,
                if self.parent.is_none() { 17. } else { 14. },
                r.width() * 0.82,
            );
        }
        if self.folded {
            let center = r.right_top();
            scene.paint.circle_filled(center, 10., ink);
            scene.paint.text(
                center,
                Align2::CENTER_CENTER,
                self.children.len().to_string(),
                FontId::proportional(12.),
                scene.colors.recessed,
            );
        }
    }
    fn outline(&self, scene: &Scene<'_>, r: Rect, stroke: Stroke, fill: Color32) {
        let cloud = self.form as i32 == NODE_TYPE_CLOUD;
        let count = if cloud { 96 } else { 24 };
        let mut points = Vec::new();
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(r.center(), fill);
        for i in 0..count {
            let angle = i as f32 * std::f32::consts::TAU / count as f32;
            let radius = if cloud {
                0.93 + 0.07 * (angle * 8.).cos()
            } else if i % 2 == 0 {
                1.
            } else {
                0.81
            };
            let pt = r.center() + Vec2::angled(angle) * r.size() * (radius * 0.5);
            points.push(pt);
            mesh.colored_vertex(pt, fill);
            mesh.add_triangle(0, i + 1, (i + 1) % count + 1);
        }
        scene.paint.add(Shape::mesh(mesh));
        scene.paint.add(Shape::closed_line(points, stroke));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mixed_branches_have_distinct_boxes_and_folded_children_cannot_be_picked() {
        let mut tree = Tree::read(super::super::tests::IDEAS).unwrap();
        let plan = Plan::new(&tree.topics);
        for (i, &r) in plan.rects.iter().enumerate() {
            assert!(!plan.rects[..i].iter().any(|other| r.intersects(*other)));
            assert_eq!(plan.hit(r.center()), Some(i));
        }
        tree.fold(1);
        let next = Plan::new(&tree.topics);
        assert!(!next.rects[2].is_finite());
        assert!(next.rects[0].is_finite());
        assert!(next.bounds.height() < plan.bounds.height());
    }
}
