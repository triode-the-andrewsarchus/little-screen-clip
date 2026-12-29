//! Pick and paint the visible stroke. A halo knocks out the wire underneath
//! each crossing. An actual junction always has its own terminal.
use super::*;
use egui::Shape;

impl Board<'_> {
    pub(super) fn wire(&self, t: &Trace) {
        let selected = t.endpoints.iter().any(|e| self.trace.contains(e));
        let hovered = t.endpoints.iter().any(|e| self.hovered.contains(e));
        let active = selected || hovered;
        let scale = self.camera.scale as f32;
        let points = t
            .stroke()
            .iter()
            .map(|&pt| self.pos(pt))
            .collect::<Vec<_>>();
        if !self.rect.intersects(Rect::from_points(&points).expand(6.)) {
            return;
        }
        let accent = self.visual.selection.bg_fill;
        let base = t
            .bands
            .first()
            .copied()
            .map(rgb)
            .unwrap_or(self.visual.weak_text_color());
        let slim = (3.2 * scale).clamp(1.85, 5.);
        let width = slim + if active { 0.8 } else { 0. };
        let p = &self.p;
        let line = |w, c| p.add(Shape::line(points.clone(), (w, c)));
        let jacket = if active { width + 5.5 } else { width + 1.9 };
        line(
            jacket + (scale * 4.).clamp(2., 5.),
            self.visual.extreme_bg_color,
        );
        if active {
            line(jacket, accent);
        }
        if t.mating {
            pattern(
                p,
                &points,
                Stroke::new(slim, self.visual.strong_text_color()),
                6.,
                4.,
                0.,
            );
            return;
        }
        // A black core stays black in dark mode and white stays white on
        // paper. Only its outline changes with contrast.
        let edge = self.outline(base);
        line(width + 1.9, edge);
        line(width, base);
        for (n, band) in t.bands.iter().enumerate().skip(1) {
            let dash = (6. * scale).clamp(4., 10.);
            pattern(
                p,
                &points,
                Stroke::new(width, rgb(*band)),
                dash,
                dash * (t.bands.len() - 1) as f32,
                dash * n as f32,
            );
        }
    }

    pub(super) fn outline(&self, base: Color32) -> Color32 {
        let dim = base.intensity() < 0.39;
        if dim && self.visual.dark_mode {
            self.visual.strong_text_color().lerp_to_gamma(base, 0.26)
        } else if !dim && !self.visual.dark_mode {
            self.visual.text_color().lerp_to_gamma(base, 0.22)
        } else {
            self.visual.weak_text_color()
        }
    }
}

/// The dashed-line tessellator emits a shape per dash. Clip arbitrarily
/// distant off-screen runs before subdividing, even with manual coordinates.
fn pattern(p: &Painter, points: &[Pos2], stroke: Stroke, dash: f32, gap: f32, offset: f32) {
    let clip = p.clip_rect().expand(10.);
    if points.iter().all(|pt| clip.contains(*pt)) {
        p.extend(egui::Shape::dashed_line_with_offset(
            points,
            stroke,
            &[dash],
            &[gap],
            offset,
        ));
        return;
    }
    let mut from = 0.;
    for seg in points.windows(2) {
        let [a, b] = [seg[0], seg[1]];
        if clip.intersects(Rect::from_two_pos(a, b)) {
            let start = clip.clamp(a);
            let phase = (offset - from - start.distance(a)).rem_euclid(dash + gap);
            // At this zoom an elbow can be partly clipped. Its short,
            // diagonal samples can be left to the painter's clip rect.
            let ab = if a.x == b.x || a.y == b.y {
                [start, clip.clamp(b)]
            } else {
                [a, b]
            };
            if phase > gap {
                let len = ab[0].distance(ab[1]).min(phase - gap);
                p.line_segment([ab[0], ab[0] + (ab[1] - ab[0]).normalized() * len], stroke);
            }
            p.extend(egui::Shape::dashed_line_with_offset(
                &ab,
                stroke,
                &[dash],
                &[gap],
                phase,
            ));
        }
        from += a.distance(b);
    }
}
