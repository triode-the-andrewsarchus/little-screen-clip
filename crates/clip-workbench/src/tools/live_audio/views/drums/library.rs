use super::*;
use crate::tools::{
    Task,
    settings::{JsonFile, STORAGE, Writer},
};
use little_clip_core::config::get_user_config_path;

type Shelf = BTreeMap<String, Kit>;
type Document = (JsonFile, Shelf);
#[derive(Default)]
pub struct Library {
    read: Option<Task<Result<Document, String>>>,
    doc: Option<Document>,
    write: Writer<Document>,
    pub name: String,
    pub selected: String,
    pub editing: bool,
    error: Option<String>,
}
impl Library {
    pub fn poll(&mut self, ctx: &egui::Context) -> bool {
        if let Some(result) = self.read.as_ref().and_then(Task::poll) {
            self.read = None;
            match result.map_err(|e| e.to_string()).and_then(|v| v) {
                Ok(doc) => self.doc = Some(doc),
                Err(e) => self.error = Some(e),
            }
        }
        if let Some(doc) = self.write.poll(ctx) {
            self.doc = Some(doc);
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
        ui.toggle_value(
            &mut self.editing,
            if self.write.busy() {
                "Saving…"
            } else {
                "Save kit…"
            },
        );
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
            .width(172.)
            .selected_text(&self.selected)
            .show_ui(ui, |ui| {
                for (i, name) in KITS.iter().enumerate() {
                    if ui.selectable_label(self.selected == *name, *name).clicked() {
                        self.selected = name.to_string();
                        *kit = Kit::preset(i);
                        self.name.clear();
                    }
                }
                if let Some((_, shelf)) = &self.doc
                    && !shelf.is_empty()
                {
                    ui.separator();
                    for (name, k) in shelf {
                        if ui.selectable_label(self.selected == *name, name).clicked() {
                            self.selected = name.clone();
                            self.name = name.clone();
                            *kit = *k;
                        }
                    }
                }
            });
    }
    pub fn save(&mut self, ui: &mut Ui, kit: Kit) {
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
                self.selected = name.clone();
                data.insert(name, kit);
                self.write.start(ui.ctx(), move || {
                    file.write(&data)?;
                    Ok((file, data))
                });
                self.editing = false;
            }
            if ui.button("Cancel").clicked() {
                self.editing = false;
            }
        });
    }
}
