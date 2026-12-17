use super::*;
use crate::tools::{
    Task,
    settings::{JsonFile, STORAGE, Writer},
};
use little_clip_core::config::get_user_config_path;

type Shelf = BTreeMap<String, Kit>;
type Document = (JsonFile, Shelf);
#[derive(Clone, PartialEq)]
pub(super) struct Snapshot {
    pub name: String,
    pub kit: Kit,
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
    pub name: String,
    pub selected: String,
    pub editing: bool,
    error: Option<String>,
}
impl Library {
    pub fn snapshot(&self, kit: Kit) -> Snapshot {
        Snapshot {
            name: self.selected.clone(),
            kit,
        }
    }
    pub fn restore(&mut self, state: Snapshot, kit: &mut Kit) {
        self.selected = state.name;
        *kit = state.kit;
        self.editing = false;
    }
    fn original(&self, name: &str) -> Option<Kit> {
        if let Some(i) = KITS.iter().position(|&s| s == name) {
            return Some(Kit::preset(i));
        }
        self.doc.as_ref()?.1.get(name).copied()
    }
    pub fn title(&self, name: &str, kit: &Kit) -> String {
        if self.original(name).as_ref() == Some(kit) {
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
                Ok((file, shelf))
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
                        self.editing = false;
                    }
                }
                if let Some((_, shelf)) = &self.doc
                    && !shelf.is_empty()
                {
                    ui.separator();
                    for (name, k) in shelf {
                        if ui.selectable_label(self.selected == *name, name).clicked() {
                            self.selected = name.clone();
                            self.editing = false;
                            *kit = *k;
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
            let Some((file, shelf)) = &self.doc else {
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
                let mut file = file.clone();
                let mut data = shelf.clone();
                let previous = self.snapshot(kit);
                data.insert(name.clone(), kit);
                self.write.start(ui.ctx(), move || {
                    file.write(&data)?;
                    Ok(Saved {
                        doc: (file, data),
                        side,
                        previous,
                        name,
                    })
                });
                self.editing = false;
            }
            if ui.button("Cancel").clicked() {
                self.editing = false;
            }
        });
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
                let _ = ctx.run_ui(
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
                            drums.perform(ui);
                        }
                    },
                );
                assert_eq!(drums.library.title(name, &drums.kit), *name);
            }
        }
    }
}
