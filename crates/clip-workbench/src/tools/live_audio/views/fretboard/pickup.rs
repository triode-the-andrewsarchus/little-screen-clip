//! Ideal plucked-string velocity sampled by the active magnetic pickups.
mod diagram;
use super::*;
use std::f32::consts::PI;

#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq)]
struct Pickup {
    kind: usize,
    distance: f32,
    gain: f32,
}

const MIDDLE: Color32 = Color32::from_rgb(210, 155, 249);
const KINDS: [&str; 4] = ["Off", "Single coil", "P-90", "Humbucker"];

impl Pickup {
    fn response(&self, k: f32, length: f32) -> f32 {
        let (width, spacing) = match self.kind {
            1 => (6., 0.),
            2 => (13., 0.),
            3 => (7., 18.),
            _ => return 0.,
        };
        // The string beyond the stop or bridge contributes no motion.
        let sample = |center: f32| {
            let lo = (center - width * 0.5).clamp(0., length);
            let hi = (center + width * 0.5).clamp(0., length);
            ((k * lo).cos() - (k * hi).cos()) / (k * width)
        };
        self.gain
            * 0.5
            * (sample(self.distance - spacing * 0.5) + sample(self.distance + spacing * 0.5))
    }

    fn edit(&mut self, ui: &mut Ui, id: &str, color: Color32) {
        ui.horizontal_wrapped(|ui| {
            ui.add_sized(
                [59., ui.spacing().interact_size.y],
                egui::Label::new(RichText::new(id).color(trace_color(ui, color)))
                    .halign(egui::Align::Min),
            );
            egui::ComboBox::from_id_salt(id)
                .width(122.)
                .selected_text(KINDS[self.kind])
                .show_ui(ui, |ui| {
                    for (i, name) in KINDS.iter().enumerate() {
                        ui.selectable_value(&mut self.kind, i, *name);
                    }
                });
            ui.add_enabled_ui(self.kind != 0, |ui| {
                ui.add(
                    egui::DragValue::new(&mut self.distance)
                        .range(5.0..=320.)
                        .suffix(" mm")
                        .fixed_decimals(1)
                        .speed(0.5),
                )
                .on_hover_text("Center distance from bridge");

                ui.add(
                    egui::Slider::new(&mut self.gain, 0.0..=1.)
                        .text("Level")
                        .fixed_decimals(2),
                );
            });
        });
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq)]
#[serde(default)]
pub struct Rig {
    middle: Pickup,
    switch: Switch,
    volume: f32,
    tone: f32,
    bridge: Pickup,
    neck: Pickup,
    reverse: bool,
    pluck: f32,
    force: f32,
}

impl Default for Rig {
    fn default() -> Self {
        Self {
            middle: Pickup {
                kind: 0,
                distance: 100.,
                gain: 0.85,
            },
            switch: Switch::Center,
            volume: 0.8,
            tone: 1.,
            bridge: Pickup {
                kind: 1,
                distance: 42.,
                gain: 1.,
            },
            neck: Pickup {
                kind: 3,
                distance: 158.,
                gain: 0.7,
            },
            reverse: false,
            pluck: 0.19,
            force: 1.,
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq)]
enum Switch {
    Neck,
    NeckMiddle,
    Center,
    MiddleBridge,
    Bridge,
}

impl Switch {
    fn active(self, middle: bool) -> [bool; 3] {
        match self {
            Self::Neck => [true, false, false],
            Self::NeckMiddle => [true, middle, false],
            Self::Center => [!middle, middle, !middle],
            Self::MiddleBridge => [false, middle, true],
            Self::Bridge => [false, false, true],
        }
    }
}

impl Rig {
    pub(super) fn valid(&self) -> bool {
        (0.01..=0.99).contains(&self.pluck)
            && (0.1..=3.).contains(&self.force)
            && (0.0..=1.).contains(&self.volume)
            && (0.0..=1.).contains(&self.tone)
            && (self.middle.kind != 0
                || !matches!(self.switch, Switch::NeckMiddle | Switch::MiddleBridge))
            && [&self.neck, &self.middle, &self.bridge].iter().all(|p| {
                p.kind < KINDS.len()
                    && (5.0..=320.).contains(&p.distance)
                    && (0.0..=1.).contains(&p.gain)
            })
    }

