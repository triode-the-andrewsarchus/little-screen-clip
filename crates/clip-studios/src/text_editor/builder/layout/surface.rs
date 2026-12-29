use super::*;
use clip_ui::{
    buttons::{selection_button, toggle},
    icons::Icon,
};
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
        let toolbar_edit = self.toolbar(ui, p, view, s);
        if self.can_create() {
            self.palette(ui, p);
        }
        ui.add_space(4.);
        let (r, response) = drawing::canvas(ui, view);
        view.update_rect(ui, &response, self.bounds());
        if std::mem::take(&mut self.tools.reveal)
            && let Some(area) = self.selection_rect()
        {
            view.reveal(area, r);
            response.request_focus();
        }
        let k = view.scene(ui, r, p).scale();
        let mut edit = self
            .gesture(ui, view, &response, s, k)
            .or_else(|| self.keys(ui, &response, s, view));
        let cursor = clip_ui::ui_ext::drag_position(ui, &response)
            .or_else(|| ui.input(|i| i.pointer.hover_pos()))
            .filter(|pt| r.contains(*pt))
            .map(|pt| view.world(pt, r));
        let stamp = egui::DragAndDrop::payload::<Stamp>(ui.ctx())
            .filter(|chip| Arc::ptr_eq(&chip.document, &self.token));
        let kind = stamp.as_ref().map(|chip| chip.kind).or(self.tools.place);
        if stamp.is_some()
            && ui.input(|i| i.pointer.primary_released())
            && let Some(pt) = cursor
            && let Some(drop) = egui::DragAndDrop::take_payload::<Stamp>(ui.ctx())
        {
            edit = self.place_at(s, drop.kind, pt);
            response.request_focus();
        }
        let scene = view.scene(ui, r, p);
        self.draw(&scene, cursor, kind);
        if let Some(message) = self.tools.notice {
            ui.colored_label(scene.colors.warning, message);
        } else {
            ui.small(self.hint());
        }
        if self.tools.prompt.is_some()
            && let Some(selected) = self.selection_rect()
        {
            let mut anchor = scene.rect(selected).intersect(r);
            if !anchor.is_positive() {
                anchor = Rect::from_center_size(r.center(), Vec2::splat(1.));
            }
            edit = self.prompt(ui, &response, anchor, s, p);
        }
        toolbar_edit.or(edit)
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
        if rect.is_positive() {
            rect.expand2(vec2(48., 54.))
        } else {
            Rect::from_min_size(Pos2::ZERO, vec2(640., 360.))
        }
    }

    fn toolbar(&mut self, ui: &mut Ui, p: &AppPalette, view: &mut View, s: &str) -> Option<String> {
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            self.categories(ui, p);
            ui.separator();
            if ui.available_size_before_wrap().x < 205. {
                ui.end_row();
            }
            view.controls(ui, p);
            ui.checkbox(&mut self.tools.snap, "Snap")
                .on_hover_text(format!(
                    "Snap positions and bends to a {}-unit grid",
                    self.tools.step
                ));
            if self.layers.len() > 1 || self.layers.first().is_some_and(|l| !l.visible) {
                edit = self.layer_menu(ui, p).map(|e| patches(s, vec![e]));
            }
            if let Some(process) = &self.process {
                let label = if process.has_pools() {
                    "Pool"
                } else {
                    "Wrap in pool"
                };
                if ui
                    .add_enabled(
                        self.shapes.len() < 128,
                        ButtonRole::Secondary
                            .button_with_icon(Some(Icon::Plus), label, p)
                            .compact(),
                    )
                    .on_hover_text("Create a participant and matching process layout")
                    .clicked()
                {
                    edit = process.pool(s, &self.next_id, &self.shapes);
                    if edit.is_some() {
                        self.focus = Some(Pick::Port(0.into()));
                        view.reset();
                    }
                }
            }
            if let Some(Pick::Port(port)) = self.selected
                && self.can_start(port.node)
            {
                let mut connecting = self.tools.connect == Some(port.node);
                if toggle(ui, &mut connecting, "Connect")
                    .on_hover_text("Choose another shape   ·   C, arrows, Enter")
                    .changed()
                {
                    self.tools.target = None;
                    self.tools.connect = connecting.then_some(port.node);
                    self.tools.place = None;
                }
            }
            if (self.tools.place.is_some() || self.tools.connect.is_some())
                && ui
                    .add(
                        ButtonRole::Secondary
                            .button_with_icon(Some(Icon::Close), "", p)
                            .compact(),
                    )
                    .on_hover_text("Cancel   ·   Escape")
                    .clicked()
            {
                self.cancel();
            }
        });
        edit
    }

    fn categories(&mut self, ui: &mut Ui, p: &AppPalette) {
        let groups = kind::groups(self.format);
        if groups.len() == 1 || !self.can_create() {
            ui.strong(groups[0].0);
            return;
        }
        for (i, &(label, _)) in groups.iter().enumerate() {
            if ui
                .add(selection_button(None, label, self.tools.group == i, p))
                .clicked()
            {
                self.cancel();
                self.tools.group = i;
            }
        }
    }

    fn layer_menu(&mut self, ui: &mut Ui, p: &AppPalette) -> Option<Patch> {
        let text = self
            .layers
            .iter()
            .find(|l| Some(&l.id) == self.layer.as_ref())
            .map_or_else(|| "Layers".into(), |l| short(&l.name, 14));
        let button = ui.add(
            ButtonRole::Secondary
                .button_with_icon(Some(Icon::Layers), text, p)
                .compact(),
        );
        let mut edit = None;
        egui::Popup::menu(&button).show(|ui| {
            ui.strong("Drawing layer");
            ui.small("Choose a layer for new shapes. Check to show.");
            egui::ScrollArea::vertical()
                .max_height(230.)
                .show(ui, |ui| {
                    for layer in &self.layers {
                        ui.horizontal(|ui| {
                            let mut on = layer.visible;
                            if ui.checkbox(&mut on, "").changed() {
                                edit = Some(layer.toggle.put(if on { "1" } else { "0" }));
                                ui.close();
                            }
                            let active = self.layer.as_ref() == Some(&layer.id);
                            if ui
                                .add_enabled(
                                    on,
                                    selection_button(None, short(&layer.name, 30), active, p),
                                )
                                .clicked()
                            {
                                self.layer = Some(layer.id.clone());
                                ui.close();
                            }
                        });
                    }
                });
        });
        if edit.is_some() {
            self.select(None);
        }
        edit
    }

    pub(super) fn palette(&mut self, ui: &mut Ui, p: &AppPalette) {
        let short = ui.available_height() < 222.;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(5., 4.);
            let items = kind::groups(self.format)[self.tools.group].1;
            let gap = ui.spacing().item_spacing.x;
            // Leave one gap of slack for egui's per-tile rounding at a
            // fractional divider position. Wrapping shifts the whole page.
            let w = (ui.available_width() / items.len() as f32 - gap).clamp(32., 103.);
            let h = if short || w < 54. { 36. } else { 56. };
            for &kind in items {
                let (r, response) = ui.allocate_exact_size(vec2(w, h), Sense::click_and_drag());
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
            "Choose a destination   ·   C then arrows and Enter   ·   Esc cancels"
        } else if self.tools.place.is_some() {
            "Click the canvas to place the shape   ·   Esc cancels"
        } else if self.selected.is_some_and(|p| matches!(p, Pick::Link(_))) {
            "Drag endpoints to reconnect   ·   Drag a segment to bend   ·   Select a bend and press Delete"
        } else if self.selected.is_some() {
            "Double-click to edit   ·   Drag the square to resize or the dot to connect   ·   Arrows move"
        } else if self.can_create() {
            "Drag a shape from above   ·   Select a shape or line to edit   ·   Drag empty space to pan"
        } else {
            "Select a shape or line to edit   ·   Use Source for lanes and nested scopes"
        }
    }
}
