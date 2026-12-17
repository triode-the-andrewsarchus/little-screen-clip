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
    "Hat · edge",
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
    last: Option<(u8, u8, Option<usize>)>,
    // Controllers may send the same grab on the edge and bow, or
    // multiple pads may map to the same plate. Never sum their force.
    grips: std::collections::BTreeMap<(Arc<str>, u8, u8), (usize, u8)>,
}

impl PadView {
    pub(super) fn retain_inputs(&mut self, play: &mut Play, keep: impl Fn(&str, u8) -> bool) {
        self.grips.retain(|(port, ch, _), _| keep(port, *ch));
        self.update_pressure(play);
    }

    fn update_pressure(&self, play: &mut Play) {
        play.grips.fill(0);
        for &(id, value) in self.grips.values() {
            play.grips[id] = play.grips[id].max(value);
        }
    }
}

impl Drums {
    pub(super) fn handle_packet(&mut self, event: crate::tools::midi_monitor::input::Packet) {
        match *event.bytes {
            [status, key, value] => self.midi_message(event.device, status, key, value),
            [0xff] => self.release_inputs(|d, _| d != event.device.as_ref()),
            _ => {}
        }
    }

    fn pressure(&mut self, device: Arc<str>, channel: u8, key: u8, value: u8) {
        let source = (device, channel, key);
        self.pad_view.grips.remove(&source);
        if value > 0
            && let Some(i) = self.kit.pads.notes.iter().position(|n| *n == key)
        {
            let id = pad_target(PAD_KEYS[i]).0;
            if metal(id) {
                self.pad_view.grips.insert(source, (id, value));
            } else {
                self.trigger(Action::Choke(id));
            }
        }
        self.pad_view.update_pressure(&mut self.play);
    }

    pub(super) fn midi_message(&mut self, device: Arc<str>, status: u8, key: u8, value: u8) {
        let channel = status & 15;
        match (status & 0xf0, key, value) {
            (0xb0, 4, _) => {
                let v = f32::from(value) / 127.;
                let open = if self.kit.pads.reversed { v } else { 1. - v };
                self.pedal_source = Some((device, channel, true));
                let from = self.playing_kit().pieces[HAT].open;
                self.pedal_open = Some(open);
                if !self.hold {
                    self.trigger(Action::Pedal { from });
                }
            }
            (0xa0, _, _) => self.pressure(device, channel, key, value),
            (0xb0, 120 | 121 | 123, _) => {
                self.release_inputs(|d, ch| d != device.as_ref() || ch != channel);
            }
            (0x90, _, 1..) => self.note_on(device, channel, key, value),
            _ => {}
        }
    }
    fn note_on(&mut self, device: Arc<str>, channel: u8, key: u8, value: u8) {
        let pads = &mut self.kit.pads;
        if let Some(i) = self.pad_view.learning.take() {
            pads.assign(i, key);
        }
        let hit = pads.notes.iter().position(|&n| n == key);
        self.pad_view.last = Some((key, value, hit));
        let Some(i) = hit.filter(|_| value >= pads.threshold) else {
            return;
        };
        let v = (f32::from(value) / 127.).powf(pads.curve);
        let controlled = self
            .pedal_source
            .as_ref()
            .is_some_and(|(d, c, cc)| *cc && *d == device && *c == channel);
        if !controlled && pad_target(PAD_KEYS[i]).0 == HAT {
            self.pedal_source = Some((device, channel, false));
        }
        if self.motion.focused && self.pad_view.follow && !self.mix_mode && !self.pad_view.visible {
            self.select_pad(i);
        }
        self.play_pad(i, v, controlled);
    }

    fn select_pad(&mut self, index: usize) {
        let key = PAD_KEYS[index];
        let (id, radius) = pad_target(key);
        self.select(id);
        self.play.stroke = match key {
            37 => Stroke::CrossStick,
            40 => Stroke::Rimshot,
            44 => Stroke::Pedal,
            _ => {
                self.play.radius[id] = radius;
                Stroke::Surface
            }
        };
    }

