use super::*;
use egui::{Mesh, Painter, Shape, epaint::CubicBezierShape};

impl Dial {
    pub(super) fn paint(&self, paint: &Painter, p: &AppPalette, radar: &Radar, hover: Option<Hit>) {
        let colors = WorkbenchColors::from_palette(p);
        paint.rect_filled(self.rect, 6., colors.recessed);
        let active = radar.selected;
        self.grid(paint, &colors, radar);
        let row = active.series;
        let others = (0..radar.doc.curves.len()).filter(|&i| i != row);
        for index in others.chain([row]) {
            let color = drawing::series(p, index).lerp_to_gamma(colors.text_primary, 0.09);
            self.curve(paint, radar, index, color, &colors, hover);
        }
        for (index, &rect) in self.labels.iter().enumerate() {
            if rect.is_positive() {
                let axis = radar.axis_at(index);
                let selected = active.axis == axis || hover == Some(Hit::Axis(index));
                self.label(paint, &colors, radar, axis, rect, selected);
                for (point, slot) in radar.readouts(axis, rect) {
                    let color = drawing::series(p, point.series);
                    let value = radar.visible_score(point);
                    let outside =
                        !(radar.doc.data.options.min..=radar.doc.maximum).contains(&value);
                    let ink = if outside { colors.warning } else { color };
                    paint.with_clip_rect(slot).text(
                        slot.center(),
                        Align2::CENTER_CENTER,
                        compact_number(value, slot.width()),
                        FontId::monospace(12.),
                        ink,
                    );
                }
            }
        }
        if let Some(Drag::Axis { location, over }) = radar.drag {
            let start = self.at(active.axis, 1.);
            let tip = over
                .map(|i| self.labels[i])
                .filter(|r| r.contains(location))
                .map_or(location, |r| r.expand(4.).clamp(start));
            drawing::drag_arrow(paint, start, tip, Stroke::new(1.8, colors.accent));
        }
    }

    fn grid(&self, paint: &Painter, colors: &WorkbenchColors, radar: &Radar) {
        let opts = &radar.doc.data.options;
        let polygon = opts.graticule == "polygon";
        let ticks = opts.ticks.clamp(0., 32.);
        let ring = |scale: f32, stroke: Stroke| {
            if polygon {
                let path = self
                    .directions
                    .iter()
                    .map(|dir| self.center + *dir * (scale * self.radius))
                    .collect();
                paint.add(Shape::closed_line(path, stroke));
            } else {
                paint.circle_stroke(self.center, self.radius * scale, stroke);
            }
        };
        let n = ticks.ceil() as usize;
        for i in 1..=n {
            let t = (i as f64 / ticks).min(1.) as f32;
            ring(t, Stroke::new(if i == n { 1.5 } else { 1. }, colors.border));
        }
        for (axis, dir) in self.directions.iter().enumerate() {
            let active = radar.axis_at(axis) == radar.selected.axis;
            let ink = if active { colors.accent } else { colors.border };
            paint.line_segment(
                [self.center, self.center + self.radius * *dir],
                Stroke::new(if active { 1.8 } else { 1. }, ink),
            );
        }
        let step = self.radius / ticks.max(1.) as f32;
        let every = (18. / step).ceil().max(1.) as usize;
        for i in (1..n).step_by(every) {
            let t = (i as f64 / ticks) as f32;
            let at = self.at(0, t);
            let blocked = (0..radar.doc.curves.len()).any(|series| {
                let score = radar.visible_score(Point {
                    series,
                    axis: radar.axis_at(0),
                });
                at.distance(self.at(0, radar.doc.extent.fraction(score))) < 18.
            });
            if blocked || self.directions.len() > 10 {
                continue;
            }
            let label = compact_number(radar.doc.extent.value(t), 40.);
            let size = vec2(7. * label.len() as f32 + 6., 15.);
            paint.rect_filled(Rect::from_center_size(at, size), 4., colors.recessed);
            paint.text(
                at,
                Align2::CENTER_CENTER,
                label,
                FontId::monospace(11.),
                colors.text_secondary,
            );
        }
        paint.circle_filled(self.center, 2.5, colors.text_secondary);
    }

