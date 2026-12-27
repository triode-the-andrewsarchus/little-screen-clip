//! Component headings use the same mating geometry as the parts bench.
//! At overview scale keep the designator readable and hide fine print first.
use super::*;
use clip_harness::layout::Port;

impl Board<'_> {
    pub(super) fn block(&self, ui: &Ui, m: &Model, i: usize, b: &Block) {
        let rect = self.camera.screen_rect(b.rect, self.rect);
        if !self.rect.intersects(rect) {
            return;
        }
        let scale = self.camera.scale as f32;
        let accent = self.visual.selection.bg_fill;
        let selected = self.selected == Some(b.body)
            || b.ports.iter().any(|t| Some(t.endpoint) == self.selected);
        let cable = matches!(b.body, Endpoint::Cable { .. });
        let tint = if cable {
            accent
        } else {
            self.visual.text_color()
        };
        let border = if self.blocked == Some(i) {
            Stroke::new(2., self.visual.error_fg_color)
        } else if selected || self.hit.header == Some(i) {
            Stroke::new(2., accent)
        } else {
            Stroke::new(1., tint.gamma_multiply(0.36))
        };
        self.p
            .rect(rect, 6., self.visual.panel_fill, border, StrokeKind::Inside);
        let p = self.p.with_clip_rect(rect.shrink(1.5));
        let head = Rect::from_min_size(rect.min, vec2(rect.width(), HEADER * scale));
        p.rect_filled(
            head,
            4.,
            tint.gamma_multiply(if cable { 0.15 } else { 0.07 }),
        );
        self.heading(ui, m, &p, b, head);
        if b.folded {
            let row = Rect::from_min_max(head.left_bottom(), rect.max);
            label(
                &p,
                row.shrink2(vec2(10. * scale, 0.)),
                "Bundled",
                12. * scale,
                accent,
            );
        } else if scale > 0.24 {
            for (j, port) in b.ports.iter().enumerate() {
                let c = self.pos(b.center(j));
                let row = Rect::from_center_size(c, vec2(rect.width(), ROW * scale));
                if row.intersects(self.rect) {
                    self.row(&p, row, port, j);
                }
            }
        }
    }

    fn heading(&self, ui: &Ui, m: &Model, p: &Painter, b: &Block, head: Rect) {
        let s = self.camera.scale as f32;
        let fg = self.visual.strong_text_color();
        if s < 0.42 {
            label(p, head.shrink(2.), &b.name, 10., fg);
            return;
        }
        let icon =
            Rect::from_center_size(head.left_center() + vec2(26. * s, 0.), vec2(41., 42.) * s);
        if let Endpoint::Connector(index) = b.body
            && let Some(def) = m.part(index).definition()
        {
            faces::thumbnail(ui, icon, def, m.part(index).gender());
        } else {
            self.symbol(b, icon);
        }
        let title = head.min + vec2(51., 3.) * s;
        let center = pos2(head.right() - 6. * s, head.center().y + 1. * s);
        let top = Rect::from_min_max(title, center);
        label(p, top, &b.name, (s * 16.).max(10.), fg);
        let caption = Rect::from_min_max(
            pos2(title.x, center.y),
            pos2(center.x, head.bottom() - 3. * s),
        );
        label(
            p,
            caption,
            &b.subtitle,
            (s * 11.8).max(8.5),
            self.visual.text_color(),
        );
    }

    fn symbol(&self, b: &Block, icon: Rect) {
        let s = self.camera.scale as f32;
        let c = icon.center();
        let ink = self.visual.text_color();
        let rim = self.visual.weak_text_color();
        if matches!(b.body, Endpoint::Cable { .. }) {
            self.p
                .circle(c, 16. * s, self.visual.extreme_bg_color, (1.8 * s, rim));
            let n = b.ports.len().min(6);
            for (i, core) in b.ports.iter().take(n).enumerate() {
                let turn = std::f32::consts::TAU * i as f32 / n as f32;
                let v = egui::Vec2::angled(turn - std::f32::consts::FRAC_PI_2);
                let r = if n > 1 { 8. * s } else { 0. };
                let color = core.bands.first().copied().map(rgb).unwrap_or(rim);
                self.p.circle(
                    c + v * r,
                    (if n > 4 { 3.6 } else { 5.0 }) * s,
                    color,
                    (s, self.outline(color)),
                );
            }
        } else if b.ports.len() == 1 {
            self.p.line_segment(
                [c - vec2(16., 0.) * s, c + vec2(16., 0.) * s],
                (3. * s, rim),
            );
            self.p.circle(c, 6. * s, ink, (1.5 * s, rim));
        } else {
            let r = Rect::from_center_size(c, vec2(34., 25.) * s);
            self.p.rect(
                r,
                3.,
                self.visual.extreme_bg_color,
                (1.4 * s, rim),
                StrokeKind::Inside,
            );
            let n = b.ports.len().min(6);
            let w = n.div_ceil(2).max(2);
            for i in 0..n {
                let row = if n <= 2 {
                    0.
                } else if i < w {
                    -5.
                } else {
                    5.
                };
                let x = (i % w) as f32 * 10. - (w - 1) as f32 * 5.;
                self.p.circle_filled(c + vec2(x, row) * s, 2.6 * s, ink);
            }
        }
    }

    fn row(&self, p: &Painter, row: Rect, port: &Port, i: usize) {
        let e = port.endpoint;
        let hover = self.hit.port == Some(e);
        let active = self.trace.contains(&e) || self.hovered.contains(&e);
        let s = self.camera.scale as f32;
        let ink = self.visual.strong_text_color();
        let accent = self.visual.selection.bg_fill;
        if active || hover {
            p.rect_filled(
                row,
                1.,
                accent.gamma_multiply(if hover || self.selected == Some(e) {
                    0.25
                } else {
                    0.13
                }),
            );
        } else if !i.is_multiple_of(2) {
            p.rect_filled(row, 0., self.visual.faint_bg_color);
        }
        let color = port.bands.first().copied().map(rgb).unwrap_or(ink);
        for pt in [row.left_center(), row.right_center()] {
            if hover || active {
                self.p.circle_filled(pt, (7. * s).clamp(3.5, 13.), accent);
            }
            self.p.circle(
                pt,
                (4.2 * s).clamp(1.45, 10.),
                color,
                (1., self.outline(color)),
            );
        }
        if s < 0.4 {
            return;
        }
        let ink = if active {
            self.visual.text_color().lerp_to_gamma(accent, 0.72)
        } else {
            ink
        };
        self.contact_text(p, row, port, ink);
    }

    fn contact_text(&self, p: &Painter, row: Rect, port: &Port, ink: Color32) {
        let s = self.camera.scale as f32;
        let origin = row.left_center();
        let offset = if port.bands.is_empty() {
            11.
        } else {
            let width = 7. * s;
            let rect = Rect::from_center_size(origin + vec2(14. * s, 0.), vec2(width, 16. * s));
            for (i, band) in port.bands.iter().enumerate() {
                let h = rect.height() / port.bands.len() as f32;
                let r = Rect::from_min_size(rect.min + vec2(0., i as f32 * h), vec2(width, h));
                p.rect_filled(r, 0., rgb(*band));
            }
            p.rect_stroke(
                rect,
                1.,
                (1., self.outline(rgb(port.bands[0]))),
                StrokeKind::Outside,
            );
            24.
        };
        let x = origin.x + offset * s;
        let key_width = ((port.id.chars().take(6).count() as f32 * 8. + 5.).max(24.) * s).max(14.);
        let cell = |start, end| Rect::from_x_y_ranges(start..=end, row.y_range());
        let right = row.right() - 9. * s;
        let end = if port.label.is_empty() {
            right
        } else {
            x + key_width
        };
        label(p, cell(x, end), &port.id, (s * 12.5).max(9.), ink);
        if !port.label.is_empty() {
            label(
                p,
                cell(end + 2. * s, right),
                &port.label,
                (s * 14.).max(9.),
                ink,
            );
        }
    }
}

fn label(p: &Painter, rect: Rect, value: &str, size: f32, color: Color32) {
    if rect.width() < 5. || value.is_empty() {
        return;
    }
    let mut job = egui::text::LayoutJob::simple_singleline(
        value.chars().take(96).collect(),
        FontId::proportional(size.clamp(7., 60.)),
        color,
    );
    job.wrap.max_width = rect.width();
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let g = p.layout_job(job);
    p.galley(rect.left_center() - vec2(0., g.size().y * 0.5), g, color);
}
