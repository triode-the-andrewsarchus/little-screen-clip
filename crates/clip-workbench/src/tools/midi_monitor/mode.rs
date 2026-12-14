//! Presentation and bend defaults are local to each instrument. The raw log,
//! controller history and decoder always retain their original channel numbers.
use super::Ui;
use crate::tools::{BackgroundJobs, Task, settings::JsonFile};
use little_clip_core::config::get_user_config_path;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Default, Copy, Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Mode {
    #[default]
    Auto,
    Mpe,
    Channels,
}
impl Mode {
    pub fn merged(self, zones: [u8; 2]) -> bool {
        match self {
            Self::Auto => zones != [0, 0],
            Self::Mpe => true,
            Self::Channels => false,
        }
    }
}

// A MIDI port ID can be reused by another device. Store manual choices only,
// keyed by both the reported name and the port ID.
type Choices = BTreeMap<String, BTreeMap<String, Mode>>;
type Document = Result<(JsonFile, Choices), String>;

#[derive(Default)]
pub(in crate::tools) struct Modes {
    live: Choices,
    demo: Option<Choices>,
    file: Option<JsonFile>,
    job: Option<Task<Document>>,
    dirty: bool,
    pub(super) error: Option<String>,
}
impl Modes {
    pub(super) fn connect(&mut self) {
        self.demo = None;
        if self.file.is_none() && self.job.is_none() && self.error.is_none() {
            self.job = Some(Task::start_unbounded(BackgroundJobs::global(), |_| {
                let path = get_user_config_path()
                    .ok_or("No user configuration directory")?
                    .with_file_name("midi-modes.json");
                JsonFile::read(&path)
            }));
        }
    }

    pub(super) fn example(&mut self) {
        self.demo = Some(Choices::new());
    }

    /// Keep the owner alive across tab switches and until the last write exits.
    /// A later edit made during a save uses the revision returned by that save.
    pub fn poll(&mut self, ctx: &egui::Context) -> bool {
        if let Some(result) = self.job.as_ref().and_then(Task::poll) {
            self.job = None;
            match result.map_err(|e| e.to_string()).and_then(|r| r) {
                Ok((file, choices)) => {
                    if self.file.is_none() {
                        self.live = choices;
                    }
                    self.file = Some(file);
                }
                Err(error) => {
                    self.error = Some(error);
                    self.file = None;
                    self.dirty = false;
                }
            }
        }
        if self.dirty
            && self.job.is_none()
            && let Some(mut file) = self.file.clone()
        {
            let choices = self.live.clone();
            self.dirty = false;
            self.job = Some(Task::start_unbounded(BackgroundJobs::global(), move |_| {
                file.write(&choices)?;
                Ok((file, choices))
            }));
        }
        if self.job.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
        }
        self.job.is_some() && self.file.is_some()
    }

    pub(super) fn get(&self, id: &str, name: &str) -> Mode {
        self.demo
            .as_ref()
            .unwrap_or(&self.live)
            .get(name)
            .and_then(|ports| ports.get(id))
            .copied()
            .unwrap_or_default()
    }

    fn set(&mut self, id: &str, name: &str, mode: Mode) {
        if self.demo.is_none() && self.file.is_some() {
            self.dirty = true;
        }
        let choices = self.demo.as_mut().unwrap_or(&mut self.live);
        if mode == Mode::Auto {
            if let Some(ports) = choices.get_mut(name) {
                ports.remove(id);
                if ports.is_empty() {
                    choices.remove(name);
                }
            }
        } else {
            choices
                .entry(name.into())
                .or_default()
                .insert(id.into(), mode);
        }
    }
    pub fn select(&mut self, ui: &mut Ui, id: &str, name: &str, zones: [u8; 2]) -> bool {
        let mut mode = self.get(id, name);
        let previous = mode;
        let label = match mode {
            Mode::Auto if mode.merged(zones) => "Auto · MPE",
            Mode::Auto => "Auto · Ch",
            Mode::Mpe => "MPE",
            Mode::Channels => "Channels",
        };
        let options = [
            (
                Mode::Auto,
                "Auto · detect zones",
                "Combine voices when the input announces an MPE zone via RPN 6.",
            ),
            (
                Mode::Mpe,
                "MPE · group channels",
                "Overlay expression by voice. Unconfigured voices use ±48 semitones.",
            ),
            (
                Mode::Channels,
                "Channels · separate",
                "Keep voices separate. Unconfigured bends use ±2 semitones.",
            ),
        ];
        let loading = self.demo.is_none() && self.job.is_some() && self.file.is_none();
        ui.add_enabled_ui(!loading, |ui| {
            egui::ComboBox::from_id_salt(("expression", id))
                .width(116.)
                .selected_text(label)
                .show_ui(ui, |ui| {
                    for (value, text, hint) in options {
                        ui.selectable_value(&mut mode, value, text)
                            .on_hover_text(hint);
                    }
                })
                .response
                .on_hover_text(format!(
                    "MPE for {name}\nLower zone · {} members    Upper zone · {} members",
                    zones[0], zones[1]
                ));
        });
        if mode != previous {
            self.set(id, name, mode);
            // A stopped session has no periodic repaint to start the save.
            ui.ctx().request_repaint();
        }
        mode.merged(zones)
    }
}

