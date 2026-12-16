//! Ideal plucked-string velocity sampled by the active magnetic pickups.
mod circuit;
mod details;
mod diagram;
pub(super) mod factory;
mod placement;
use super::vibration::Site;
use super::*;
use circuit::{Coil, Harness};
use std::f32::consts::PI;

#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq)]
#[serde(from = "StoredPickup")]
struct Pickup {
    kind: usize,
    distance: f32,
    gain: f32,
    angle: f32,
    split_mm: f32,
    coil: Coil,
}
#[derive(serde::Deserialize)]
struct StoredPickup {
    kind: usize,
    distance: f32,
    gain: f32,
    #[serde(default)]
    angle: f32,
    #[serde(default = "default_split")]
    split_mm: f32,
    coil: Option<Coil>,
}
impl From<StoredPickup> for Pickup {
    fn from(p: StoredPickup) -> Self {
        Self {
            kind: p.kind,
            distance: p.distance,
            gain: p.gain,
            angle: p.angle,
            split_mm: p.split_mm,
            coil: p.coil.unwrap_or_else(|| Coil::typical(p.kind)),
        }
    }
}
fn default_split() -> f32 {
    20.
}

const MIDDLE: Color32 = Color32::from_rgb(210, 155, 249);
const KINDS: [&str; 7] = [
    "Off",
    "Single coil",
    "P-90",
    "Humbucker",
    "Split P",
    "Compact twin",
    "Wide single",
];

impl Pickup {
    fn new(kind: usize, distance: f32, gain: f32) -> Self {
        Self {
            kind,
            distance,
            gain,
            angle: 0.,
            split_mm: 20.,
            coil: Coil::typical(kind),
        }
    }

    fn valid(&self) -> bool {
        self.kind < KINDS.len()
            && self.coil.valid()
            && (-30.0..=30.).contains(&self.angle)
            && (-40.0..=40.).contains(&self.split_mm)
            && (5.0..=320.).contains(&self.distance)
            && (0.0..=1.).contains(&self.gain)
    }

    fn response(&self, k: f32, length: f32, distance: f32) -> (f32, f32) {
        let (width, spacing) = match self.kind {
            1 => (6., 0.),
            2 => (13., 0.),
            3 => (7., 18.),
            4 => (10., 0.),
            5 => (5., 12.7),
            6 => (16., 0.),
            _ => return (0., 0.),
        };
        let cos = self.angle.to_radians().cos();
        let width = width / cos;
        let half = spacing / (2. * cos);
        let sample = |center: f32| {
            let lo = (center - width * 0.5).clamp(0., length);
            let hi = (center + width * 0.5).clamp(0., length);
            ((k * lo).cos() - (k * hi).cos()) / (k * width)
        };
        let a = sample(distance - half);
        let b = sample(distance + half);
        ((a + b) * 0.5, (a * a + b * b) * 0.5)
    }

    fn edit(&mut self, ui: &mut Ui, id: &str, color: Color32) {
        ui.horizontal_wrapped(|ui| {
            ui.add_sized(
                [59., ui.spacing().interact_size.y],
                egui::Label::new(RichText::new(id).color(trace_color(ui, color)))
                    .halign(egui::Align::Min),
            );
            let old = self.kind;
            egui::ComboBox::from_id_salt(id)
                .width(145.)
                .truncate()
                .selected_text(KINDS[self.kind])
                .show_ui(ui, |ui| {
                    for (i, name) in KINDS.iter().enumerate() {
                        ui.selectable_value(&mut self.kind, i, *name);
                    }
                })
                .response
                .accessible_name(format!("{id} pickup type"));
            if old != self.kind && self.kind != 0 {
                self.coil = Coil::typical(self.kind);
                if self.kind == 4 && self.split_mm == 0. {
                    self.split_mm = 20.;
                }
            }
            ui.add_enabled_ui(self.kind != 0, |ui| {
                details::toggle(ui, id);
                ui.add(
                    egui::DragValue::new(&mut self.distance)
                        .min_size(number_size(ui, "888.8 mm"))
                        .range(5.0..=320.)
                        .suffix(" mm")
                        .fixed_decimals(1)
                        .speed(0.5),
                )
                .accessible_name(format!("{id} distance"))
                .on_hover_text("Center distance from bridge");

                value_slider(
                    ui,
                    "0.00",
                    &mut self.gain,
                    match id {
                        "Neck" => 0.70,
                        "Middle" => 0.85,
                        _ => 1.,
                    },
                    |val| {
                        egui::Slider::new(val, 0.0..=1.)
                            .text("Level")
                            .fixed_decimals(2)
                    },
                );
            });
        });
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq)]
#[serde(default)]
pub struct Rig {
    harness: Harness,
    spacing_mm: Option<f32>,
    middle: Pickup,
    switch: Switch,
    volume: f32,
    tone: f32,
    bridge: Pickup,
    neck: Pickup,
    reverse: bool,
    pluck: f32,
    pub(super) force: f32,
}

