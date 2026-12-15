//! One interactive canvas shared by the four arrangements.
use super::{
    Chemistry, ELEMENTS, FAMILIES,
    layouts::{Layout, Map, Tile},
    view,
};
use egui::{
    Align2, Color32, FontId, Mesh, Painter, Pos2, Rect, Sense, Shape, Ui, Vec2,
    emath::RectTransform, vec2,
};

#[derive(Default)]
pub(super) struct Explorer {
    pub(super) inspector: super::Inspector,
    pub(super) colors: super::maps::Scheme,
    pub(super) orbitals: super::orbitals::Panel,
    pub(super) spectra: super::spectra::Spectra,
    pub(super) nuclides: super::nuclides::Panel,
    pub(super) partner: Option<usize>,
    pub(super) hovered: Option<usize>,
    layout: Layout,
    camera: Camera,
    previous: String,
    locate: bool,
}

struct Camera {
    zoom: f32,
    pan: Vec2,
}
impl Default for Camera {
    fn default() -> Self {
        Self {
            zoom: 1.,
            pan: Vec2::ZERO,
        }
    }
}
impl Camera {
    fn scale(&mut self, factor: f32, anchor: Vec2) {
        let old = self.zoom;
        self.zoom = (self.zoom * factor).clamp(1., 8.);
        self.pan = anchor + (self.pan - anchor) * (self.zoom / old);
        if self.zoom == 1. {
            self.pan = Vec2::ZERO;
        }
    }
    fn project(&mut self, bounds: Rect, canvas: Rect, target: Option<Pos2>) -> RectTransform {
        let frame = canvas.shrink(14.);
        let scale = frame.size() / bounds.size();
        let s = scale.min_elem() * self.zoom;
        // One scale on both axes keeps the hexagons regular and arcs circular.
        let size = bounds.size() * s;
        if let Some(t) = target {
            self.pan = (bounds.center() - t) * size / bounds.size();
        }
        let limit = size * (self.zoom - 1.).clamp(0., 0.5);
        self.pan = self.pan.clamp(-limit, limit);
        RectTransform::from_to(
            bounds,
            Rect::from_center_size(canvas.center() + self.pan, size),
        )
    }
}

