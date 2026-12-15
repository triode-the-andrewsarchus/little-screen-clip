//! Presets store instrument properties. The active scale and fret selection
//! remain independent, so the player can compare the same pattern on two necks.
use super::*;
use little_clip_core::config::AppConfig;
use serde::{Deserialize, Serialize};

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Preset {
    instrument: Instrument,
    frets: i32,
    left_handed: bool,
    true_spacing: bool,
    reference_hz: f32,
}

impl Preset {
    fn valid(&self) -> bool {
        let n = &self.instrument.neck;
        Fretboard::choices(n.layout.bass).contains(&n.layout.count)
            && n.layout.count == n.wires.len()
            && (12.0..=48.).contains(&n.bass_end)
            && (12.0..=48.).contains(&n.treble_end)
            && (0..=24).contains(&n.neutral)
            && n.wires.iter().all(|s| {
                (0..=100).contains(&s.note)
                    && (-99..=99).contains(&s.cents)
                    && (5.0..=200.).contains(&s.gauge)
            })
            && (5..=30).contains(&self.frets)
            && (390.0..=490.).contains(&self.reference_hz)
            && self.instrument.pickups.valid()
    }

    fn decode(value: &toml::Value) -> Result<Self, String> {
        let preset: Self = value
            .clone()
            .try_into()
            .map_err(|e: toml::de::Error| e.to_string())?;
        if !preset.valid() {
            return Err("Invalid string count or out-of-range instrument settings".into());
        }
        Ok(preset)
    }
}

#[derive(Default)]
pub(super) struct Library {
    entries: Option<BTreeMap<String, Result<Preset, String>>>,
    selected: String,
    editing: Option<String>,
    deleting: bool,
    focus_name: bool,
    writer: settings::Writer<(String, Option<Preset>)>,
}

impl Library {
    pub fn clear_selection(&mut self) {
        self.selected.clear();
        self.editing = None;
        self.deleting = false;
    }

    fn write(&mut self, ui: &Ui, name: String, preset: Option<Preset>) {
        self.writer.start(ui, move || {
            let value = preset
                .as_ref()
                .map(toml::Value::try_from)
                .transpose()
                .map_err(|e| e.to_string())?;
            AppConfig::save_guitar(&name, value).map_err(|e| e.to_string())?;
            Ok((name, preset))
        });
    }
}

impl Fretboard {
    pub(in crate::tools::live_audio) fn configure(
        &mut self,
        config: &BTreeMap<String, toml::Value>,
    ) {
        self.library.entries.get_or_insert_with(|| {
            config
                .iter()
                .map(|(name, v)| (name.clone(), Preset::decode(v)))
                .collect()
        });
    }

    pub(in crate::tools::live_audio) fn poll_settings(&mut self, ctx: &egui::Context) -> bool {
        let lib = &mut self.library;
        if let Some((name, preset)) = lib.writer.poll(ctx) {
            lib.clear_selection();
            let entries = lib.entries.get_or_insert_default();
            if let Some(p) = preset {
                entries.insert(name.clone(), Ok(p));
                lib.selected = name;
            } else {
                entries.remove(&name);
            }
        }
        lib.writer.busy()
    }

    fn snapshot(&self, music: &music::Music) -> Preset {
        Preset {
            instrument: self.banks[&self.layout()].instrument.clone(),
            frets: self.board.frets,
            left_handed: self.board.lefty,
            true_spacing: self.board.physical,
            reference_hz: music.reference_hz,
        }
    }

    fn recall(&mut self, music: &mut music::Music, name: String, preset: Preset) {
        let layout = preset.instrument.neck.layout;
        let Some(index) = Self::choices(layout.bass)
            .iter()
            .position(|n| *n == layout.count)
        else {
            return;
        };
        self.bass = layout.bass;
        self.variant[layout.bass as usize] = index;
        let bank = self
            .banks
            .entry(layout)
            .or_insert_with(|| Bank::new(layout));
        bank.undo.add_undo(&bank.instrument);
        bank.instrument = preset.instrument;
        self.board.lefty = preset.left_handed;
        self.board.physical = preset.true_spacing;
        self.board.frets = preset.frets;
        self.board
            .select(Position { wire: 0, fret: 0 }, false, layout);
        music.reference_hz = preset.reference_hz;
        self.library.clear_selection();
        self.library.selected = name;
        self.library.writer.error = None;
    }