impl Default for Rig {
    fn default() -> Self {
        Self {
            harness: Harness::default(),
            spacing_mm: None,
            middle: Pickup::new(0, 100., 0.85),
            switch: Switch::Center,
            volume: 0.8,
            tone: 1.,
            bridge: Pickup::new(1, 42., 1.),
            neck: Pickup::new(3, 158., 0.7),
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
        self.harness.valid()
            && self.spacing_mm.is_none_or(|s| (6.0..=25.).contains(&s))
            && (0.01..=0.99).contains(&self.pluck)
            && (0.1..=3.).contains(&self.force)
            && (0.0..=1.).contains(&self.volume)
            && (0.0..=1.).contains(&self.tone)
            && (self.middle.kind != 0
                || !matches!(self.switch, Switch::NeckMiddle | Switch::MiddleBridge))
            && [&self.neck, &self.middle, &self.bridge]
                .into_iter()
                .all(Pickup::valid)
    }

    pub(super) fn partials(&self, string: StringModel) -> impl Iterator<Item = Mode> + '_ {
        string
            .modes(self.pluck, self.force)
            .enumerate()
            .map(move |(i, mut mode)| {
                self.load_mode(string, i + 1, &mut mode);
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
        self.diagram(ui, string, fret);
        if ui.available_width() > 1140. && ui.available_height() < 470. {
            ui.columns(2, |cols| {
                self.controls(&mut cols[0]);
                self.chart(&mut cols[1], string, reference, solo);
            })
        } else {
            self.controls(ui);
            self.chart(ui, string, reference, solo);
        }
        self.details(ui, string.site);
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
        let width = ui.available_width().min(980.);
        ui.scope(|ui| {
            ui.set_width(width);
            let fixed = 59.
                + 145.
                + 36.
                + number_size(ui, "888.8 mm").x
                + number_size(ui, "0.00").x
                + 50.
                + ui.spacing().item_spacing.x * 6.;
            ui.spacing_mut().slider_width = (width - fixed).max(55.);
            self.selector(ui);
            self.neck.edit(ui, "Neck", AQUA);
            let old = self.middle.kind;
            self.middle.edit(ui, "Middle", MIDDLE);
            if old != self.middle.kind && (old == 0 || self.middle.kind == 0) {
                self.switch = Switch::Center;
            }
            self.bridge.edit(ui, "Bridge", GOLD);
            ui.horizontal_wrapped(|ui| {
                let label = ui.add_sized(
                    [59., ui.spacing().interact_size.y],
                    egui::Label::new(RichText::new("Pluck").color(trace_color(ui, BLUE)))
                        .halign(egui::Align::Min),
                );
                ui.spacing_mut().slider_width = (width - 421.).max(65.);
                value_slider(ui, "88.8%", &mut self.pluck, 0.19, |val| {
                    egui::Slider::new(val, 0.01..=0.99)
                        .custom_formatter(|v, _| format!("{:.1}%", v * 100.))
                        .custom_parser(|s| {
                            Some(s.trim_end_matches('%').parse::<f64>().ok()? / 100.)
                        })
                })
                .labelled_by(label.id);
                let force = ui.label("Force");
                ui.add(
                    egui::DragValue::new(&mut self.force)
                        .min_size(number_size(ui, "8.88 N"))
                        .range(0.1..=3.)
                        .speed(0.02)
                        .fixed_decimals(2)
                        .suffix(" N"),
                )
                .labelled_by(force.id)
                .on_hover_text(
                    "Transverse pick force. Pluck again to hear the change in attack pitch.",
                );
                ui.checkbox(&mut self.reverse, "Invert neck");
            });
            ui.add_space(4.);
            ui.horizontal(|ui| {
                dial(ui, &mut self.harness, "Volume", &mut self.volume, 0.8);
                ui.separator();
                dial(ui, &mut self.harness, "Tone", &mut self.tone, 1.);
            });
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
                    "{solo}  ·  #{n}   {}   {freq:.1} Hz   {db:.1} dB   {:+.1} cents",
                    tuner::label(midi),
                    1200. * (freq / (string.hz * n as f32)).log2()
                );
                p.vline(x, chart.y_range(), (1., ink));
            }
        }
        p.text(r.min + vec2(10., 6.), Align2::LEFT_TOP, label, font, ink);
    }
}

fn dial(ui: &mut Ui, harness: &mut Harness, name: &str, value: &mut f32, reset: f32) {
    let label = ui.add_sized(
        [59., ui.spacing().interact_size.y],
        egui::Label::new(name).halign(egui::Align::Min),
    );
    let (r, res) = ui.allocate_exact_size(vec2(44., 44.), Sense::click_and_drag());
    if res.double_clicked() {
        *value = reset;
    }
    if res.dragged() {
        let d = res.drag_delta();
        *value = (*value + (d.x - d.y) / 140.).clamp(0., 1.);
    }
    res.accessible_name(format!("{name} knob"))
        .on_hover_cursor(egui::CursorIcon::ResizeVertical)
        .on_hover_text(format!("Drag to adjust {name}. Double-click to reset."));
    dynamics::draw_knob(ui, r.center(), 19., *value, trace_color(ui, BLUE));
    let mut scaled = *value * 10.;
    if ui
        .add(
            egui::DragValue::new(&mut scaled)
                .min_size(number_size(ui, "10.0"))
                .range(0.0..=10.)
                .speed(0.05)
                .fixed_decimals(1),
        )
        .labelled_by(label.id)
        .changed()
    {
        *value = scaled / 10.;
    }
    harness.gear(ui, name);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pickup_rows_stay_aligned_and_circuit_menus_follow_pluck() {
        use egui_kittest::{Harness as UiHarness, kittest::Queryable};
        let mut rig = Rig::default();
        rig.neck.distance = 320.;
        rig.middle.kind = 5;
        rig.middle.distance = 88.;
        rig.bridge.distance = 5.;
        let mut h = UiHarness::builder()
            .with_context_setup(clip_ui::ui_ext::configure_workbench_style)
            .with_size([590., 540.])
            .build_ui_state(|ui, r: &mut Rig| r.controls(ui), rig);
        h.run();
        let distance = h.get_by_label("Neck distance").rect().x_range();
        for id in ["Middle distance", "Bridge distance"] {
            assert_eq!(h.get_by_label(id).rect().x_range(), distance);
        }
        let levels = h
            .get_all_by_role_and_label(egui::Role::Slider, "Level")
            .map(|s| s.rect().x_range())
            .collect::<Vec<_>>();
        assert_eq!(levels.len(), 3);
        assert!(levels.iter().all(|r| *r == levels[0]));
        let volume = h.get_by_label("Volume circuit").rect();
        let tone = h.get_by_label("Tone circuit").rect();
        assert!(volume.top() > h.get_by_label("Invert neck").rect().bottom());
        assert_eq!(volume.top(), tone.top());
        h.state_mut().neck.distance = 5.;
        h.state_mut().volume = 1.;
        h.run();
        assert_eq!(distance, h.get_by_label("Neck distance").rect().x_range());
        assert_eq!(tone, h.get_by_label("Tone circuit").rect());
        h.get_by_label("Tone circuit").click();
        h.run();
        h.get_by_label("Tone capacitor");
    }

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
        assert!(rig.bridge.response(2. * PI / 640., 640., 160.).0.abs() > 0.1);
        assert!(rig.bridge.response(2. * PI / 320., 320., 160.).0.abs() < 1e-5);
        rig.neck = rig.bridge.clone();
        rig.reverse = true;
        assert_eq!(signal(&rig, 0), 0.);
    }

    #[test]
    fn selector_loads_only_the_active_coils_and_tone_rolls_off_highs() {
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
        assert_ne!(nm, m);
        assert_ne!(mb, b);
        assert_ne!(nm, mb);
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
        for id in ["bridge", "neck"] {
            let old = data[id].as_table_mut().unwrap();
            for key in ["angle", "coil", "split_mm"] {
                old.remove(key);
            }
        }
        data.as_table_mut().unwrap().remove("harness");
        let mut rig: Rig = data.try_into().unwrap();
        assert!(rig.valid());
        assert!(rig.neck.coil == Coil::typical(3));
        rig.neck.angle = 12.;
        rig.neck.coil.turns = 9400;
        rig.neck.coil.active = true;
        rig.bridge.kind = 4;
        rig.bridge.split_mm = -15.;
        rig.harness.cap_nf = 47.;
        rig.spacing_mm = Some(11.);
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
