use super::*;
use crate::tools::{
    Task,
    settings::{JsonFile, STORAGE, Writer},
};
use little_clip_core::config::get_user_config_path;

use serde::{Deserialize, Serialize};
use std::sync::Arc;

type Designs = BTreeMap<usize, metalwork::Design>;

// Keep the legacy Kit fields at the top level. Recipes are small and
// portable. No meshes, cached eigenvectors or audio state enter the file.
#[derive(Clone, Serialize, Deserialize)]
#[serde(try_from = "serde_json::Value")]
struct StoredKit {
    #[serde(flatten)]
    kit: Kit,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    cymbals: Designs,
}

// Deserialize through serde_json so float tokens keep their numeric
// representation. Serde's generic flatten buffer can turn these into
// maps when another workspace dependency enables arbitrary precision.
impl TryFrom<serde_json::Value> for StoredKit {
    type Error = serde_json::Error;

    fn try_from(mut value: serde_json::Value) -> Result<Self, Self::Error> {
        let cymbals = value
            .as_object_mut()
            .and_then(|v| v.remove("cymbals"))
            .map(serde_json::from_value)
            .transpose()?
            .unwrap_or_default();
        Ok(Self {
            kit: serde_json::from_value(value)?,
            cymbals,
        })
    }
}

impl StoredKit {
    fn valid(&self) -> bool {
        self.kit.valid()
            && self
                .cymbals
                .iter()
                .all(|(&slot, d)| slot < N && d.valid(self.kit.role(slot)))
    }
}

type Shelf = BTreeMap<String, StoredKit>;
type Document = (JsonFile, Arc<Shelf>);
#[derive(Clone, PartialEq)]
pub(super) struct Snapshot {
    pub name: String,
    pub kit: Kit,
    pub designs: Arc<Designs>,
}

