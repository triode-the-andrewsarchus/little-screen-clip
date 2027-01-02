//! The generic panel is available for every device, including devices
//! without an embeddable window. Parameter values stay in the native units.
use super::{Id, Ink, Slot, Studio, Track};
use clip_timeline::{Lock, Parameter, Point};
use egui::{ComboBox, DragValue, Slider, Ui};
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Controls {
    parameter: Option<u32>,
    filter: String,
}
impl Controls {
    fn choose<'a>(&mut self, ui: &mut Ui, s: &'a Slot) -> Option<&'a Parameter> {
        let list = &s.device.parameters;
        let id = self.parameter.get_or_insert(list.first()?.id);
        let p = s.device.parameter(*id).unwrap_or(&list[0]);
        *id = p.id;
        let width = ui.available_width();
        ComboBox::from_id_salt("parameter")
            .width(width)
            .selected_text(&p.name)
            .show_ui(ui, |ui| {
                ui.set_max_width(width);
                ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("Find parameter"))
                    .accessible_name("Find parameter");
                let query = self.filter.trim().to_lowercase();
                for p in list
                    .iter()
                    .filter(|p| query.is_empty() || p.name.to_lowercase().contains(&query))
                {
                    ui.push_id(p.id, |ui| {
                        if ui.selectable_value(id, p.id, &p.name).clicked() {
                            ui.close();
                        }
                    });
                }
            })
            .response
            .accessible_name("Device parameter");
        s.device.parameter(*id)
    }
}

