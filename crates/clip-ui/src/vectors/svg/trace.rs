//! Bounded outlines for selecting individual strokes in an interactive SVG.
//! Built beside the scene on the worker. Coordinates include ancestor transforms.
use egui::{
    Pos2, Rect,
    epaint::{CubicBezierShape, QuadraticBezierShape},
    pos2,
};
use usvg::tiny_skia_path::PathSegment;

#[derive(Default)]
pub struct Trace {
    pub strokes: Vec<Vec<Pos2>>,
    /// Bounds of filled parts in the same units as the stroke center lines.
    pub fills: Vec<Rect>,
}

impl Trace {
    /// Put drag handles just inside the longest open stroke, clear of the
    /// node and arrowhead. A renderer may emit the path backwards and keep
    /// the caption, arrowheads and shaft in separate SVG groups.
    pub fn connection_handles<'a>(
        traces: impl IntoIterator<Item = &'a Self>,
        screen: impl Fn(Pos2) -> Pos2,
        first_node: Option<Pos2>,
    ) -> Option<[Pos2; 2]> {
        let path = traces
            .into_iter()
            .flat_map(|t| &t.strokes)
            .filter(|p| p.len() > 1 && p.first() != p.last())
            .max_by(|a, b| {
                let span = |p: &[Pos2]| p[0].distance_sq(p[p.len() - 1]);
                span(a).total_cmp(&span(b))
            })?;
        let (mut a, mut b) = (screen(path[0]), screen(*path.last()?));
        let length = a.distance(b);
        if length < 26. {
            return None;
        }
        let inset = (length * 0.14).min(8.);
        a = toward(a, path.iter().copied().map(&screen), inset);
        b = toward(b, path.iter().rev().copied().map(&screen), inset);
        if first_node.is_some_and(|start| start.distance_sq(a) > start.distance_sq(b)) {
            std::mem::swap(&mut a, &mut b);
        }
        Some([a, b])
    }

    /// Follow the same worker-flattened geometry used for pointer picking.
    pub fn highlight(
        &self,
        paint: &egui::Painter,
        stroke: egui::Stroke,
        screen: impl Fn(Pos2) -> Pos2,
    ) {
        let ink = egui::Stroke::new(stroke.width + 2., stroke.color.gamma_multiply(0.68));
        for path in &self.strokes {
            let points = path.iter().copied().map(&screen).collect();
            paint.add(egui::Shape::line(points, ink));
        }
    }

    /// Keep a caption painted by the renderer legible even when an
    /// underlying path runs straight through it. The gap is in screen space.
    pub fn highlight_avoiding(
        &self,
        paint: &egui::Painter,
        stroke: egui::Stroke,
        screen: impl Fn(Pos2) -> Pos2,
        caption: Option<Rect>,
    ) {
        let rect = paint.clip_rect();
        let Some(avoid) = caption.filter(|r| r.intersects(rect)) else {
            self.highlight(paint, stroke, screen);
            return;
        };
        let (above, rest) = rect.split_top_bottom_at_y(avoid.top());
        let (middle, below) = rest.split_top_bottom_at_y(avoid.bottom());
        let (left, rest) = middle.split_left_right_at_x(avoid.left());
        let right = rest.split_left_right_at_x(avoid.right()).1;
        for clip in [above, below, left, right] {
            if clip.is_positive() {
                self.highlight(&paint.with_clip_rect(clip), stroke, &screen);
            }
        }
    }

    /// Test the closed silhouette of a node. An open path, a glyph or a
    /// small interior detail cannot decide whether the node contains a
    /// point. In those cases let the caller choose a fallback.
    pub fn encloses(&self, bounds: Rect, point: Pos2) -> Option<bool> {
        let body = bounds.shrink2(bounds.size() * 0.1);
        let border = self.strokes.iter().find(|path| {
            path.len() >= 4
                && path.first() == path.last()
                && Rect::from_points(path).contains_rect(body)
        })?;
        let mut inside = false;
        for side in border.windows(2) {
            let (a, b) = (side[0], side[1]);
            if crate::ui_ext::segment_hit(point, a, b).1 <= 0.25 {
                return Some(true);
            }
            // A half-open vertical span counts a shared vertex once.
            if (a.y > point.y) != (b.y > point.y) {
                let x = a.x + (b.x - a.x) * ((point.y - a.y) / (b.y - a.y));
                inside ^= point.x < x;
            }
        }
        Some(inside)
    }

    /// Distance to the painted center line or a filled label, in SVG units.
    pub fn distance(&self, point: Pos2) -> f32 {
        let outline = self
            .strokes
            .iter()
            .flat_map(|points| points.windows(2))
            .map(|pair| crate::ui_ext::segment_hit(point, pair[0], pair[1]).1);
        self.fills
            .iter()
            .map(|r| r.distance_sq_to_pos(point))
            .chain(outline)
            .fold(f32::INFINITY, f32::min)
            .sqrt()
    }

    pub(super) fn collect(group: &usvg::Group, remaining: &mut usize) -> Option<Self> {
        let mut result = Self::default();
        let mut allowance = (*remaining).min(4096);
        let initial = allowance;
        let mut todo = vec![group];
        while let Some(g) = todo.pop() {
            for child in g.children() {
                if allowance == 0 {
                    break;
                }
                match child {
                    usvg::Node::Group(sub) => todo.push(sub),
                    usvg::Node::Path(path) if path.is_visible() => result.add(path, &mut allowance),
                    _ => {}
                }
            }
        }
        *remaining -= initial - allowance;
        (!result.strokes.is_empty() || !result.fills.is_empty()).then_some(result)
    }

    fn add(&mut self, path: &usvg::Path, remaining: &mut usize) {
        if path.fill().is_some()
            && let Some(r) = path.abs_bounding_box()
        {
            self.fills.push(Rect::from_min_max(
                pos2(r.left(), r.top()),
                pos2(r.right(), r.bottom()),
            ));
            *remaining -= 1;
        }
        if path.stroke().is_none() {
            return;
        }
        let point = |mut p| {
            path.abs_transform().map_point(&mut p);
            pos2(p.x, p.y)
        };
        let mut points = vec![];
        for segment in path.data().segments() {
            if *remaining < 17 {
                break;
            }
            let last = points.last().copied().unwrap_or(Pos2::ZERO);
            let mut cost = 1;
            match segment {
                PathSegment::MoveTo(p) => {
                    if points.len() > 1 {
                        self.strokes.push(std::mem::take(&mut points));
                    }
                    points.clear();
                    points.push(point(p));
                }
                PathSegment::LineTo(p) => points.push(point(p)),
                PathSegment::QuadTo(a, b) => {
                    let curve = QuadraticBezierShape::from_points_stroke(
                        [last, point(a), point(b)],
                        false,
                        egui::Color32::TRANSPARENT,
                        egui::Stroke::NONE,
                    );
                    cost = 12;
                    points.extend((1..=cost).map(|i| curve.sample(i as f32 / cost as f32)));
                }
                PathSegment::CubicTo(a, b, c) => {
                    let curve = CubicBezierShape::from_points_stroke(
                        [last, point(a), point(b), point(c)],
                        false,
                        egui::Color32::TRANSPARENT,
                        egui::Stroke::NONE,
                    );
                    cost = 16;
                    points.extend((1..=cost).map(|i| curve.sample(i as f32 / cost as f32)));
                }
                PathSegment::Close => {
                    if let Some(start) = points.first().copied() {
                        points.push(start)
                    }
                }
            }
            *remaining -= cost;
        }
        if points.len() > 1 {
            self.strokes.push(points);
        }
    }
}

