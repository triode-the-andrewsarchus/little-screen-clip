//! Pad assignments stay with the kit. Receiving a note already used by
//! another row swaps the two, so a controller never plays two unintended hits.
use super::*;

const LABELS: [&str; PAD_KEYS.len()] = [
    "Kick",
    "Kick · second pedal",
    "Snare",
    "Side stick",
    "Rimshot",
    "High tom",
    "High tom · edge",
    "Mid tom",
    "Mid tom · edge",
    "Floor tom",
    "Floor tom · edge",
    "Hat · closed",
    "Hat · open",
    "Hat · foot chick",
    "Hat · shoulder",
    "Crash",
    "Crash · bow",
    "Ride",
    "Ride · bell",
    "Ride · edge",
    "Splash",
    "China",
    "Timpani",
    "Taiko",
    "Rototom",
];

#[derive(Default)]
pub(super) struct PadView {
    pub visible: bool,
    pub follow: bool,
    pub learning: Option<usize>,
    pub(super) last: Option<(u8, u8, Option<usize>)>,
}

// Preserve pad assignments when a second kick, crash or more toms
// occupy the positions used by extra articulations on smaller kits.
fn assignment(mask: u32, index: usize) -> Option<(usize, f32)> {
    let key = PAD_KEYS[index];
    let has = |i: usize| mask & (1 << i) != 0;
    let result = match key {
        35 if has(LEFT_KICK) => (LEFT_KICK, 0.12),
        57 if has(CRASH_2) => (CRASH_2, 0.92),
        41 | 43 | 45 | 47 | 48 | 50 if has(FLOOR_2) => {
            // Ascending GM tom notes run from the lowest floor to the high rack.
            let id = match key {
                50 => 2,
                48 if has(3) => 3,
                48 => 2,
                47 if has(RACK_3) => RACK_3,
                47 if has(3) => 3,
                47 => 2,
                45 if has(RACK_4) => RACK_4,
                45 => 4,
                43 if has(FLOOR_3) => FLOOR_2,
                43 => 4,
                _ if has(FLOOR_3) => FLOOR_3,
                _ => FLOOR_2,
            };
            (id, 0.32)
        }
        _ => pad_target(key),
    };
    has(result.0).then_some(result)
}
fn label(mask: u32, index: usize) -> &'static str {
    match assignment(mask, index) {
        None => "Unassigned",
        Some(target) if target == pad_target(PAD_KEYS[index]) => LABELS[index],
        Some((id, _)) => NAMES[id],
    }
}

mod input;
pub(super) use input::Link;

impl Drums {
    fn select_pad(&mut self, index: usize) {
        if index >= PAD_KEYS.len() {
            let id = index - PAD_KEYS.len();
            if self.kit.has(id) {
                self.select(id);
                let piece = self.kit.pieces[id];
                if let (Some(b), Some(start), Some((key, _, _))) =
                    (piece.build, piece.midi_note, self.pad_view.last)
                    && let Some(j) = key.checked_sub(start).filter(|&j| j < piece.zone_count())
                {
                    (self.play.radius[id], self.play.angle[id]) = b.point(usize::from(j));
                }
            }
            return;
        }
        let key = PAD_KEYS[index];
        let Some((id, radius)) = assignment(self.kit.gm_mask(), index) else {
            return;
        };
        self.select(id);
        self.play.stroke = match key {
            35 if id == KICK => {
                self.play.radius[id] = radius;
                Stroke::SecondPedal
            }
            37 => Stroke::CrossStick,
            40 => Stroke::Rimshot,
            44 => Stroke::Pedal,
            26 => {
                self.play.radius[id] = radius;
                Stroke::Shoulder
            }
            _ => {
                self.play.radius[id] = radius;
                Stroke::Surface
            }
        };
    }