    fn curve(
        &self,
        paint: &Painter,
        radar: &Radar,
        series: usize,
        color: Color32,
        colors: &WorkbenchColors,
        hover: Option<Hit>,
    ) {
        let active = series == radar.selected.series;
        let points: Vec<_> = (0..self.directions.len())
            .map(|i| {
                let point = Point {
                    series,
                    axis: radar.axis_at(i),
                };
                self.at(i, radar.doc.extent.fraction(radar.visible_score(point)))
            })
            .collect();
        let path = if radar.doc.data.options.graticule == "polygon" {
            points.clone()
        } else {
            smooth(&points)
        };
        // A radar trace can be concave. Triangles to the origin keep its
        // interior translucent without filling the convex hull of the data.
        let mut mesh = Mesh::default();
        let tint = color.gamma_multiply(if active { 0.19 } else { 0.09 });
        mesh.colored_vertex(self.center, tint);
        for (i, &point) in path.iter().enumerate() {
            mesh.colored_vertex(point, tint);
            let next = (i + 1) % path.len();
            mesh.add_triangle(0, i as u32 + 1, next as u32 + 1);
        }
        paint.add(Shape::mesh(mesh));
        let outline = Stroke::new(if active { 2.7 } else { 1.8 }, color);
        paint.add(Shape::closed_line(path, outline));
        for (i, pos) in points.into_iter().enumerate() {
            let point = Point {
                series,
                axis: radar.axis_at(i),
            };
            let selected = point == radar.selected || hover == Some(Hit::Score(point));
            if selected {
                paint.circle_filled(pos, 11., colors.panel);
                paint.circle_stroke(pos, 10., Stroke::new(1.7, color));
            }
            let radius = if active || selected { 5.1 } else { 4.2 };
            paint.circle(pos, radius, color, Stroke::new(1.3, colors.panel));
        }
    }

    fn label(
        &self,
        paint: &Painter,
        c: &WorkbenchColors,
        radar: &Radar,
        axis: usize,
        r: Rect,
        selected: bool,
    ) {
        if selected {
            paint.rect(
                r,
                5.,
                c.panel,
                Stroke::new(1.4, c.accent),
                StrokeKind::Inside,
            );
        }
        let name = &radar.doc.data.axes[axis].label;
        let size = if self.directions.len() > 8 { 12. } else { 14. };
        let mut caption = name.clone();
        let font = FontId::proportional(size);
        let width = r.width() - 8.;
        let inset = if r.height() > 28. { 7. } else { 0. };
        if paint
            .layout_no_wrap(caption.clone(), font.clone(), c.text_primary)
            .size()
            .x
            > width
        {
            caption = short(name, (width / size * 1.45).max(1.) as usize);
        }
        let paint = paint.with_clip_rect(r);
        paint.text(
            r.center() - vec2(0., inset),
            Align2::CENTER_CENTER,
            caption,
            font,
            c.text_primary,
        );
    }
}

impl Radar {
    fn axis_at(&self, i: usize) -> usize {
        if let Some(Drag::Axis {
            over: Some(target), ..
        }) = self.drag
        {
            if i == target {
                return self.selected.axis;
            }
            if i == self.selected.axis {
                return target;
            }
        }
        i
    }
}

// Match Mermaid's default curved grid interpolation at the control points.
// Custom theme and curvature settings remain visible in Rendered.
fn smooth(points: &[Pos2]) -> Vec<Pos2> {
    let n = points.len();
    let mut path = Vec::with_capacity(n * 12);
    for i in 0..n {
        let a = points[i];
        let b = points[(i + 1) % n];
        let c1 = a + (b - points[(i + n - 1) % n]) * 0.17;
        let c2 = b - (points[(i + 2) % n] - a) * 0.17;
        let segment = CubicBezierShape::from_points_stroke(
            [a, c1, c2, b],
            false,
            Color32::TRANSPARENT,
            Stroke::NONE,
        );
        path.extend((0..12).map(|j| segment.sample(j as f32 / 12.)));
    }
    path
}
