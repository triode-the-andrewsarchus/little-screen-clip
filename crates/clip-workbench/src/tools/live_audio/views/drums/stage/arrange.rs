//! Change the stage on release. Rewriting the acoustic delay lines on
//! every pointer event would introduce clicks and fragment undo history.
use super::*;

fn destination(kit: &Kit, id: usize, cursor: Vec2) -> (Option<usize>, [f32; 2]) {
    let r = LAYOUT[id].2;
    let x = cursor.x.clamp(r, 1. - r);
    let y = cursor.y.clamp(r, 0.72 - r);
    let mut target = None;
    let mut nearest = f32::INFINITY;
    for j in kit.bank(percussion(id)).filter(|&i| i != id) {
        let [a, b] = kit.positions.0[j];
        let d = (x - a).hypot(y - b);
        if d < r.max(LAYOUT[j].2) && d < nearest {
            target = Some(j);
            nearest = d;
        }
    }
    (target, [x, y])
}

impl Drums {
    fn arrange_tools(&mut self, ui: &mut Ui) {
        let ids = self.kit.bank(self.play.percussion);
        ui.horizontal_wrapped(|ui| {
            if ui
                .button("Mirror")
                .on_hover_text("Switch between right- and left-handed layouts")
                .clicked()
            {
                for i in ids.clone() {
                    let [x, y] = self.kit.positions.0[i];
                    self.kit.move_piece(i, [1. - x, y]);
                    self.kit.placement.stands[i].yaw *= -1.;
                }
            }
            if ui.button("Reset positions").clicked() {
                let default = self.kit.home_positions();
                for i in ids.clone() {
                    self.kit.move_piece(i, default.0[i]);
                    self.kit.placement.stands[i] = placement::Stand::factory(self.kit.role(i));
                }
            }
            if ui
                .button("Pan to kit")
                .on_hover_text("Reset close-mic panning to follow kit positions.")
                .clicked()
            {
                for i in ids {
                    self.kit.channels[i].pan = self.kit.positions.0[i][0] * 2. - 1.;
                }
            }
            ui.separator();
            ui.weak("Drag to move or swap · Click to play");
        });
    }

