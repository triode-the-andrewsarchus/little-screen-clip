use super::*;
use numbers::compact_number;

impl Grid {
    pub(super) fn draw(
        &self,
        canvas: &Painter,
        p: &AppPalette,
        timing: &Timing,
        hover: Option<Hit>,
    ) {
        let c = WorkbenchColors::from_palette(p);
        canvas.rect_filled(self.visible, 5., c.recessed);
        let paint = canvas.with_clip_rect(self.body);
        let labels = canvas.with_clip_rect(Rect::from_min_max(
            pos2(self.visible.left(), self.body.top()),
            self.body.left_bottom(),
        ));
        labels.rect_filled(labels.clip_rect(), 0., c.panel);
        self.ruler(canvas, &c, &timing.doc);
        let head = timing
            .drag
            .as_ref()
            .and_then(|drag| drag.target)
            .or(match hover {
                Some(Hit::Cell(at) | Hit::Boundary(at) | Hit::Marker(at)) => Some(at),
                _ => None,
            });
        if let Some(at) = head {
            let track = &self.tracks[at.row];
            paint.vline(
                track.x(at.index),
                self.body.y_range(),
                Stroke::new(1.25, c.accent.gamma_multiply(0.64)),
            );
        }
        let mut captions = Vec::new();
        for (row, track) in self.tracks.iter().enumerate() {
            if track.rect.bottom() < self.body.top()
                || track.rect.top() > self.body.bottom() + GROUP
            {
                continue;
            }
            let lane = &timing.doc.lanes[row];
            let selected = row == timing.cell.row;
            let active = head.filter(|at| at.row == row);
            let ink = drawing::series(p, row).lerp_to_gamma(c.text_primary, 0.32);
            if selected {
                paint.rect_filled(track.rect, 0., c.accent.gamma_multiply(0.046));
                labels.rect_filled(track.rect, 0., c.accent.gamma_multiply(0.1));
            }
            let name_rect =
                Rect::from_x_y_ranges(labels.clip_rect().x_range(), track.rect.y_range());
            if track.group {
                self.group(canvas, &c, lane, track.rect.top());
            }
            track.name(&labels, name_rect, &c, lane, ink);
            labels.hline(
                name_rect.x_range(),
                track.rect.bottom(),
                Stroke::new(1., c.border_subtle),
            );
            paint.hline(
                self.body.x_range(),
                track.rect.bottom(),
                Stroke::new(1., c.border_subtle),
            );
            if lane.samples.is_empty() {
                let tip = if lane.editable() {
                    "Add a cell to start this lane"
                } else {
                    "Extended wave syntax  ·  Edit in Source"
                };
                paint.text(
                    pos2(self.body.left() + 14., track.rect.center().y),
                    Align2::LEFT_CENTER,
                    tip,
                    FontId::proportional(13.),
                    c.text_secondary,
                );
                continue;
            }
            if let Some(at) = active {
                paint.rect_filled(track.cell(at.index).shrink(1.), 3., c.hover);
            }
            let preview = timing
                .drag
                .as_ref()
                .filter(|drag| drag.start.row == row)
                .and_then(|drag| drag.preview.as_deref());
            let samples = preview.unwrap_or(&lane.samples);
            track.trace(&paint, p, &c, samples, ink, &mut captions);
        }
        self.selection(&paint, &c, timing, hover);
        self.links(&paint, &c, timing, hover);
        for caption in captions {
            caption.paint(&paint, &c);
        }
        self.feedback(&paint, &c, timing);
        canvas.vline(
            self.body.left(),
            self.visible.y_range(),
            Stroke::new(1., c.border),
        );
        canvas.rect_stroke(
            self.visible,
            5.,
            Stroke::new(1., c.border),
            StrokeKind::Inside,
        );
    }

    fn selection(&self, paint: &Painter, c: &WorkbenchColors, timing: &Timing, hover: Option<Hit>) {
        let selected = &self.tracks[timing.cell.row];
        if timing.pane != Pane::Signal && timing.edge.is_none() && selected.count > 0 {
            paint.rect_stroke(
                selected.cell(timing.cell.index).shrink(1.),
                4.,
                Stroke::new(1.5, c.accent),
                StrokeKind::Inside,
            );
        }
        if let Some(Hit::Boundary(at)) = hover {
            let track = &self.tracks[at.row];
            let x = track.x(at.index);
            paint.vline(
                x,
                track.wave().expand(5.).y_range(),
                Stroke::new(2.5, c.accent),
            );
            paint.circle_filled(pos2(x, track.wave().top() - 4.), 4., c.accent);
        }
    }

