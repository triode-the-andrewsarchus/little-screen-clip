use super::*;
use canvas::Tip;
use clip_ui::ui_ext::trace_ink;
use edit::Place;
use tools::Drag;

mod glyph;
pub(super) use glyph::draw as glyph;

fn dotted(sc: &Scene<'_>, r: Rect, color: Color32) {
    let path = [
        r.left_top(),
        r.right_top(),
        r.right_bottom(),
        r.left_bottom(),
        r.left_top(),
    ];
    sc.paint.extend(egui::Shape::dashed_line(
        &path,
        Stroke::new(1.2, color),
        5.,
        4.,
    ));
}

fn tint(p: &AppPalette, item: &Item) -> Color32 {
    item.tint.unwrap_or_else(|| {
        drawing::series(
            p,
            match item.data.block_type.as_str() {
                "cylinder" => 3,
                "diamond" => 6,
                "composite" => 4,
                "circle" | "doublecircle" | "hexagon" => 1,
                "stadium" | "round" | "block_arrow" => 2,
                _ => 0,
            },
        )
    })
}

fn marker(code: &str) -> Tip {
    if code == "arrow_point" {
        Tip::Arrow
    } else {
        Tip::Line
    }
}

impl Blocks {
    pub(super) fn paint(
        &self,
        sc: &Scene<'_>,
        p: &AppPalette,
        pt: Option<Pos2>,
        hover: Option<Pick>,
    ) {
        sc.background();
        self.ruler(sc);
        let on = |i: usize| {
            hover == Some(i.into())
                || self.tools.selected == Some(i.into())
                || self.tools.from == Some(i)
        };
        for (i, item) in self
            .grid
            .items
            .iter()
            .enumerate()
            .skip(1)
            .filter(|(_, item)| item.group())
        {
            self.frame(sc, i, tint(p, item), on(i))
        }
        self.holes(sc, pt);
        self.links(sc, hover);
        for (i, item) in self
            .grid
            .items
            .iter()
            .enumerate()
            .skip(1)
            .filter(|(_, item)| !item.gap())
        {
            if !item.group() {
                self.shape(sc, i, tint(p, item), on(i))
            }
            if on(i) || self.tools.connect {
                self.handles(sc, i)
            }
        }
        for (i, route) in self.map.routes.iter().enumerate() {
            if let Some(label) = route.label
                && sc.r.intersects(sc.rect(label))
            {
                sc.line_label(
                    label,
                    &self.grid.links[i].data.label,
                    self.tools.selected == Some(Pick::Link(i)),
                );
            }
        }
        if let Some(pos) = pt {
            self.feedback_on_grid(sc, pos)
        }
    }

    fn ruler(&self, sc: &Scene<'_>) {
        let top = &self.map.tiles[0];
        let fg = sc.colors.text_muted;
        for col in 0..top.columns {
            let center = pos2(20. + (col as f32 + 0.5) * top.pitch - 26., 15.);
            let text = if col < 26 {
                char::from(b'A' + col as u8).to_string()
            } else {
                (col + 1).to_string()
            };
            sc.fitted_text(sc.xy(center), text, fg, 12., 32.);
            for side in [-1., 1.] {
                let ends =
                    [14., top.pitch * 0.5 - 26.].map(|dx| sc.xy(center + vec2(side * dx, 0.)));
                sc.paint
                    .line_segment(ends, Stroke::new(1., sc.colors.border));
            }
        }
    }

