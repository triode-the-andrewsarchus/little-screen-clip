use super::*;
use canvas::Scene;
use egui::{Color32, Painter, Shape, epaint::CubicBezierShape};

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

pub(super) struct Plan {
    pub rects: Vec<Rect>,
    pub bounds: Rect,
    root: usize,
}

impl Plan {
    pub(super) fn new(nodes: &[Topic], root: usize) -> Self {
        let mut height = Vec::from_iter(nodes.iter().map(|n| n.size().y + 20.));
        for (i, node) in nodes.iter().enumerate().rev() {
            if !node.folded {
                height[i] = height[i].max(node.children.iter().map(|&c| height[c]).sum());
            }
        }
        let mut rects = vec![Rect::NOTHING; nodes.len()];
        rects[root] = Rect::from_center_size(Pos2::ZERO, nodes[root].size());
        let mut wings = [0.; 2];
        let mut left = vec![false; nodes.len()];
        // Stable wings keep a distant branch from crossing the entire map when a sibling gains a leaf or folds.
        for (ordinal, &child) in nodes[root].children.iter().enumerate() {
            left[child] = ordinal % 2 == 1;
            wings[usize::from(left[child])] += height[child];
        }
        for (i, node) in nodes.iter().enumerate() {
            if node.folded || !rects[i].is_finite() {
                continue;
            }
            let parent = rects[i];
            let mut tops = if i == root {
                wings.map(|sum| sum * -0.5)
            } else {
                [parent.center().y - height[i] * 0.5; 2]
            };
            for &child in &node.children {
                if i != root {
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
        Self {
            rects,
            root,
            bounds,
        }
    }
    pub(super) fn hit(&self, pt: Pos2) -> Option<usize> {
        self.rects.iter().position(|r| r.expand(4.).contains(pt))
    }
    fn routes(&self, scene: &Scene<'_>, tree: &Tree, p: &AppPalette) {
        let topics = &tree.topics;
        for (i, node) in topics.iter().enumerate().skip(self.root + 1) {
            let b = self.rects[i];
            if !b.is_finite() {
                continue;
            }
            let parent = node.parent.unwrap();
            let a = self.rects[parent];
            let left = b.left() < a.left();
            let start = topics[parent].anchor(a, left);
            let end = node.anchor(b, !left);
            let active = (i..node.end).contains(&tree.selected);
            let color = drawing::series(p, node.ink);
            let factor = if active {
                4.5
            } else if parent == self.root {
                3.8
            } else {
                2.
            };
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Handle {
    Child,
    Fold,
}

#[derive(Default)]
pub(super) struct Controls {
    pub add: Option<Pos2>,
    pub fold: Option<Pos2>,
}

impl Controls {
    pub fn hit(&self, pt: Pos2) -> Option<Handle> {
        [(self.add, Handle::Child), (self.fold, Handle::Fold)]
            .into_iter()
            .find_map(|(at, action)| at.filter(|p| p.distance(pt) < 12.).map(|_| action))
    }
    pub fn paint(&self, scene: &Scene<'_>, collapsed: bool, hover: Option<Handle>) {
        for (center, action) in [(self.add, Handle::Child), (self.fold, Handle::Fold)] {
            let Some(center) = center else {
                continue;
            };
            let hot = Some(action) == hover;
            let stroke = Stroke::new(if hot { 2.2 } else { 1.6 }, scene.colors.accent);
            let fill = scene
                .colors
                .raised
                .lerp_to_gamma(stroke.color, if hot { 0.22 } else { 0. });
            let paint = &scene.paint;
            paint.circle(center, 10., fill, stroke);
            if action == Handle::Child {
                paint.hline(center.x - 4.5..=center.x + 4.5, center.y, stroke);
                paint.vline(center.x, center.y - 4.5..=center.y + 4.5, stroke);
            } else {
                let dy = if collapsed { -2. } else { 2. };
                paint.add(Shape::line(
                    vec![
                        center + vec2(-4., -dy),
                        center + vec2(0., dy),
                        center + vec2(4., -dy),
                    ],
                    stroke,
                ));
            }
        }
    }
}

impl Plan {
    pub(super) fn controls(&self, tree: &Tree, scene: &Scene<'_>) -> Controls {
        let i = tree.selected;
        if !self.rects[i].is_finite()
            || scene.scale() < 0.55
            || tree.editor.is_some()
            || tree.drag.is_some()
        {
            return Controls::default();
        }
        let topic = &tree.topics[i];
        let r = scene.rect(self.rects[i]);
        let center = if i == self.root {
            r.center_top() - vec2(0., 14.)
        } else if self.rects[i].center().x < 0. {
            r.left_center() - vec2(13., 0.)
        } else {
            r.right_center() + vec2(13., 0.)
        };
        let delta = if topic.children.is_empty() {
            Vec2::ZERO
        } else if i == self.root {
            vec2(12., 0.)
        } else {
            vec2(0., 12.)
        };
        Controls {
            add: (tree.topics.len() < LIMIT).then_some(center - delta),
            fold: (!topic.children.is_empty()).then_some(center + delta),
        }
    }

    pub(super) fn draw(
        &self,
        scene: &Scene<'_>,
        tree: &Tree,
        p: &AppPalette,
        hover: Option<usize>,
    ) {
        scene.background();
        self.routes(scene, tree, p);
        for (i, topic) in tree.topics.iter().enumerate() {
            if !self.rects[i].is_finite() {
                continue;
            }
            let color = drawing::series(p, topic.ink);
            topic.paint(
                scene,
                self.rects[i],
                color,
                tree.selected == i,
                hover == Some(i),
            );
        }
    }

    pub(super) fn feedback(
        &self,
        scene: &Scene<'_>,
        tree: &Tree,
        p: &AppPalette,
        from: usize,
        at: Pos2,
        hover: Option<usize>,
    ) {
        let target = hover.filter(|&i| tree.target(from, i).is_ok());
        let (ink, caption) = if let Some(i) = target {
            let ink = scene.colors.success;
            let r = scene.rect(self.rects[i]).expand(5.);
            scene
                .paint
                .rect_stroke(r, 5., Stroke::new(2., ink), StrokeKind::Outside);
            (ink, format!("Under {}", short(&tree.topics[i].name, 25)))
        } else {
            let hint = hover
                .and_then(|i| tree.target(from, i).err())
                .unwrap_or("Drop on the new parent");
            (scene.colors.text_secondary, hint.to_owned())
        };
        let r = scene.rect(self.rects[from]);
        let side = if at.x > r.center().x {
            r.right_center()
        } else {
            r.left_center()
        };
        let end = target.map_or(at, |i| {
            let target = scene.rect(self.rects[i]).expand(5.);
            if target.center().x < r.center().x {
                target.right_center()
            } else {
                target.left_center()
            }
        });
        curve(scene, side, end, ink, 2.8);
        clip_ui::ui_ext::CanvasBadge {
            heading: &format!("Move {}", short(&tree.topics[from].name, 26)),
            value: Some(&caption),
            accent: Some(ink),
        }
        .paint(
            &scene.paint,
            at + vec2(14., -14.),
            Align2::LEFT_BOTTOM,
            scene.r,
            280.,
            p,
        );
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
            .lerp_to_gamma(ink, if selected { 0.27 } else { 0.11 });
        let stroke = Stroke::new(if selected || hover { 2.5 } else { 1.35 }, ink);
        if self.underline() {
            if selected || hover {
                scene.paint.rect_filled(r, 5., fill);
            }
            scene
                .paint
                .hline(r.x_range(), r.bottom() - 3. * scene.scale(), stroke);
        } else {
            glyph(&scene.paint, r, self.form, fill, stroke);
        }
        if selected && self.form as i32 == NODE_TYPE_CIRCLE {
            scene
                .paint
                .circle_stroke(r.center(), r.width() * 0.5 + 4., Stroke::new(1., ink));
        }
        if scene.scale() > 0.26 {
            scene.fitted_text(
                r.center(),
                short(&self.name, 21),
                scene.colors.text_primary,
                if self.parent.is_none() { 17. } else { 14. },
                r.width() * 0.82,
            );
        }
        if self.folded && scene.scale() > 0.4 {
            let center = r.center_bottom() + vec2(0., 4.);
            let dot = Rect::from_center_size(center, vec2(30., 16.));
            scene.paint.rect_filled(dot, 8., ink);
            let text = clip_ui::ui_ext::trace_ink(ink, scene.colors.recessed);
            scene.paint.text(
                center,
                Align2::CENTER_CENTER,
                format!("+{}", self.children.len()),
                FontId::proportional(11.),
                text,
            );
        }
    }
}

/// The chooser and the map paint the same symbols.
pub(super) fn glyph(paint: &Painter, r: Rect, form: usize, fill: Color32, stroke: Stroke) {
    match form as i32 {
        NODE_TYPE_CIRCLE => {
            paint.circle(r.center(), r.height().min(r.width()) * 0.5, fill, stroke);
        }
        NODE_TYPE_HEXAGON => {
            let v = vec2(r.height() * 0.28, 0.);
            paint.add(Shape::convex_polygon(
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
        NODE_TYPE_CLOUD | NODE_TYPE_BANG => {
            outline(paint, r, stroke, fill, form as i32 == NODE_TYPE_CLOUD)
        }
        NODE_TYPE_RECT => canvas::Shape::Box.paint(paint, r, fill, stroke, 0.4),
        _ => canvas::Shape::Round.paint(paint, r, fill, stroke, 1.),
    }
}

fn outline(paint: &Painter, r: Rect, stroke: Stroke, fill: Color32, cloud: bool) {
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
    paint.add(Shape::mesh(mesh));
    paint.add(Shape::closed_line(points, stroke));
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mixed_branches_have_distinct_boxes_and_folded_children_cannot_be_picked() {
        let mut tree = Tree::read(super::super::tests::IDEAS).unwrap();
        let plan = Plan::new(&tree.topics, 0);
        for (i, &r) in plan.rects.iter().enumerate() {
            assert!(!plan.rects[..i].iter().any(|other| r.intersects(*other)));
            assert_eq!(plan.hit(r.center()), Some(i));
        }
        tree.fold(1);
        let next = Plan::new(&tree.topics, 0);
        assert!(!next.rects[2].is_finite());
        assert!(next.rects[0].is_finite());
        assert!(next.bounds.height() < plan.bounds.height());
    }
}
