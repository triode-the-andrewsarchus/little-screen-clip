use super::*;
use egui::Painter;
use layout::Tile;

struct Paint<'a> {
    painter: &'a Painter,
    tree: &'a Treemap,
    palette: &'a AppPalette,
    colors: WorkbenchColors,
    hover: Option<Hit>,
}

impl Layout {
    pub(super) fn paint(
        &self,
        p: &Painter,
        palette: &AppPalette,
        tree: &Treemap,
        hover: Option<Hit>,
        list: bool,
    ) {
        let ink = Paint {
            painter: p,
            palette,
            tree,
            hover,
            colors: WorkbenchColors::from_palette(palette),
        };
        if self.tiles.is_empty() {
            let text = if tree.doc.nodes[tree.cursor.root].children.is_empty() {
                "Add an item or group to begin"
            } else {
                "Choose Outline to edit items with no visible area"
            };
            p.text(
                p.clip_rect().center(),
                Align2::CENTER_CENTER,
                text,
                FontId::proportional(15.),
                ink.colors.text_secondary,
            );
            return;
        }
        for t in &self.tiles {
            if t.rect.intersects(p.clip_rect()) {
                ink.tile(t, list);
            }
        }
        for (k, cut) in self.cuts.iter().enumerate() {
            let active = if let Some(Drag::Resize { cut: old, .. }) = &tree.drag {
                cut.same_boundary(old)
            } else {
                hover == Some(Hit::Cut(k))
            };
            ink.grip(cut, active);
        }
        if let Some(Drag::Move { at, destination }) = tree.drag
            && let Some(t) = self.tiles.iter().find(|t| t.id == tree.cursor.selected)
        {
            let from = t.rect.expand(1.).clamp(at);
            let tip = destination
                .and_then(|target| {
                    let (Drop::Into(id) | Drop::Exchange(id)) = target;
                    self.tiles.iter().find(|t| t.id == id)
                })
                .map_or(at, |t| t.rect.clamp(from));
            if from.distance(tip) > 8. {
                drawing::drag_arrow(p, from, tip, Stroke::new(2., ink.colors.accent));
            }
        }
    }
}

