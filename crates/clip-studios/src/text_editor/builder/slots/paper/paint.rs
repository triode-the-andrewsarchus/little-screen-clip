use super::*;
use canvas::Scene;
use clip_ui::ui_ext::trace_ink;
use egui::{Painter, epaint::TextShape};

impl Grid {
    pub fn surface(&self, sc: &Scene<'_>, book: &Book, s: &str) {
        let track = &book.tracks[self.track];
        let title = sc.rect(self.title());
        let ink = sc.colors.text_primary;
        let font = FontId::proportional((16. * sc.scale()).clamp(12., 21.));
        let label = if self.rack {
            if track.title.is_empty() {
                format!("Rack {}", self.track + 1)
            } else {
                short(
                    &track.title,
                    ((title.width() - 80.).max(54.) / (font.size * 0.56)) as usize,
                )
            }
        } else if book.stream() {
            "Offset (hex)".into()
        } else {
            "Bit offset".into()
        };
        sc.paint
            .text(title.left_center(), Align2::LEFT_CENTER, label, font, ink);
        if self.rack {
            self.chassis(sc, book, s)
        } else {
            self.ruler(sc, book)
        }
    }

    fn chassis(&self, sc: &Scene<'_>, book: &Book, s: &str) {
        let r = sc.rect(self.rect);
        let p = &sc.paint;
        let c = &sc.colors;
        let margin = (13. * sc.scale()).max(3.);
        let outer = r.expand2(vec2(margin, margin * 0.65));
        p.rect(
            outer,
            4.,
            c.panel,
            Stroke::new(1.5, c.border),
            StrokeKind::Inside,
        );
        p.rect_filled(r, 1., c.recessed);
        let mut used = 0;
        let mut amps = 0.;
        let mut kg = 0.;
        for item in book.items.iter().filter(|i| i.place.track == self.track) {
            used += item.place.size;
            let e = item.entry().unwrap();
            amps += addressed::Entry::metric(s, &e.amps);
            kg += addressed::Entry::metric(s, &e.kg);
        }
        let status = format!("{} / {}U", used, self.limit);
        let color = if used == self.limit {
            c.warning
        } else {
            c.accent
        };
        if r.width() > 138. {
            p.text(
                sc.rect(self.title()).right_center(),
                Align2::RIGHT_CENTER,
                status,
                FontId::monospace(13.),
                c.text_primary,
            );
        }
        let gauge =
            Rect::from_min_size(outer.left_bottom() + vec2(0., 9.), vec2(outer.width(), 4.));
        p.rect_filled(gauge, 2., c.border_subtle);
        p.rect_filled(
            Rect::from_min_size(
                gauge.min,
                vec2(gauge.width() * used as f32 / self.limit as f32, 4.),
            ),
            2.,
            color,
        );
        let mut text = format!("{}U free", self.limit - used);
        if r.width() > 150. && amps > 0. {
            text.push_str(&format!("    {amps:.1} A"))
        }
        if r.width() > 150. && kg > 0. {
            text.push_str(&format!("    {kg:.1} kg"))
        }
        p.text(
            gauge.left_bottom() + vec2(0., 5.),
            Align2::LEFT_TOP,
            text,
            FontId::proportional(12.),
            c.text_secondary,
        );
        for i in 0..self.limit {
            let unit = sc.rect(self.cell(i));
            if !p.clip_rect().intersects(unit.expand(48.)) {
                continue;
            }
            p.hline(unit.x_range(), unit.top(), Stroke::new(1., c.border_subtle));
            if unit.height() >= 9. || (i + 1) % 5 == 0 {
                let label = unit.left_center() - vec2(margin + 7., 0.);
                p.text(
                    label,
                    Align2::RIGHT_CENTER,
                    i + 1,
                    FontId::monospace(12f32.min(unit.height().max(9.) - 1.)),
                    c.text_secondary,
                );
            }
            let hole = sc.colors.border;
            for x in [outer.left() + margin * 0.5, outer.right() - margin * 0.5] {
                p.circle_filled(
                    pos2(x, unit.center().y),
                    (margin * 0.19).clamp(1., 3.),
                    hole,
                );
            }
        }
    }

    fn ruler(&self, sc: &Scene<'_>, book: &Book) {
        let p = &sc.paint;
        let c = &sc.colors;
        let r = sc.rect(self.rect);
        let subtitle = if book.stream() {
            format!("{} columns", self.columns)
        } else if self.reverse {
            format!("{} bits per row    ←", self.columns)
        } else {
            format!("{} bits per row    →", self.columns)
        };
        p.text(
            sc.rect(self.title()).right_center(),
            Align2::RIGHT_CENTER,
            subtitle,
            FontId::proportional(13.),
            c.text_secondary,
        );
        p.rect(
            r,
            4.,
            c.recessed,
            Stroke::new(1., c.border),
            StrokeKind::Inside,
        );
        let step = self.step.x * sc.scale();
        let nth = if step < 9. {
            8
        } else if step < 18. {
            4
        } else {
            1
        };
        for i in 0..self.columns {
            let x = sc.rect(self.cell(i));
            if i % nth == 0 {
                let val = if book.stream() {
                    format!("{i:x}")
                } else {
                    i.to_string()
                };
                let at = x.center_top() - vec2(0., 7.);
                p.text(
                    at,
                    Align2::CENTER_BOTTOM,
                    val,
                    FontId::monospace(11.),
                    c.text_secondary,
                );
            }
            if i > 0 && step >= 4. {
                let rule = if i % 8 == 0 {
                    c.border
                } else {
                    c.border_subtle
                };
                p.vline(
                    if self.reverse { x.right() } else { x.left() },
                    r.y_range(),
                    Stroke::new(1., rule),
                );
            }
        }
        self.offsets(sc, book);
    }

