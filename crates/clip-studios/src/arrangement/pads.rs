//! Pads are an instrument mapping. Swapping two sounds leaves the timing and
//! expression on both rows intact, including any key-specific subdivisions.
use super::{Ink, Studio, files::Purpose, input::Target, inspector, roll, surface::text};
use clip_timeline::{Id, Layer, Track};
use egui::{Align2, DragValue, Rect, Response, Sense, StrokeKind, Ui, vec2};

pub(super) struct Pads {
    first: u8,
    expanded: bool,
    pub(super) focused: Option<Id>,
}
impl Default for Pads {
    fn default() -> Self {
        Self {
            first: 36,
            expanded: false,
            focused: None,
        }
    }
}

#[derive(Clone, Copy)]
struct Sound {
    row: Id,
    key: u8,
}

impl Pads {
    pub fn reveal(&mut self, key: u8) {
        self.expanded = true;
        if !(self.first..self.first + 16).contains(&key) {
            self.first = key.saturating_sub(4).min(112);
        }
    }

    fn bank(&mut self, ui: &mut Ui, t: &Track, key: u8) {
        ui.horizontal(|ui| {
            if ui.small_button("−16").clicked() {
                self.first = self.first.saturating_sub(16);
            }
            let lo = roll::key_name(&t.sequence.tuning, self.first);
            let hi = roll::key_name(&t.sequence.tuning, self.first + 15);
            if ui
                .small_button(format!("{lo} – {hi}"))
                .on_hover_text("Center on the selected piano key")
                .clicked()
            {
                self.reveal(key);
            }
            if ui.small_button("+16").clicked() {
                self.first = (self.first + 16).min(112);
            }
            if ui
                .small_button("C2")
                .on_hover_text("Return to key 36")
                .clicked()
            {
                self.first = 36;
            }
        });
    }
}