    fn stand_controls(&mut self, ui: &mut Ui) {
        let id = self.play.selected;
        let body = placement::Geometry::new(&self.kit).instruments[id];
        let auto = placement::Stand::nominal_height(id, self.kit.pieces[id]);
        let mount = &mut self.kit.placement.stands[id];
        let mut height = mount.height.unwrap_or(auto) * 100.;
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(
                trace_color(ui, mix::color(id)),
                self.kit.pieces[id].label(id),
            );
            ui.label(if self.kit.pieces[id].role(id) == KICK {
                "Center"
            } else {
                "Height"
            });
            if ui
                .add(
                    egui::DragValue::new(&mut height)
                        .fixed_decimals(1)
                        .suffix(" cm")
                        .range(0.0..=700.)
                        .speed(0.2),
                )
                .on_hover_text("Measured from the floor to the batter, cymbal or kick center")
                .changed()
            {
                mount.height = Some(height * 0.01);
            }
            for (label, angle) in [("Tilt", &mut mount.tilt), ("Azimuth", &mut mount.yaw)] {
                ui.label(label);
                ui.add(
                    egui::DragValue::new(angle)
                        .fixed_decimals(1)
                        .suffix("°")
                        .range(-180.0..=180.)
                        .speed(0.25),
                );
            }
            if ui
                .button("Reset stand")
                .on_hover_text("Restore automatic height and original angles")
                .clicked()
            {
                *mount = placement::Stand::factory(self.kit.pieces[id].role(id));
            }
            if body.limit.is_some() {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!("Room limit · {:.1} cm high", body.anchor.z * 100.),
                );
            }
        });
    }

    fn dragged_kit(
        &mut self,
        ui: &Ui,
        response: &egui::Response,
        origin: Pos2,
        size: f32,
        faces: &[Face; N],
    ) -> Kit {
        let outlines: [_; N] = std::array::from_fn(|i| self.outline(i));
        let hovered = |pt: Pos2| {
            self.kit
                .bank(self.play.percussion)
                .filter(|&i| faces[i].hit(pt, outlines[i]).is_some())
                .min_by(|&i, &j| {
                    (pt - faces[i].c)
                        .length_sq()
                        .total_cmp(&(pt - faces[j].c).length_sq())
                })
        };
        if let Some(i) = response.hover_pos().and_then(hovered) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            if response.clicked() {
                self.select(i);
                self.strike();
                return self.kit;
            }
        }
        if response.drag_started() {
            self.moving = ui.input(|s| s.pointer.press_origin()).and_then(|pt| {
                let i = hovered(pt)?;
                Some((i, faces[i].c - pt))
            });
        }
        if !response.dragged() && !response.drag_stopped() {
            self.moving = None;
        }
        let mut preview = self.kit;
        if let Some((id, offset)) = self.moving
            && let Some(pt) = response.interact_pointer_pos()
        {
            self.select(id);
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            let (swap, point) = destination(&self.kit, id, (pt + offset - origin) / size);
            if let Some(other) = swap {
                preview.move_piece(other, self.kit.positions.0[id]);
                preview.move_piece(id, self.kit.positions.0[other]);
            } else {
                preview.move_piece(id, point);
            }
            if response.drag_stopped() {
                self.moving = None;
                if response.rect.contains(pt) {
                    self.kit = preview;
                }
            }
        }
        preview
    }

    pub(in super::super) fn arrange(&mut self, ui: &mut Ui) {
        self.arrange_tools(ui);
        self.stand_controls(ui);
        let h = (ui.available_height() - 116.).max(245.);
        let (area, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click_and_drag());
        let p = ui.painter_at(area);
        p.rect_filled(area, 10., plot_bg(ui));
        let base = Kit::default();
        let extent = self.footprint(&base, false, false);
        let g = placement::Geometry::new(&self.kit);
        let mic_extent = g.overhead.map(|mic| {
            let [x, y] = g.bounds.stage(mic.position);
            vec2((x - 0.5).abs(), (y - 0.36).abs()) * 2.
        });
        let extent = extent.max(mic_extent[0]).max(mic_extent[1]);
        let size = ((area.width() - 64.) / extent.x).min((area.height() - 70.) / extent.y);
        let origin = area.center() - vec2(0.5, 0.36) * size;
        let face = |i, kit: &Kit| Face::place(i, kit, base.pieces[i], false, origin, size);
        let faces = std::array::from_fn(|i| face(i, &self.kit));
        let preview = self.dragged_kit(ui, &response, origin, size, &faces);
        let id = self.play.selected;
        let now = ui.input(|s| s.time);
        let grid = plot_grid(ui);
        for x in -7..=7 {
            p.vline(
                area.center().x + x as f32 * size / 12.,
                area.y_range(),
                (1., grid),
            );
        }
        for y in -4..=4 {
            p.hline(
                area.x_range(),
                area.center().y + y as f32 * size / 12.,
                (1., grid),
            );
        }
        for i in self
            .kit
            .bank(self.play.percussion)
            .filter(|&i| i != id)
            .chain([id])
        {
            let f = face(i, &preview);
            f.paint(&p, preview.pieces[i], i, &self.builder);
        }
        let geometry = placement::Geometry::new(&preview);
        let selected = geometry.instruments[id];
        let source = origin + Vec2::from(geometry.bounds.stage(selected.anchor)) * size;
        for (capsule, (side, label)) in geometry.overhead.into_iter().zip([(-1., "L"), (1., "R")]) {
            let mic = origin + Vec2::from(geometry.bounds.stage(capsule.position)) * size;
            p.add(egui::Shape::dashed_line(
                &[source, mic],
                (1.5, Color32::from_white_alpha(175)),
                5.,
                5.,
            ));
            p.circle(mic, 4., trace_color(ui, AQUA), (1., Color32::BLACK));
            let anchor = pos2(mic.x, area.top() + 17.);
            p.line_segment(
                [anchor, mic],
                (1., trace_color(ui, AQUA).gamma_multiply(0.6)),
            );
            badge(&p, anchor + vec2(side * 13., 0.), label, 14., true);
        }
        for i in self.kit.bank(self.play.percussion) {
            self.mark(ui, &p, i, face(i, &preview), now);
        }
        let [x, y] = preview.positions.0[id];
        let [l, r] = geometry
            .overhead_paths(id)
            .map(|p| placement::milliseconds(p.distance));
        ui.horizontal_wrapped(|ui| {
            let position = (selected.anchor - geometry.bounds.origin) * 100.;
            ui.monospace(format!(
                "{:+.0} cm across   {:+.0} cm forward",
                position.x, position.y
            ));
            ui.separator();
            let strike=selected.strike(self.play.radius[id],self.play.angle[id]);
            ui.label(format!("Impact {:.1} cm high",strike.z*100.)).on_hover_text("Strike height at the current position on the head. The sound of the whole instrument radiates from its surfaces.");
            ui.label("Overheads");
            ui.monospace(format!("L {l:.2} ms   R {r:.2} ms"));
            if self.moving.is_some()
                && let Some(j) = self
                    .kit
                    .bank(self.play.percussion)
                    .find(|&j| j != id && self.kit.positions.0[j] == [x, y])
            {
                ui.colored_label(trace_color(ui, GOLD), format!("Swap with {}", self.kit.label(j)));
            }
        });
    }
}

#[test]
fn moving_to_another_center_swaps_within_the_current_bank_only() {
    let kit = Kit::default();
    let swap = |id, dest: usize| destination(&kit, id, kit.positions.0[dest].into()).0;
    assert_eq!(swap(HAT, RIDE), Some(RIDE));
    assert_eq!(swap(ROTO, TIMP), Some(TIMP));
    assert_ne!(swap(SNARE, TIMP), Some(TIMP));
    let (_, [x, y]) = destination(&kit, HAT, vec2(-2., 5.));
    assert!(x >= LAYOUT[HAT].2 && y <= 0.72 - LAYOUT[HAT].2);
}
