//! One background import, with an explicit decision before replacing edits.
//! Only saving the complete custom document records a clean history revision.
use super::*;
use boards::BoardDef;

pub(super) enum Change {
    Board(Option<BoardId>),
    Import(Box<ImportOutcome>),
    Close,
}

pub(super) struct Loading {
    revision: u64,
    job: Task<Result<Option<ImportOutcome>, String>>,
}

pub(super) struct Exported {
    path: PathBuf,
    revision: Option<u64>,
}

fn read_config(
    path: Option<PathBuf>,
    board: &BoardDef,
    cancel: &AtomicBool,
) -> Result<Option<ImportOutcome>, String> {
    let path = match path {
        Some(path) => path,
        None => {
            let Some(path) = choose_file(
                &[
                    "--title=Load keyboard configuration",
                    "--file-filter=Keyboard configs | *.json *.vil *.keymap *.c *.h *.dtsi *.overlay",
                    "--file-filter=All files | *",
                ],
                cancel,
            )?
            else {
                return Ok(None);
            };
            path
        }
    };
    let bytes = read_file_snapshot(&path, formats::MAX_CONFIG_BYTES)?;
    if cancel.load(std::sync::atomic::Ordering::Relaxed) {
        return Ok(None);
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| "Configuration file is not valid UTF-8.")?;
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("config.json");
    import_auto(name, text, board).map(Some)
}

fn write_export(mut path: PathBuf, suffix: &str, content: &str) -> Result<PathBuf, String> {
    if !path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(suffix))
    {
        path.as_mut_os_string().push(format!(".{suffix}"));
    }
    let dir = create_content_directory(path.parent().ok_or("Missing folder")?)
        .map_err(|e| e.to_string())?;
    write_new_file_in(&path, &dir, |out| {
        out.write_all(content.as_bytes()).map_err(|e| e.to_string())
    })
    .map_err(|error| {
        format!(
            "Could not export to {}. Choose a new filename. {error}",
            path.display()
        )
    })?;
    Ok(path)
}

impl Tester {
    pub(super) fn dirty(&self) -> bool {
        self.history.state_revision() != self.saved_revision
    }

    pub(in crate::tools::hardware) fn handle_drop(
        &mut self,
        ctx: &Context,
        path: Option<PathBuf>,
        hovered: bool,
    ) {
        self.hovered_drop = hovered;
        if path.is_some() {
            self.load(ctx, path);
        }
    }

    pub(super) fn load(&mut self, ctx: &Context, path: Option<PathBuf>) {
        if self.io_job.is_some() || self.pending.is_some() {
            return;
        }
        self.io_error = None;
        self.io_notice = None;
        let board = self.doc.board.clone();
        let ctx = ctx.clone();
        self.io_job = Some(Loading {
            revision: self.history.revision(),
            job: Task::start_unbounded(&STORAGE, move |cancel| {
                let result = read_config(path, &board, cancel);
                ctx.request_repaint();
                result
            }),
        });
    }

    pub(super) fn poll_import(&mut self, ctx: &Context) {
        let Some(load) = &self.io_job else { return };
        let Some(result) = load.job.poll() else {
            ctx.request_repaint_after(Duration::from_millis(25));
            return;
        };
        let revision = load.revision;
        self.io_job = None;
        match result {
            Ok(Ok(Some(import))) => {
                self.request_change(ctx, Change::Import(Box::new(import)), revision)
            }
            Ok(Ok(None)) => {}
            Ok(Err(e)) => self.io_error = Some(e),
            Err(e) => self.io_error = Some(e.to_string()),
        }
    }

    pub(super) fn request_change(&mut self, ctx: &Context, change: Change, revision: u64) {
        if self.pending.is_some() {
            return;
        }
        let replaces = match &change {
            Change::Import(import) => match import.as_ref() {
                ImportOutcome::CustomAssignments(_, board, _, _) => {
                    board.is_some() && *board != self.doc.board.id
                }
                _ => true,
            },
            _ => true,
        };
        if revision != self.history.revision() || (replaces && self.dirty()) {
            self.stop();
            self.pending = Some(change);
            ctx.request_repaint();
        } else {
            self.apply_change(ctx, change);
        }
    }

    pub(in crate::tools::hardware) fn defer_close(&mut self) -> bool {
        if !self.dirty() {
            return false;
        }
        self.stop();
        self.pending = Some(Change::Close);
        true
    }

