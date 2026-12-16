//! Presets store instrument properties. The active scale and fret selection
//! remain independent, so the player can compare the same pattern on two necks.
use super::*;
mod session;
use little_clip_core::config::AppConfig;
use serde::{Deserialize, Serialize};

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Preset {
    instrument: Instrument,
    frets: i32,
    left_handed: bool,
    true_spacing: bool,
    reference_hz: f32,
}

impl Bank {
    fn snapshot(&self, board: &Board, music: &music::Music) -> Preset {
        Preset {
            instrument: self.instrument.clone(),
            frets: board.frets,
            left_handed: board.lefty,
            true_spacing: board.physical,
            reference_hz: music.reference_hz,
        }
    }
    fn apply(&mut self, preset: &Preset, board: &mut Board, music: &mut music::Music) {
        self.instrument = preset.instrument.clone();
        board.lefty = preset.left_handed;
        board.physical = preset.true_spacing;
        board.frets = preset.frets;
        music.reference_hz = preset.reference_hz;
    }
    pub(super) fn history(&mut self, ui: &mut Ui, board: &mut Board, music: &mut music::Music) {
        let mut preset = self.snapshot(board, music);
        if crate::tools::history(ui, &mut self.undo, &mut preset) {
            self.apply(&preset, board, music);
        }
    }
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

pub(super) struct Factory {
    name: &'static str,
    voice: &'static str,
    preset: Preset,
}

impl Factory {
    fn row(&self, ui: &Ui) -> egui::text::LayoutJob {
        let n = &self.preset.instrument.neck;
        let scale = if n.fan {
            format!("{}–{}″", n.treble_end, n.bass_end)
        } else {
            format!("{}″", n.treble_end)
        };
        let strings = format!("{} strings", n.layout.count);
        let font = egui::TextStyle::Button.resolve(ui.style());
        let format = egui::TextFormat::simple(font.clone(), Color32::PLACEHOLDER);
        let mut job = egui::text::LayoutJob::default();
        let mut space = 0.;
        for (text, width) in [
            (self.name, 8.),
            (strings.as_str(), 5.),
            (scale.as_str(), 6.),
            (self.voice, 0.),
        ] {
            job.append(text, space, format.clone());
            let galley =
                ui.painter()
                    .layout_no_wrap(text.to_owned(), font.clone(), Color32::PLACEHOLDER);
            space = (width * font.size - galley.size().x).max(10.);
        }
        job
    }

    pub(super) fn new(
        name: &'static str,
        voice: &'static str,
        instrument: Instrument,
        frets: i32,
    ) -> Self {
        Self {
            name,
            voice,
            preset: Preset {
                true_spacing: instrument.neck.fan,
                instrument,
                frets,
                left_handed: false,
                reference_hz: 440.,
            },
        }
    }
}

static FACTORY: std::sync::LazyLock<[Vec<Factory>; 2]> =
    std::sync::LazyLock::new(|| [pickup::factory::guitars(), pickup::factory::basses()]);

type Entries = BTreeMap<String, Result<Preset, String>>;

struct Selection {
    name: String,
    preset: Preset,
    factory: bool,
}

#[derive(Default)]
pub(super) struct Library {
    session: session::Session,
    entries: Option<[Entries; 2]>,
    selected: Option<Selection>,
    previous: BTreeMap<Layout, (Option<Selection>, i32, bool)>,
    editing: Option<String>,
    deleting: bool,
    focus_name: bool,
    writer: settings::Writer<(Layout, String, Option<Preset>)>,
}

impl Library {
    pub fn switch_layout(&mut self, old: Layout, new: Layout, board: &mut Board) {
        self.previous
            .insert(old, (self.selected.take(), board.frets, board.physical));
        self.clear_selection();
        if let Some((selected, frets, physical)) = self.previous.remove(&new) {
            self.selected = selected;
            board.frets = frets;
            board.physical = physical;
        }
    }

    fn clear_selection(&mut self) {
        self.selected = None;
        self.editing = None;
        self.deleting = false;
    }

    fn menu(&self, ui: &mut Ui, bass: bool, title: &str) -> Option<Selection> {
        ui.spacing_mut().interact_size.y = 26.;
        ui.spacing_mut().button_padding.y = 3.;
        ui.spacing_mut().item_spacing.y = 3.;
        let selected = |name: &str, factory: bool| {
            self.selected
                .as_ref()
                .is_some_and(|s| s.name == name && s.factory == factory)
        };
        if let Some(entries) = self
            .entries
            .as_ref()
            .map(|e| &e[bass as usize])
            .filter(|e| !e.is_empty())
        {
            ui.weak(title);
            for (name, entry) in entries {
                match entry {
                    Ok(p) => {
                        let label =
                            format!("{name}    ·    {} strings", p.instrument.neck.layout.count);
                        if ui.selectable_label(selected(name, false), label).clicked() {
                            return Some(Selection {
                                name: name.clone(),
                                preset: p.clone(),
                                factory: false,
                            });
                        }
                    }
                    Err(e) => {
                        ui.weak(format!("{name}  ·  Invalid setup"))
                            .on_hover_text(e);
                    }
                }
            }
            ui.separator();
        }
        ui.weak(if bass {
            "Factory basses"
        } else {
            "Factory guitars"
        });
        for f in &FACTORY[bass as usize] {
            if ui
                .selectable_label(selected(f.name, true), f.row(ui))
                .clicked()
            {
                return Some(Selection {
                    name: f.name.into(),
                    preset: f.preset.clone(),
                    factory: true,
                });
            }
        }
        None
    }