    fn frame(&self, sc: &Scene<'_>, i: usize, tint: Color32, active: bool) {
        let tile = &self.map.tiles[i];
        let rect = sc.rect(tile.rect);
        if !sc.r.intersects(rect) {
            return;
        }
        let c = sc.colors;
        let k = sc.scale();
        let border = if active {
            c.accent
        } else {
            trace_ink(c.recessed, tint)
        };
        sc.paint.rect(
            rect,
            10.,
            c.recessed.lerp_to_gamma(tint, 0.065),
            Stroke::new(
                if active { 2. } else { 1. },
                border.gamma_multiply(if active { 1. } else { 0.68 }),
            ),
            StrokeKind::Inside,
        );
        let item = &self.grid.items[i];
        let left = rect.min + vec2(16., 20.) * k;
        let label = short(item.caption(), tile.caption_limit());
        sc.paint.text(
            left,
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(14. * k),
            border,
        );
        let right = rect.right_top() + vec2(-16., 20.) * k;
        sc.paint.text(
            right,
            Align2::RIGHT_CENTER,
            units(tile.columns, "column"),
            FontId::proportional(12. * k),
            c.text_secondary,
        );
    }

    fn holes(&self, sc: &Scene<'_>, pt: Option<Pos2>) {
        let c = sc.colors;
        for slot in &self.map.slots {
            let rect = sc.rect(slot.rect);
            if !sc.r.intersects(rect) {
                continue;
            }
            let explicit = matches!(slot.place, Place::Gap(..));
            let selected = matches!(slot.place,Place::Gap(i,_) if Some(i)==self.tools.node());
            let hovered = pt.is_some_and(|p| slot.rect.contains(p));
            let active = hovered || selected || self.tools.adding.is_some();
            let edge = if active {
                c.accent
            } else if explicit {
                c.text_muted
            } else {
                c.border
            };
            if hovered {
                sc.paint
                    .rect_filled(rect, 4., c.accent.gamma_multiply(0.09));
            }
            paint_slot(sc, *slot, edge, active);
        }
    }

    fn links(&self, sc: &Scene<'_>, hover: Option<Pick>) {
        for (i, wire) in self.map.routes.iter().enumerate() {
            let edge = &self.grid.links[i];
            let selected = self.tools.selected == Some(Pick::Link(i));
            let active = hover == Some(Pick::Link(i)) || selected;
            let tips = [
                edge.data.arrow_type_start.as_deref(),
                edge.data.arrow_type_end.as_deref(),
            ]
            .map(|v| marker(v.unwrap_or("")));
            let heavy = edge.data.thickness.as_str() == "thick";
            let color = (!active && heavy).then_some(sc.colors.text_primary);
            sc.line(
                &wire.points,
                tips,
                edge.data.pattern.as_str() == "dotted",
                active || heavy,
                color,
            );
        }
    }

    fn shape(&self, sc: &Scene<'_>, i: usize, tint: Color32, active: bool) {
        let c = sc.colors;
        let k = sc.scale();
        let item = &self.grid.items[i];
        let r = sc.rect(self.map.tiles[i].rect);
        if !sc.r.intersects(r) {
            return;
        }
        let alpha = if item.tint.is_some() { 0.89 } else { 0.12 };
        let fill = c
            .raised
            .lerp_to_gamma(tint, if active { alpha + 0.08 } else { alpha });
        let border = if active {
            c.accent
        } else {
            trace_ink(fill, item.stroke.unwrap_or(tint)).gamma_multiply(0.9)
        };
        let stroke = Stroke::new(if active { 2.3 } else { 1.45 }, border);
        let kind = item.data.block_type.as_str();
        glyph(&sc.paint, r, kind, &item.data.directions, fill, stroke, k);
        let mut at = r.center();
        let width = match kind {
            "diamond" => 0.62,
            "circle" | "doublecircle" | "block_arrow" | "hexagon" => 0.69,
            "cylinder" => {
                at.y += k * 5.;
                0.82
            }
            _ => 0.8,
        };
        let fg = trace_ink(fill, c.text_primary);
        sc.fitted_text(
            at,
            short(&item.caption().replace('\n', " "), 48),
            fg,
            16.,
            r.width() * width,
        );
    }

