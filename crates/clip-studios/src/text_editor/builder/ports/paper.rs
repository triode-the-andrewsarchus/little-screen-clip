//! Native pin and section hit boxes share the renderer's transform.
use super::*;
use crate::diagram_preview::NativeFrame;
use crate::text_editor::builder::drawing::drag_arrow;
use egui::{Color32, CursorIcon, Painter, PointerButton::Primary, Pos2, emath::RectTransform};
use little_clip_render::diagram::DrawingLayout;

mod gesture;
mod ink;
mod navigation;
pub(super) use gesture::Drag;
use gesture::Drop;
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
        let s = page.source;
        self.restore(s, view);
        self.toolbar(ui, view, page.palette, s);
        ui.add_space(5.);
        let mut area = ui.available_rect_before_wrap();
        if view.docked && area.width() < 634. {
            // The host panel has a fixed minimum size. Reserve the compact
            // footer inside a child region without changing the parent.
            area.max.y -= 16.;
        }
        let open = ui
            .scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
                Sheet::open(ui, view, page.palette, page.frame, self.page())
            })
            .inner;
        let Some((sheet, r)) = open else {
            self.drag = None;
            return None;
        };
        if std::mem::take(&mut self.reveal)
            && let Some(boxes) = self.selected.and_then(|t| sheet.rect(t))
        {
            let world = Rect::from_two_pos(
                view.world(boxes.min, sheet.r),
                view.world(boxes.max, sheet.r),
            );
            view.reveal(world, sheet.r);
            r.request_focus();
            ui.ctx().request_repaint();
        }
        let edit = self.interact(ui, &r, &sheet, s, view);
        self.hint(ui);
        let (next, key) = edit?;
        self.request(view, &key);
        view.reset();
        Some(next)
    }

    fn hint(&self, ui: &mut Ui) {
        if let Some(msg) = self.note {
            ui.colored_label(ui.visuals().warn_fg_color, msg);
            return;
        }
        let text = match self.selected {
            Some(Target::Pin(_)) if matches!(self.form.width, Width::Bits(_)) => {
                "Drag the dot to size · Drag across to change direction · F2 to rename"
            }
            Some(Target::Pin(_)) => {
                "Drag across to change direction · Drop on a pin to swap · F2 to rename"
            }
            Some(Target::Parameter(_)) => {
                "Drag a width onto a pin to link · + and − change a numeric default"
            }
            Some(Target::Section(_)) => "Drag across named sections to swap both groups",
            Some(_) => "Enter to apply · Escape to cancel",
            None => "Drag across to change direction · Drop on a pin to swap · Ctrl+F to find",
        };
        ui.add(egui::Label::new(egui::RichText::new(text).small()).truncate())
            .on_hover_text(text);
    }

    fn press(&mut self, ui: &Ui, r: &egui::Response, sheet: &Sheet, s: &str) {
        let Some(pt) = drawing::press(ui, r) else {
            return;
        };
        if let Some((pin, start, center)) = sheet.grip(s, self)
            && pt.distance(center) <= 10.
        {
            if r.drag_started_by(Primary) {
                self.drag = Some(Drag::Width {
                    pin,
                    anchor: pt.x,
                    start,
                });
            }
            return;
        }
        let item = sheet.hit(pt);
        if r.drag_started_by(Primary) {
            if item.is_some() {
                self.select(s, item);
            }
            self.drag = Some(item.map_or(Drag::Pan, Drag::Item));
        } else {
            self.select(s, item);
            self.focus = r.double_clicked();
        }
    }

    fn interact(
        &mut self,
        ui: &Ui,
        r: &egui::Response,
        sheet: &Sheet,
        s: &str,
        view: &mut View,
    ) -> Option<(String, String)> {
        self.press(ui, r, sheet, s);
        if matches!(self.drag, Some(Drag::Pan)) {
            view.pan(r.drag_delta());
        }
        let pointer = if self.drag.is_some() {
            drawing::drag_position(ui, r)
        } else {
            r.hover_pos()
        }
        .filter(|pt| sheet.r.contains(*pt));
        let intent = self
            .drag
            .and_then(|drag| sheet.intent(self.page(), drag, pointer?));
        sheet.feedback(ui, s, self, pointer, intent);
        if self.drag.is_none() {
            return self.navigate(ui, r, s, sheet);
        }
        if ui.input(clip_ui::ui_ext::drag_held) {
            return None;
        }
        self.drag = None;
        ui.ctx().request_repaint();
        let drop = intent?;
        if let Some(reason) = drop.blocked(s, self.page()) {
            self.note = Some(reason);
            return None;
        }
        let edit = drop.apply(self.page(), s);
        if edit.is_none() {
            self.note = Some("This change needs a type or comment edit in Source.");
        }
        edit
    }
}