    fn play_pad(&mut self, i: usize, v: f32, controlled: bool) {
        let key = PAD_KEYS[i];
        let (id, r) = pad_target(key);
        let a = match key {
            37 | 40 => Action::Rim {
                side: key == 37,
                velocity: v,
            },
            44 => {
                if !controlled {
                    self.pedal_open = Some(0.);
                }
                Action::Foot(v)
            }
            _ => {
                if id == HAT && !controlled {
                    self.pedal_open = Some(if key == 46 { 1. } else { 0. });
                }
                Action::Hit(id, r, v)
            }
        };
        self.trigger(a);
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
        egui::ScrollArea::vertical()
            .id_salt("pad_rows")
            .show(ui, |ui| {
                ui.columns(3, |cols| {
                    for (col, title, range) in [
                        (0, "Drums", 0..11),
                        (0, "Percussion", 22..25),
                        (1, "Hi-hat", 11..15),
                        (1, "Cymbals", 15..22),
                    ] {
                        let col = &mut cols[col];
                        col.strong(title);
                        for i in range {
                            col.push_id(i, |ui| self.pad_row(ui, i));
                        }
                    }
                    self.pad_response(&mut cols[2], available);
                });
            });
    }
    fn pad_response(&mut self, ui: &mut Ui, h: f32) {
        ui.strong("Velocity response");
        let pads = &mut self.kit.pads;
        let height = (h * 0.34).clamp(190., 440.);
        let (r, _) = graph(ui, height);
        let p = ui.painter_at(r);
        let plot = r.shrink(20.);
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
        ui.spacing_mut().slider_width = (ui.available_width() - 230.).max(90.);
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
            let name = i.map_or("Unassigned", |i| LABELS[i]);
            ui.colored_label(ink, format!("Note {n}  ·  {name}  ·  velocity {v}"));
        } else {
            ui.weak("Play a pad to check the input level.");
        }
        ui.add_space(10.);
        ui.strong("Audition");
        self.stage(ui, (h - height - 236.).max(225.));
    }
    fn pad_row(&mut self, ui: &mut Ui, i: usize) {
        let learning = self.pad_view.learning == Some(i);
        let id = pad_target(PAD_KEYS[i]).0;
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
                    ui.add_sized(
                        [w - 230., 30.],
                        egui::Label::new(RichText::new(LABELS[i]).color(ink))
                            .halign(egui::Align::LEFT),
                    );
                    let mut note = self.kit.pads.notes[i];
                    if ui
                        .add_sized([64., 30.], egui::DragValue::new(&mut note).range(0..=127))
                        .changed()
                    {
                        self.kit.pads.assign(i, note);
                    }
                    if ui
                        .add_sized(
                            [80., 30.],
                            egui::Button::new(if learning { "Cancel" } else { "Learn" })
                                .selected(learning),
                        )
                        .clicked()
                    {
                        self.pad_view.learning = (!learning).then_some(i);
                        self.midi_on |= !learning;
                    }
                    if ui.button("Play").clicked() {
                        self.select_pad(i);
                        self.play_pad(i, self.play.strength, false);
                    }
                });
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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

    #[test]
    fn pressure_follows_the_strongest_active_zone_and_releases_by_device() {
        let mut drums = Drums::default();
        let one: Arc<str> = "kit".into();
        drums.midi_message(one.clone(), 0xa9, 49, 127);
        drums.midi_message(one.clone(), 0xa9, 57, 80);
        drums.midi_message("pad".into(), 0xa9, 49, 43);
        assert_eq!(drums.play.grips[CRASH], 127);
        drums.midi_message(one.clone(), 0xa9, 49, 0);
        assert_eq!(drums.play.grips[CRASH], 80);
        drums.midi_message(one, 0xb9, 121, 0);
        assert_eq!(drums.play.grips[CRASH], 43);
        drums.release_inputs(|_, _| false);
        assert_eq!(drums.play.grips, [0; N]);
    }

    #[test]
    fn learn_only_consumes_nonzero_note_on_and_reversal_uses_the_same_pedal() {
        let mut drums = Drums::default();
        drums.kit.pads.threshold = 90;
        drums.pad_view.learning = Some(0);
        let device: Arc<str> = "kit".into();
        drums.midi_message(device.clone(), 0x99, 38, 0);
        drums.midi_message(device.clone(), 0x89, 38, 92);
        assert_eq!(drums.pad_view.learning, Some(0));
        drums.midi_message(device.clone(), 0x99, 38, 30);
        assert_eq!(drums.pad_view.learning, None);
        assert_eq!(drums.kit.pads.notes[0], 38);
        assert_eq!(drums.kit.pads.notes[2], 36);
        assert_eq!(drums.pad_view.last, Some((38, 30, Some(0))));
        drums.hold = true;
        drums.midi_message(device.clone(), 0xb9, 4, 127);
        assert_eq!(drums.pedal_open, Some(0.));
        drums.kit.pads.reversed = true;
        drums.midi_message(device, 0xb9, 4, 127);
        assert_eq!(drums.playing_kit().pieces[HAT].open, 0.);
        drums.hold = false;
        assert_eq!(drums.playing_kit().pieces[HAT].open, 1.);
        assert_eq!(drums.kit.pieces[HAT].open, Kit::default().pieces[HAT].open);
        assert!(PAD_KEYS.iter().all(|&n| pad_target(n).0 < N));
    }
}