struct Saved {
    doc: Document,
    side: bool,
    previous: Snapshot,
    name: String,
}
#[derive(Default)]
pub struct Library {
    read: Option<Task<Result<Document, String>>>,
    doc: Option<Document>,
    write: Writer<Saved>,
    pub designs: Arc<Designs>,
    pub name: String,
    pub selected: String,
    pub editing: bool,
    error: Option<String>,
}
impl Library {
    pub fn snapshot(&self, kit: Kit) -> Snapshot {
        Snapshot {
            name: self.selected.clone(),
            designs: self.designs.clone(),
            kit,
        }
    }
    pub fn restore(&mut self, state: Snapshot, kit: &mut Kit) {
        self.selected = state.name;
        self.designs = state.designs;
        *kit = state.kit;
        self.editing = false;
    }
    pub fn title(&self, name: &str, kit: &Kit) -> String {
        self.title_with(name, kit, &self.designs)
    }
    pub fn title_with(&self, name: &str, kit: &Kit, designs: &Designs) -> String {
        let pristine = if let Some(i) = KITS.iter().position(|&s| s == name) {
            designs.is_empty() && *kit == Kit::preset(i)
        } else {
            self.doc
                .as_ref()
                .and_then(|doc| doc.1.get(name))
                .is_some_and(|s| s.kit == *kit && s.cymbals == *designs)
        };
        if pristine {
            name.to_owned()
        } else {
            format!("• {name}  (edited)")
        }
    }
    pub fn poll(
        &mut self,
        ctx: &egui::Context,
        side: bool,
        kit: &Kit,
        other: &mut Option<Snapshot>,
    ) -> bool {
        if let Some(result) = self.read.as_ref().and_then(Task::poll) {
            self.read = None;
            match result.map_err(|e| e.to_string()).and_then(|v| v) {
                Ok(doc) => self.doc = Some(doc),
                Err(e) => self.error = Some(e),
            }
        }
        if let Some(saved) = self.write.poll(ctx) {
            // A background completion owns the shelf update. It can rename
            // only the exact comparison side that initiated the save.
            self.doc = Some(saved.doc);
            if side == saved.side {
                if self.snapshot(*kit) == saved.previous {
                    self.selected = saved.name;
                }
            } else if let Some(previous) = other
                && *previous == saved.previous
            {
                previous.name = saved.name;
            }
        }
        if self.read.is_some() {
            ctx.request_repaint_after(Duration::from_millis(40));
        }
        self.write.busy()
    }
    pub fn controls(&mut self, ui: &mut Ui, kit: &mut Kit) {
        self.load();
        if self.selected.is_empty() {
            self.selected = KITS[0].into();
        }
        self.choose(ui, kit);
        if ui
            .add_enabled(
                !self.write.busy(),
                egui::Button::new(if self.write.busy() {
                    "Saving…"
                } else {
                    "Save kit…"
                })
                .selected(self.editing),
            )
            .clicked()
        {
            self.editing = !self.editing;
            self.name = if KITS.contains(&self.selected.as_str()) {
                String::new()
            } else {
                self.selected.clone()
            };
        }
        if let Some(e) = self.error.as_ref().or(self.write.error.as_ref()) {
            ui.colored_label(ui.visuals().error_fg_color, e);
        }
    }
    fn load(&mut self) {
        if self.read.is_none() && self.doc.is_none() && self.error.is_none() {
            self.read = Some(Task::start_unbounded(&STORAGE, |_| {
                let path = get_user_config_path()
                    .ok_or("No configuration directory")?
                    .with_file_name("drum-kits.json");
                let (file, shelf) = JsonFile::read::<Shelf>(&path)?;
                if shelf.values().any(|k| !k.valid()) {
                    return Err("Invalid drum kit settings".into());
                }
                Ok((file, Arc::new(shelf)))
            }));
        }
    }
    fn choose(&mut self, ui: &mut Ui, kit: &mut Kit) {
        egui::ComboBox::from_id_salt("drum shelf")
            .width(255.)
            .height(525.)
            .truncate()
            .selected_text(self.title(&self.selected, kit))
            .show_ui(ui, |ui| {
                for (i, name) in KITS.iter().enumerate() {
                    let detail = match i {
                        5 => " · 1 up, 1 down",
                        6 => " · Kick, snare, hats",
                        7 => " · 2 floors",
                        8 => " · 2 kicks, 5 toms",
                        9 => " · Open toms",
                        _ => "",
                    };
                    if ui
                        .selectable_label(self.selected == *name, format!("{name}{detail}"))
                        .clicked()
                    {
                        self.selected = name.to_string();
                        *kit = Kit::preset(i);
                        self.designs = Arc::default();
                        self.editing = false;
                    }
                }
                if let Some((_, shelf)) = &self.doc
                    && !shelf.is_empty()
                {
                    ui.separator();
                    for (name, k) in shelf.iter() {
                        if ui.selectable_label(self.selected == *name, name).clicked() {
                            self.selected = name.clone();
                            self.editing = false;
                            *kit = k.kit;
                            self.designs = Arc::new(k.cymbals.clone());
                        }
                    }
                }
            });
    }
    pub fn save(&mut self, ui: &mut Ui, kit: Kit, side: bool) {
        if !self.editing {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.add(
                TextEdit::singleline(&mut self.name)
                    .hint_text("Name this setup")
                    .char_limit(50),
            );
            let name = self.name.trim().to_owned();
            let Some((_, shelf)) = &self.doc else {
                return;
            };
            let replace = shelf.contains_key(&name);
            let ok = !name.is_empty() && !KITS.contains(&name.as_str()) && !self.write.busy();
            if ui
                .add_enabled(
                    ok,
                    egui::Button::new(if replace {
                        "Update kit"
                    } else {
                        "Save new kit"
                    }),
                )
                .clicked()
            {
                self.store(ui.ctx(), kit, side, name.clone(), false);
            }
            if ok && replace && self.selected == name {
                ui.menu_button("Delete…", |ui| {
                    ui.label(format!("Remove “{name}” from saved kits?"));
                    ui.weak("The working copy stays open.");
                    if ui.button("Remove saved kit").clicked() {
                        self.store(ui.ctx(), kit, side, name, true);
                        ui.close();
                    }
                });
            }
            if ui.button("Cancel").clicked() {
                self.editing = false;
            }
        });
    }
    fn store(&mut self, ctx: &egui::Context, kit: Kit, side: bool, name: String, delete: bool) {
        let Some((mut file, mut data)) = self.doc.clone() else {
            return;
        };
        let previous = self.snapshot(kit);
        if delete && (name != previous.name || !data.contains_key(&name)) {
            return;
        }
        self.write.start(ctx, move || {
            if delete {
                Arc::make_mut(&mut data).remove(&name);
            } else {
                let value = StoredKit {
                    kit,
                    cymbals: (*previous.designs).clone(),
                };
                Arc::make_mut(&mut data).insert(name.clone(), value);
            }
            file.write(&*data)?;
            // On deletion the working copy keeps its own name and becomes
            // an edited, unsaved kit. Never substitute a factory preset.
            Ok(Saved {
                doc: (file, data),
                side,
                previous,
                name,
            })
        });
        self.editing = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_and_undo_belong_to_each_side_and_copy_preserves_the_destination() {
        let mut d = Drums::default();
        d.library.selected = KITS[0].into();
        let original = d.library.snapshot(d.kit);
        d.undo[0].add_undo(&original);
        d.kit.pieces[SNARE].damping = 0.91;
        assert!(d.library.title(KITS[0], &d.kit).contains("edited"));
        let adjusted = d.library.snapshot(d.kit);
        d.swap_setup();
        d.library.selected = KITS[1].into();
        d.kit = Kit::preset(1);
        let contrast = d.library.snapshot(d.kit);
        d.swap_setup();
        assert!(d.library.snapshot(d.kit) == adjusted);
        d.copy_setup();
        d.swap_setup();
        assert!(d.undo[1].undo(&adjusted) == Some(&contrast));
        assert!(d.undo[0].undo(&adjusted) == Some(&original));
        assert!(d.undo[1].redo(&contrast) == Some(&adjusted));
    }

    #[test]
    fn custom_blanks_round_trip_separately_from_stock_kits_and_comparison_sides() {
        let kit = Kit::default();
        let stock = serde_json::to_string(&kit).unwrap();
        let mut stored: StoredKit = serde_json::from_str(&stock).unwrap();
        assert!(stored.valid() && stored.cymbals.is_empty() && stored.kit == kit);
        let mut top = metalwork::Design::from_piece(kit.pieces[HAT]);
        top.top = metalwork::Template::Vintage.face();
        top.bottom = Some(metalwork::Template::Wave.face());
        stored.cymbals.insert(HAT, top.clone());
        let json = serde_json::to_string(&stored).unwrap();
        let mut edited: StoredKit = serde_json::from_str(&json).unwrap();
        assert!(edited.valid() && edited.cymbals == stored.cymbals);
        let mut d = Drums::default();
        d.library.selected = KITS[0].into();
        d.library.designs = Arc::new(stored.cymbals);
        assert!(d.library.title(KITS[0], &kit).contains("edited"));
        d.swap_setup();
        Arc::make_mut(&mut d.library.designs).clear();
        d.swap_setup();
        assert_eq!(d.library.designs[&HAT], top);
        assert!(d.other.as_ref().unwrap().designs.is_empty());
        edited.cymbals.insert(SNARE, top);
        assert!(!edited.valid());
    }

    #[test]
    fn deletion_only_removes_the_loaded_kit_and_keeps_its_working_copy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("kits.json");
        let (mut file, mut shelf) = JsonFile::read::<Shelf>(&path).unwrap();
        let kit = Kit::default();
        for name in ["A", "B"] {
            shelf.insert(
                name.into(),
                StoredKit {
                    kit,
                    cymbals: Designs::new(),
                },
            );
        }
        file.write(&shelf).unwrap();
        let mut bank = Library {
            selected: "A".into(),
            doc: Some((file, Arc::new(shelf))),
            ..Default::default()
        };
        let ctx = egui::Context::default();
        bank.store(&ctx, kit, false, "B".into(), true);
        assert!(!bank.write.busy());
        bank.store(&ctx, kit, false, "A".into(), true);
        assert_eq!(bank.selected, "A");
        let start = std::time::Instant::now();
        while bank.poll(&ctx, false, &kit, &mut None) {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::yield_now();
        }
        assert_eq!(bank.selected, "A");
        assert!(bank.title("A", &kit).contains("edited"));
        let (_, shelf) = JsonFile::read::<Shelf>(&path).unwrap();
        assert!(!shelf.contains_key("A") && shelf.contains_key("B"));
    }

    #[test]
    fn a_failed_save_keeps_the_previous_name_and_the_edit() {
        let mut bank = Library {
            selected: KITS[0].into(),
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let mut edit = Kit::default();
        edit.pieces[SNARE].damping = 0.97;
        bank.write.start(&ctx, || Err("Failed".into()));
        let start = std::time::Instant::now();
        while bank.poll(&ctx, false, &edit, &mut None) {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::yield_now();
        }
        assert_eq!(bank.selected, KITS[0]);
        assert!(bank.title(&bank.selected, &edit).contains("edited"));
        assert_eq!(bank.write.error.as_deref(), Some("Failed"));
    }
}

#[test]
fn opening_any_factory_preset_keeps_it_pristine_in_all_views() {
    let ctx = egui::Context::default();
    let setup = Setup::default();
    let mut drums = Drums::default();
    for (i, name) in KITS.iter().enumerate() {
        drums.kit = Kit::preset(i);
        drums.library.selected = name.to_string();
        for id in 0..N {
            drums.select(id);
            for view in 0..4 {
                if view == 1 && metal(id) {
                    continue;
                }
                drums.page = view;
                let mut out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            vec2(1920., 1080.),
                        )),
                        ..Default::default()
                    },
                    |ui| {
                        if view == 3 {
                            drums.mixer(ui, 1000.);
                        } else {
                            drums.inspector(ui, &setup, 440.);
                            drums.perform_and_drawer_bar(ui);
                        }
                    },
                );
                out.textures_delta.clear();
                assert_eq!(drums.library.title(name, &drums.kit), *name);
            }
        }
    }
}