    fn feedback(&self, paint: &Painter, c: &WorkbenchColors, timing: &Timing) {
        let Some(drag) = &timing.drag else { return };
        let Some(target) = drag.target else { return };
        let start = &self.tracks[drag.start.row];
        let dest = &self.tracks[target.row];
        let ink = if timing.error.is_some() {
            c.warning
        } else {
            c.accent
        };
        match drag.motion {
            Motion::Reorder => {
                let y = if target.row > drag.start.row {
                    dest.rect.bottom()
                } else {
                    dest.rect.top()
                };
                paint.hline(self.body.x_range(), y, Stroke::new(3., ink));
            }
            Motion::Connect | Motion::Marker => {
                let point = dest.marker(target.index);
                paint.circle_stroke(point, 9., Stroke::new(1.5, ink));
                if target != drag.start {
                    drawing::drag_arrow(
                        paint,
                        start.marker(drag.start.index),
                        point,
                        Stroke::new(2.3, ink),
                    );
                }
            }
            Motion::Boundary => {
                paint.vline(
                    dest.x(target.index),
                    dest.rect.y_range(),
                    Stroke::new(2., ink),
                );
            }
            Motion::Paint(_) => {
                let range = start.cell(drag.start.index).union(dest.cell(target.index));
                paint.rect_filled(range, 3., ink.gamma_multiply(0.10));
                paint.rect_stroke(
                    range.shrink(1.),
                    3.,
                    Stroke::new(1.5, ink),
                    StrokeKind::Inside,
                );
            }
        }
    }

    fn group(&self, canvas: &Painter, c: &WorkbenchColors, lane: &Lane, y: f32) {
        let rect = Rect::from_x_y_ranges(self.visible.x_range(), y - GROUP..=y);
        let paint = canvas.with_clip_rect(rect.intersect(Rect::from_min_max(
            pos2(self.visible.left(), self.body.top()),
            self.visible.max,
        )));
        paint.rect_filled(rect, 0., c.raised);
        let label = lane
            .groups
            .iter()
            .map(|name| short(name, 36))
            .collect::<Vec<_>>()
            .join("   /   ");
        paint.text(
            rect.left_center() + vec2(12., 0.),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(13.),
            c.text_primary,
        );
    }

    fn ruler(&self, canvas: &Painter, c: &WorkbenchColors, doc: &Document) {
        let rect =
            Rect::from_x_y_ranges(self.visible.x_range(), self.visible.top()..=self.body.top());
        canvas.rect_filled(rect, 3., c.raised);
        canvas.text(
            rect.left_center() + vec2(12., 0.),
            Align2::LEFT_CENTER,
            "Signal",
            FontId::proportional(13.),
            c.text_secondary,
        );
        let area = Rect::from_min_max(pos2(self.body.left(), rect.top()), self.visible.max);
        let paint = canvas.with_clip_rect(area);
        let stride = (34. / self.unit).max(1.).log2().ceil().exp2();
        let first = ((area.left() - self.origin) / self.unit / stride).ceil();
        let count = (area.width() / self.unit / stride).ceil() as usize;
        for n in 0..=count.min(512) {
            let tick = (first + n as f32) * stride;
            let x = self.origin + tick * self.unit;
            if x > area.right() + 1. {
                break;
            }
            let label = compact_number(doc.tick + f64::from(tick), self.unit * stride);
            paint.text(
                pos2(x, rect.center().y - 2.),
                Align2::CENTER_CENTER,
                label,
                FontId::monospace(12.),
                c.text_secondary,
            );
            paint.vline(
                x,
                rect.bottom() - 6.0..=rect.bottom(),
                Stroke::new(1., c.text_muted),
            );
            paint.vline(x, self.body.y_range(), Stroke::new(1., c.border_subtle));
        }
        canvas.hline(rect.x_range(), self.body.top(), Stroke::new(1., c.border));
    }
}

impl Track {
    fn name(&self, paint: &Painter, rect: Rect, c: &WorkbenchColors, lane: &Lane, ink: Color32) {
        let center = rect.left_center();
        for dx in [9., 13.] {
            for dy in [-5., 0., 5.] {
                paint.circle_filled(center + vec2(dx, dy), 1.2, c.text_muted);
            }
        }
        paint.vline(center.x + 22., self.wave().y_range(), Stroke::new(3., ink));
        let width = rect.width() - 34.;
        let name = if lane.name.is_empty() {
            "Unnamed"
        } else {
            &lane.name
        };
        paint.text(
            center + vec2(31., -9.),
            Align2::LEFT_CENTER,
            short(name, (width / 7.6) as usize),
            FontId::monospace(13.),
            c.text_primary,
        );
        let detail = if lane.phase != 0. || lane.period != 1. {
            format!(
                "×{}   φ {}",
                compact_number(lane.period, 44.),
                compact_number(lane.phase, 44.)
            )
        } else {
            let kind = if lane.samples.iter().any(Sample::bus) {
                "Bus"
            } else if lane.wave.bytes().any(|code| b"pPnN".contains(&code)) {
                "Clock"
            } else if !lane.editable() {
                "Source"
            } else {
                "Logic"
            };
            format!("{kind}   ·   {}", lane.wave.chars().count())
        };
        paint.text(
            center + vec2(31., 10.),
            Align2::LEFT_CENTER,
            detail,
            FontId::proportional(12.),
            c.text_secondary,
        );
    }
}
