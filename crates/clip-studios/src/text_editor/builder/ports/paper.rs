//! Native pin and section hit boxes share the renderer's transform.
use super::*;
use crate::diagram_preview::NativeFrame;
use crate::text_editor::builder::drawing::drag_arrow;
use egui::{Color32, CursorIcon, Painter, PointerButton::Primary, Pos2, emath::RectTransform};
use little_clip_render::diagram::DrawingLayout;

#[derive(Clone, Copy)]
pub(super) enum Drag {
    Pan,
    Pin(usize),
}

#[derive(Clone, Copy)]
enum Drop {
    Direction(Direction),
    Exchange(usize),
}

struct Sheet {
    targets: Vec<(Target, Rect)>,
    ink: Color32,
    paint: Painter,
    r: Rect,
}
impl Sheet {
    fn open(
        ui: &mut Ui,
        view: &mut View,
        p: &AppPalette,
        frame: Option<&NativeFrame>,
        page: &Page,
    ) -> Option<(Self, egui::Response)> {
        let (response, paint, frame) = drawing::plane::sheet_area(ui, view, frame)?;
        let r = response.rect;
        let geometry = frame.geometry.as_deref();
        let bounds = geometry.and_then(|g| g.groups.get(&format!("{}page", page.prefix)).copied());
        let layout = bounds.map_or(frame.layout, |rect| DrawingLayout {
            origin: [rect.left().into(), rect.top().into()],
            size: [rect.width().into(), rect.height().into()],
        });
        view.update(ui, &response, layout, 4.);
        let image = view.image(frame.layout, r);
        let crop = view.image(layout, r).intersect(r);
        if crop.is_positive()
            && let Some(error) = frame.paint(ui, crop, image, Default::default(), Color32::WHITE)
        {
            ui.colored_label(ui.visuals().warn_fg_color, error);
        }
        crate::diagram_preview::paint_updating_badge(
            &paint,
            ui,
            r,
            !frame.fresh,
            "Updating interface…",
            "pin_draft",
            p,
        );
        let geo = geometry.filter(|_| frame.fresh)?;
        if !page.matches(geo) || bounds.is_none() {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Check declarations in Source. The rendered pin list differs.",
            );
            return None;
        }
        let map = RectTransform::from_to(Rect::from_min_size(Pos2::ZERO, geo.size), image);
        let targets = page.targets(geo, map);
        let ink = clip_ui::ui_ext::trace_ink(Color32::WHITE, crate::hex_to_c32(&p.harmonies.base));
        Some((
            Self {
                targets,
                ink,
                paint,
                r,
            },
            response,
        ))
    }
    fn hit(&self, pt: Pos2) -> Option<Target> {
        self.targets
            .iter()
            .find(|(_, r)| r.expand(2.).contains(pt))
            .map(|(k, _)| *k)
    }
    fn rect(&self, target: Target) -> Option<Rect> {
        self.targets
            .iter()
            .find(|(k, _)| *k == target)
            .map(|(_, r)| *r)
    }
    fn intent(&self, page: &Page, i: usize, pt: Pos2) -> Option<Drop> {
        let decl = &page.groups[page.ports[i].group];
        if let Some(Target::Pin(j)) = self.hit(pt) {
            if i == j {
                return None;
            }
            let other = page.groups[page.ports[j].group].dir;
            if other.right() == decl.dir.right() {
                return Some(Drop::Exchange(j));
            }
            return Some(Drop::Direction(other));
        }
        let section = self.rect(Target::Section(decl.section))?;
        let right = pt.x > section.center().x;
        if right == decl.dir.right() || (pt.x - section.center().x).abs() < 8. {
            return None;
        }
        Some(Drop::Direction(if right {
            Direction::Output
        } else {
            Direction::Input
        }))
    }
    fn mark(&self, item: Target, active: bool) {
        let Some(rect) = self.rect(item) else {
            return;
        };
        let stroke = Stroke::new(if active { 2.0 } else { 1.2 }, self.ink);
        let tint = self.ink.gamma_multiply(if active { 0.10 } else { 0.04 });
        let r = rect.expand2(vec2(5., 3.));
        self.paint.rect(r, 4., tint, stroke, StrokeKind::Outside);
    }
    fn feedback(&self, ui: &Ui, ports: &Ports, pointer: Option<Pos2>, intent: Option<Drop>) {
        if let Some(selected) = ports.selected {
            self.mark(selected, true);
        }
        let Some(pt) = pointer else {
            return;
        };
        if let Some(target) = self.hit(pt) {
            if Some(target) != ports.selected {
                self.mark(target, false);
            }
            ui.ctx()
                .set_cursor_icon(if matches!(target, Target::Pin(_)) {
                    CursorIcon::Grab
                } else {
                    CursorIcon::PointingHand
                });
        }
        if let Some(Drag::Pin(i)) = ports.drag {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            self.drag(ports.page(), i, pt, intent);
        }
    }
    fn drag(&self, page: &Page, i: usize, pt: Pos2, intent: Option<Drop>) {
        let Some(start) = self.rect(Target::Pin(i)) else {
            return;
        };
        let name = short(&page.ports[i].name, 20);
        let label = match intent {
            Some(Drop::Direction(dir)) => format!("{name}  →  {}", dir.label()),
            Some(Drop::Exchange(j)) => format!("{name}  ↔  {}", short(&page.ports[j].name, 20)),
            None => name,
        };
        drag_arrow(&self.paint, start.center(), pt, Stroke::new(1.7, self.ink));
        let galley = self
            .paint
            .layout_no_wrap(label, FontId::proportional(14.), Color32::WHITE);
        let size = galley.size() + vec2(20., 12.);
        let origin = pt - vec2(size.x * 0.5, size.y + 10.);
        let r = Rect::from_min_size(
            origin.clamp(self.r.min, (self.r.max - size).max(self.r.min)),
            size,
        );
        self.paint.rect_filled(r, 6., self.ink);
        self.paint
            .galley(r.min + vec2(10., 6.), galley, Color32::WHITE);
    }
}