struct Filter {
    matches: [bool; 118],
    first: Option<usize>,
}
impl Filter {
    fn new(query: &str) -> Self {
        let exact = ELEMENTS.iter().position(|e| {
            e.symbol.eq_ignore_ascii_case(query) || e.name.eq_ignore_ascii_case(query)
        });
        let family = FAMILIES.iter().any(|(s, _)| s.eq_ignore_ascii_case(query));
        let matches = std::array::from_fn(|i| {
            let e = &ELEMENTS[i];
            if let Some(id) = exact {
                i == id
            } else if family {
                e.family.eq_ignore_ascii_case(query)
            } else {
                e.matches(query, i + 1)
            }
        });
        Self {
            first: matches.iter().position(|&v| v).map(|i| i + 1),
            matches,
        }
    }
}
impl Chemistry {
    fn controls(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            let compact = ui.max_rect().width() < 1320.;
            if compact {
                ui.spacing_mut().item_spacing.x = 4.;
                ui.spacing_mut().button_padding.x = 6.;
            }
            let ex = &mut self.explorer;
            for (layout, title, hint) in Layout::ALL {
                if ui
                    .selectable_value(&mut ex.layout, layout, title)
                    .on_hover_text(hint)
                    .changed()
                {
                    ex.camera = Camera::default();
                }
            }
            ui.separator();
            ex.colors.fields(ui);
            ui.separator();
            ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .desired_width(if compact { 175. } else { 285. })
                    .hint_text(if compact {
                        "Find an element"
                    } else {
                        "Symbol, number, name or family"
                    }),
            );
            if ui
                .add_enabled(!self.query.is_empty(), egui::Button::new("Clear"))
                .clicked()
            {
                self.query.clear();
            }
            ui.separator();
            if ui.button("−").on_hover_text("Zoom out").clicked() {
                ex.camera.scale(0.8, Vec2::ZERO);
            }
            if ui
                .button("Fit")
                .on_hover_text("Show the whole table")
                .clicked()
            {
                ex.camera = Camera::default();
            }
            if ui.button("+").on_hover_text("Zoom in").clicked() {
                ex.camera.scale(1.25, Vec2::ZERO);
            }
            if ui
                .button("Locate")
                .on_hover_text("Zoom to selected element")
                .clicked()
            {
                ex.locate = true;
            }
        });
    }
    pub(in super::super) fn elements(&mut self, ui: &mut Ui) {
        self.controls(ui);
        if self.explorer.colors.state() {
            self.explorer.colors.atmosphere(ui);
        }
        let filter = Filter::new(&self.query.trim().to_ascii_lowercase());
        let ex = &mut self.explorer;
        if ex.previous != self.query {
            ex.previous.clone_from(&self.query);
            if let Some(z) = filter.first
                && !filter.matches[self.atom - 1]
            {
                self.atom = z;
                ex.locate = ex.camera.zoom > 1.;
            }
        }
        ui.separator();
        let width = ui.available_width();
        let legend_height = if ex.colors.families() { 94. } else { 60. };
        let height = (ui.clip_rect().bottom() - ui.cursor().top() - legend_height).max(300.);
        if width < 790. {
            self.table(ui, &filter, height.min(width * 0.95));
            self.details(ui);
        } else {
            ui.horizontal_top(|ui| {
                let w = width - (width * 0.31).clamp(365., 475.);
                ui.allocate_ui_with_layout(
                    vec2(w, 0.),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| self.table(ui, &filter, height),
                );
                ui.vertical(|ui| view::panel(ui, |ui| self.details(ui)));
            });
        }
    }
    fn advance(&mut self, step: isize) {
        self.atom = self.atom.saturating_add_signed(step).clamp(1, 118);
        self.query.clear();
        self.explorer.locate = self.explorer.camera.zoom > 1.;
    }
    pub(super) fn navigation(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            let z = self.atom;
            let before = if z > 1 { ELEMENTS[z - 2].symbol } else { "" };
            let after = ELEMENTS.get(z).map_or("", |e| e.symbol);
            if ui
                .add_enabled(
                    z > 1,
                    egui::Button::new(format!("← {before}")).min_size(vec2(58., 0.)),
                )
                .on_hover_text("Previous atomic number")
                .clicked()
            {
                self.advance(-1);
            }
            view::copy(ui, "Copy symbol", ELEMENTS[z - 1].symbol);
            if ui
                .add_enabled(
                    z < 118,
                    egui::Button::new(format!("{after} →")).min_size(vec2(58., 0.)),
                )
                .on_hover_text("Next atomic number")
                .clicked()
            {
                self.advance(1);
            }
        });
    }
    fn table(&mut self, ui: &mut Ui, filter: &Filter, height: f32) {
        let (canvas, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
        if response.has_focus() {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    response.id,
                    egui::EventFilter {
                        horizontal_arrows: true,
                        ..Default::default()
                    },
                )
            });
            let step = ui.input_mut(|i| {
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight) as isize
                    - i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft) as isize
            });
            if step != 0 {
                self.advance(step);
            }
        }
        let ex = &mut self.explorer;
        let map = ex.layout.map();
        let pointer = response.hover_pos();
        if let Some(cursor) = pointer {
            let scroll = ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y));
            ex.camera
                .scale((scroll / 260.).exp(), cursor - canvas.center());
        }
        if response.dragged() {
            ex.camera.pan += response.drag_delta();
        }
        let target = std::mem::take(&mut ex.locate).then(|| {
            ex.camera.zoom = ex.camera.zoom.max(2.5);
            map.tiles[self.atom - 1].center
        });
        let project = ex.camera.project(map.bounds, canvas, target);
        let hit = pointer.filter(|_| !response.dragged()).and_then(|p| {
            let world = project.inverse() * p;
            map.tiles.iter().find(|t| t.contains(world)).map(|t| t.z)
        });
        ex.hovered = hit;
        if let Some(z) = hit {
            if response.clicked() {
                response.request_focus();
                if ui.input(|i| i.modifiers.shift) {
                    ex.partner = Some(z);
                    ex.inspector = super::Inspector::Compare;
                } else {
                    self.atom = z;
                    ex.locate = response.double_clicked();
                }
                if !filter.matches[z - 1] {
                    self.query.clear();
                }
            }
            let e = &ELEMENTS[z - 1];
            response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text_at_pointer(format!(
                    "{} · {} ({})\n{} u · {}\nShift-click to compare",
                    z,
                    e.name,
                    e.symbol,
                    e.mass,
                    ex.colors.readout(z, self.atom)
                ));
        } else if ex.camera.zoom > 1. {
            let cursor = if response.dragged() {
                egui::CursorIcon::Grabbing
            } else {
                egui::CursorIcon::Grab
            };
            response.on_hover_cursor(cursor);
        }
        Chart {
            colors: ex.colors.colors(self.atom),
            partner: ex
                .partner
                .filter(|_| ex.inspector == super::Inspector::Compare),
            numbers: ex.layout == Layout::Grid || ex.camera.zoom > 1.4,
            p: ui.painter_at(canvas),
            project,
            background: view::plot_bg(ui),
            grid: view::plot_grid(ui),
            ink: ui.visuals().text_color(),
        }
        .paint(map, self.atom, hit, filter);
        if ex.colors.families() {
            self.legend(ui);
        } else {
            ex.colors.legend(ui, self.atom);
        }
    }
}

