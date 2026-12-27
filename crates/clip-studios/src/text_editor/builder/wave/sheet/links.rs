//! Marker chips and editable links occupy rails below the signal traces.
//! Mixed-case marker IDs remain visible for editing even if hidden in print.
use super::*;
use egui::epaint::CubicBezierShape;
use little_clip_core::diagram::wavejson::timing::Edge;

struct Path {
    points: Vec<Pos2>,
    tag: Rect,
}

impl Path {
    fn hit(&self, pt: Pos2) -> bool {
        self.tag.contains(pt)
            || self.points.windows(2).any(|pair| {
                let d = pair[1] - pair[0];
                let t = ((pt - pair[0]).dot(d) / d.length_sq().max(0.001)).clamp(0., 1.);
                (pair[0] + d * t).distance(pt) < 5.
            })
    }

    fn paint(&self, paint: &Painter, c: &WorkbenchColors, edge: &Edge, active: bool) {
        let ink = if active { c.accent } else { c.link };
        let stroke = Stroke::new(if active { 2.4 } else { 1.5 }, ink);
        let last = self.points.len() - 1;
        paint.line(
            self.points.clone(),
            Stroke::new(stroke.width + 2.5, c.recessed.gamma_multiply(0.84)),
        );
        paint.line(self.points.clone(), stroke);
        if edge.shape.ends_with('>') {
            arrow(paint, self.points[last], self.points[last - 1], stroke);
        }
        if edge.shape.starts_with('<') {
            arrow(paint, self.points[0], self.points[1], stroke);
        }
        if !edge.label.is_empty() {
            paint.rect_filled(self.tag, 3., c.recessed);
            let label = short(&edge.label, ((self.tag.width() - 8.) / 7.) as usize);
            paint.with_clip_rect(self.tag).text(
                self.tag.center(),
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(12.),
                ink,
            );
        }
    }
}

fn arrow(paint: &Painter, tip: Pos2, from: Pos2, stroke: Stroke) {
    let dir = (from - tip).normalized();
    let end = tip + dir * 10.;
    let tail = end + dir * 7.;
    let delta = dir.rot90() * 4.;
    paint.line(vec![tail + delta, end, tail - delta], stroke);
}

impl Grid {
    /// Put labels on the rail of an intervening lane, or in the space
    /// before the next trace. Interpolate on the actual routed polyline.
    fn link_label(&self, points: &[Pos2], from: usize, to: usize, text: &str) -> Rect {
        let (Some(&a), Some(&b)) = (points.first(), points.last()) else {
            return Rect::NOTHING;
        };
        if text.is_empty() {
            return Rect::NOTHING;
        }
        let mut width = text.chars().take(23).count() as f32 * 7. + 10.;
        let mut center = a.lerp(b, 0.5);
        if from == to {
            width = width.min((a.x - b.x).abs().max(80.) - 40.);
        } else {
            let first = from.min(to);
            let row = first + from.abs_diff(to) / 2;
            let y = if first == row {
                self.tracks[row].rect.bottom() + 8.
            } else {
                self.tracks[row].marker(0).y
            };
            if let Some(segment) = points.windows(2).find(|v| (v[0].y - y) * (v[1].y - y) < 0.) {
                let t = (y - segment[0].y) / (segment[1].y - segment[0].y);
                center = segment[0].lerp(segment[1], t);
            }
        }
        Rect::from_center_size(center, vec2(width, 18.))
    }

    fn path(&self, doc: &Document, edge: &Edge) -> Option<Path> {
        let point = |at: Cell| {
            let track = &self.tracks[at.row];
            (at.index < track.count).then(|| track.marker(at.index))
        };
        let (from, to) = (doc.location(edge.from)?, doc.location(edge.to)?);
        let (a, b) = (point(from)?, point(to)?);
        let center = a.lerp(b, 0.5);
        let shape = edge.shape.trim_matches(['<', '>']);
        let points = match shape {
            "-|" => vec![a, pos2(b.x, a.y), b],
            "|-" => vec![a, pos2(a.x, b.y), b],
            "-|-" => vec![a, pos2(center.x, a.y), pos2(center.x, b.y), b],
            "~" | "-~" | "~-" if a.y != b.y => {
                let left = if shape == "~-" { 0. } else { 0.7 };
                let right = if shape == "-~" { 1. } else { 0.3 };
                let ctrl = [
                    a,
                    pos2(a.lerp(b, left).x, a.y),
                    pos2(a.lerp(b, right).x, b.y),
                    b,
                ];
                CubicBezierShape::from_points_stroke(
                    ctrl,
                    false,
                    Color32::TRANSPARENT,
                    Stroke::NONE,
                )
                .flatten(Some(1.))
            }
            _ => vec![a, b],
        };
        let tag = self.link_label(&points, from.row, to.row, &edge.label);
        (points.len() > 1).then_some(Path { points, tag })
    }

    pub(super) fn link_hit(&self, timing: &Timing, pt: Pos2) -> Option<Hit> {
        if let Some(row) = self.row_at(pt) {
            let track = &self.tracks[row];
            let lane = &timing.doc.lanes[row];
            let index = track.index(pt.x);
            if lane.marker(index).is_some() && track.marker(index).distance(pt) < 11. {
                return Some(Hit::Marker(Cell { row, index }));
            }
            if track.wave().contains(pt)
                && let Some(start) = run_start(&lane.samples, index)
                && lane.samples[start].bus()
            {
                return None;
            }
        }
        timing
            .doc
            .edges
            .iter()
            .enumerate()
            .rev()
            .find_map(|(index, edge)| {
                self.path(&timing.doc, edge)
                    .filter(|path| path.hit(pt))
                    .map(|_| Hit::Edge(index))
            })
    }

    pub(super) fn links(
        &self,
        paint: &Painter,
        c: &WorkbenchColors,
        timing: &Timing,
        hover: Option<Hit>,
    ) {
        for (index, edge) in timing.doc.edges.iter().enumerate() {
            if let Some(path) = self.path(&timing.doc, edge) {
                let active = Some(index) == timing.edge || hover == Some(Hit::Edge(index));
                path.paint(paint, c, edge, active);
            }
        }
        for (row, track) in self.tracks.iter().enumerate() {
            if !track.rect.intersects(self.body) {
                continue;
            }
            let lane = &timing.doc.lanes[row];
            for (index, id) in lane.nodes.bytes().take(track.count).enumerate() {
                if id == b'.' {
                    continue;
                }
                let pos = track.marker(index);
                if !self.body.expand(12.).contains(pos) {
                    continue;
                }
                let cell = Cell { row, index };
                let active = hover == Some(Hit::Marker(cell))
                    || (timing.pane == Pane::Links && timing.cell == cell);
                let ink = if active { c.accent } else { c.link };
                paint.circle_filled(pos, 9., c.recessed);
                paint.circle_stroke(pos, 9., Stroke::new(if active { 2. } else { 1. }, ink));
                paint.text(
                    pos,
                    Align2::CENTER_CENTER,
                    char::from(id),
                    FontId::monospace(12.),
                    ink,
                );
            }
        }
    }
}