impl Studio {
    pub(super) fn sample_rack(&mut self, ui: &mut Ui, t: &Track, ink: Ink) {
        ui.horizontal(|ui| {
            let count = t.sequence.layers.len();
            let caption = if count == 0 {
                "Sample pads".into()
            } else {
                format!("Sample pads · {count}")
            };
            ui.toggle_value(&mut self.pads.expanded, caption)
                .on_hover_text("Map drum hits or pitched samples to keys and velocity ranges");
            if ui
                .selectable_label(self.roll.active() == Some(t.id), "Piano roll")
                .clicked()
            {
                if self.roll.active() == Some(t.id) {
                    self.roll.close();
                } else {
                    self.open_roll(t.id);
                }
            }
        });
        if !self.pads.expanded {
            return;
        }
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing = vec2(3., 3.);
            self.pads.bank(ui, t, self.roll.key);
            let width = (ui.available_width() - 9.) * 0.25;
            let size = vec2(width.max(25.), (width * 0.67).clamp(36., 64.));
            for row in (0..4).rev() {
                ui.horizontal(|ui| {
                    for col in 0..4 {
                        let key = self.pads.first + row * 4 + col;
                        let (r, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
                        self.pad(ui, t, key, r, resp, ink);
                    }
                });
            }
        });
        self.pad_actions(ui, t, ink);
        let key = self.roll.key;
        for l in t
            .sequence
            .layers
            .iter()
            .filter(|l| l.keys[0] <= key && key <= l.keys[1] || l.root == key)
        {
            ui.push_id(l.id, |ui| self.layer_panel(ui, t, l, ink));
        }
    }

    fn pad(&mut self, ui: &mut Ui, t: &Track, key: u8, r: Rect, resp: Response, ink: Ink) {
        let s = &t.sequence;
        let name = roll::key_name(&s.tuning, key);
        paint_pad(ui, t, key, &name, self.roll.key == key, &resp, ink);
        if resp.contains_pointer()
            && let Some(path) = ui.input(|i| {
                i.raw
                    .dropped_files
                    .first()
                    .map(|file| file.path().to_owned())
            })
        {
            self.import(path, Target::Pad { track: t.id, key });
        }
        resp.dnd_set_drag_payload(Sound { row: t.id, key });
        if let Some(drag) = resp.dnd_release_payload::<Sound>()
            && drag.row == t.id
            && drag.key != key
        {
            self.modify_track(t.id, |row| {
                swap_pads(&mut row.sequence.layers, drag.key, key)
            });
        }
        if resp.clicked() || resp.secondary_clicked() || resp.double_clicked() {
            self.pad_press(
                t,
                key,
                pad_velocity(r, &resp),
                resp.secondary_clicked() || resp.double_clicked(),
            );
        }
        resp.on_hover_text(format!("{name} · Key {key}\nPlay near the top for higher velocity. Double-click or drop audio to add a layer. Drag to swap pads without moving notes."));
    }
    fn pad_press(&mut self, t: &Track, key: u8, velocity: f32, load: bool) {
        self.open_roll(t.id);
        self.roll.focus_key(key);
        self.pads.focused = t
            .sequence
            .layers
            .iter()
            .rev()
            .find(|l| l.root == key)
            .map(|l| l.id);
        if load {
            self.open_dialog(Purpose::Import(Target::Pad { track: t.id, key }));
        } else {
            self.roll.velocity = velocity;
            self.audition_key(t.id, key, velocity);
        }
    }
    fn pad_actions(&mut self, ui: &mut Ui, t: &Track, ink: Ink) {
        let key = self.roll.key;
        let mut velocity = (self.roll.velocity * 127.).round() as u8;
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(ink.focus, roll::key_name(&t.sequence.tuning, key));
            if ui.button("+ Layer").clicked() {
                self.open_dialog(Purpose::Import(Target::Pad { track: t.id, key }));
            }
            if ui
                .add(DragValue::new(&mut velocity).range(1..=127).prefix("Vel "))
                .changed()
            {
                self.roll.velocity = velocity as f32 / 127.;
            }
        });
        let count = t.sequence.layers.iter().filter(|l| l.root == key).count();
        if count > 1
            && count <= 127
            && ui
                .small_button("Split velocity evenly")
                .on_hover_text("Assign this pad’s layers contiguous ranges, soft to loud")
                .clicked()
        {
            self.modify_track(t.id, |r| distribute(&mut r.sequence.layers, key));
        }
    }
    fn layer_panel(&mut self, ui: &mut Ui, t: &Track, l: &Layer, ink: Ink) {
        let mut changed = l.clone();
        let enabled = l.velocity[0] as f32 <= self.roll.velocity * 127. + 0.5
            && l.velocity[1] as f32 >= self.roll.velocity * 127. - 0.5;
        let selected = self.pads.focused == Some(l.id);
        let label = if l.name.is_empty() { "Sample" } else { &l.name };
        ui.horizontal(|ui| {
            let tint = if enabled { ink.focus } else { ink.dim };
            let name = if selected {
                egui::RichText::new(label).strong()
            } else {
                egui::RichText::new(label).color(tint)
            };
            if ui
                .add(egui::Button::selectable(selected, name).truncate())
                .on_hover_text("Edit layer mapping and level")
                .clicked()
            {
                self.pads.focused = (!selected).then_some(l.id);
            }
        });
        if !selected {
            return;
        }
        ui.spacing_mut().item_spacing = vec2(4., 4.);
        edit_layer(ui, &mut changed);
        if changed != *l
            && let Some(old) = self
                .doc
                .track(t.id)
                .and_then(|t| t.sequence.layers.iter_mut().find(|m| m.id == l.id))
        {
            *old = changed;
        }
        if ui
            .small_button("Remove layer")
            .on_hover_text("Keep all notes and other sounds")
            .clicked()
        {
            self.modify_track(t.id, |r| r.sequence.layers.retain(|m| m.id != l.id));
            self.pads.focused = None;
        }
    }
}

