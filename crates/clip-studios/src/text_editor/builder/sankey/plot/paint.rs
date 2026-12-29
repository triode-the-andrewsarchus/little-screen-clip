use super::*;

impl Band {
    fn paint(&self, scene: &Scene, colors: [Color32; 2], active: bool, dim: bool) {
        let mut strip = egui::Mesh::default();
        let mut top = Vec::new();
        let mut bottom = Vec::new();
        let delta = vec2(0., self.thickness * scene.scale() * 0.5);
        let opacity = if active {
            0.68
        } else if dim {
            0.15
        } else {
            0.41
        };
        for (index, &pt) in self.points.iter().enumerate() {
            let center = scene.xy(pt);
            let t = index as f32 / (self.points.len() - 1) as f32;
            let color = colors[0]
                .lerp_to_gamma(colors[1], t)
                .gamma_multiply(opacity);
            strip.colored_vertex(center - delta, color);
            strip.colored_vertex(center + delta, color);
            if index > 0 {
                let a = (index * 2) as u32;
                strip.add_triangle(a - 2, a - 1, a);
                strip.add_triangle(a - 1, a + 1, a);
            }
            top.push(center - delta);
            bottom.push(center + delta);
        }
        let border = if active {
            scene.colors.accent
        } else {
            scene.colors.recessed.gamma_multiply(0.65)
        };
        let stroke = Stroke::new(if active { 1.5 } else { 1. }, border);
        if delta.y < 1.5 {
            let ink = if active { border } else { colors[0] };
            scene.paint.line(top, Stroke::new(1.5, ink));
        } else {
            scene.paint.add(egui::Shape::mesh(strip));
            scene.paint.line(top, stroke);
            scene.paint.line(bottom, stroke);
        }
    }

    fn badge(&self, scene: &Scene, active: bool, occupied: &mut Vec<Rect>) -> Option<Rect> {
        let c = &scene.colors;
        let center = scene.xy(self.middle());
        let text = compact_number(self.value, 72.);
        let size = (13. * scene.scale()).clamp(11., 15.);
        let font = FontId::monospace(size);
        let galley = scene.paint.layout_no_wrap(text, font, c.text_primary);
        let tag = Rect::from_center_size(center, galley.size() + vec2(12., 5.));
        if !active && occupied.iter().any(|r| r.intersects(tag.expand(2.))) {
            return None;
        }
        occupied.push(tag);
        let stroke = if active {
            Stroke::new(1., c.accent)
        } else {
            Stroke::NONE
        };
        scene
            .paint
            .rect(tag, 4., c.panel, stroke, StrokeKind::Inside);
        scene
            .paint
            .galley(center - galley.size() * 0.5, galley, c.text_primary);
        Some(Rect::from_center_size(
            self.middle(),
            tag.size() / scene.scale(),
        ))
    }
}

impl Plot {
    fn node_ink(&self, scene: &Scene, p: &AppPalette, node: &Node, i: usize, active: bool) {
        let c = &scene.colors;
        let bar = scene.rect(self.bars[i]);
        let color = drawing::series(p, i).lerp_to_gamma(c.text_primary, 0.12);
        let bar = Rect::from_center_size(
            bar.center(),
            vec2(bar.width().max(3.), bar.height().max(3.)),
        );
        scene.paint.rect_filled(bar, 2., color);
        let mut title = scene.rect(self.title(i));
        if active {
            scene.paint.rect_stroke(
                bar.expand(3.),
                4.,
                Stroke::new(1.8, c.accent),
                StrokeKind::Outside,
            );
        }
        if scene.scale() < 0.33 && !active {
            return;
        }
        title = Rect::from_center_size(title.center(), title.size().max(vec2(0., 28.)));
        let inside = title.intersects(bar);
        if active || inside {
            let stroke = if active {
                Stroke::new(1.5, c.accent)
            } else {
                Stroke::new(1., c.border)
            };
            scene
                .paint
                .rect(title, 5., c.panel, stroke, StrokeKind::Inside);
        }
        let offset = vec2(0., 0.22 * title.height());
        let details = |rows: &[usize]| rows.iter().map(|&i| self.bands[i].value).sum::<f64>();
        let (input, output) = (details(&node.incoming), details(&node.outgoing));
        let max_chars = if title.width() >= 77. {
            17
        } else {
            (title.width() / 5.9) as usize
        };
        scene.fitted_text(
            title.center() - offset,
            short(&node.name, max_chars),
            c.text_primary,
            16f32.max(12. / scene.scale()),
            title.width() - 6.,
        );
        let (value, ink) = if let Some(net) = node.imbalance(input, output) {
            (format!("Net {:+}", rounded(net)), c.warning)
        } else {
            (
                compact_number(rounded(input.max(output)), title.width()),
                c.text_secondary,
            )
        };
        scene.fitted_text(
            title.center() + offset,
            value,
            ink,
            14f32.max(11. / scene.scale()),
            title.width() - 5.,
        );
    }
}

