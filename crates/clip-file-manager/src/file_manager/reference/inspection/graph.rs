use super::*;
use clip_file_formats::inspection::graph::Graph;
use egui::Vec2;
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct View {
    scene: bool,
    sheet: usize,
    folded: HashSet<usize>,
    zoom: f32,
    pan: Vec2,
    last: Option<usize>,
}
impl View {
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        doc: &Report,
        g: &Graph,
        height: f32,
        c: WorkbenchColors,
        selected: usize,
    ) -> Option<usize> {
        if selected >= g.nodes.len() {
            return None;
        }
        if self.last != Some(selected) {
            if self.sheet != g.nodes[selected].sheet {
                self.reset();
            }
            self.last = Some(selected);
            self.sheet = g.nodes[selected].sheet;
            let mut parent = g.nodes[selected].parent;
            while let Some(p) = parent {
                self.folded.remove(&p);
                parent = g.nodes[p].parent;
            }
        }
        let go = self.toolbar(ui, g, selected);
        let (rect, response) = ui.allocate_exact_size(
            vec2(ui.available_width(), height),
            egui::Sense::click_and_drag(),
        );
        self.pan += response.drag_delta();
        if response.hovered() {
            let z = self.zoom.max(1.);
            self.zoom =
                (z * (0.003 * ui.input(|i| i.smooth_scroll_delta.y)).exp()).clamp(1., 32768.);
            let anchor = response.hover_pos().unwrap_or(rect.center()) - rect.center();
            self.pan = anchor - (anchor - self.pan) * (self.zoom / z);
        }
        let clicked = response
            .clicked()
            .then(|| response.interact_pointer_pos())
            .flatten();
        self.draw(ui, rect, doc, g, c, clicked).or(go)
    }
    fn toolbar(&mut self, ui: &mut Ui, g: &Graph, selected: usize) -> Option<usize> {
        let mut go = None;
        let mut sheet = self.sheet;
        ui.horizontal_wrapped(|ui| {
            if g.nodes.iter().any(|node| node.scene.is_some())
                && ui
                    .checkbox(&mut self.scene, "Scene positions")
                    .on_hover_text("Node origins in 2D, using saved translations")
                    .changed()
            {
                self.reset();
            }
            if g.sheets.len() > 1 {
                egui::ComboBox::from_id_salt("sheet")
                    .selected_text(&g.sheets[sheet])
                    .show_ui(ui, |ui| {
                        for (i, title) in g.sheets.iter().enumerate() {
                            ui.selectable_value(&mut sheet, i, title);
                        }
                    });
            }
            if let Some(target) = g.nodes[selected].target
                && ui.button("Open subpatch").clicked()
            {
                sheet = target;
            }
            if g.nodes.iter().any(|n| n.parent == Some(selected)) {
                let closed = self.folded.contains(&selected);
                if ui
                    .button(if closed {
                        "Expand branch"
                    } else {
                        "Collapse branch"
                    })
                    .clicked()
                    && !self.folded.remove(&selected)
                {
                    self.folded.insert(selected);
                }
            }
            if ui.button("Fit").clicked() {
                self.reset();
            }
            if ui.button("Locate").clicked() {
                self.zoom = 0.;
            }
            ui.weak("Drag to pan · scroll to zoom");
        });
        if self.sheet != sheet {
            self.sheet = sheet;
            self.reset();
            go = g.nodes.iter().position(|n| n.sheet == sheet);
        }
        go
    }
    fn reset(&mut self) {
        self.zoom = 1.;
        self.pan = Vec2::ZERO;
    }
    fn layout(&self, g: &Graph) -> Vec<Option<Vec2>> {
        let mut coords = Vec::with_capacity(g.nodes.len());
        let mut y = 0.;
        for n in &g.nodes {
            if self.scene {
                coords.push(n.scene.map(|[x, y]| vec2(x, y)));
                continue;
            }
            let visible = n.sheet == self.sheet
                && !n.parent.is_some_and(|p| {
                    coords.get(p).is_none_or(Option::is_none) || self.folded.contains(&p)
                });
            coords.push(visible.then(|| {
                let mut p = vec2(n.pos[0], n.pos[1]);
                if !self.folded.is_empty() {
                    p.y = y;
                    y += 42.;
                }
                p
            }));
        }
        coords
    }
    fn draw(
        &mut self,
        ui: &Ui,
        rect: Rect,
        doc: &Report,
        g: &Graph,
        c: WorkbenchColors,
        click: Option<egui::Pos2>,
    ) -> Option<usize> {
        let selected = self.last.unwrap_or(0);
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 3., c.recessed);
        let mut coords = self.layout(g);
        let mut bounds = Rect::NOTHING;
        for v in coords.iter().flatten() {
            bounds.extend_with(v.to_pos2());
        }
        if !bounds.is_finite() {
            return None;
        }
        let patch = doc.title == "Pure Data";
        let size = if patch {
            vec2(86., 18.)
        } else {
            vec2(164., 30.)
        };
        let fit = (rect.size() / (bounds.size() + size + vec2(12., 12.)))
            .min_elem()
            .min(1.6);
        if self.zoom == 0. {
            self.zoom = 1. / fit;
            self.pan = bounds.center().to_vec2() - coords[selected].unwrap_or_default();
        }
        let scale = fit * self.zoom;
        for v in coords.iter_mut().flatten() {
            *v = rect.center().to_vec2() + self.pan + (*v - bounds.center().to_vec2()) * scale;
        }
        let boxsize = size * scale;
        let delta = if patch {
            vec2(0., boxsize.y / 2.)
        } else {
            vec2(boxsize.x / 2., 0.)
        };
        draw_edges(g, &coords, &p, selected, delta, c);
        let mut hit = None;
        for (i, point) in coords.into_iter().enumerate() {
            let Some(point) = point else { continue };
            let r = Rect::from_center_size(point.to_pos2(), boxsize.max(Vec2::splat(1.)));
            if !rect.intersects(r) {
                continue;
            }
            let active = selected == i;
            let bg = if active { c.accent } else { c.panel };
            p.rect_filled(r, 2., bg);
            p.rect_stroke(r, 2., (1., c.link), egui::StrokeKind::Inside);
            if click.is_some_and(|pt| r.contains(pt)) {
                hit = Some(i);
            }
            if r.height() >= 8. {
                let label = &doc.rows[i].name;
                let prefix = if self.folded.contains(&i) { "▸ " } else { "" };
                let label = if g.sheets[self.sheet] == "Contents" {
                    label
                        .trim_end_matches('/')
                        .rsplit('/')
                        .next()
                        .unwrap_or(label)
                } else {
                    label
                };
                p.with_clip_rect(r).text(
                    r.left_center() + vec2(3., 0.),
                    Align2::LEFT_CENTER,
                    format!("{prefix}{label}"),
                    FontId::proportional((r.height() * 0.58).min(17.)),
                    if active { c.canvas } else { c.text_primary },
                );
            }
        }
        hit
    }
}
pub(super) fn strip(ui: &Ui, rect: Rect, doc: &Report, g: &Graph, c: WorkbenchColors) {
    View {
        zoom: 1.,
        ..Default::default()
    }
    .draw(ui, rect, doc, g, c, None);
}
fn draw_edges(
    g: &Graph,
    coords: &[Option<Vec2>],
    p: &egui::Painter,
    selected: usize,
    delta: Vec2,
    c: WorkbenchColors,
) {
    for &(a, b) in &g.edges {
        if let (Some(from), Some(to)) = (coords[a], coords[b]) {
            let line = [(from + delta).to_pos2(), (to - delta).to_pos2()];
            let color = if a == selected || b == selected {
                c.accent
            } else {
                c.text_secondary
            };
            p.line_segment(line, (1., color));
        }
    }
}