    fn response(&self, n: usize, length: f32) -> f32 {
        let h = n as f32 * PI;
        let [neck, middle, bridge] = self.switch.active(self.middle.kind != 0);
        let sample = |p: &Pickup, on| {
            if on {
                p.response(h / length, length)
            } else {
                0.
            }
        };
        let n = sample(&self.neck, neck);
        sample(&self.bridge, bridge)
            + sample(&self.middle, middle)
            + if self.reverse { -n } else { n }
    }

    pub(super) fn partials(&self, string: StringModel) -> impl Iterator<Item = Mode> + '_ {
        let rolloff = (1. - self.tone).powi(3) / 400.;
        string
            .modes(self.pluck, self.force)
            .enumerate()
            .map(move |(i, mut mode)| {
                let ratio = mode.hz * rolloff;
                mode.level *=
                    self.response(i + 1, string.mm) * self.volume / (1. + ratio * ratio).sqrt();
                mode
            })
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        string: StringModel,
        fret: i32,
        reference: f32,
        solo: &str,
    ) {
        self.diagram(ui, string.mm, fret);
        if ui.available_width() > 1140. && ui.available_height() < 470. {
            ui.columns(2, |cols| {
                self.controls(&mut cols[0]);
                self.chart(&mut cols[1], string, reference, solo);
            })
        } else {
            self.controls(ui);
            self.chart(ui, string, reference, solo);
        }
    }

    fn selector(&mut self, ui: &mut Ui) {
        let middle = self.middle.kind != 0;
        use Switch::*;
        ui.horizontal_wrapped(|ui| {
            ui.weak(if middle { "5-way" } else { "3-way" });
            ui.selectable_value(&mut self.switch, Neck, "Neck");
            if middle {
                ui.selectable_value(&mut self.switch, NeckMiddle, "N + M");
                ui.selectable_value(&mut self.switch, Center, "Middle");
                ui.selectable_value(&mut self.switch, MiddleBridge, "M + B");
            } else {
                ui.selectable_value(&mut self.switch, Center, "N + B");
            }
            ui.selectable_value(&mut self.switch, Bridge, "Bridge");
        });
    }