fn toward(end: Pos2, mut path: impl Iterator<Item = Pos2>, inset: f32) -> Pos2 {
    let point = path.find(|pt| pt.distance(end) >= inset).unwrap_or(end);
    end + (point - end).normalized() * inset
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vectors::svg::Geometry;
    #[test]
    fn handles_follow_the_shaft_and_the_authored_endpoint_order() {
        let trace = Trace {
            strokes: vec![
                vec![pos2(105., 8.), pos2(70., 8.), pos2(20., 8.)],
                vec![Pos2::ZERO, pos2(400., 100.), Pos2::ZERO],
                vec![pos2(107., 8.), pos2(103., 11.)],
            ],
            ..Default::default()
        };
        let pair = Trace::connection_handles([&trace], |p| p * 2., Some(Pos2::ZERO)).unwrap();
        assert_eq!(pair, [pos2(48., 16.), pos2(202., 16.)]);
        assert!(Trace::connection_handles([&trace], |p| p * 0.25, None).is_none());
    }
    #[test]
    fn highlights_preserve_a_native_caption_and_both_visible_ends() {
        let mut trace = Trace::default();
        trace.strokes.push(vec![pos2(10., 40.), pos2(100., 40.)]);
        let gap = Rect::from_min_max(pos2(30., 30.), pos2(80., 50.));
        let ctx = egui::Context::default();
        let output = crate::test_support::run_frame(&ctx, Default::default(), |ctx| {
            let pen = egui::Stroke::new(2., egui::Color32::BLUE);
            trace.highlight_avoiding(&ctx.debug_painter(), pen, |pt| pt, Some(gap));
        });
        let visible = |point| {
            output.shapes.iter().any(|item| {
                matches!(item.shape, egui::Shape::Path(_)) && item.clip_rect.contains(point)
            })
        };
        assert!(!visible(gap.center()));
        for end in &trace.strokes[0] {
            assert!(visible(*end));
        }
    }

    #[test]
    fn curves_and_zero_height_lines_use_their_transformed_strokes() {
        let tree=usvg::Tree::from_str(r#"<svg xmlns="http://www.w3.org/2000/svg" width="140" height="100"><g transform="translate(10 20) scale(2)"><g id="item-curve"><path fill="none" stroke="red" d="M0 0C0 40 40 40 40 0"/></g><g id="item-line"><path fill="none" stroke="blue" d="M0 0h40"/></g></g></svg>"#,&Default::default()).unwrap();
        let geometry = Geometry::with_traces(&tree, "item-", "item-");
        let curve = &geometry.traces["item-curve"];
        assert!(curve.distance(pos2(50., 80.)) < 0.01);
        assert!(curve.distance(pos2(50., 25.)) > 20.);
        assert!(geometry.groups.contains_key("item-line"));
        assert!(geometry.traces["item-line"].distance(pos2(50., 20.)) < 0.01);
    }
}
