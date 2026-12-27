use super::*;
use clip_ui::buttons::toggle;
use tools::Drag;

struct Stamp {
    document: Arc<()>,
    kind: Kind,
}

impl Layout {
    pub(in crate::text_editor::builder) fn show(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
    ) -> Option<String> {
        ui.add_space(6.);
        self.toolbar(ui, p, view);
        if self.can_create() {
            self.palette(ui, p);
        }
        ui.add_space(4.);
        let height = (ui.available_height() - if view.docked { 31. } else { 165. }).max(116.);
        let (r, response) = ui.allocate_exact_size(
            vec2(ui.available_width().max(1.), height),
            Sense::click_and_drag(),
        );
        view.update_rect(ui, &response, self.bounds());
        let k = view.scene(ui, r, p).scale();
        let mut edit = self.gesture(ui, view, &response, s, k);
        let cursor = ui
            .input(|i| i.pointer.interact_pos())
            .filter(|pt| r.contains(*pt))
            .map(|pt| view.world(pt, r));
        let stamp = response
            .dnd_hover_payload::<Stamp>()
            .filter(|chip| Arc::ptr_eq(&chip.document, &self.token));
        let kind = stamp.as_ref().map(|chip| chip.kind).or(self.tools.place);
        if stamp.is_some()
            && let Some(drop) = response.dnd_release_payload::<Stamp>()
            && let Some(pt) = cursor
        {
            edit = self.place_at(s, drop.kind, pt);
        }
        self.draw(&view.scene(ui, r, p), cursor, kind);
        ui.small(self.hint());
        edit
    }

    fn bounds(&self) -> Rect {
        let mut rect = self
            .shapes
            .iter()
            .map(Shape::rect)
            .fold(Rect::NOTHING, Rect::union);
        for link in &self.links {
            rect = rect.union(Rect::from_points(&link.base));
        }
        rect.expand2(vec2(48., 54.))
    }

    fn toolbar(&mut self, ui: &mut Ui, p: &AppPalette, view: &mut View) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Layout");
            view.controls(ui, p);
            ui.separator();
            ui.checkbox(&mut self.tools.snap, "Snap to 10");
            if let Some(Pick::Port(port)) = self.selected
                && self.can_start(port.node)
            {
                let mut connecting = self.tools.connect == Some(port.node);
                if toggle(ui, &mut connecting, "Connect").changed() {
                    self.tools.connect = connecting.then_some(port.node);
                    self.tools.place = None;
                }
            }
            if (self.tools.place.is_some() || self.tools.connect.is_some())
                && ui
                    .add(ButtonRole::Secondary.button("Cancel", p).compact())
                    .clicked()
            {
                self.cancel();
                self.tools.place = None;
            }
        });
    }

    fn palette(&mut self, ui: &mut Ui, p: &AppPalette) {
        ui.horizontal_wrapped(|ui| {
            let items = kind::palette(self.format);
            let w = (ui.available_width() / items.len() as f32 - ui.spacing().item_spacing.x)
                .clamp(62., 93.);
            for &kind in items {
                let (r, response) = ui.allocate_exact_size(vec2(w, 56.), Sense::click_and_drag());
                let active = self.tools.place == Some(kind);
                response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::Role::Button,
                        ui.is_enabled(),
                        active,
                        kind.title(),
                    )
                });
                paint::tile(
                    ui,
                    p,
                    r,
                    kind,
                    active,
                    response.hovered() || response.has_focus(),
                );
                response.dnd_set_drag_payload(Stamp {
                    document: self.token.clone(),
                    kind,
                });
                if response
                    .on_hover_cursor(egui::CursorIcon::Grab)
                    .on_hover_text(format!(
                        "Drag {} onto the canvas or click to place",
                        kind.title()
                    ))
                    .clicked()
                {
                    self.tools.place = (!active).then_some(kind);
                    self.tools.connect = None;
                }
            }
        });
    }

    fn hint(&self) -> &'static str {
        if self.tools.connect.is_some() || matches!(self.tools.drag, Some(Drag::Join(_))) {
            "Choose a destination   ·   Esc cancels"
        } else if self.tools.place.is_some() {
            "Click the canvas to place the shape   ·   Esc cancels"
        } else if self.selected.is_some_and(|p| matches!(p, Pick::Link(_))) {
            "Drag a segment to add a bend   ·   Drag a point to move it   ·   Click it to remove"
        } else if self.selected.is_some() {
            "Drag the square to resize   ·   Drag the round handle to connect   ·   Esc cancels"
        } else if self.can_create() {
            "Drag a shape from above   ·   Select a shape or line to edit   ·   Drag empty space to pan"
        } else {
            "Select a shape or line to edit   ·   Use Source for lanes and nested scopes"
        }
    }
}