impl Paint<'_> {
    fn tile(&self, tile: &Tile, list: bool) {
        let id = tile.id;
        let tint = self.tree.ink(self.palette, id);
        let active =
            id == self.tree.cursor.selected && !matches!(self.tree.drag, Some(Drag::Resize { .. }));
        let hover = self.hover == Some(Hit::Item(id));
        let inside = matches!(self.tree.drag, Some(Drag::Move { destination: Some(Drop::Into(i) | Drop::Exchange(i)), .. }) if i == id);
        let stroke = if inside {
            Stroke::new(3., self.colors.success)
        } else if active {
            Stroke::new(2.2, self.colors.accent)
        } else if hover {
            Stroke::new(1.6, self.colors.text_primary)
        } else {
            Stroke::new(1., self.colors.recessed.lerp_to_gamma(tint, 0.48))
        };
        let shade = if tile.expanded || list {
            0.12
        } else if active || hover {
            0.29
        } else {
            0.20
        };
        let fill = self.colors.panel.lerp_to_gamma(tint, shade);
        let r = tile.rect;
        self.painter.rect(r, 5., fill, stroke, StrokeKind::Inside);
        let p = self.painter.with_clip_rect(r.shrink(1.));
        if list {
            self.row(&p, tile, tint);
        } else if tile.expanded {
            self.group(&p, tile, tint);
        } else if r.width() >= 26. && r.height() >= 16. {
            self.label(&p, tile);
        }
    }

    fn group(&self, p: &Painter, t: &Tile, tint: Color32) {
        let r = t.rect;
        let top = r.top() + 15.;
        let value = weights::show(self.tree.weights()[t.id]);
        let width = (value.len() as f32 * 8. + 8.).min(r.width() * 0.4);
        let mut header = Rect::from_center_size(pos2(r.center().x, top), vec2(r.width(), 25.));
        p.circle_filled(pos2(r.left() + 13., top), 4., tint);
        header.min.x += 23.;
        header.max.x -= 9.;
        let (name, total) = header.split_left_right_at_x(header.right() - width);
        fitted_line(
            Align2::LEFT_CENTER,
            p,
            name,
            &self.tree.doc.nodes[t.id].name,
            14.,
            self.colors.text_primary,
        );
        fitted_line(
            Align2::RIGHT_CENTER,
            p,
            total,
            &value,
            13.,
            self.colors.text_secondary,
        );
    }

    fn label(&self, p: &Painter, t: &Tile) {
        let r = t.rect.shrink(5.);
        let n = &self.tree.doc.nodes[t.id];
        let value = self.tree.weights()[t.id];
        let name = if n.group() {
            format!("{}  ›", n.name)
        } else {
            n.name.clone()
        };
        let compact = r.height() < 40.;
        let size = if r.width() > 140. && r.height() > 108. {
            18.
        } else {
            14.
        };
        let extra = r.height() > 78. && r.width() > 46.;
        let offset = if compact {
            0.
        } else if extra {
            23.
        } else {
            11.
        };
        let area = |y: f32| r.translate(vec2(0., y));
        fitted_line(
            Align2::CENTER_CENTER,
            p,
            area(-offset),
            &name,
            size,
            self.colors.text_primary,
        );
        if compact {
            return;
        }
        let large = if extra {
            (r.width() / 6.).clamp(18., 28.)
        } else {
            15.
        };
        let quantity =
            numbers::compact_number(value as f64 / weights::UNIT as f64, r.width() * 13. / large);
        fitted_line(
            Align2::CENTER_CENTER,
            p,
            area(if extra { 0. } else { 10. }),
            &quantity,
            large,
            self.colors.text_primary,
        );
        if extra {
            let percent = share(value, self.tree.weights()[self.tree.cursor.root]);
            fitted_line(
                Align2::CENTER_CENTER,
                p,
                area(24.),
                &percent,
                13.,
                self.colors.text_secondary,
            );
        }
    }

    fn row(&self, p: &Painter, t: &Tile, tint: Color32) {
        let root = self.tree.cursor.root;
        let node = &self.tree.doc.nodes[t.id];
        let depth = node.depth - self.tree.doc.nodes[root].depth - 1;
        let r = t.rect.shrink(8.);
        let (mut label, rest) = r.split_left_right_at_fraction(0.46);
        let (bar, detail) = rest.split_left_right_at_fraction(0.40);
        let (amount, percent) = detail.split_left_right_at_fraction(0.60);
        label.min.x += (depth as f32 * 16.).min(label.width() * 0.55);
        p.circle_filled(
            label.left_center() + vec2(5., 0.),
            if node.group() { 5. } else { 3. },
            tint,
        );
        label.min.x += 16.;
        let name = if node.group() {
            format!("{}  ›", node.name)
        } else {
            node.name.clone()
        };
        fitted_line(
            Align2::LEFT_CENTER,
            p,
            label,
            &name,
            14.,
            self.colors.text_primary,
        );
        let value = self.tree.weights()[t.id];
        let total = self.tree.weights()[root];
        let width = (bar.width() - 10.).max(1.);
        let track = Rect::from_center_size(bar.center(), vec2(width, 6.));
        p.rect_filled(track, 3., self.colors.recessed);
        let (filled, _) = track.split_left_right_at_fraction(value as f32 / total.max(1) as f32);
        p.rect_filled(filled, 3., tint);
        fitted_line(
            Align2::RIGHT_CENTER,
            p,
            amount,
            &weights::show(value),
            14.,
            self.colors.text_primary,
        );
        fitted_line(
            Align2::RIGHT_CENTER,
            p,
            percent,
            &share(value, total),
            13.,
            self.colors.text_secondary,
        );
    }

    fn grip(&self, cut: &Divider, active: bool) {
        let line = cut.line;
        let axis = if cut.vertical {
            vec2(0., 1.)
        } else {
            vec2(1., 0.)
        };
        if active {
            let delta = axis * (line.size().max_elem() * 0.5 - 3.);
            self.painter.line_segment(
                [line.center() - delta, line.center() + delta],
                Stroke::new(2., self.colors.accent),
            );
        }
        let ink = if active {
            self.colors.accent
        } else {
            self.colors.border
        };
        let size = if cut.vertical {
            vec2(3., 22.)
        } else {
            vec2(22., 3.)
        };
        self.painter
            .rect_filled(Rect::from_center_size(line.center(), size), 2., ink);
    }
}