    pub(in crate::tools::hardware) fn confirm_change(&mut self, ctx: &Context) {
        let Some(change) = &self.pending else { return };
        let (title, action) = match change {
            Change::Close => ("Close with unsaved keyboard edits?", "Discard and close"),
            Change::Board(_) => ("Discard edits and change the keyboard?", "Change board"),
            Change::Import(_) => ("Apply the import over your keyboard edits?", "Apply import"),
        };
        let modal = egui::Modal::new(egui::Id::unique("keyboard_replace")).show(ctx, |ui| {
            ui.heading(title);
            ui.label("To keep your changes, cancel and export a custom tester layout first.");
            ui.horizontal(|ui| (ui.button("Cancel").clicked(), ui.button(action).clicked()))
                .inner
        });
        if modal.inner.1 {
            if let Some(change) = self.pending.take() {
                self.apply_change(ctx, change);
            }
        } else if modal.inner.0 || modal.should_close() {
            self.pending = None;
        }
    }

    pub(super) fn replace_document(&mut self, doc: KeymapDoc, imported: bool) {
        self.stop();
        self.io_job = None;
        self.doc = doc;
        self.imported = imported;
        self.history.clear();
        self.saved_revision = self.history.state_revision();
        self.active_layer = 0;
        self.selected_key = None;
        self.editor = EditorState::default();
        self.drag_from = None;
        self.reset_sim_layers();
        self.hits.clear();
        self.last.clear();
        self.peak = 0;
        self.show_combos = true;
        self.io_notice = None;
        self.io_error = None;
    }