    fn offsets(&self, sc: &Scene<'_>, book: &Book) {
        let p = &sc.paint;
        let c = &sc.colors;
        let r = sc.rect(self.rect);
        let mut after = 0;
        for i in (0..self.limit).step_by(self.columns) {
            let row = sc.rect(self.cell(i));
            let text = if !book.stream() {
                i.to_string()
            } else if after > 0 {
                format!("+{:02x}", i - after)
            } else {
                format!("{i:02x}")
            };
            if book.stream()
                && let Some(gap) = book.find(0, i).filter(|&k| book.items[k].gap())
                && book.items[gap].place.end() == i + self.columns
            {
                after = i + self.columns;
                continue;
            }
            if row.height() >= 12. {
                p.text(
                    pos2(r.left() - 10., row.center().y),
                    Align2::RIGHT_CENTER,
                    text,
                    FontId::monospace(12.),
                    c.text_secondary,
                );
            }
            p.hline(r.x_range(), row.top(), Stroke::new(1., c.border));
        }
    }

    pub fn item(&self, sc: &Scene<'_>, s: &str, item: &Item) {
        let base = Color32::from_hex(&item.fill).unwrap_or(sc.colors.raised);
        let ink = trace_ink(base, sc.colors.text_primary);
        for (part, rect) in self.parts(item.place) {
            let r = sc.rect(rect);
            if !sc.paint.clip_rect().intersects(r) {
                continue;
            }
            if item.gap() {
                self.gap(sc, item, part, r, base);
                continue;
            }
            if item.series() {
                self.run(sc, item, part, base, ink);
                continue;
            }
            let r = r.shrink2(vec2(1.4, (r.height() * 0.055).min(1.4)));
            let border = trace_ink(base, sc.colors.text_muted).gamma_multiply(0.45);
            sc.paint
                .rect(r, 3., base, Stroke::new(1., border), StrokeKind::Inside);
            if self.rack {
                self.device(sc, s, item, r, ink);
            } else {
                box_text(sc, item, r, ink);
            }
        }
    }

    fn device(&self, sc: &Scene<'_>, s: &str, item: &Item, r: Rect, ink: Color32) {
        let e = item.entry().unwrap();
        let mut specs = vec![];
        if e.amps.is_some() {
            specs.push(format!("{} A", addressed::Entry::metric(s, &e.amps)))
        }
        if e.kg.is_some() {
            specs.push(format!("{} kg", addressed::Entry::metric(s, &e.kg)))
        }
        let detail = r.height() > 43. && !specs.is_empty();
        let text = r.shrink2(vec2(13., 0.));
        let mid = text.left_center();
        let size = (15. * sc.scale()).clamp(12., 21.).min(r.height() + 0.5);
        let font = FontId::proportional(size);
        if r.height() < 7. || r.width() < 62. {
            return;
        }
        let inline = !detail && !specs.is_empty() && r.width() > 254. && r.height() >= 14.;
        let width = (text.width() - if inline { 151. } else { 48. }).max(0.);
        let label = Rect::from_min_size(text.min, vec2(width, text.height()));
        let offset = if detail { 10. } else { 0. };
        sc.paint.with_clip_rect(label.expand2(vec2(0., 1.))).text(
            mid - vec2(0., offset),
            Align2::LEFT_CENTER,
            &item.label,
            font,
            ink,
        );
        if detail {
            sc.paint.text(
                mid + vec2(0., 10.),
                Align2::LEFT_CENTER,
                specs.join("    "),
                FontId::proportional(12.),
                ink,
            );
        }
        if inline {
            sc.paint.text(
                text.right_center() - vec2(42., 0.),
                Align2::RIGHT_CENTER,
                specs.join("   "),
                FontId::proportional(11.),
                ink,
            );
        }
        if r.width() > 86. && r.height() > 13. {
            sc.paint.text(
                text.right_center(),
                Align2::RIGHT_CENTER,
                format!("{}U", item.place.size),
                FontId::monospace(12.),
                ink,
            );
        }
    }

