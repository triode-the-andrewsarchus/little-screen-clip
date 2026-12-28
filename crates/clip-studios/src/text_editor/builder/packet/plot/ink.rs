use super::*;

struct Ink<'a> {
    paint: &'a Painter,
    palette: &'a AppPalette,
    colors: WorkbenchColors,
    grid: &'a Grid,
    editor: &'a Packet,
    hover: Option<Hit>,
}

impl Packet {
    pub(super) fn paint(
        &self,
        paint: &Painter,
        p: &AppPalette,
        grid: &Grid,
        shown: &Preview,
        hover: Option<Hit>,
    ) {
        let ink = Ink {
            paint,
            palette: p,
            colors: WorkbenchColors::from_palette(p),
            grid,
            editor: self,
            hover,
        };
        paint.rect_filled(paint.clip_rect(), 5., ink.colors.recessed);
        for lane in 0..grid.lanes {
            let band = grid.band(lane);
            if !band.expand(28.).intersects(paint.clip_rect()) {
                continue;
            }
            let first = lane * grid.columns;
            grid.ruler(
                paint,
                &ink.colors,
                band,
                first,
                self.doc.layout.numbers.then_some(0),
            );
            for (index, bits) in shown.ranges.iter().enumerate() {
                ink.field(lane, bits, Some(index));
            }
            if let Some(draft) = &shown.draft {
                ink.field(lane, draft, None);
            }
        }
        ink.grips(shown);
    }
}

impl Ink<'_> {
    fn field(&self, lane: usize, bits: &Range<usize>, index: Option<usize>) {
        let Some(rect) = self.grid.fragment(lane, bits.clone()) else {
            return;
        };
        if !self.paint.clip_rect().intersects(rect) {
            return;
        }
        let active = index == Some(self.editor.index) && self.editor.mode == Mode::Edit;
        let hovering = self.hover.map(Hit::index) == index && index.is_some();
        let target = matches!(self.editor.drag,Some(Drag::Move(i)) if i!=self.editor.index && index==Some(i));
        let color = index.map_or(self.colors.success, |i| drawing::series(self.palette, i));
        let fill = self
            .colors
            .raised
            .lerp_to_gamma(color, if active || hovering { 0.32 } else { 0.2 });
        let stroke = if target || index.is_none() {
            Stroke::new(2.5, self.colors.success)
        } else if active {
            Stroke::new(2.4, self.colors.accent)
        } else {
            Stroke::new(if hovering { 1.9 } else { 1. }, color)
        };
        self.paint
            .rect(rect.shrink(0.75), 3., fill, stroke, StrokeKind::Inside);
        if rect.width() >= 13. {
            self.caption(rect, bits, lane, index);
        }
    }

    fn caption(&self, r: Rect, bits: &Range<usize>, lane: usize, i: Option<usize>) {
        let label = match i {
            Some(i) if self.editor.mode == Mode::Edit && i == self.editor.index => {
                if self.editor.form.name.is_empty() {
                    "Unnamed"
                } else {
                    &self.editor.form.name
                }
            }
            Some(i) => self.editor.doc.fields[i].name(),
            None if self.editor.form.name.is_empty() => "New field",
            None => &self.editor.form.name,
        };
        let paint = self.paint.with_clip_rect(r.shrink(1.));
        let name = short(label, 100).replace(['\r', '\n'], " ");
        if r.width() < 42. {
            let mut job = egui::text::LayoutJob::simple_singleline(
                name,
                FontId::proportional((r.width() - 3.).clamp(10., 12.)),
                self.colors.text_primary,
            );
            job.wrap.max_width = r.height() - 6.;
            job.wrap.max_rows = 1;
            let text = paint.layout_job(job);
            let pos = r.center() + vec2(-text.size().y, text.size().x) * 0.5;
            paint.add(
                egui::epaint::TextShape::new(pos, text, self.colors.text_primary)
                    .with_angle(-std::f32::consts::FRAC_PI_2),
            );
            return;
        }
        let first = lane * self.grid.columns;
        let part = bits.start.max(first)..bits.end.min(first + self.grid.columns);
        let row = |dy: f32| r.shrink(5.).translate(vec2(0., dy));
        fitted_line(
            Align2::CENTER_CENTER,
            &paint,
            row(-9.),
            &name,
            if r.width() > 100. { 16. } else { 14. },
            self.colors.text_primary,
        );
        let detail = if part != *bits && r.width() > 100. {
            format!("{} of {} bits", part.len(), bits.len())
        } else if self.editor.doc.layout.numbers && r.width() > 157. {
            format!("{}   ·   {}", address(&part), units(part.len(), "bit"))
        } else {
            units(part.len(), "bit")
        };
        fitted_line(
            Align2::CENTER_CENTER,
            &paint,
            row(10.),
            &detail,
            12.,
            self.colors.text_secondary,
        );
        if part != *bits && r.width() > 70. {
            self.continuations(&paint, r, part.start > bits.start, part.end < bits.end);
        }
    }

    fn continuations(&self, p: &Painter, r: Rect, before: bool, after: bool) {
        let reverse = self.editor.doc.layout.reverse;
        for (active, left) in [(before, !reverse), (after, reverse)] {
            if !active {
                continue;
            }
            let side = if left { -1. } else { 1. };
            let x = r.center().x + side * (r.width() * 0.5 - 11.);
            let y = r.center().y;
            p.line(
                vec![pos2(x, y - 4.), pos2(x + side * 4., y), pos2(x, y + 4.)],
                Stroke::new(1.6, self.colors.text_secondary),
            );
        }
    }

    fn grips(&self, shown: &Preview) {
        if !self.editor.pending() {
            for bits in shown.ranges.iter().skip(1) {
                for (x, band) in self.grid.handles(bits.start) {
                    let handle = Rect::from_center_size(pos2(x, band.center().y), vec2(5., 17.));
                    self.paint.rect(
                        handle,
                        2.5,
                        self.colors.text_secondary,
                        Stroke::new(1., self.colors.raised),
                        StrokeKind::Inside,
                    );
                }
            }
        }
        match (self.editor.drag, self.hover) {
            (Some(Drag::Resize(at)), _) => self.grid.grip(self.paint, at, self.colors.accent),
            (Some(Drag::Move(i)), _) if i != self.editor.index => {
                self.insertion(&shown.ranges[i], i)
            }
            (_, Some(Hit::Resize(i))) => {
                self.grid
                    .grip(self.paint, shown.ranges[i].end, self.colors.accent)
            }
            _ if self.editor.mode == Mode::Split
                && let Some(split) = &shown.draft =>
            {
                self.grid.grip(self.paint, split.start, self.colors.success)
            }
            _ => (),
        }
    }

    fn insertion(&self, range: &Range<usize>, i: usize) {
        let before = i < self.editor.index;
        let at = if before { range.start } else { range.end };
        let lane = if before { at } else { at - 1 } / self.grid.columns;
        let band = self.grid.band(lane);
        let x = self.grid.x(at - lane * self.grid.columns);
        let color = self.colors.success;
        self.paint
            .vline(x, band.expand(6.).y_range(), Stroke::new(3., color));
        for y in [band.top() - 6., band.bottom() + 6.] {
            self.paint.circle_filled(pos2(x, y), 4., color);
        }
    }
}