    pub(super) fn saved_controls(&mut self, ui: &mut Ui, music: &mut music::Music) {
        let lib = &self.library;
        let Some(entries) = lib.entries.as_ref() else {
            return;
        };
        let label = if lib.selected.is_empty() {
            "Saved guitars".to_owned()
        } else if entries
            .get(&lib.selected)
            .and_then(|p| p.as_ref().ok())
            .is_some_and(|p| *p == self.snapshot(music))
        {
            lib.selected.clone()
        } else {
            format!("{} *", lib.selected)
        };
        let mut restore = None;
        ui.add_enabled_ui(!lib.writer.busy() && !entries.is_empty(), |ui| {
            egui::ComboBox::from_id_salt("saved-guitars")
                .width(163.)
                .truncate()
                .selected_text(label)
                .show_ui(ui, |ui| {
                    for (name, entry) in entries {
                        match entry {
                            Ok(p) => {
                                let layout = p.instrument.neck.layout;
                                let kind = if layout.bass { "bass" } else { "guitar" };
                                if ui
                                    .selectable_label(
                                        *name == lib.selected,
                                        format!("{name}    ·    {}-string {kind}", layout.count),
                                    )
                                    .clicked()
                                {
                                    restore = Some((name.clone(), p.clone()));
                                }
                            }
                            Err(e) => {
                                ui.weak(format!("{name}  ·  Invalid setup"))
                                    .on_hover_text(e);
                            }
                        }
                    }
                })
                .response
                .on_hover_text("Recall a saved guitar or bass. An asterisk marks unsaved changes.");
        });
        if let Some((name, preset)) = restore {
            self.recall(music, name, preset);
        }
        let lib = &mut self.library;
        if ui
            .add_enabled(!lib.writer.busy(), egui::Button::new("Save as…"))
            .on_hover_text("Save, update or remove a named instrument in config.toml")
            .clicked()
        {
            lib.editing = Some(lib.selected.clone());
            lib.deleting = false;
            lib.focus_name = true;
            ui.ctx().request_repaint();
        }
    }

    pub(super) fn edit_name(&mut self, ui: &mut Ui, music: &music::Music) {
        let lib = &mut self.library;
        if let Some(error) = &lib.writer.error {
            ui.colored_label(
                ui.visuals().error_fg_color,
                format!("Could not save instrument · {error}"),
            );
        }
        if lib.writer.busy() {
            ui.weak("Saving instrument…");
            return;
        }
        let Some(name) = &mut lib.editing else {
            return;
        };
        let mut action = None;
        let mut cancel = false;
        ui.horizontal_wrapped(|ui| {
            ui.label("Instrument name");
            let input = ui.add(
                TextEdit::singleline(name)
                    .id(egui::Id::unique("guitar-name"))
                    .hint_text("Guitar or bass name")
                    .char_limit(64)
                    .desired_width(240.),
            );
            if lib.focus_name && !ui.input(|i| i.pointer.any_released()) {
                input.request_focus();
                lib.focus_name = false;
            }
            if input.changed() {
                lib.deleting = false;
            }
            let name = name.trim();
            let exists = lib
                .entries
                .as_ref()
                .is_some_and(|entries| entries.contains_key(name));
            let enter = input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            action = name_actions(ui, name, exists, enter, &mut lib.deleting);
            cancel = ui.button("Cancel").clicked();
        });
        if cancel {
            lib.editing = None;
            lib.writer.error = None;
        }
        if let Some((name, action)) = action {
            let preset = match action {
                Action::Save => Some(self.snapshot(music)),
                Action::Remove => None,
            };
            self.library.write(ui, name, preset);
        }
    }
}

enum Action {
    Save,
    Remove,
}

fn name_actions(
    ui: &mut Ui,
    name: &str,
    exists: bool,
    enter: bool,
    deleting: &mut bool,
) -> Option<(String, Action)> {
    if *deleting {
        return ui
            .button("Confirm remove")
            .clicked()
            .then(|| (name.to_owned(), Action::Remove));
    }
    let submit = ui
        .add_enabled(
            !name.is_empty(),
            egui::Button::new(if exists { "Replace" } else { "Save" }),
        )
        .clicked();
    if exists && ui.button("Remove").clicked() {
        *deleting = true;
    }
    // Enter may create a new name. Overwriting always takes an explicit click.
    (submit || (enter && !exists && !name.is_empty())).then(|| (name.to_owned(), Action::Save))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recall_restores_all_three_course_members_and_reference() {
        let mut f = Fretboard::default();
        let mut music = music::Music::default();
        let mut bank = Bank::new(Layout {
            bass: true,
            count: 12,
        });
        bank.instrument.neck.wires[2].cents = -8;
        bank.instrument.neck.fan = true;
        let preset = Preset {
            instrument: bank.instrument,
            frets: 24,
            left_handed: true,
            true_spacing: true,
            reference_hz: 432.,
        };
        let value = toml::Value::try_from(&preset).unwrap();
        f.recall(&mut music, "Bass".into(), Preset::decode(&value).unwrap());
        assert!(f.snapshot(&music) == preset);
        let mut bad = preset;
        bad.instrument.neck.wires.clear();
        assert!(Preset::decode(&toml::Value::try_from(&bad).unwrap()).is_err());
    }
}
