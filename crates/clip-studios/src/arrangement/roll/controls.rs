use super::{
    Ink, Studio,
    harmony::{self, KEYS, MODES, Reference},
};
use crate::{
    arrangement::{files::Purpose, input::Target},
    icons::Icon,
};
use clip_timeline::{Kind, Track, Tuning, pitch::Interval};
use egui::{ComboBox, DragValue, RichText, Ui};

impl Studio {
    pub(super) fn roll_controls(&mut self, ui: &mut Ui, t: &Track, ink: Ink) {
        let data = self.doc.snapshot();
        ui.spacing_mut().item_spacing.y = 3.;
        ui.spacing_mut().interact_size.y = 23.;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            if ink
                .icon(ui, Icon::Close, "Collapse piano roll  ·  Esc", false, true)
                .clicked()
            {
                self.roll.close();
            }
            if ink
                .icon(
                    ui,
                    Icon::ZoomFit,
                    "Expand or restore the roll",
                    self.roll.expanded,
                    true,
                )
                .clicked()
            {
                self.roll.expanded = !self.roll.expanded;
            }
            let name = &t.name;
            let title = name.chars().take(18).collect::<String>();
            ui.menu_button(RichText::new(title).color(ink.focus).strong(), |ui| {
                for row in data
                    .project
                    .tracks
                    .iter()
                    .filter(|r| r.kind == Kind::Instrument)
                {
                    if ui.selectable_label(row.id == t.id, &row.name).clicked() {
                        self.open_roll(row.id);
                        ui.close();
                    }
                }
                if ui.button("+ Instrument track").clicked() {
                    self.add_track(Kind::Instrument);
                    ui.close();
                }
            });
            self.scale_menu(ui, t);
            self.stack_menu(ui, t, ink);
            self.tuning_menu(ui, t);
            ui.toggle_value(&mut self.roll.paint, "Paint")
                .on_hover_text(
                    "B  ·  Paint one note per grid cell. Turn off to drag out a single gate.",
                );
            if ink
                .icon(
                    ui,
                    Icon::Volume,
                    "Hear notes as you enter them",
                    self.roll.listen,
                    true,
                )
                .clicked()
            {
                self.roll.listen = !self.roll.listen;
            }
            ui.menu_button("Edit", |ui| self.note_menu(ui, t));
        });
    }
    fn scale_menu(&mut self, ui: &mut Ui, t: &Track) {
        let s = &t.sequence;
        let steps = s.tuning.cents.len() - 1;
        let mut guide = s.scale.clone();
        let label = if self.roll.harmony.hide_scale {
            "Scale off".to_owned()
        } else if steps == 12 {
            let name = MODES
                .iter()
                .find(|(_, mode)| *mode == guide.degrees)
                .map_or("Custom", |(n, _)| *n);
            format!("{} {name}", KEYS[guide.root as usize % 12])
        } else {
            format!("Scale · {steps}°")
        };
        ui.menu_button(label, |ui| {
            if ui
                .selectable_label(!self.roll.harmony.hide_scale, "Highlight scale")
                .clicked()
            {
                self.roll.harmony.hide_scale = !self.roll.harmony.hide_scale;
            }
            if steps == 12 {
                ui.horizontal(|ui| {
                    ComboBox::from_id_salt("tonic")
                        .width(55.)
                        .selected_text(KEYS[guide.root as usize % 12])
                        .show_ui(ui, |ui| {
                            for (i, label) in KEYS.iter().enumerate() {
                                ui.selectable_value(&mut guide.root, 60 + i as u8, *label);
                            }
                        })
                        .response
                        .accessible_name("Scale root");
                    ComboBox::from_id_salt("mode")
                        .selected_text("Choose mode")
                        .show_ui(ui, |ui| {
                            for (name, mode) in MODES {
                                ui.selectable_value(&mut guide.degrees, mode.to_vec(), *name);
                            }
                        })
                        .response
                        .accessible_name("Scale mode");
                });
            } else {
                ui.add(
                    DragValue::new(&mut guide.root)
                        .prefix("Root key ")
                        .range(0..=127),
                );
                if ui.button("Highlight the whole tuning").clicked() {
                    guide.degrees.clear();
                }
            }
            ui.set_max_width(246.);
            ui.small(
                "Select any degree, or right-click a key to toggle it. Notes keep their pitches.",
            );
            let n = steps.min(128);
            ui.horizontal_wrapped(|ui| {
                for i in 0..n as u16 {
                    let name = if steps == 12 {
                        KEYS[(i + u16::from(guide.root)) as usize % 12].to_owned()
                    } else {
                        i.to_string()
                    };
                    if ui
                        .selectable_label(
                            guide.degrees.is_empty() || guide.degrees.contains(&i),
                            name,
                        )
                        .clicked()
                    {
                        toggle_degree(&mut guide, i, steps);
                    }
                }
            });
        });
        if guide != s.scale {
            self.roll.harmony.hide_scale = false;
            self.modify_track(t.id, |t| t.sequence.scale = guide);
        }
    }
    fn stack_menu(&mut self, ui: &mut Ui, t: &Track, ink: Ink) {
        let project = self.doc.project();
        let h = &mut self.roll.harmony;
        let label = h
            .reference
            .title(project)
            .chars()
            .take(15)
            .collect::<String>();
        ui.menu_button(format!("↔ {label}"),|ui|{
            ui.set_width(248.);
            ui.strong("Compare pitches with");
            for mode in [Reference::Entered,Reference::Earlier,Reference::Off]{
                ui.selectable_value(&mut h.reference,mode,mode.title(project));
            }
            ui.separator();
            ui.strong("Other rolls");
            ui.small("Show one or more behind this roll. Choose a reference to follow its sounding notes.");
            let mut available=false;
            for track in project.tracks.iter().filter(|other|other.kind==Kind::Instrument && other.id!=t.id){
                available=true;
                let id=track.id;
                ui.push_id(id,|ui|ui.horizontal(|ui|{
                    let mut on=h.ghosts.contains(&id);
                    if ui.checkbox(&mut on,"").on_hover_text("Show behind notes").changed(){
                        if on { h.ghosts.insert(id); }
                        else{h.ghosts.remove(&id);if h.reference==Reference::Track(id){h.reference=Reference::Entered;}}
                    }
                    if ui.selectable_value(&mut h.reference,Reference::Track(id),"Reference").clicked(){h.ghosts.insert(id);}
                    ui.add(egui::Label::new(&track.name).truncate());
                }));
            }
            if !available{ui.weak("Add another instrument to stack rolls.");}
            ui.separator();
            let mut shape = !h.uniform_notes;
            if ui.checkbox(&mut shape, "Shape notes by tension")
                .on_hover_text("Higher tension narrows both edges. The center follows pitch.").changed() {
                h.uniform_notes = !shape;
            }
            ui.small("Hue follows interval. Saturation estimates tension. Lightness marks scale membership.");
            ui.horizontal_wrapped(|ui|{
                for i in 0..12{
                    let step=Interval::new(60.,60.+i as f64);
                    let name=step.label();
                    let color=crate::ui_ext::trace_ink(ui.visuals().window_fill(),harmony::interval_color(step,ink.dark,1.));
                    ui.colored_label(color,name.trim_start_matches("↑ "));
                }
            });
            ui.small("This is a visual guide. Hover for interval and cents, including bends on both tracks.");
        });
    }
    fn tuning_menu(&mut self, ui: &mut Ui, t: &Track) {
        let mut tuning = t.sequence.tuning.clone();
        let mut mpe = t.sequence.mpe;
        let mut range = t.sequence.bend_range;
        ui.menu_button(if mpe { "MPE" } else { "Tuning" }, |ui| {
            ui.set_max_width(275.);
            ui.label(&tuning.name);
            let mut divisions = tuning.cents.len() - 1;
            if ui
                .add(
                    DragValue::new(&mut divisions)
                        .prefix("Equal divisions ")
                        .range(1..=4096),
                )
                .changed()
            {
                tuning.cents = Tuning::equal(divisions as u16).cents;
                tuning.name = format!("{divisions} EDO");
            }
            ui.horizontal(|ui| {
                ui.add(
                    DragValue::new(&mut tuning.root)
                        .range(0..=127)
                        .prefix("Key "),
                );
                ui.add(
                    DragValue::new(&mut tuning.frequency)
                        .range(1.0..=20000.)
                        .speed(0.1)
                        .suffix(" Hz"),
                );
            });
            if ui.button("Import Scala tuning…").clicked() {
                self.open_dialog(Purpose::Import(Target::Tracks {
                    time: self.cursor,
                    row: Some(t.id),
                }));
                ui.close();
            }
            if ui.button("Reset to 12 EDO").clicked() {
                tuning = Tuning::default();
            }
            ui.separator();
            ui.checkbox(&mut mpe, "MPE · independent channels");
            ui.add(
                DragValue::new(&mut range)
                    .prefix("Bend range ±")
                    .range(1..=96)
                    .suffix(" st"),
            );
            ui.add(egui::Slider::new(&mut self.roll.row, 10.0..=38.).text("Row height"));
        });
        if tuning != t.sequence.tuning || mpe != t.sequence.mpe || range != t.sequence.bend_range {
            self.modify_track(t.id, |row| {
                let s = &mut row.sequence;
                if s.tuning.cents != tuning.cents {
                    s.scale.degrees.clear();
                    s.scale.root = tuning.root;
                }
                s.tuning = tuning;
                s.mpe = mpe;
                s.bend_range = range;
            });
        }
    }
}
pub(super) fn toggle_degree(scale: &mut clip_timeline::Scale, index: u16, steps: usize) {
    if scale.degrees.is_empty() {
        scale.degrees = (0..steps as u16).collect();
    }
    match scale.degrees.binary_search(&index) {
        Ok(i) => {
            scale.degrees.remove(i);
        }
        Err(i) => scale.degrees.insert(i, index),
    }
}