    fn handles(&self, sc: &Scene<'_>, i: usize) {
        let tile = &self.map.tiles[i];
        let c = sc.colors;
        let k = sc.scale();
        if self.grid.items[i].named() {
            sc.paint.circle(
                sc.xy(tile.socket()),
                (5.2 * k).max(3.),
                c.recessed,
                Stroke::new(2., c.accent),
            );
        }
        if self.tools.node() == Some(i) {
            let grip = sc.xy(tile.resize());
            sc.paint.rect_filled(
                Rect::from_center_size(grip, vec2(13., 12.) * k),
                2.,
                c.accent,
            );
            for d in [-2., 2.] {
                sc.paint.line_segment(
                    [grip + vec2(d, -3.) * k, grip + vec2(d, 3.) * k],
                    Stroke::new(1.1, c.recessed),
                );
            }
        }
    }

    pub(super) fn place_rect(&self, place: Place) -> Option<Rect> {
        match place {
            Place::Beside(i, after) => {
                let rect = self.map.tiles[i].rect;
                let at = if after {
                    rect.right_center() + vec2(12., 0.)
                } else {
                    rect.left_center() - vec2(12., 0.)
                };
                Some(Rect::from_center_size(at, vec2(5., rect.height())))
            }
            Place::Swap(i) => Some(self.map.tiles[i].rect.expand(5.)),
            _ => self
                .map
                .slots
                .iter()
                .find(|s| s.place == place)
                .map(|s| s.rect),
        }
    }

    fn feedback_on_grid(&self, sc: &Scene<'_>, pt: Pos2) {
        let c = sc.colors;
        let (rect, label) = if let Some(Drag::Resize(i)) = self.tools.drag {
            let tile = &self.map.tiles[i];
            let item = &self.grid.items[i];
            let width = self.width_at(i, pt);
            let mut rect = tile.rect;
            rect.max.x += self.map.tiles[item.parent].pitch * (width as f32 - item.span as f32);
            (rect, units(width, "column"))
        } else if let Some(i) = self.tools.from {
            drawing::drag_arrow(
                &sc.paint,
                sc.xy(self.map.tiles[i].socket()),
                sc.xy(pt),
                Stroke::new(2.2, c.accent),
            );
            return;
        } else if let Some(place) = self.placement(pt)
            && let Some(rect) = self.place_rect(place)
        {
            let title = match place {
                Place::Swap(_) => "Swap",
                Place::Beside(..) => "Insert",
                _ => "Place",
            };
            (rect, title.to_owned())
        } else {
            return;
        };
        let r = sc.rect(rect);
        sc.paint.rect(
            r,
            5.,
            c.accent.gamma_multiply(0.15),
            Stroke::new(2., c.accent),
            StrokeKind::Outside,
        );
        let tag = Rect::from_center_size(r.center_top() - vec2(0., 14.), vec2(84., 22.));
        sc.paint.rect_filled(tag, 5., c.accent);
        sc.paint.text(
            tag.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(12.),
            trace_ink(c.accent, c.recessed),
        );
    }
}

fn paint_slot(sc: &Scene<'_>, slot: layout::Slot, edge: Color32, active: bool) {
    let rect = sc.rect(slot.rect);
    let explicit = matches!(slot.place, Place::Gap(..));
    let k = sc.scale();
    let c = sc.colors;
    if active || explicit || slot.rect.height() > 35. {
        dotted(sc, rect, edge);
    } else {
        for sign in [-1., 1.] {
            let ends =
                [11. * k, rect.width() * 0.5 - 4.].map(|dx| rect.center() + vec2(sign * dx, 0.));
            sc.paint.line_segment(ends, Stroke::new(1., edge));
        }
    }
    let plus = if active { c.accent } else { c.text_muted };
    let center = sc.xy(slot.button);
    if explicit {
        sc.paint
            .circle_stroke(center, k * 12., Stroke::new(1., edge));
    }
    for d in [Vec2::X, Vec2::Y] {
        sc.paint.line_segment(
            [center - d * k * 5., center + d * k * 5.],
            Stroke::new(1.5, plus),
        );
    }
}