#[test]
fn instrument_controls_are_independent_even_with_identical_names() {
    use egui_kittest::{Harness, kittest::Queryable};
    let mut h = Harness::builder()
        .with_context_setup(clip_ui::ui_ext::configure_workbench_style)
        .with_size([560., 350.])
        .build_ui_state(
            |ui, modes: &mut Modes| {
                modes.select(ui, "port-1", "Keyboard", [10, 0]);
                modes.select(ui, "port-2", "Keyboard", [0, 0]);
            },
            Modes::default(),
        );
    h.get_by_value("Auto · Ch").click();
    h.run();
    h.get_by_label("MPE · group channels").click();
    h.run();
    assert_eq!(h.state().get("port-2", "Keyboard"), Mode::Mpe);
    assert_eq!(h.state().get("port-2", "Reassigned"), Mode::Auto);
    h.get_by_value("Auto · MPE").click();
    h.run();
    h.get_by_label("Channels · separate").click();
    h.run();
    assert_eq!(h.state().get("port-1", "Keyboard"), Mode::Channels);
    assert_eq!(h.state().get("port-2", "Keyboard"), Mode::Mpe);
    h.get_by_value("Channels").click();
    h.run();
    h.get_by_label("Auto · detect zones").click();
    h.run();
    assert_eq!(h.state().get("port-1", "Keyboard"), Mode::Auto);
    h.get_by_value("Auto · MPE");
}

#[test]
fn edits_during_save_use_the_new_revision_and_the_offline_example_is_ephemeral() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("subdir/midi-modes.json");
    let ctx = egui::Context::default();
    let (file, initial) = JsonFile::read(&path).unwrap();
    let mut modes = Modes {
        file: Some(file),
        live: initial,
        ..Default::default()
    };
    let settle = |modes: &mut Modes| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while modes.poll(&ctx) {
            assert!(
                std::time::Instant::now() < deadline,
                "MIDI preferences did not finish"
            );
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
    };
    modes.set("10:1", "Keys", Mode::Mpe);
    assert!(modes.poll(&ctx));
    modes.set("11:1", "Keys", Mode::Channels);
    modes.example();
    modes.set("example 0", "Expressive keys", Mode::Mpe);
    settle(&mut modes);
    assert!(modes.error.is_none(), "{:?}", modes.error);
    let (file, live) = JsonFile::read(&path).unwrap();
    let mut reopened = Modes {
        file: Some(file),
        live,
        ..Default::default()
    };
    assert_eq!(reopened.get("10:1", "Keys"), Mode::Mpe);
    assert_eq!(reopened.get("11:1", "Keys"), Mode::Channels);
    assert_eq!(reopened.get("11:1", "Pads"), Mode::Auto);
    assert_eq!(reopened.get("example 0", "Expressive keys"), Mode::Auto);
    reopened.set("10:1", "Keys", Mode::Auto);
    settle(&mut reopened);
    let (_, map) = JsonFile::read::<Choices>(&path).unwrap();
    assert_eq!(map.len(), 1);
    assert_eq!(map["Keys"].len(), 1);
    assert_eq!(map["Keys"]["11:1"], Mode::Channels);
    // An older writer must not overwrite the more recent change.
    modes.connect();
    modes.set("10:1", "Keys", Mode::Channels);
    settle(&mut modes);
    assert!(modes.error.is_some());
    assert_eq!(JsonFile::read::<Choices>(&path).unwrap().1, map);
}
