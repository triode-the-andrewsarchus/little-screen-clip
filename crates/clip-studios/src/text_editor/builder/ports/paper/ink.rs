//! All interaction marks sit over the native figure. Badge positions
//! use the extents of both the name and the printed HDL range.
use super::*;

impl Sheet {
    fn mark(&self, item: Target, active: bool) {
        let Some(rect) = self.rect(item) else { return };
        let stroke = Stroke::new(if active { 2. } else { 1.2 }, self.ink);
        let tint = self.ink.gamma_multiply(if active { 0.12 } else { 0.045 });
        let r = rect.expand2(vec2(4., 1.5));
        self.paint.rect(r, 4., tint, stroke, StrokeKind::Outside);
    }

    fn badge(&self, s: &str, ports: &Ports, i: usize) {
        let page = ports.page();
        let Some(rect) = self.rect(Target::Pin(i)) else {
            return;
        };
        let d = &page.groups[page.ports[i].group];
        let Some(n) = d.resolved(s, page, ports.preview(s)) else {
            return;
        };
        if rect.height() < 13. {
            return;
        }
        let galley =
            self.paint
                .layout_no_wrap(format!("{n}b"), FontId::proportional(11.), Color32::WHITE);
        let size = galley.size() + vec2(8., 3.);
        let x = if d.dir.right() {
            rect.right() + 9.
        } else {
            rect.left() - size.x - 9.
        };
        let origin = pos2(x, rect.center().y - size.y / 2.);
        let r = Rect::from_min_size(origin, size);
        if self.r.shrink(2.).contains_rect(r) {
            self.paint.rect_filled(r, 4., self.ink);
            self.paint
                .galley(origin + vec2(4., 1.5), galley, Color32::WHITE);
        }
    }

    fn links(&self, s: &str, ports: &Ports, focus: Target) {
        let page = ports.page();
        match focus {
            Target::Parameter(i) => {
                for j in page.dependents(i) {
                    self.mark(Target::Pin(j), false);
                    self.badge(s, ports, j);
                }
            }
            Target::Pin(i) => {
                for (j, p) in page.params.iter().enumerate() {
                    if p.drives(page.ports[i].group) {
                        self.mark(Target::Parameter(j), false);
                    }
                }
            }
            _ => {}
        }
    }

    fn handle(&self, s: &str, ports: &Ports, pt: Option<Pos2>) -> bool {
        let Some((_, _, center)) = self.grip(s, ports) else {
            return false;
        };
        let hot = pt.is_some_and(|pt| center.distance(pt) <= 10.);
        let radius = if hot { 7. } else { 5.5 };
        self.paint
            .circle(center, radius, self.ink, Stroke::new(1.5, Color32::WHITE));
        for x in [-1.5, 1.5] {
            self.paint.line_segment(
                [center + vec2(x, -2.5), center + vec2(x, 2.5)],
                Stroke::new(1.1, Color32::WHITE),
            );
        }
        hot
    }

    pub(super) fn feedback(
        &self,
        ui: &Ui,
        s: &str,
        ports: &Ports,
        pt: Option<Pos2>,
        drop: Option<Drop>,
    ) {
        let hover = pt.and_then(|p| self.hit(p));
        if let Some(selected) = ports.selected {
            self.mark(selected, true);
        }
        if let Some(focus) = ports.selected.or(hover) {
            self.links(s, ports, focus);
        }
        let grip = self.handle(s, ports, pt);
        let Some(pt) = pt else { return };
        if let Some(drag) = ports.drag {
            self.drag(s, ports.page(), drag, pt, drop);
            let icon = match drag {
                _ if drop.is_some_and(|d| d.blocked(s, ports.page()).is_some()) => {
                    CursorIcon::NotAllowed
                }
                Drag::Width { .. } => CursorIcon::ResizeHorizontal,
                Drag::Item(_) | Drag::Pan => CursorIcon::Grabbing,
            };
            ui.ctx().set_cursor_icon(icon);
        } else if grip {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        } else if let Some(item) = hover {
            if ports.selected != Some(item) {
                self.mark(item, false);
            }
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
        }
    }

    fn drag(&self, s: &str, page: &Page, drag: Drag, pt: Pos2, drop: Option<Drop>) {
        let (item, guide) = match drag {
            Drag::Item(t @ Target::Pin(_)) => (t, "Swap pins or change side"),
            Drag::Item(t @ Target::Parameter(_)) => (t, "Drop onto a pin to link"),
            Drag::Item(t @ Target::Section(_)) => (t, "Drop onto a named section"),
            Drag::Width { pin, .. } => (Target::Pin(pin), "Drag outward to add bits"),
            _ => return,
        };
        let Some(rect) = self.rect(item) else { return };
        if matches!(drag, Drag::Item(_)) {
            drag_arrow(&self.paint, rect.center(), pt, Stroke::new(1.7, self.ink));
        }
        let label = drop.map_or_else(|| guide.to_string(), |d| d.label(s, page));
        let galley = self
            .paint
            .layout_no_wrap(label, FontId::proportional(14.), Color32::WHITE);
        let size = galley.size() + vec2(20., 12.);
        let origin = pt - vec2(size.x * 0.5, size.y + 12.);
        let r = Rect::from_min_size(
            origin.clamp(self.r.min, (self.r.max - size).max(self.r.min)),
            size,
        );
        self.paint.rect_filled(r, 6., self.ink);
        self.paint
            .galley(r.min + vec2(10., 6.), galley, Color32::WHITE);
    }
}

impl Drop {
    fn label(self, s: &str, page: &Page) -> String {
        if let Some(reason) = self.blocked(s, page) {
            return reason.to_owned();
        }
        let name = |i: usize| short(&page.ports[i].name, 18);
        let section = |i: usize| short(page.sections[i].label(s), 16);
        match self {
            Self::Direction(i, dir) => format!("{}  →  {}", name(i), dir.label()),
            Self::Exchange(i, j) => format!("{}  ↔  {}", name(i), name(j)),
            Self::Sections(i, j) => format!("{}  ↔  {}", section(i), section(j)),
            Self::Link(i, j) => format!("{}  →  {}", short(&page.params[j].name, 18), name(i)),
            Self::Width(i, n) => format!("{}   ·   {}", name(i), units(usize::from(n), "bit")),
        }
    }
}