    fn write(&mut self, ui: &Ui, layout: Layout, name: String, preset: Option<Preset>) {
        self.writer.start(ui.ctx(), move || {
            let value = preset
                .as_ref()
                .map(toml::Value::try_from)
                .transpose()
                .map_err(|e| e.to_string())?;
            AppConfig::save_instrument(&name, layout.bass, value).map_err(|e| e.to_string())?;
            Ok((layout, name, preset))
        });
    }
}

impl Fretboard {
    pub(in crate::tools::live_audio) fn configure(
        &mut self,
        config: &little_clip_core::config::WorkbenchConfig,
        music: &mut music::Music,
    ) {
        if self.library.entries.is_some() {
            return;
        }
        self.library.entries = Some({
            let mut entries = [Entries::new(), Entries::new()];
            for (name, value) in &config.guitars {
                let p = Preset::decode(value);
                let bass = p.as_ref().is_ok_and(|v| v.instrument.neck.layout.bass);
                entries[bass as usize].insert(name.clone(), p);
            }
            for (name, value) in &config.basses {
                let p = Preset::decode(value).and_then(|preset| {
                    if preset.instrument.neck.layout.bass {
                        Ok(preset)
                    } else {
                        Err("Expected a bass setup".into())
                    }
                });
                entries[1].insert(name.clone(), p);
            }
            entries
        });
        self.restore(config.fretboard.as_ref(), music);
    }

    pub(in crate::tools::live_audio) fn poll_settings(&mut self, ctx: &egui::Context) -> bool {
        let current = self.layout();
        let lib = &mut self.library;
        if let Some((layout, name, preset)) = lib.writer.poll(ctx) {
            if current == layout {
                lib.clear_selection();
                lib.selected = preset.as_ref().map(|p| Selection {
                    name: name.clone(),
                    preset: p.clone(),
                    factory: false,
                });
            }
            for (key, (selected, _, _)) in &mut lib.previous {
                if key.bass == layout.bass
                    && selected
                        .as_ref()
                        .is_some_and(|s| !s.factory && s.name == name)
                {
                    *selected = None;
                }
            }
            let entries = &mut lib.entries.get_or_insert_default()[layout.bass as usize];
            if let Some(p) = preset {
                entries.insert(name, Ok(p));
            } else {
                entries.remove(&name);
            }
        }
        lib.session.poll(ctx) || lib.writer.busy()
    }

    fn snapshot(&self, music: &music::Music) -> Preset {
        self.banks[&self.layout()].snapshot(&self.board, music)
    }

    fn recall(&mut self, music: &mut music::Music, name: String, preset: Preset, factory: bool) {
        let layout = preset.instrument.neck.layout;
        let Some(index) = Self::choices(layout.bass)
            .iter()
            .position(|n| *n == layout.count)
        else {
            return;
        };
        let old = self.layout();
        if old != layout {
            self.library.switch_layout(old, layout, &mut self.board);
        }
        self.bass = layout.bass;
        self.variant[layout.bass as usize] = index;
        let bank = self
            .banks
            .entry(layout)
            .or_insert_with(|| Bank::new(layout));
        bank.undo.add_undo(&bank.snapshot(&self.board, music));
        bank.apply(&preset, &mut self.board, music);
        self.board
            .select(Position { wire: 0, fret: 0 }, false, layout);
        self.library.clear_selection();
        self.library.selected = Some(Selection {
            name,
            preset,
            factory,
        });
        self.library.writer.error = None;
    }

    pub(super) fn saved_controls(&mut self, ui: &mut Ui, music: &mut music::Music) {
        let lib = &self.library;
        let title = if self.bass {
            "Saved basses"
        } else {
            "Saved guitars"
        };
        let label = match &lib.selected {
            None => title.to_owned(),
            Some(s) if s.preset == self.snapshot(music) => s.name.clone(),
            Some(s) => format!("{} *", s.name),
        };
        let mut restore = None;
        ui.add_enabled_ui(!lib.writer.busy(), |ui| {
            egui::ComboBox::from_id_salt(("saved-instruments", self.bass))
                .width(163.)
                .height(470.)
                .truncate()
                .selected_text(label)
                .show_ui(ui, |ui| {
                    restore = lib.menu(ui, self.bass, title);
                })
                .response
                .on_hover_text("Recall an instrument. An asterisk marks unsaved changes.");
        });
        if let Some(mut s) = restore {
            if s.factory {
                s.preset.left_handed = self.board.lefty;
                s.preset.reference_hz = music.reference_hz;
                s.preset.true_spacing |= self.board.physical;
            }
            self.recall(music, s.name, s.preset, s.factory);
        }
        let lib = &mut self.library;
        if ui
            .add_enabled(!lib.writer.busy(), egui::Button::new("Save as…"))
            .on_hover_text("Save, update or remove a named instrument in config.toml")
            .clicked()
        {
            lib.editing = Some(
                lib.selected
                    .as_ref()
                    .filter(|s| !s.factory)
                    .map(|s| s.name.clone())
                    .unwrap_or_default(),
            );
            lib.deleting = false;
            lib.focus_name = true;
            ui.ctx().request_repaint();
        }
    }