    fn apply_change(&mut self, ctx: &Context, change: Change) {
        match change {
            Change::Board(choice) => {
                let board = choice.unwrap_or_else(|| self.default_board());
                self.replace_document(KeymapDoc::default_for(board.build()), false);
                self.remember_board(ctx, choice);
            }
            Change::Import(import) => self.install_import(ctx, *import),
            Change::Close => {
                self.saved_revision = self.history.state_revision();
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    fn remember_board(&mut self, ctx: &Context, choice: Option<BoardId>) {
        self.edited_prefs = true;
        if self.prefs.manual_board != choice {
            self.prefs.manual_board = choice;
            self.save_prefs(ctx);
        }
    }

    pub(super) fn install_import(&mut self, ctx: &Context, import: ImportOutcome) {
        let message = match import {
            ImportOutcome::Keymap(doc, msg) => {
                let id = doc.board.id;
                self.replace_document(*doc, true);
                self.remember_board(ctx, id);
                msg
            }
            ImportOutcome::BoardOnly(board, msg) => {
                self.replace_document(KeymapDoc::default_for(board), true);
                msg
            }
            ImportOutcome::CustomAssignments(assigns, board, name, msg) => {
                if let Some(id) = board
                    && self.doc.board.id != Some(id)
                {
                    self.replace_document(KeymapDoc::default_for(id.build()), true);
                    self.remember_board(ctx, Some(id));
                }
                if name.as_ref().is_some_and(|n| *n != self.doc.name)
                    || assigns
                        .iter()
                        .any(|(k, a)| self.doc.custom_assigns.get(k) != Some(a))
                {
                    self.history.push(&self.doc);
                    self.doc.custom_assigns.extend(assigns);
                    if let Some(name) = name {
                        self.doc.name = name;
                    }
                }
                msg
            }
        };
        self.io_notice = Some(message);
    }

    #[cfg(test)]
    pub(super) fn apply_import(&mut self, ctx: &Context, filename: &str, text: &str) {
        let import = import_auto(filename, text, &self.doc.board).unwrap();
        // Tests exercise installation without changing desktop preferences.
        match &import {
            ImportOutcome::Keymap(doc, _) => self.prefs.manual_board = doc.board.id,
            ImportOutcome::CustomAssignments(_, Some(id), _, _) => {
                self.prefs.manual_board = Some(*id)
            }
            _ => {}
        }
        self.install_import(ctx, import);
    }

    pub(super) fn start_export(&mut self, ctx: &Context, format: Export) {
        if self.export_writer.busy() {
            return;
        }
        self.io_error = None;
        self.io_notice = None;
        let doc = self.doc.clone();
        let layout = self.active_layout();
        let combos = self.show_combos;
        let revision = matches!(format, Export::Custom).then(|| self.history.state_revision());
        self.export_writer.start(ctx, move || {
            let slug = doc.board.qmk_name.replace('/', "_");
            let (filename, suffix, content) = match format {
                Export::Vial => (format!("{slug}.vil"), "vil", export_vial(&doc)?),
                Export::Svg => (
                    format!("{slug}_cheatsheet.svg"),
                    "svg",
                    export_svg_cheatsheet(&doc, layout, combos),
                ),
                Export::QmkJson => (
                    format!("{slug}_keymap.json"),
                    "json",
                    export_qmk_json(&doc)?,
                ),
                Export::QmkC => ("keymap.c".into(), "c", export_qmk_c(&doc)?),
                Export::Zmk => (format!("{slug}.keymap"), "keymap", export_zmk_keymap(&doc)?),
                Export::Custom => (
                    format!("{slug}_tester.json"),
                    "json",
                    export_custom_json(&doc)?,
                ),
            };
            let Some(path) = choose_file(
                &[
                    "--save",
                    "--title=Export keyboard layout to a new file",
                    &format!("--filename={filename}"),
                ],
                &AtomicBool::new(false),
            )?
            else {
                return Ok(None);
            };
            let path = write_export(path, suffix, &content)?;
            Ok(Some(Exported { path, revision }))
        });
    }

    pub(in crate::tools::hardware) fn poll_save(&mut self, ctx: &Context) -> bool {
        self.writer.poll(ctx);
        if let Some(Some(saved)) = self.export_writer.poll(ctx) {
            if saved.revision == Some(self.history.state_revision()) {
                self.saved_revision = self.history.state_revision();
                self.imported = true;
            }
            self.io_notice = Some(format!("Saved {}", saved.path.display()));
        }
        self.writer.busy() || self.export_writer.busy()
    }
}

#[derive(Clone, Copy)]
pub(super) enum Export {
    Vial,
    Svg,
    QmkJson,
    QmkC,
    Zmk,
    Custom,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assignments_for_another_board_require_confirmation_and_start_new_history() {
        let ctx = Context::default();
        let mut tester = Tester {
            prefs: Prefs {
                manual_board: Some(BoardId::Ansi104),
                ..Default::default()
            },
            doc: KeymapDoc::default_for(BoardId::FerrisSweep.build()),
            ..Default::default()
        };
        tester.apply_key_swap(1, 2, false);
        tester.active_layer = 1;
        tester.drag_from = Some(3);
        tester.sim_held_keys.insert(4, 1);
        let import = import_auto(
            "assign.json",
            r#"{"board":"Ansi104","assignments":{"0":"KeyB"}}"#,
            &tester.doc.board,
        )
        .unwrap();
        tester.request_change(
            &ctx,
            Change::Import(Box::new(import)),
            tester.history.revision(),
        );
        assert_eq!(tester.doc.board.id, Some(BoardId::FerrisSweep));
        assert!(tester.dirty());
        let pending = tester.pending.take().unwrap();
        tester.apply_change(&ctx, pending);
        assert_eq!(tester.doc.board.id, Some(BoardId::Ansi104));
        assert_eq!(tester.active_layer, 0);
        assert!(tester.selected_key.is_none() && tester.drag_from.is_none());
        assert!(tester.sim_held_keys.is_empty());
        assert_eq!(tester.doc.custom_assigns[&0].code.as_deref(), Some("KeyB"));
        assert!(tester.history.undo(&mut tester.doc));
        assert!(!tester.history.undo(&mut tester.doc));
        assert!(tester.doc.layers.iter().all(|l| l.bindings.len() == 104));
        assert!(!tester.dirty());
    }

    #[test]
    fn delayed_assignment_import_waits_for_confirmation_even_after_undo() {
        let ctx = Context::default();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("map.json");
        std::fs::write(&path, r#"{"0":"KeyB"}"#).unwrap();
        let mut tester = Tester::default();
        tester.load(&ctx, Some(path));
        tester.apply_key_swap(0, 1, false);
        assert!(tester.history.undo(&mut tester.doc));
        assert!(!tester.dirty());
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while tester.io_job.is_some() {
            assert!(std::time::Instant::now() < deadline, "import timed out");
            tester.poll_import(&ctx);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(
            matches!(tester.pending, Some(Change::Import(_))),
            "{:?}",
            tester.io_error
        );
        assert!(tester.doc.custom_assigns.is_empty());
    }

    #[test]
    fn cancelling_board_replacement_or_close_preserves_edits() {
        let mut tester = Tester::default();
        let ctx = Context::default();
        tester.apply_key_swap(0, 1, false);
        let bindings = tester.doc.layers[0].bindings.clone();
        tester.request_change(
            &ctx,
            Change::Board(Some(BoardId::FerrisSweep)),
            tester.history.revision(),
        );
        assert!(matches!(tester.pending.take(), Some(Change::Board(_))));
        assert!(tester.defer_close());
        assert!(matches!(tester.pending.take(), Some(Change::Close)));
        assert_eq!(tester.doc.layers[0].bindings, bindings);
        assert!(tester.history.undo(&mut tester.doc));
        assert!(!tester.defer_close());
    }

    #[test]
    fn export_adds_missing_suffix_and_never_replaces_existing_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("layout");
        let dest = write_export(path.clone(), "json", "original").unwrap();
        assert_eq!(dest, path.with_extension("json"));
        let error = write_export(path, "json", "changed").unwrap_err();
        assert!(error.contains("Choose a new filename"));
        assert_eq!(std::fs::read_to_string(dest).unwrap(), "original");
    }
}
