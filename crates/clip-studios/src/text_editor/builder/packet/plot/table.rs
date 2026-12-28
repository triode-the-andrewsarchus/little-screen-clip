use super::*;

const ROW: f32 = 37.;

impl Packet {
    pub(in super::super) fn matches(&self) -> Vec<usize> {
        let query = self.query.trim().to_lowercase();
        let bit = query.parse::<usize>().ok();
        self.doc
            .fields
            .iter()
            .enumerate()
            .filter(|(_, f)| {
                query.is_empty()
                    || bit.is_some_and(|n| f.bits.contains(&n))
                    || f.label.to_lowercase().contains(&query)
            })
            .map(|(i, _)| i)
            .collect()
    }

    pub(super) fn table(
        &mut self,
        ui: &mut Ui,
        p: &AppPalette,
        size: Vec2,
        reveal: bool,
    ) -> Option<Edit> {
        let rows = self.matches();
        let colors = WorkbenchColors::from_palette(p);
        let (head, _) = ui.allocate_exact_size(vec2(size.x, 25.), Sense::hover());
        cells(
            ui.painter(),
            head,
            colors.text_secondary,
            ["Bit range", "Field", "Bits", "Source"],
        );
        let height = (size.y - 30.).max(65.);
        egui::ScrollArea::vertical()
            .id_salt("packet_fields")
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let size = vec2(ui.available_width(), (rows.len() as f32 * ROW).max(height));
                let (area, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
                if let Some(pos) = drawing::press(ui, &response)
                    && let Some(&i) = rows.get(((pos.y - area.top()) / ROW) as usize)
                {
                    self.select(i);
                    self.focus_name = response.double_clicked();
                }
                let painter = ui.painter_at(area);
                if rows.is_empty() {
                    painter.text(
                        area.center(),
                        Align2::CENTER_CENTER,
                        "No matching fields",
                        FontId::proportional(14.),
                        colors.text_secondary,
                    );
                }
                for (row, &i) in rows.iter().enumerate() {
                    let at = area.min + vec2(0., row as f32 * ROW);
                    let rect = Rect::from_min_size(at, vec2(area.width(), ROW - 2.));
                    if i == self.index && reveal {
                        ui.scroll_to_rect(rect, None);
                    }
                    if rect.intersects(painter.clip_rect()) {
                        let hover = response.hover_pos().is_some_and(|pt| rect.contains(pt));
                        self.line(&painter, p, rect, i, hover);
                    }
                }
                self.keys(ui, &response, Some(&rows))
            })
            .inner
    }

    fn line(&self, paint: &Painter, p: &AppPalette, r: Rect, i: usize, hover: bool) {
        let colors = WorkbenchColors::from_palette(p);
        let ink = drawing::series(p, i);
        let field = &self.doc.fields[i];
        let active = i == self.index;
        let fill = if active {
            colors.panel.lerp_to_gamma(ink, 0.26)
        } else if hover {
            colors.raised
        } else {
            colors.recessed
        };
        paint.rect_filled(r, 3., fill);
        if active {
            paint.rect_stroke(r, 3., Stroke::new(1.6, colors.accent), StrokeKind::Inside);
        }
        paint.vline(r.left() + 4., r.shrink(5.).y_range(), Stroke::new(3., ink));
        let range = address(&field.bits);
        let count = field.bits.len().to_string();
        let position = &self.doc.source[field.statement.start..field.number.end];
        cells(
            paint,
            r,
            colors.text_primary,
            [&range, field.name(), &count, position],
        );
    }
}

fn cells(p: &Painter, area: Rect, color: Color32, text: [&str; 4]) {
    let content = area.shrink2(vec2(12., 1.));
    let outside = content.width().min(480.) * 0.2;
    let (range, rest) = content.split_left_right_at_x(content.left() + outside);
    let (body, notation) = rest.split_left_right_at_x(content.right() - outside);
    let (label, width) = body.split_left_right_at_x(body.right() - outside * 0.6);
    for (r, value) in [range, label, width, notation].into_iter().zip(text) {
        fitted_line(Align2::LEFT_CENTER, p, r.shrink(2.), value, 14., color);
    }
}