impl Studio {
    pub(super) fn plugin_controls(
        &mut self,
        ui: &mut Ui,
        t: &Track,
        s: &Slot,
        c: &mut Controls,
        ink: Ink,
    ) {
        self.device_mix(ui, t, s);
        if let Some(p) = c.choose(ui, s) {
            self.parameter(ui, t, s, p, ink);
        }
    }
    pub(super) fn device_mix(&mut self, ui: &mut Ui, t: &Track, s: &Slot) {
        let mut wet = s.wet * 100.;
        ui.horizontal_wrapped(|ui| {
            ui.label(if s.instrument() { "Layer" } else { "Wet" });
            if ui
                .add(
                    DragValue::new(&mut wet)
                        .speed(0.5)
                        .range(0.0..=100.)
                        .suffix("%"),
                )
                .changed()
            {
                self.change_slot(t.id, s.id, |v| v.wet = wet / 100.);
            }
            if s.instrument() {
                self.zone(ui, t, s);
            }
        });
    }
    fn zone(&mut self, ui: &mut Ui, t: &Track, s: &Slot) {
        let mut keys = s.keys;
        let mut velocity = s.velocity;
        ui.menu_button(
            format!(
                "Keys {}–{}  ·  Vel {}–{}",
                keys[0], keys[1], velocity[0], velocity[1]
            ),
            |ui| {
                for (label, values, min) in [("Keys", &mut keys, 0), ("Velocity", &mut velocity, 1)]
                {
                    ui.horizontal(|ui| {
                        ui.label(label);
                        let [lo, hi] = values;
                        ui.add(DragValue::new(lo).range(min..=*hi));
                        ui.label("–");
                        ui.add(DragValue::new(hi).range(*lo..=127));
                    });
                }
                if ui.button("Full range").clicked() {
                    keys = [0, 127];
                    velocity = [1, 127];
                }
            },
        );
        if keys != s.keys || velocity != s.velocity {
            self.change_slot(t.id, s.id, |v| {
                v.keys = keys;
                v.velocity = velocity;
            });
        }
    }
    fn parameter(&mut self, ui: &mut Ui, t: &Track, s: &Slot, p: &Parameter, ink: Ink) {
        let mut value = s.value(p);
        ui.spacing_mut().slider_width = (ui.available_width() - 95.).max(60.);
        let response = ui.add_enabled(
            p.min < p.max,
            Slider::new(&mut value, p.min..=p.max).smart_aim(false),
        );
        if response.double_clicked() {
            value = p.default;
        }
        if value != s.value(p) && (response.changed() || response.double_clicked()) {
            self.change_slot(t.id, s.id, |v| {
                v.values.insert(p.id, value);
            });
        }
        if !(p.min as f32).is_finite()
            || !(p.max as f32).is_finite()
            || p.min as f32 >= p.max as f32
        {
            return;
        }
        let active = self.rack.lane == Some((t.id, s.id, p.id));
        let cursor = self.cursor;
        let curve = s.automation.get(&p.id);
        if let Some(c) = curve.filter(|c| !c.points.is_empty()) {
            let now = c.at(cursor, value as f32);
            ui.colored_label(
                ink.warm,
                format!("At cursor   {now:.3}    ·    {} points", c.points.len()),
            );
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .selectable_label(self.automation && active, "Draw")
                .on_hover_text(
                    "Edit this parameter on the track. Right-click a breakpoint to delete it.",
                )
                .clicked()
            {
                self.automation = !active || !self.automation;
                self.rack.lane = self.automation.then_some((t.id, s.id, p.id));
            }
            if ui
                .small_button("+ Point")
                .on_hover_text("Set this value at the playhead")
                .clicked()
            {
                self.change_slot(t.id, s.id, |v| {
                    v.automation
                        .entry(p.id)
                        .or_default()
                        .set(Point::new(cursor, value as f32))
                });
                self.automation = true;
                self.rack.lane = Some((t.id, s.id, p.id));
            }
            if curve.is_some() && ui.small_button("Clear lane").clicked() {
                self.change_slot(t.id, s.id, |v| {
                    v.automation.remove(&p.id);
                });
            }
        });
        self.lock_buttons(
            ui,
            t,
            Lock {
                slot: s.id,
                parameter: p.id,
                value,
            },
        );
    }
    fn lock_buttons(&mut self, ui: &mut Ui, t: &Track, change: Lock) {
        if self.roll.active() != Some(t.id) || self.roll.selected.is_empty() {
            return;
        }
        let selected = &self.roll.selected;
        let matching = |l: &Lock| l.slot == change.slot && l.parameter == change.parameter;
        let count = t
            .sequence
            .notes
            .iter()
            .filter(|n| selected.contains(&n.id) && n.locks.iter().any(matching))
            .count();
        ui.horizontal_wrapped(|ui|{
            let lock=ui.small_button(format!("Lock to {} notes",selected.len())).on_hover_text("Override this parameter during each selected note, then return to its previous value").clicked();
            let unlock=count>0&&ui.small_button(format!("Release {count}")).clicked();
            if (lock||unlock) && let Some(track)=self.doc.track(t.id){
                set_lock(track,selected,&change,lock);
            }
        });
    }
}

fn set_lock(t: &mut Track, selected: &BTreeSet<Id>, change: &Lock, enabled: bool) {
    for n in t
        .sequence
        .notes
        .iter_mut()
        .filter(|n| selected.contains(&n.id))
    {
        n.locks
            .retain(|l| l.slot != change.slot || l.parameter != change.parameter);
        if enabled {
            n.locks.push(change.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clip_timeline::{Kind, Note};
    #[test]
    fn locks_stay_local_and_replace_only_the_same_parameter() {
        let mut row = Track::new(1, Kind::Instrument, "");
        row.sequence.notes = vec![Note::new(3, 0., 1., 60, 0.6), Note::new(4, 1., 1., 61, 0.6)];
        let selected = BTreeSet::from([3]);
        let mut changed = Lock {
            slot: 2,
            parameter: 7,
            value: 0.72,
        };
        set_lock(&mut row, &selected, &changed, true);
        changed.value = 0.8;
        set_lock(&mut row, &selected, &changed, true);
        assert_eq!(row.sequence.notes[0].locks, [changed.clone()]);
        changed.parameter = 8;
        set_lock(&mut row, &selected, &changed, true);
        set_lock(&mut row, &selected, &changed, false);
        assert_eq!(row.sequence.notes[0].locks.len(), 1);
        assert!(row.sequence.notes[1].locks.is_empty());
    }
}