struct Chart {
    colors: [Color32; 118],
    partner: Option<usize>,
    numbers: bool,
    p: Painter,
    project: RectTransform,
    background: Color32,
    grid: Color32,
    ink: Color32,
}
impl Chart {
    fn paint(&self, map: &Map, selected: usize, hover: Option<usize>, filter: &Filter) {
        self.p.rect_filled(self.p.clip_rect(), 6., self.background);
        for route in &map.routes {
            let path = route.iter().map(|p| self.project * *p).collect::<Vec<_>>();
            self.p
                .extend(Shape::dashed_line(&path, (1.2, self.grid), 5., 4.));
        }
        for (pos, label) in &map.guides {
            self.p.text(
                self.project * *pos,
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(if label.len() > 2 { 10. } else { 12. }),
                self.ink,
            );
        }
        for t in &map.tiles {
            if self
                .p
                .clip_rect()
                .intersects(self.project.transform_rect(t.rect))
            {
                self.tile(t, filter.matches[t.z - 1]);
            }
        }
        if filter.first.is_none() {
            let pos = self.p.clip_rect().center();
            let text = FontId::proportional(17.);
            let message = self
                .p
                .layout_no_wrap("No matching elements".into(), text, self.ink);
            let rect = Rect::from_center_size(pos, message.size());
            self.p.rect_filled(rect.expand(10.), 6., self.background);
            self.p.galley(rect.min, message, self.ink);
            return;
        }
        if let Some(z) = hover
            && z != selected
        {
            self.border(&map.tiles[z - 1], 2., self.ink);
        }
        if let Some(z) = self.partner {
            self.border(&map.tiles[z - 1], 4., Color32::BLACK);
            self.border(&map.tiles[z - 1], 2., Color32::from_rgb(255, 204, 50));
        }
        let t = &map.tiles[selected - 1];
        self.border(t, 4., Color32::WHITE);
        self.border(t, 2., Color32::BLACK);
    }
    fn border(&self, t: &Tile, width: f32, color: Color32) {
        let path = t.outline.iter().map(|p| self.project * *p).collect();
        self.p.add(Shape::closed_line(path, (width, color)));
    }
    fn tile(&self, t: &Tile, enabled: bool) {
        let e = &ELEMENTS[t.z - 1];
        let fill =
            self.colors[t.z - 1].lerp_to_gamma(self.background, if enabled { 0.05 } else { 0.85 });
        let mut mesh = Mesh::default();
        for &p in &t.outline {
            mesh.colored_vertex(self.project * p, fill);
        }
        mesh.indices.extend_from_slice(&t.triangles);
        self.p.add(Shape::mesh(mesh));
        self.border(t, 1.25, self.background);
        let ink = if enabled {
            Color32::from_gray(19)
        } else {
            self.ink.lerp_to_gamma(self.background, 0.45)
        };
        let c = self.project * t.center;
        let room = self.project.scale().min_elem() * t.room;
        let number = self.numbers && room >= 32.;
        let size = if number {
            (room * 0.45).min(22.)
        } else {
            (room * 0.60).clamp(10.5, 20.)
        };
        let mass = room >= 82. && number;
        let center = c + vec2(0., if number && !mass { 5. } else { 0. });
        if number {
            self.p.text(
                center - vec2(0., size * 0.48 + 5.),
                Align2::CENTER_CENTER,
                t.z,
                FontId::proportional(if mass { 12. } else { 10. }),
                ink,
            );
        }
        self.p.text(
            center,
            Align2::CENTER_CENTER,
            e.symbol,
            FontId::proportional(size),
            ink,
        );
        if mass {
            self.p.text(
                center + vec2(0., 19.),
                Align2::CENTER_CENTER,
                e.mass,
                FontId::proportional(12.),
                ink,
            );
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn search_selects_symbols_and_distinguishes_metal_families() {
        assert_eq!(Filter::new("c").first, Some(6));
        assert_eq!(Filter::new("118").first, Some(118));
        assert_eq!(Filter::new("xyz").first, None);
        let t = Filter::new("transition metal");
        assert!(t.matches[25]);
        assert!(!t.matches[12]);
    }
    #[test]
    fn hexagons_stay_regular_on_wide_and_tall_surfaces_at_any_zoom() {
        let map = Layout::Hex.map();
        for size in [vec2(800., 410.), vec2(3060., 1760.), vec2(400., 710.)] {
            let frame = Rect::from_min_size(Pos2::ZERO, size);
            for zoom in [1., 1.25, 2.5, 8.] {
                let mut camera = Camera {
                    zoom,
                    pan: vec2(35., -24.),
                };
                let project = camera.project(map.bounds, frame, None);
                for tile in &map.tiles {
                    let center = project * tile.center;
                    let radius = center.distance(project * tile.outline[0]);
                    assert_eq!(tile.outline.len(), 6);
                    for i in 0..6 {
                        let a = project * tile.outline[i];
                        let b = project * tile.outline[(i + 1) % 6];
                        assert!((a.distance(b) - radius).abs() < 0.005);
                        assert!((a.distance(center) - radius).abs() < 0.005);
                    }
                }
            }
        }
    }
    #[test]
    fn zoom_keeps_the_point_under_the_pointer_and_locate_centers() {
        let map = Layout::Hex.map();
        let frame = Rect::from_min_size(Pos2::ZERO, vec2(800., 410.));
        let mut camera = Camera::default();
        let t = map.tiles[5].center;
        let p = camera.project(map.bounds, frame, None) * t;
        camera.scale(2., p - frame.center());
        assert!((camera.project(map.bounds, frame, None) * t).distance(p) < 0.01);
        let end = map.tiles[117].center;
        assert!(
            (camera.project(map.bounds, frame, Some(end)) * end).distance(frame.center()) < 0.01
        );
        camera.scale(0.1, Vec2::ZERO);
        assert_eq!(camera.pan, Vec2::ZERO);
    }
}