    fn controls(&mut self, ui: &mut Ui) {
        ui.horizontal_top(|ui| {
            let wide = ui.available_width() >= 690.;
            let width = if wide {
                (ui.available_width() - 195.).min(980.)
            } else {
                455.
            };
            ui.vertical(|ui| {
                ui.set_width(width);
                ui.spacing_mut().slider_width = (width - 405.).max(77.);
                self.selector(ui);
                self.neck.edit(ui, "Neck", AQUA);
                let old = self.middle.kind;
                self.middle.edit(ui, "Middle", MIDDLE);
                if old != self.middle.kind && (old == 0 || self.middle.kind == 0) {
                    self.switch = Switch::Center;
                }
                self.bridge.edit(ui, "Bridge", GOLD);
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(trace_color(ui, BLUE), "Pluck");
                    ui.spacing_mut().slider_width = (width - 421.).max(65.);
                    ui.add(
                        egui::Slider::new(&mut self.pluck, 0.01..=0.99)
                            .custom_formatter(|v, _| format!("{:.1}%", v * 100.))
                            .custom_parser(|s| {
                                Some(s.trim_end_matches('%').parse::<f64>().ok()? / 100.)
                            }),
                    );
                    ui.label("Force");
                    ui.add(
                        egui::DragValue::new(&mut self.force)
                            .range(0.1..=3.)
                            .speed(0.02)
                            .fixed_decimals(2)
                            .suffix(" N"),
                    )
                    .on_hover_text(
                        "Transverse pick force. Pluck again to hear the change in attack pitch.",
                    );
                    ui.checkbox(&mut self.reverse, "Invert neck");
                });
            });
            ui.add_space(8.);
            let knobs = |ui: &mut Ui| {
                dial(ui, "Volume", &mut self.volume, 0.8, wide);
                dial(ui, "Tone", &mut self.tone, 1., wide);
            };
            if wide {
                ui.horizontal(knobs);
            } else {
                ui.vertical(knobs);
            }
        });
    }

    fn chart(&self, ui: &mut Ui, string: StringModel, reference: f32, solo: &str) {
        let levels: Vec<_> = self.partials(string).collect();
        let count = levels.len();
        if count == 0 {
            ui.weak("Fundamental above 20 kHz");
            return;
        }
        let max = levels.iter().map(|a| a.level.abs()).fold(0f32, f32::max);
        let (r, res) = graph(ui, ui.available_height().clamp(150., 640.));
        let p = ui.painter();
        let ink = ui.visuals().text_color();
        let font = FontId::monospace(12.);
        if max < 1e-5 {
            p.text(
                r.center(),
                Align2::CENTER_CENTER,
                "No pickup signal",
                font,
                ink,
            );
            return;
        }
        let chart = Rect::from_min_max(r.min + vec2(37., 30.), r.max - vec2(8., 22.));
        for db in [0, -20, -40, -60] {
            let y = chart.top() - db as f32 / 60. * chart.height();
            p.hline(chart.x_range(), y, (1., plot_grid(ui)));
            p.text(
                pos2(chart.left() - 6., y),
                Align2::RIGHT_CENTER,
                db,
                font.clone(),
                ink,
            );
        }
        let width = chart.width() / count as f32;
        let attack = 1200. * (1. + levels[0].glide).log2();
        let mut label = format!("{solo}  ·  relative dB  ·  attack +{attack:.1} cents");
        for (i, a) in levels.iter().enumerate() {
            let db = meter::db(a.level.abs() / max);
            let x = chart.left() + (i as f32 + 0.5) * width;
            let y = chart.top() - db.max(-60.) / 60. * chart.height();
            let n = i + 1;
            let freq = a.hz;
            let midi = tuner::midi(freq, reference).round() as i32;
            let [red, green, blue] = spectrum::OCTAVE[midi.rem_euclid(12) as usize];
            let color = trace_color(ui, Color32::from_rgb(red, green, blue));
            let w = (width * 0.7).min(32.);
            p.rect_filled(
                Rect::from_min_max(pos2(x - w / 2., y), pos2(x + w / 2., chart.bottom())),
                2.,
                color,
            );
            if n == 1 || n.is_multiple_of((30. / width).ceil() as usize) {
                p.text(
                    pos2(x, chart.bottom() + 10.),
                    Align2::CENTER_CENTER,
                    n,
                    font.clone(),
                    ink,
                );
            }
            if res
                .hover_pos()
                .is_some_and(|pt| (pt.x - x).abs() < width / 2.)
            {
                label = format!(
                    "{solo}  ·  #{n}   {}   {freq:.1} Hz   {db:.1} dB   +{:.1} cents",
                    tuner::label(midi),
                    1200. * (freq / (string.hz * n as f32)).log2()
                );
                p.vline(x, chart.y_range(), (1., ink));
            }
        }
        p.text(r.min + vec2(10., 6.), Align2::LEFT_TOP, label, font, ink);
    }
}

