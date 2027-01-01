mod mind;
use super::*;
use clip_file_formats::inspection::graph::Graph;
use egui::Vec2;
use std::collections::HashSet;

#[derive(Clone, Copy, PartialEq)]
enum Layout {
    Vertical,
    Horizontal,
    Mind,
}

impl Layout {
    fn of(doc: &Report) -> Self {
        match doc.title.as_str() {
            "Pure Data" | "Max/MSP" => Self::Vertical,
            "XMind" => Self::Mind,
            _ => Self::Horizontal,
        }
    }
}

#[derive(Default)]
pub(super) struct View {
    scene: bool,
    sheet: usize,
    folded: HashSet<usize>,
    camera: Camera,
    last: Option<usize>,
    hover: Option<Vec2>,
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
        if self.last != Some(selected) || self.sheet >= g.sheets.len() {
            self.focus(doc, g, selected);
        }
        let go = self.toolbar(ui, doc, g, selected);
        let (rect, response) = ui.allocate_exact_size(
            vec2(ui.available_width(), height),
            egui::Sense::click_and_drag(),
        );
        self.camera.navigate(ui, rect, &response);
        let clicked = response
            .clicked()
            .then(|| response.interact_pointer_pos())
            .flatten();
        self.draw(ui, rect, doc, g, c, clicked).or(go)
    }
    fn focus(&mut self, doc: &Report, g: &Graph, selected: usize) {
        let hierarchy = g.inventory_start.is_some() || !doc.branches.is_empty();
        if self.last.is_none() && hierarchy && g.nodes.len() > 16 {
            self.folded
                .extend(g.nodes.iter().filter_map(|node| node.parent).filter(|&i| {
                    doc.branches.is_empty() || (g.nodes[i].parent.is_some() && i != selected)
                }));
        }
        if self.sheet != g.nodes[selected].sheet {
            self.camera = Camera::default();
        }
        self.camera.locate = hierarchy && g.nodes.len() > 6;
        self.last = Some(selected);
        self.sheet = g.nodes[selected].sheet;
        let mut parent = g.nodes[selected].parent;
        while let Some(p) = parent {
            self.folded.remove(&p);
            parent = g.nodes[p].parent;
        }
    }

    fn toolbar(&mut self, ui: &mut Ui, doc: &Report, g: &Graph, selected: usize) -> Option<usize> {
        let mut go = None;
        let mut sheet = self.sheet;
        ui.horizontal_wrapped(|ui| {
            if g.nodes.iter().any(|node| node.scene.is_some())
                && ui
                    .checkbox(&mut self.scene, "Scene positions")
                    .on_hover_text("Node origins in 2D, using saved translations")
                    .changed()
            {
                self.camera = Camera::default();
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
                && ui
                    .button(if doc.title == "Node-RED" {
                        "Open subflow"
                    } else {
                        "Open subpatch"
                    })
                    .clicked()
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
                {
                    if !self.folded.remove(&selected) {
                        self.folded.insert(selected);
                    }
                    self.camera.locate = true;
                }
            }
            self.camera
                .tools(ui, !self.scene || g.nodes[selected].scene.is_some());
        });
        if self.sheet != sheet {
            self.sheet = sheet;
            self.camera = Camera::default();
            go = g.nodes.iter().position(|n| n.sheet == sheet);
        }
        go
    }
    fn layout(&self, g: &Graph) -> Vec<Option<Vec2>> {
        let mut coords = Vec::with_capacity(g.nodes.len());
        let mut y = 0.;
        for n in &g.nodes {
            let visible = n.sheet == self.sheet
                && !n.parent.is_some_and(|p| {
                    coords.get(p).is_none_or(Option::is_none) || self.folded.contains(&p)
                });
            if self.scene {
                coords.push(n.scene.filter(|_| visible).map(Vec2::from));
                continue;
            }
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
    fn boxes(
        &mut self,
        g: &Graph,
        rect: Rect,
        layout: Layout,
        selected: usize,
    ) -> Option<Vec<Option<Rect>>> {
        let mut positions = self.layout(g);
        let default_size = match layout {
            Layout::Vertical => vec2(86., 18.),
            Layout::Horizontal => vec2(164., 30.),
            Layout::Mind => {
                mind::arrange(g, &mut positions);
                mind::NODE_SIZE
            }
        };
        let mut bounds = Rect::NOTHING;
        let mut boxes: Vec<_> = positions
            .into_iter()
            .zip(&g.nodes)
            .map(|(point, node)| {
                let size = node.size.map(Vec2::from).unwrap_or(default_size);
                let r = Rect::from_center_size(point?.to_pos2(), size);
                bounds = bounds.union(r);
                Some(r)
            })
            .collect();
        let ts = if let Some(pointer) = self.hover {
            mind::hover_transform(rect, bounds, pointer)?
        } else {
            self.camera
                .transform(rect, bounds, boxes.get(selected)?.map(|r| r.center()))?
        };
        for r in boxes.iter_mut().flatten() {
            *r = ts.mul_rect(*r);
        }
        Some(boxes)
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
        let layout = Layout::of(doc);
        let boxes = self.boxes(g, rect, layout, selected)?;
        draw_edges(g, &boxes, &p, selected, layout, c);
        let mut hit = None;
        for (i, position) in boxes.into_iter().enumerate() {
            let Some(r) = position else {
                continue;
            };
            if !rect.intersects(r) {
                continue;
            }
            let active = selected == i;
            let bg = if active { c.accent } else { c.panel };
            p.rect_filled(r, 2., bg);
            p.rect_stroke(r, 2., (1., c.link), egui::StrokeKind::Inside);
            draw_ports(&p, r, g.nodes[i].ports, layout == Layout::Vertical, c);
            if click.is_some_and(|pt| r.contains(pt)) {
                hit = Some(i);
            }
            if layout == Layout::Mind {
                mind::label(
                    &p,
                    r,
                    &doc.rows[i].name,
                    active,
                    self.folded.contains(&i),
                    c,
                );
            } else if r.height() >= 8. {
                let label = &doc.rows[i].name;
                let prefix = if self.folded.contains(&i) { "▸ " } else { "" };
                let label = if g.inventory_start.is_some() {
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
    if Layout::of(doc) == Layout::Mind {
        mind::strip(ui, rect, doc, g, c);
    } else if let Some(first) = g.inventory_start {
        let (metadata, listing) = rect.split_left_right_at_fraction(0.55);
        super::facts(ui, metadata, &doc.summary, doc.rows.iter().take(first), c);
        if listing.width() > 110. {
            super::facts(ui, listing, "Contents", doc.rows.iter().skip(first), c);
        }
    } else {
        let area = super::with_summary(ui, rect, doc, c);
        if doc.branches.len() > 12 {
            outline(ui, area, doc, c);
        } else {
            View::default().draw(ui, area, doc, g, c, None);
        }
    }
}
// Large SVDs can contain thousands of fields. Fit the first four levels
// across the strip instead of shrinking an entire circuit tree into a line.
fn outline(ui: &Ui, area: Rect, doc: &Report, c: WorkbenchColors) {
    let p = ui.painter_at(area);
    let step = area.width() / doc.branches.len() as f32;
    let h = area.height() / 4.;
    let fills = [c.link, c.accent, c.text_secondary, c.text_muted];
    let mut right = [f32::NEG_INFINITY; 4];
    for (i, b) in doc.branches.iter().enumerate().filter(|(_, b)| b.depth < 4) {
        let end = area.left() + step * b.end as f32;
        if end - right[b.depth] < 1. {
            continue;
        }
        right[b.depth] = end;
        let x = area.left() + step * i as f32;
        let top = area.top() + h * b.depth as f32;
        let width = (end - x - 0.8).max(0.8);
        let rect = Rect::from_min_size(pos2(x, top), vec2(width, (h - 1.).max(0.5)));
        let color = fills[b.depth].gamma_multiply(if i % 2 == 0 { 0.85 } else { 0.65 });
        p.rect_filled(rect, 1, color);
        if width > 40. && h > 10. {
            p.with_clip_rect(rect).text(
                pos2(x + 3., rect.center().y),
                Align2::LEFT_CENTER,
                &doc.rows[i].name,
                FontId::monospace(10.),
                c.canvas,
            );
        }
    }
}

fn port(r: Rect, vertical: bool, output: bool, index: u16, count: u16) -> egui::Pos2 {
    let t = (f32::from(index) + 0.5) / f32::from(count.max(1));
    if vertical {
        pos2(
            r.left() + t * r.width(),
            if output { r.bottom() } else { r.top() },
        )
    } else {
        pos2(
            if output { r.right() } else { r.left() },
            r.top() + t * r.height(),
        )
    }
}

fn draw_ports(p: &egui::Painter, r: Rect, ports: [u16; 2], vertical: bool, c: WorkbenchColors) {
    if r.height() < 10. {
        return;
    }
    for (side, count) in ports.into_iter().enumerate() {
        for n in 0..count.min(32) {
            let at = port(r, vertical, side == 1, n, count);
            p.circle(at, 2.4, c.recessed, (1., c.link));
        }
    }
}

fn draw_edges(
    g: &Graph,
    boxes: &[Option<Rect>],
    p: &egui::Painter,
    selected: usize,
    layout: Layout,
    c: WorkbenchColors,
) {
    let vertical = layout == Layout::Vertical;
    for (i, &(a, b)) in g.edges.iter().enumerate() {
        let (Some(from), Some(to)) = (boxes[a], boxes[b]) else {
            continue;
        };
        let [out, input] = g.jacks.get(i).copied().unwrap_or_default();
        let start = port(from, vertical, true, out, g.nodes[a].ports[1]);
        let end = port(to, vertical, false, input, g.nodes[b].ports[0]);
        let color = if a == selected || b == selected {
            c.accent
        } else {
            c.text_secondary
        };
        if layout == Layout::Mind && from.height() > 7. && g.nodes[b].parent == Some(a) {
            if p.clip_rect().intersects(Rect::from_two_pos(start, end)) {
                super::super::connection(p, start, end, color);
            }
        } else {
            p.line_segment([start, end], (1., color));
        }
        if !g.jacks.is_empty() && start.distance(end) > 24. {
            let step = (end - start).normalized() * 13.;
            p.arrow(end - step * 1.4, step, (1.25, color));
        }
    }
}

#[derive(Default)]
pub(super) struct Camera {
    zoom: f32,
    pan: Vec2,
    locate: bool,
}

impl Camera {
    pub(super) fn tools(&mut self, ui: &mut Ui, can_locate: bool) {
        if ui.button("Fit").clicked() {
            *self = Self::default();
        }
        if can_locate && ui.button("Locate").clicked() {
            self.locate = true;
        }
        ui.weak("Drag to pan · scroll to zoom");
    }
    pub(super) fn navigate(&mut self, ui: &Ui, rect: Rect, response: &egui::Response) {
        self.pan += response.drag_delta();
        if response.hovered() {
            let z = self.zoom.max(1.);
            self.zoom =
                (z * (0.003 * ui.input(|i| i.smooth_scroll_delta.y)).exp()).clamp(1., 32768.);
            let anchor = response.hover_pos().unwrap_or(rect.center()) - rect.center();
            self.pan = anchor - (anchor - self.pan) * (self.zoom / z);
        }
    }
    pub(super) fn transform(
        &mut self,
        rect: Rect,
        bounds: Rect,
        target: Option<egui::Pos2>,
    ) -> Option<egui::emath::TSTransform> {
        self.transform_capped(rect, bounds, target, 1.6)
    }

    /// Fit image-like documents to their pane, including physical drawings
    /// whose coordinate units can be much smaller than screen points.
    pub(super) fn image_view(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        bounds: Rect,
    ) -> Option<(egui::Response, egui::emath::TSTransform)> {
        if !area.is_positive() {
            return None;
        }
        let response = ui.allocate_rect(area, egui::Sense::click_and_drag());
        self.navigate(ui, area, &response);
        let transform = self.transform_capped(area, bounds, None, f32::INFINITY)?;
        Some((response, transform))
    }

    pub(super) fn transform_capped(
        &mut self,
        rect: Rect,
        bounds: Rect,
        target: Option<egui::Pos2>,
        max_fit: f32,
    ) -> Option<egui::emath::TSTransform> {
        if !bounds.is_finite() || !rect.is_positive() {
            return None;
        }
        let fit = (rect.size() / (bounds.size() + vec2(12., 12.)))
            .min_elem()
            .min(max_fit);
        if std::mem::take(&mut self.locate)
            && let Some(point) = target
        {
            self.zoom = (1. / fit).max(1.);
            self.pan = (bounds.center() - point) * self.zoom * fit;
        }
        let scale = fit * self.zoom.max(1.);
        Some(egui::emath::TSTransform::new(
            rect.center().to_vec2() + self.pan - bounds.center().to_vec2() * scale,
            scale,
        ))
    }
}

#[test]
fn scene_positions_respect_folded_ancestors() {
    use clip_file_formats::inspection::graph::Node;
    let mut graph = Graph::default();
    for (i, parent) in [None, Some(0), Some(1)].into_iter().enumerate() {
        graph.nodes.push(Node {
            ports: [0, 0],
            size: None,
            scene: Some([i as f32, 0.]),
            target: None,
            sheet: 0,
            parent,
            pos: [0., 0.],
        });
    }
    let mut view = View {
        scene: true,
        ..Default::default()
    };
    assert_eq!(view.layout(&graph).iter().flatten().count(), 3);
    view.folded.insert(0);
    assert_eq!(view.layout(&graph), [Some(Vec2::ZERO), None, None]);
}