    fn run(&self, sc: &Scene<'_>, item: &Item, part: Place, base: Color32, ink: Color32) {
        let cells = &item.field().unwrap().cells;
        for i in part.first..part.end() {
            let r = sc.rect(self.cell(i)).shrink2(vec2(0.65, 1.4));
            let text = &cells[i - item.place.first].label;
            sc.paint.rect(
                r,
                2.,
                base,
                Stroke::new(1., sc.colors.border),
                StrokeKind::Inside,
            );
            caption(&sc.paint, r, text, ink, sc.scale(), true);
        }
    }

    fn gap(&self, sc: &Scene<'_>, item: &Item, part: Place, r: Rect, base: Color32) {
        let final_row = part.end() == item.place.end();
        let label = if item.label.is_empty() {
            "Discontinuity"
        } else {
            &item.label
        };
        if !final_row {
            sc.paint.rect_filled(r.shrink(1.4), 2., base);
            if part.end() + self.columns == item.place.end() {
                caption(
                    &sc.paint,
                    r,
                    label,
                    trace_ink(base, sc.colors.text_primary),
                    sc.scale(),
                    false,
                );
            }
            return;
        }
        let top = r.top() + r.height() * 0.25;
        let end = r.bottom() - r.height() * 0.25;
        let p = &sc.paint;
        let line = Stroke::new(1.5, sc.colors.text_muted);
        for offset in [-4., 4.] {
            p.line_segment(
                [pos2(r.left(), top + offset), pos2(r.right(), end + offset)],
                line,
            );
        }
        if item.place.size == self.columns {
            p.text(
                r.center_top() + vec2(0., 5.),
                Align2::CENTER_TOP,
                label,
                FontId::proportional(12.),
                sc.colors.text_secondary,
            );
        }
    }
}

fn box_text(sc: &Scene<'_>, item: &Item, r: Rect, ink: Color32) {
    let style = item.field().map(|f| &f.attrs);
    let continued = style.and_then(|a| a.borders.as_deref());
    if let Some(kind) = continued {
        let color = ink.gamma_multiply(0.6);
        if kind != ":box-above" {
            sc.paint.line_segment(
                [r.center_top(), r.center_top() + vec2(0., 7.)],
                Stroke::new(2., color),
            );
        }
        if kind != ":box-below" {
            sc.paint.line_segment(
                [r.center_bottom(), r.center_bottom() - vec2(0., 7.)],
                Stroke::new(2., color),
            );
        }
    }
    if r.width() >= 76. && r.height() >= 40. {
        let kind = if item.field().is_some() {
            Format::Bytefield
        } else {
            Format::Packetdiag
        };
        let label = item.address(kind);
        sc.paint.text(
            r.min + vec2(7., 5.),
            Align2::LEFT_TOP,
            label,
            FontId::monospace(10.5),
            ink,
        );
    }
    let text = if item.label.is_empty() {
        if continued.is_some() { "↕" } else { "·" }
    } else {
        &item.label
    };
    let mono = item.field().is_some_and(|f| f.cells[0].numeric);
    let vertical =
        style.is_some_and(|a| a.vertical) || (r.width() < 38. && text.chars().count() > 2);
    if vertical {
        upright(&sc.paint, r, text, ink, sc.scale());
    } else {
        caption(&sc.paint, r, text, ink, sc.scale(), mono)
    }
}

fn upright(p: &Painter, r: Rect, text: &str, ink: Color32, scale: f32) {
    let font = FontId::proportional((13. * scale).min(r.width() - 3.).clamp(8., 16.));
    let galley = p.layout_no_wrap(text.to_owned(), font, ink);
    let size = galley.size();
    let at = r.center() + vec2(size.y, -size.x) * 0.5;
    let shape = TextShape::new(at, galley, ink).with_angle(std::f32::consts::FRAC_PI_2);
    p.with_clip_rect(r).add(shape);
}

fn caption(p: &Painter, r: Rect, text: &str, ink: Color32, scale: f32, mono: bool) {
    if r.width() < 6. || r.height() < 7. {
        return;
    }
    let mut font = if mono {
        FontId::monospace((16. * scale).clamp(10., 20.))
    } else {
        FontId::proportional((16. * scale).clamp(12., 21.))
    };
    let galley = p.layout_no_wrap(text.into(), font.clone(), ink);
    let width = (r.width() - 7.).max(1.);
    if galley.size().x > width {
        font.size = (font.size * width / galley.size().x).max(9.)
    }
    p.with_clip_rect(r)
        .text(r.center(), Align2::CENTER_CENTER, text, font, ink);
}

impl Board {
    pub(super) fn preview(&self, sc: &Scene<'_>, place: Place, color: Color32, name: &str) {
        let grid = &self.grids[place.track];
        for (_, part) in grid.parts(place) {
            let rect = sc.rect(part);
            if !rect.intersects(sc.r) {
                continue;
            }
            let ink = trace_ink(color, sc.colors.text_primary);
            sc.paint.rect_filled(rect, 3., color);
            if rect.width() < 40. && rect.height() > 45. {
                upright(&sc.paint, rect, name, ink, sc.scale())
            } else {
                caption(&sc.paint, rect, name, ink, sc.scale(), false)
            }
        }
    }
}