fn paint_pad(ui: &Ui, t: &Track, key: u8, name: &str, selected: bool, resp: &Response, ink: Ink) {
    let s = &t.sequence;
    let r = resp.rect;
    let mut matching = s
        .layers
        .iter()
        .filter(|l| l.keys[0] <= key && key <= l.keys[1]);
    let first = matching.next();
    let count = matching.count();

    let tint = first.map_or(ink.focus, |l| ink.track(l.choke.into(), None));
    let base = if first.is_some() {
        ink.raised.lerp_to_gamma(tint, 0.21)
    } else {
        ink.canvas
    };
    let over = resp.contains_pointer();
    let fill = if over || selected {
        base.lerp_to_gamma(ink.focus, 0.18)
    } else {
        base
    };
    let border = if selected { ink.focus } else { ink.line };
    let p = ui.painter();
    p.rect(
        r,
        4,
        fill,
        (if selected { 1.8 } else { 0.8 }, border),
        StrokeKind::Inside,
    );
    let label = r.shrink(4.);
    text(
        ui,
        label,
        Align2::LEFT_TOP,
        name,
        11.,
        if selected { ink.focus } else { ink.soft },
    );
    if let Some(l) = first {
        let caption = if count > 0 {
            format!("+{count}")
        } else if l.choke > 0 {
            format!("×{}", l.choke)
        } else {
            String::new()
        };
        text(ui, label, Align2::RIGHT_TOP, caption, 10., tint);
        text(ui, label, Align2::LEFT_BOTTOM, &l.name, 11., ink.text);
    }
    if over {
        let velocity = pad_velocity(r, resp);
        let y = r.bottom() - r.height() * velocity;
        p.hline(r.x_range(), y, (1., ink.focus));
    }
}
fn pad_velocity(r: Rect, resp: &Response) -> f32 {
    let p = resp
        .interact_pointer_pos()
        .or_else(|| resp.hover_pos())
        .unwrap_or(r.center());
    ((r.bottom() - p.y) / r.height()).clamp(1. / 127., 1.)
}

fn edit_layer(ui: &mut Ui, l: &mut Layer) {
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut l.one_shot, "One shot")
            .on_hover_text("Play the full sample, or follow the length of each note");
        ui.add(DragValue::new(&mut l.choke).range(0..=32).prefix("Choke "))
            .on_hover_text("Next note in this group cuts earlier voices. Group 0 lets them ring.");
    });
    zone(ui, "Velocity", &mut l.velocity, 1);
    zone(ui, "Keys", &mut l.keys, 0);
    ui.horizontal_wrapped(|ui| {
        ui.add(DragValue::new(&mut l.root).range(0..=127).prefix("Root "))
            .on_hover_text("Key at the recorded pitch");
        ui.add(
            DragValue::new(&mut l.cents)
                .range(-9600.0..=9600.)
                .suffix("¢"),
        );
    });
    ui.horizontal_wrapped(|ui| {
        inspector::level(ui, &mut l.gain, "Sample level", 16.);
        ui.add(
            DragValue::new(&mut l.pan)
                .range(-1.0..=1.)
                .prefix("Pan ")
                .speed(0.01),
        );
    });
}
fn zone(ui: &mut Ui, label: &str, range: &mut [u8; 2], low: u8) {
    ui.horizontal(|ui| {
        ui.label(label);
        let max = range[1];
        ui.add(DragValue::new(&mut range[0]).range(low..=max));
        ui.weak("–");
        let min = range[0];
        ui.add(DragValue::new(&mut range[1]).range(min..=127));
    });
}
fn swap_pads(layers: &mut [Layer], a: u8, b: u8) {
    for l in layers {
        if l.keys[0] != l.keys[1] {
            continue;
        }
        let old = l.keys[0];
        let new = if old == a {
            b
        } else if old == b {
            a
        } else {
            continue;
        };
        l.keys = [new, new];
        l.root = (i16::from(l.root) + i16::from(new) - i16::from(old)).clamp(0, 127) as u8;
    }
}
fn distribute(layers: &mut [Layer], key: u8) {
    let n = layers.iter().filter(|l| l.root == key).count();
    if n > 127 {
        return;
    }
    for (i, l) in layers.iter_mut().filter(|l| l.root == key).enumerate() {
        l.velocity = [(1 + i * 127 / n) as u8, ((i + 1) * 127 / n) as u8];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn full_velocity_coverage_and_pad_swaps_keep_pitched_zones() {
        let mut layers = vec![
            Layer::pad(1, 9, "soft".into(), 36),
            Layer::pad(2, 8, "hard".into(), 36),
            Layer::pad(3, 7, "other".into(), 37),
        ];
        distribute(&mut layers, 36);
        for i in 1..=127 {
            let note = clip_timeline::Note::new(42, 0., 1., 36, i as f32 / 127.);
            assert_eq!(layers.iter().filter(|l| l.matches(&note)).count(), 1);
        }
        let mut wide = layers[2].clone();
        wide.keys = [0, 127];
        layers.push(wide.clone());
        swap_pads(&mut layers, 36, 37);
        assert_eq!(layers[3], wide);
        assert_eq!(layers[0].keys, [37, 37]);
        assert_eq!(layers[2].root, 36);
        assert_eq!(layers[0].velocity[1] + 1, layers[1].velocity[0]);
    }
}