impl Editor {
    fn preview(&self) -> Option<Plot> {
        let Gesture::Scale { row, value, .. } = self.drag?.gesture else {
            return None;
        };
        Some(self.plan.plot(&self.data, Some((row, value))))
    }

    pub(super) fn paint(
        &self,
        scene: &Scene,
        p: &AppPalette,
        hover: Option<Hit>,
    ) -> Vec<(usize, Rect)> {
        scene.paint.rect_filled(scene.r, 5., scene.colors.recessed);
        let preview = self.preview();
        let plot = preview.as_ref().unwrap_or(&self.base);
        let highlight = match (self.drag, hover) {
            (None, Some(Hit::Band(i) | Hit::Grip(i, _))) => Some(Pick::Link(i)),
            (None, Some(Hit::Node(i))) => Some(i.into()),
            _ => self.selected(),
        };
        let linked = |i: usize| match highlight {
            Some(Pick::Port(p)) => self.data.flows[i].ends.contains(&p.node),
            Some(Pick::Link(index)) => index == i,
            None => false,
        };
        let dim = hover.is_some() || self.drag.is_some();
        for pass in [false, true] {
            for (i, band) in plot
                .bands
                .iter()
                .enumerate()
                .filter(|(i, _)| linked(*i) == pass)
            {
                let colors = self.data.flows[i].ends.map(|id| drawing::series(p, id));
                band.paint(
                    scene,
                    colors,
                    highlight == Some(Pick::Link(i)),
                    dim && !pass,
                );
            }
        }
        let badges = self.badges(scene, plot, highlight);
        for (i, node) in self.data.nodes.iter().enumerate() {
            let target = self.drag.is_some_and(|d| d.target == Some(i));
            let active = target || highlight == Some(i.into()) || self.selected() == Some(i.into());
            plot.node_ink(scene, p, node, i, active);
        }
        self.grips(scene, plot);
        badges
    }

    fn badges(&self, scene: &Scene, plot: &Plot, highlight: Option<Pick>) -> Vec<(usize, Rect)> {
        let mut occupied: Vec<_> = (0..plot.bars.len())
            .map(|i| scene.rect(plot.title(i)))
            .collect();
        let mut tags = vec![];
        let mut place = |i: usize, active| {
            if let Some(rect) = plot.bands[i].badge(scene, active, &mut occupied) {
                tags.push((i, rect));
            }
        };
        if let Some(Pick::Link(i)) = highlight {
            place(i, true);
        }
        if self.selected() != highlight
            && let Some(Pick::Link(i)) = self.selected()
        {
            place(i, false);
        }
        if self.values && scene.scale() >= 0.4 {
            for i in 0..plot.bands.len() {
                if highlight != Some(Pick::Link(i)) && self.selected() != Some(Pick::Link(i)) {
                    place(i, false);
                }
            }
        }
        tags
    }

    fn grips(&self, scene: &Scene, plot: &Plot) {
        let c = &scene.colors;
        if let Some(Pick::Link(i)) = self.selected() {
            for side in 0..=1 {
                let handle = scene.xy(plot.bands[i].handle(side));
                scene
                    .paint
                    .circle(handle, 5.8, c.panel, Stroke::new(2., c.accent));
            }
        }
        if let Some(Drag { gesture, point, .. }) = self.drag {
            let start = match gesture {
                Gesture::Connect(i) => plot.bars[i].right_center(),
                Gesture::Rewire(i, side) => plot.bands[i].handle(side),
                Gesture::Scale { .. } => return,
            };
            drawing::drag_arrow(
                &scene.paint,
                scene.xy(start),
                scene.xy(point),
                Stroke::new(2.4, c.accent),
            );
        }
    }
}