    pub(super) fn mapping_view(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.heading("MIDI pads");
            ui.weak("Learn listens for the next hit. Assigning a used note swaps the two pads.");
            if ui.button("Reset mapping").clicked() {
                self.kit.pads = Pads::default();
                self.pad_view.learning = None;
            }
            if ui.button("Done").clicked() {
                self.pad_view.visible = false;
            }
        });
        ui.separator();
        let available = ui.available_height();
        let cols_count = if ui.available_width() >= 1100. { 3 } else { 2 };
        egui::ScrollArea::vertical()
            .id_salt("pad_rows")
            .show(ui, |ui| {
                ui.columns(cols_count, |cols| {
                    let c_hat = usize::from(cols_count == 3);
                    for (col, title, range) in [
                        (0, "Drums", 0..11),
                        (0, "Percussion", 22..25),
                        (c_hat, "Hi-hat", 11..15),
                        (c_hat, "Cymbals", 15..22),
                    ] {
                        let col = &mut cols[col];
                        col.strong(title);
                        for i in range {
                            col.push_id(i, |ui| self.pad_row(ui, i));
                        }
                    }
                    let added_col = &mut cols[c_hat];
                    added_col.strong("Added instruments");
                    let mut any_added = false;
                    for id in self.kit.bank(false) {
                        if self.kit.pieces[id].midi_note.is_none() {
                            continue;
                        }
                        any_added = true;
                        added_col.push_id(id, |ui| {
                            egui::Frame::new()
                                .fill(plot_bg(ui))
                                .inner_margin(8.)
                                .corner_radius(6.)
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.strong(self.kit.label(id));
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ui.button("Play").clicked() {
                                                    self.select(id);
                                                    self.play.stroke = Stroke::Surface;
                                                    self.strike();
                                                }
                                            },
                                        );
                                    });
                                    self.extra_pad(ui, id);
                                });
                        });
                    }
                    if !any_added {
                        added_col.weak("Add custom percussion or drums from the Kit pieces menu to assign consecutive MIDI zones.");
                    }
                    self.pad_response(&mut cols[cols_count - 1], available);
                });
            });
    }
    fn pad_response(&mut self, ui: &mut Ui, h: f32) {
        ui.strong("Velocity response");
        let (r, _) = graph(ui, (h * 0.30).clamp(180., 360.));
        let plot = r.shrink(20.);
        let resp = ui
            .interact(
                r,
                ui.scope_id().with("pad-velocity-edit"),
                egui::Sense::click_and_drag(),
            )
            .on_hover_text("Drag the curve to shape response · drag near the bottom axis for minimum threshold.");
        if (resp.clicked() || resp.dragged())
            && let Some(pt) = resp.interact_pointer_pos()
            && plot.width() > 2.
            && plot.height() > 2.
        {
            let tx = ((pt.x - plot.left()) / plot.width()).clamp(0.01, 0.99);
            let ty = ((plot.bottom() - pt.y) / plot.height()).clamp(0.0, 0.99);
            let pads = &mut self.kit.pads;
            if ty < 0.08 {
                pads.threshold = (tx * 127.).round().clamp(1., 126.) as u8;
            } else if tx > 0.04 {
                pads.curve = (ty.ln() / tx.ln()).clamp(0.4, 2.5);
            }
        }
        let pads = &mut self.kit.pads;
        let p = ui.painter_at(r);
        let x = |t: f32| plot.left() + t * plot.width();
        let y = |t: f32| plot.bottom() - t * plot.height();
        for t in [0., 0.25, 0.5, 0.75, 1.] {
            p.hline(plot.x_range(), y(t), (1., plot_grid(ui)));
            p.vline(x(t), plot.y_range(), (1., plot_grid(ui)));
        }
        p.line_segment(
            [plot.left_bottom(), plot.right_top()],
            (1., ui.visuals().weak_text_color()),
        );
        let ink = trace_color(ui, AQUA);
        let point = |v: u8| {
            let t = v as f32 / 127.;
            pos2(
                x(t),
                y(if v < pads.threshold {
                    0.
                } else {
                    t.powf(pads.curve)
                }),
            )
        };
        let curve = (0..=127).map(point).collect();
        p.add(egui::Shape::line(curve, (2.5, ink)));
        p.circle_filled(point(pads.threshold), 4., ink);
        if let Some((_, v, _)) = self.pad_view.last {
            p.circle_filled(point(v), 6., trace_color(ui, GOLD));
        }
        p.text(
            pos2(r.center().x, r.bottom()),
            Align2::CENTER_BOTTOM,
            "Incoming velocity    0 – 127",
            FontId::proportional(13.),
            ui.visuals().weak_text_color(),
        );
        ui.spacing_mut().slider_width = (ui.available_width() - 190.).max(90.);
        ui.add(egui::Slider::new(&mut pads.threshold, 1..=126).text("Minimum velocity"));
        ui.add(
            egui::Slider::new(&mut pads.curve, 0.4..=2.5)
                .clamping(egui::SliderClamping::Edits)
                .fixed_decimals(2)
                .text("Velocity curve"),
        )
        .on_hover_text("Below 1 boosts softer hits. Above 1 gives more room for loud accents.");
        ui.checkbox(&mut pads.reversed, "Reverse CC4 pedal");
        if let Some((n, v, i)) = self.pad_view.last {
            let name = match i {
                Some(i) if i >= PAD_KEYS.len() => self.kit.label(i - PAD_KEYS.len()),
                Some(i) => label(self.kit.gm_mask(), i),
                None => "Unassigned",
            };
            ui.colored_label(ink, format!("Note {n}  ·  {name}  ·  velocity {v}"));
        } else {
            ui.weak("Play a pad to check the input level.");
        }
        ui.add_space(6.);
        egui::Frame::new()
            .fill(plot_bg(ui))
            .inner_margin(8.)
            .corner_radius(6.)
            .show(ui, |ui| {
                ui.strong("Shortcuts");
                egui::Grid::new("pad-shortcuts")
                    .spacing([14., 2.])
                    .show(ui, |ui| {
                        for (k, d) in [
                            ("Letter keys", "Strike piece"),
                            ("Space", "Repeat active hit"),
                            ("Shift", "Hi-hat pedal"),
                            ("Right-click", "Choke / damp"),
                            ("Right-drag", "Orbit 3D stage"),
                        ] {
                            ui.monospace(k);
                            ui.weak(d);
                            ui.end_row();
                        }
                    });
            });
        ui.add_space(8.);
        ui.horizontal(|ui| {
            ui.strong("Audition");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                for (aux, text, preferred, first) in [
                    (true, "Percussion", TIMP, TIMP),
                    (false, "Kit", SNARE, KICK),
                ] {
                    if ui
                        .selectable_label(self.play.percussion == aux, text)
                        .clicked()
                    {
                        let target = if self.kit.has(preferred) {
                            preferred
                        } else {
                            self.kit.bank(aux).next().unwrap_or(first)
                        };
                        self.select(target);
                    }
                }
            });
        });
        self.stage_3d(ui, (h - (h * 0.30).clamp(180., 360.) - 330.).max(220.));
    }
    fn pad_row(&mut self, ui: &mut Ui, i: usize) {
        let learning = self.pad_view.learning == Some(i);
        let Some((id, r)) = assignment(self.kit.gm_mask(), i) else {
            return;
        };
        let active = self.pad_view.last.is_some_and(|(_, _, k)| k == Some(i));
        let ink = trace_color(ui, if metal(id) { GOLD } else { AQUA });
        let fill = if active {
            plot_bg(ui).lerp_to_gamma(ink, 0.13)
        } else {
            plot_bg(ui)
        };
        egui::Frame::new()
            .fill(fill)
            .inner_margin(8.)
            .corner_radius(6.)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let w = ui.available_width();
                    let controls_w = 56. + 72. + 48. + 18.;
                    let name = ui.add_sized(
                        [(w - controls_w).max(88.), 28.],
                        egui::Label::new(RichText::new(label(self.kit.gm_mask(), i)).color(ink))
                            .truncate()
                            .halign(egui::Align::LEFT),
                    );
                    let mut note = self.kit.pads.notes[i];
                    if ui
                        .add_sized([56., 28.], egui::DragValue::new(&mut note).range(0..=127))
                        .labelled_by(name.id)
                        .changed()
                    {
                        self.kit.pads.assign(i, note);
                    }
                    if ui
                        .add_sized(
                            [72., 28.],
                            egui::Button::new(if learning { "Cancel" } else { "Learn" })
                                .selected(learning),
                        )
                        .clicked()
                    {
                        self.pad_view.learning = (!learning).then_some(i);
                        self.midi_on |= !learning;
                    }
                    if ui.add_sized([48., 28.], egui::Button::new("Play")).clicked() {
                        self.select_pad(i);
                        let action = input::pad_action(
                            i,
                            (id, r),
                            self.play.strength,
                            Some(self.kit.pads.open_hat_gap),
                            &mut self.pedal_open,
                        );
                        self.trigger(action);
                    }
                });
                if PAD_KEYS[i] == 46 {
                    ui.spacing_mut().slider_width = (ui.available_width() - 180.).max(90.);
                    ui.add(egui::Slider::new(&mut self.kit.pads.open_hat_gap, 1..=100)
                        .suffix("%")
                        .text("Open hat gap"))
                        .on_hover_text("How far this note lifts the upper cymbal. Low settings sizzle, 100% rings freely. A CC4 pedal on the same input and channel takes over.");
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn open_hat_gap_is_editable_in_the_pad_map_and_reset_with_it() {
        use egui_kittest::{Harness, kittest::Queryable};
        for size in [[1870., 1000.], [2470., 1300.], [3730., 1100.]] {
            let mut h = Harness::builder()
                .with_size(size)
                .with_context_setup(clip_ui::ui_ext::configure_workbench_style)
                .build_ui_state(|ui, d: &mut Drums| d.mapping_view(ui), Drums::default());
            let slider = h.get_by_role_and_label(egui::Role::Slider, "Open hat gap");
            assert!(slider.rect().bottom() < h.get_by_label("Cymbals").rect().top());
            slider.click();
            h.run_steps(4);
            let gap = h.state().kit.pads.open_hat_gap;
            assert!((45..=55).contains(&gap), "{gap}");
            h.get_by_label("Reset mapping").click();
            h.run_steps(4);
            assert_eq!(h.state().kit.pads.open_hat_gap, 30);
        }
    }

    #[test]
    fn saved_pad_travel_round_trips_and_pre_control_kits_keep_full_travel() {
        let mut kit = Kit::default();
        kit.pads.open_hat_gap = 15;
        let mut saved = serde_json::to_value(kit).unwrap();
        let read_gap = |data| {
            serde_json::from_value::<Kit>(data)
                .unwrap()
                .pads
                .open_hat_gap
        };
        assert_eq!(read_gap(saved.clone()), 15);
        saved["pads"]
            .as_object_mut()
            .unwrap()
            .remove("open_hat_gap");
        assert_eq!(read_gap(saved.clone()), 100);
        saved.as_object_mut().unwrap().remove("pads");
        assert_eq!(read_gap(saved), 100);
    }

    #[test]
    fn foot_load_is_independent_of_gap_and_legacy_kits_keep_the_firm_stop() {
        use egui_kittest::{Harness, kittest::Queryable};
        let p = Kit::default().pieces[HAT];
        let mut h = Harness::builder()
            .with_size([420., 360.])
            .with_context_setup(clip_ui::ui_ext::configure_workbench_style)
            .build_ui_state(
                move |ui, piece: &mut Piece| super::super::controls::seat(ui, piece, &p),
                p,
            );
        h.get_by_role_and_label(egui::Role::Slider, "Foot pressure")
            .click();
        h.run_steps(4);
        let edited = *h.state();
        assert!((0.45..=0.55).contains(&edited.foot_pressure));
        assert_eq!(edited.open, p.open);
        let mut data = serde_json::to_value(edited).unwrap();
        assert!(serde_json::from_value::<Piece>(data.clone()).unwrap() == edited);
        data.as_object_mut().unwrap().remove("foot_pressure");
        assert_eq!(
            serde_json::from_value::<Piece>(data).unwrap().foot_pressure,
            1.
        );
    }

    #[test]
    fn second_pedal_uses_the_other_patch_unless_a_second_kick_is_present() {
        let mut d = Drums::default();
        let other = PAD_KEYS.iter().position(|&x| x == 35).unwrap();
        d.select_pad(other);
        assert!(matches!(d.play.repeat(), Action::SecondPedal(0.12, _)));
        let pedal = |index| {
            let target = assignment(Kit::preset(index).present, other).unwrap();
            input::pad_action(other, target, 0.78, Some(100), &mut None)
        };
        assert!(matches!(pedal(0), Action::SecondPedal(0.12, 0.78)));
        assert!(matches!(pedal(8), Action::Hit(LEFT_KICK, 0.12, 0.78)));
    }

    #[test]
    fn edge_pad_keeps_pedal_position_and_repeats_the_shoulder_stroke() {
        let mut d = Drums::default();
        let kit = d.kit;
        let edge = PAD_KEYS.iter().position(|&n| n == 26).unwrap();
        let mut pedal = Some(0.25);
        let action = input::pad_action(edge, pad_target(26), 0.8, None, &mut pedal);
        assert!(matches!(action, Action::Shoulder(0.96, 0.8)));
        assert_eq!(pedal, Some(0.25));
        d.select_pad(edge);
        d.select(HAT);
        assert!(matches!(d.play.repeat(), Action::Shoulder(0.96, _)));
        d.select(CRASH);
        assert!(matches!(d.play.repeat(), Action::Hit(CRASH, _, _)));
        assert!(d.kit == kit);
    }
    #[test]
    fn pad_focus_preserves_other_strike_positions_and_the_saved_kit() {
        let mut d = Drums::default();
        let kit = d.kit;
        d.play.radius[SNARE] = 0.72;
        d.play.angle[SNARE] = 1.4;
        d.select(CRASH);
        assert!(d.play.radius[CRASH] > 0.8);
        assert_eq!(d.play.angle[CRASH], 0.);
        d.select_pad(PAD_KEYS.iter().position(|&x| x == 53).unwrap());
        assert!(matches!(d.play.repeat(), Action::Hit(RIDE, r, _) if r < 0.2));
        d.select(SNARE);
        assert_eq!(d.play.radius[SNARE], 0.72);
        assert_eq!(d.play.angle[SNARE], 1.4);
        assert!(d.kit == kit);
    }
}

#[test]
fn expanded_kits_reassign_alternate_zones_to_independent_instruments() {
    let target = |kit: usize, note| {
        assignment(
            Kit::preset(kit).present,
            PAD_KEYS.iter().position(|&n| n == note).unwrap(),
        )
        .map(|v| v.0)
    };
    assert_eq!(target(0, 35), Some(KICK));
    assert_eq!(target(8, 35), Some(LEFT_KICK));
    assert_eq!(target(8, 36), Some(KICK));
    assert_eq!(target(8, 57), Some(CRASH_2));
    assert_eq!(target(6, 49), None);
    assert_eq!(
        [50, 48, 47, 45, 43, 41].map(|n| target(9, n)),
        [2, 3, RACK_3, RACK_4, 4, FLOOR_2].map(Some)
    );
}