impl Page {
    fn targets(&self, geo: &Geometry, map: RectTransform) -> Vec<(Target, Rect)> {
        let mut hits = vec![];
        let mut add = |key: &str, target| {
            if let Some(&rect) = geo.groups.get(key) {
                hits.push((target, map.transform_rect(rect)));
            }
        };
        for (i, port) in self.ports.iter().enumerate() {
            add(&port.id, Target::Pin(i));
        }
        for (i, param) in self.params.iter().enumerate() {
            add(&param.id, Target::Parameter(i));
        }
        for i in 0..self.sections.len() {
            add(
                &format!("{}port-section-{i}", self.prefix),
                Target::Section(i),
            );
        }
        hits
    }
}

impl Ports {
    pub fn show(
        &mut self,
        ui: &mut Ui,
        view: &mut View,
        page: drawing::plane::Page<'_>,
    ) -> Option<String> {
        self.restore(page.source, view);
        self.toolbar(ui, view, page.palette, page.source);
        ui.add_space(5.);
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.select(page.source, None);
        }
        let Some((sheet, r)) = Sheet::open(ui, view, page.palette, page.frame, self.page()) else {
            self.cancel();
            return None;
        };
        if r.clicked_by(Primary) || r.drag_started_by(Primary) {
            let pt = drawing::press(ui, &r)?;
            let target = sheet.hit(pt);
            self.select(page.source, target);
            if r.drag_started_by(Primary) {
                self.drag = Some(match target {
                    Some(Target::Pin(i)) => Drag::Pin(i),
                    _ => Drag::Pan,
                });
            }
        }
        if matches!(self.drag, Some(Drag::Pan)) {
            view.pan(r.drag_delta());
        }
        let pointer = clip_ui::ui_ext::drag_position(ui, &r)
            .or_else(|| r.hover_pos())
            .filter(|p| sheet.r.contains(*p));
        let intent = match self.drag {
            Some(Drag::Pin(i)) => pointer.and_then(|pt| sheet.intent(self.page(), i, pt)),
            _ => None,
        };
        sheet.feedback(ui, self, pointer, intent);
        if let Some(msg) = self.note {
            ui.colored_label(ui.visuals().warn_fg_color, msg);
        } else {
            ui.small("Drag across the symbol to change direction · Drop on a pin on the same side to swap");
        }
        if r.drag_stopped_by(Primary)
            && let Some(Drag::Pin(i)) = self.drag.take()
        {
            return self.drop_pin(page.source, view, i, intent?);
        }
        None
    }
    fn drop_pin(&mut self, s: &str, view: &mut View, i: usize, drop: Drop) -> Option<String> {
        let page = self.page();
        let edit = match drop {
            Drop::Direction(dir) => {
                let mut form = Form::read(s, page, Target::Pin(i));
                form.dir = dir;
                page.edit(s, i, &form)
            }
            Drop::Exchange(j) => page.exchange(s, i, j),
        };
        if edit.is_some() {
            self.request(view, &page.ports[i].name);
            view.reset();
        } else {
            self.note = Some("This change needs a type or comment edit in Source.");
        }
        edit
    }
}