fn dial(ui: &mut Ui, name: &str, value: &mut f32, reset: f32, wide: bool) {
    let radius = if wide { 30. } else { 19. };
    let (r, res) = ui.allocate_exact_size(vec2(82., radius * 2. + 27.), Sense::click_and_drag());
    if res.double_clicked() {
        *value = reset;
    }
    if res.dragged() {
        let d = res.drag_delta();
        *value = (*value + (d.x - d.y) / 140.).clamp(0., 1.);
    }
    res.on_hover_cursor(egui::CursorIcon::ResizeVertical)
        .on_hover_text(format!("Drag to adjust {name}. Double-click to reset."));
    let p = ui.painter();
    let c = r.center_top() + vec2(0., radius + 3.);
    let ink = ui.visuals().text_color();
    let at = |x: f32| egui::Vec2::angled(PI * (0.75 + x * 1.5));
    p.circle_filled(c, radius - 3., ui.visuals().widgets.inactive.bg_fill);
    for (end, color) in [
        (1., ui.visuals().weak_text_color()),
        (*value, trace_color(ui, BLUE)),
    ] {
        let points = (0..=48)
            .map(|i| c + at(end * i as f32 / 48.) * radius)
            .collect();
        p.add(egui::Shape::line(points, Stroke::new(2.5, color)));
    }
    p.line_segment([c, c + at(*value) * (radius - 5.)], (2.5, ink));
    p.text(
        r.center_bottom(),
        Align2::CENTER_BOTTOM,
        format!("{name} {:.1}", *value * 10.),
        FontId::proportional(13.),
        ink,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    fn test_string() -> StringModel {
        let neck = Neck::new(Layout {
            bass: false,
            count: 6,
        });
        StringModel::new(&neck, Position { wire: 1, fret: 0 }, 440.)
    }

    #[test]
    fn midpoint_pluck_and_pickup_each_reject_even_harmonics() {
        let mut rig = Rig {
            pluck: 0.5,
            ..Default::default()
        };
        let string = test_string();
        let signal = |rig: &Rig, n| rig.partials(string).nth(n).unwrap().level;
        assert!(signal(&rig, 0).abs() > 0.1);
        assert!(signal(&rig, 1).abs() < 1e-5);
        rig.pluck = 0.13;
        rig.neck.kind = 0;
        rig.bridge.distance = 160.;
        assert!(rig.response(2, 640.).abs() > 0.1);
        assert!(rig.response(2, 320.).abs() < 1e-5);
        rig.neck = rig.bridge.clone();
        rig.reverse = true;
        assert_eq!(rig.response(1, 640.), 0.);
    }

    #[test]
    fn selector_sums_only_the_active_coils_and_tone_rolls_off_highs() {
        use Switch::*;
        let mut rig = Rig::default();
        rig.middle.kind = 1;
        let mut sound = |switch| {
            rig.switch = switch;
            rig.partials(test_string())
                .map(|m| m.level)
                .collect::<Vec<_>>()
        };
        let n = sound(Neck);
        let m = sound(Center);
        let b = sound(Bridge);
        let nm = sound(NeckMiddle);
        let mb = sound(MiddleBridge);
        assert_ne!(n, m);
        assert_ne!(m, b);
        for i in 0..n.len() {
            assert!((n[i] + m[i] - nm[i]).abs() < 1e-6);
            assert!((m[i] + b[i] - mb[i]).abs() < 1e-6);
        }
        rig.switch = Center;
        rig.tone = 0.;
        let dark = rig
            .partials(test_string())
            .map(|m| m.level)
            .collect::<Vec<_>>();
        assert!(dark[0].abs() > m[0].abs() * 0.9);
        assert!(dark[20].abs() < m[20].abs() * 0.2);
        rig.volume = 0.;
        assert!(rig.partials(test_string()).all(|a| a.level == 0.));
        let mut high = test_string();
        high.hz = 8000.;
        assert_eq!(rig.partials(high).count(), 2);
    }

    #[test]
    fn legacy_two_pickup_presets_keep_their_mix_and_new_settings_round_trip() {
        let mut data = toml::Value::try_from(Rig::default()).unwrap();
        for key in ["switch", "middle", "tone", "volume", "force"] {
            data.as_table_mut().unwrap().remove(key);
        }
        let mut rig: Rig = data.try_into().unwrap();
        assert!(rig.valid());
        assert_eq!(rig.switch.active(false), [true, false, true]);
        rig.middle.kind = 2;
        rig.switch = Switch::MiddleBridge;
        rig.volume = 0.38;
        rig.tone = 0.66;
        let restored: Rig = toml::Value::try_from(&rig).unwrap().try_into().unwrap();
        assert!(restored == rig);
        rig.tone = f32::NAN;
        assert!(!rig.valid());
    }
}