    pub(super) fn edit_name(&mut self, ui: &mut Ui, music: &music::Music) {
        let lib = &mut self.library;
        if let Some(error) = &lib.session.writer.error {
            ui.colored_label(
                ui.visuals().error_fg_color,
                format!("Fretboard settings · {error}"),
            );
        }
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
                .is_some_and(|entries| entries[self.bass as usize].contains_key(name));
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
            self.library.write(ui, self.layout(), name, preset);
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
    fn factory_presets_cover_all_layouts_and_sound_on_every_string() {
        for bass in [false, true] {
            let mut counts = std::collections::BTreeSet::new();
            let mut names = std::collections::BTreeSet::new();
            for f in &FACTORY[bass as usize] {
                assert!(names.insert(f.name));
                let p = &f.preset;
                let n = &p.instrument.neck;
                assert_eq!(n.layout.bass, bass);
                counts.insert(n.layout.count);
                assert!(p.valid(), "{}", f.name);
                let value = toml::Value::try_from(p).unwrap();
                assert!(Preset::decode(&value).unwrap() == *p);
                for wire in 0..n.layout.count {
                    for fret in [0, 12, p.frets] {
                        let string = StringModel::new(n, Position { wire, fret }, 440.);
                        let mut peak = 0f32;
                        for mode in p.instrument.pickups.partials(string) {
                            assert!(mode.level.is_finite() && mode.hz.is_finite());
                            peak = peak.max(mode.level.abs());
                        }
                        assert!(peak > 1e-6, "{} wire {wire} fret {fret}", f.name);
                    }
                }
            }
            assert_eq!(
                counts.into_iter().collect::<Vec<_>>(),
                Fretboard::choices(bass)
            );
        }
    }

    #[test]
    fn saved_instruments_stay_in_their_categories_including_legacy_basses() {
        let mut config = little_clip_core::config::WorkbenchConfig::default();
        let [guitar, bass] = [0, 1].map(|i| toml::Value::try_from(&FACTORY[i][0].preset).unwrap());
        config.guitars.insert("Old bass".into(), bass.clone());
        config.guitars.insert("Stage".into(), guitar);
        config.basses.insert("Stage".into(), bass);
        let mut f = Fretboard::default();
        f.configure(&config, &mut music::Music::default());
        let [guitars, basses] = f.library.entries.unwrap();
        assert_eq!(guitars.len(), 1);
        assert_eq!(basses.len(), 2);
        assert!(
            !guitars["Stage"]
                .as_ref()
                .unwrap()
                .instrument
                .neck
                .layout
                .bass
        );
        for name in ["Stage", "Old bass"] {
            assert!(basses[name].as_ref().unwrap().instrument.neck.layout.bass);
        }
    }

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
        f.recall(
            &mut music,
            "Bass".into(),
            Preset::decode(&value).unwrap(),
            false,
        );
        assert!(f.snapshot(&music) == preset);
        let layout = f.layout();
        let bank = f.banks.get_mut(&layout).unwrap();
        let prior = bank.undo.undo(&preset).unwrap().clone();
        bank.apply(&prior, &mut f.board, &mut music);
        assert!(f.snapshot(&music) == prior);
        assert_ne!(music.reference_hz, 432.);
        let mut bad = preset;
        bad.instrument.neck.wires.clear();
        assert!(Preset::decode(&toml::Value::try_from(&bad).unwrap()).is_err());
    }
}

#[test]
#[ignore = "Writes dry reference WAVs for scripts/compare_fretboard_di.py"]
fn render_fretboard_references() {
    let root = std::path::PathBuf::from(
        std::env::var_os("FRETBOARD_RENDER_DIR")
            .expect("Set FRETBOARD_RENDER_DIR to a new directory"),
    );
    std::fs::create_dir(&root).unwrap();
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    std::thread::scope(|scope| {
        for f in FACTORY.iter().flatten() {
            let dir = root.join(f.name);
            std::fs::create_dir(&dir).unwrap();
            scope.spawn(move || {
                let instrument = &f.preset.instrument;
                let layout = instrument.neck.layout;
                for wire in (0..layout.count).step_by(layout.partners()) {
                    let string = layout.courses() - wire / layout.partners();
                    for fret in 0..=f.preset.frets.min(22) {
                        let audio = preview::reference_note(instrument, Position { wire, fret });
                        let mut wav = hound::WavWriter::create(
                            dir.join(format!("{string}-{fret}.wav")),
                            spec,
                        )
                        .unwrap();
                        for sample in audio {
                            wav.write_sample(sample).unwrap();
                        }
                        wav.finalize().unwrap();
                    }
                }
            });
        }
    });
}
