//! Small script editor; drafts survive node selection and files are saved explicitly.
use crate::icons::Icon;
use crate::shell::EscapeHatchLauncher;
use crate::text_preview::{build_highlighted_layout_job, find_syntax};
use clip_ui::buttons::ButtonRole;
use egui::text::{CCursor, CCursorRange};
use egui::{self, Id};
use little_clip_core::config::WorkbenchConfig;
use little_clip_core::file_source::{FileSource, create_file_in};
use little_clip_core::palette::AppPalette;
use little_clip_ops::pipeline::recipes::{
    create_recipe_script_from_draft, get_recipes_dir, read_recipe_script, recipe_script_path,
};
use little_clip_ops::pipeline::types::{NodeInstance, NodeKind};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

pub struct ScriptEditor {
    pub text: String,
    saved: String,
    path: Option<PathBuf>,
    filename: Option<String>,
    directory: PathBuf,
    source: Option<FileSource>,
    error: Option<String>,
    status: Option<String>,
    find: String,
    replace: String,
    search_open: bool,
    focus_find: bool,
    cached: Option<(String, String, egui::text::LayoutJob)>,
}

fn write_script_file(
    path: &Path,
    text: &str,
    source: Option<&FileSource>,
) -> Result<FileSource, String> {
    let directory = little_clip_core::kernel_interface::pin_content_directory(
        path.parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new(".")),
    )
    .map_err(|error| format!("Could not open script directory: {error}"))?;
    let parent = std::fs::read_link(format!("/proc/self/fd/{}", directory.as_raw_fd()))
        .map_err(|error| error.to_string())?;
    let destination = parent.join(path.file_name().ok_or("Missing script filename")?);
    if let Some(source) = source {
        if destination != source.path() {
            return Err("Script source or its parent changed; reload before saving.".to_owned());
        }
        source.write_in(&destination, text.as_bytes(), &directory)
    } else {
        let installed = create_file_in(&destination, text.as_bytes(), &directory)?;
        FileSource::capture_file(&installed)
    }
}

#[derive(Clone, Copy)]
enum EditorCommand {
    Save,
    ExternalEditor,
    Reload,
    Search,
    Undo,
    Redo,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SearchAction {
    None,
    Next,
    Replace,
    ReplaceAll,
}

impl ScriptEditor {
    pub fn load(node: &NodeInstance) -> Self {
        Self::load_in(node, &get_recipes_dir())
    }

    pub(crate) fn load_in(node: &NodeInstance, directory: &Path) -> Self {
        let filename = node.props.get("script_file").cloned();
        let mut path = None;
        let mut error = None;
        let mut source = None;
        let text = if let Some(filename) = &filename {
            let read = recipe_script_path(directory, filename).and_then(|resolved| {
                path = Some(resolved);
                read_recipe_script(directory, filename)
            });
            match read {
                Ok((text, observed)) => {
                    source = Some(observed);
                    text
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
                Err(e) => {
                    error = Some(format!("Could not read script: {e}"));
                    String::new()
                }
            }
        } else {
            node.props
                .get(Self::inline_key(node))
                .cloned()
                .unwrap_or_else(|| {
                    if node.kind == NodeKind::PythonScript {
                        "import sys\nsys.stdout.write(sys.stdin.read())\n".to_owned()
                    } else {
                        "cat\n".to_owned()
                    }
                })
        };
        Self {
            saved: text.clone(),
            text,
            path,
            filename,
            directory: directory.to_path_buf(),
            source,
            error,
            status: None,
            find: String::new(),
            replace: String::new(),
            search_open: false,
            focus_find: false,
            cached: None,
        }
    }

    fn inline_key(node: &NodeInstance) -> &'static str {
        if node.kind == NodeKind::PythonScript {
            "script"
        } else {
            "command"
        }
    }

    pub fn matches_source(&self, node: &NodeInstance) -> bool {
        self.filename.as_ref() == node.props.get("script_file")
            && (self.filename.is_some()
                || self.dirty()
                || node
                    .props
                    .get(Self::inline_key(node))
                    .is_none_or(|text| text == &self.saved))
    }

    /// Accept header/path updates made by the recipe saver without discarding search state.
    pub fn refresh_after_recipe_save(&mut self, node: &NodeInstance) {
        if self.path.is_some() && !self.dirty() {
            let refreshed = Self::load_in(node, &self.directory);
            self.text = refreshed.text;
            self.saved = refreshed.saved;
            self.path = refreshed.path;
            self.filename = refreshed.filename;
            self.source = refreshed.source;
            self.error = refreshed.error;
            self.cached = None;
        }
    }

    pub fn dirty(&self) -> bool {
        self.text != self.saved
    }

    pub fn save(&mut self, node: &mut NodeInstance) -> Result<(), String> {
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        if let Some(path) = &self.path {
            self.source = Some(write_script_file(path, &self.text, self.source.as_ref())?);
        } else {
            node.props
                .insert(Self::inline_key(node).to_owned(), self.text.clone());
        }
        self.saved.clone_from(&self.text);
        Ok(())
    }

    fn open_external_with(
        &mut self,
        node: &mut NodeInstance,
        editor: &str,
        launch: impl FnOnce(&str, &Path) -> Result<String, String>,
    ) -> Result<String, String> {
        if let Some(error) = &self.error {
            return Err(error.clone());
        }
        if self.path.is_none() {
            let (filename, source) = create_recipe_script_from_draft(
                &node.title,
                node.kind == NodeKind::PythonScript,
                &self.directory,
                &self.text,
            )
            .map_err(|error| format!("Could not create script file: {error}"))?;
            node.props
                .insert("script_file".to_owned(), filename.clone());
            node.props.remove(Self::inline_key(node));
            self.path = Some(source.path().to_path_buf());
            self.filename = Some(filename);
            self.source = Some(source);
            self.saved.clone_from(&self.text);
        } else if self.dirty() || self.source.is_none() {
            self.save(node)?;
        }
        let path = self
            .path
            .as_deref()
            .ok_or_else(|| "Script has no file path".to_owned())?;
        launch(editor, path)
            .map(|message| format!("{message}. Use Reload to bring external edits back."))
    }

    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        node: &mut NodeInstance,
        palette: &AppPalette,
        config: &WorkbenchConfig,
    ) {
        let id = Id::unique(("script-code", node.id));
        let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        let colors = crate::ui_appearance::WorkbenchColors::from_palette(palette);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(if node.kind == NodeKind::PythonScript {
                    "Python Script"
                } else {
                    "Bash Script"
                })
                .size(crate::ui_ext::SUBHEADING_FONT_SIZE)
                .strong()
                .color(colors.text_primary),
            );
            let name = self.filename.as_deref().unwrap_or("Inline");
            let name_label = ui.add(
                egui::Label::new(
                    egui::RichText::new(name)
                        .size(crate::ui_ext::SMALL_FONT_SIZE)
                        .color(colors.text_muted),
                )
                .truncate(),
            );
            if let Some(path) = &self.path {
                name_label.on_hover_text(path.display().to_string());
            }
        });
        let mut commands = self.render_toolbar(ui, &state, palette);
        commands.extend(self.shortcuts(ui, id));
        let mut state_changed = false;
        for command in commands {
            state_changed |= self.apply_command(command, node, &mut state, config);
        }
        let search = self.render_search(ui, id, palette);
        if search != SearchAction::None {
            self.apply_search(search, &mut state, ui.input(|i| i.time));
            state_changed = true;
        }
        if state_changed {
            state.store(ui.ctx(), id);
        }
        let status_h = ui.text_style_height(&egui::TextStyle::Small).max(16.0);
        let status_size = egui::vec2(ui.available_width(), status_h);
        ui.allocate_ui_with_layout(
            status_size,
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_size(status_size);
                ui.set_max_height(status_h);
                ui.set_clip_rect(ui.clip_rect().intersect(ui.max_rect()));
                if let Some(error) = &self.error {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(error)
                                .size(crate::ui_ext::SMALL_FONT_SIZE)
                                .color(crate::hex_to_c32(&palette.diff_del)),
                        )
                        .truncate(),
                    )
                    .on_hover_text(error);
                } else if let Some(status) = &self.status {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(status)
                                .size(crate::ui_ext::SMALL_FONT_SIZE)
                                .color(colors.text_secondary),
                        )
                        .truncate(),
                    )
                    .on_hover_text(status);
                } else {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new("Ctrl+S Save · Ctrl+F Find")
                                .size(crate::ui_ext::SMALL_FONT_SIZE)
                                .color(colors.text_muted),
                        )
                        .truncate(),
                    );
                }
            },
        );
        self.render_code(ui, node, palette, search);
    }

    fn shortcuts(&mut self, ui: &mut egui::Ui, id: Id) -> Vec<EditorCommand> {
        if !ui.memory(|m| {
            [id, id.with("find"), id.with("replace")]
                .into_iter()
                .any(|field| m.has_focus(field))
        }) {
            return Vec::new();
        }
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)) {
            self.search_open = true;
            self.focus_find = true;
        }
        let mut commands = Vec::new();
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::S)) {
            commands.push(EditorCommand::Save);
        }
        commands
    }

    fn render_toolbar(
        &self,
        ui: &mut egui::Ui,
        state: &egui::text_edit::TextEditState,
        palette: &AppPalette,
    ) -> Vec<EditorCommand> {
        let colors = crate::ui_appearance::WorkbenchColors::from_palette(palette);
        let undoer = state.undoer();
        let before = (
            state.cursor.char_range().unwrap_or_default(),
            self.text.clone(),
        );
        let mut commands = Vec::new();
        let save_width = crate::ui_ext::equal_button_width(ui, &["Save", "Save*"], true);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(
                    ButtonRole::Secondary
                        .button_with_icon(
                            Some(Icon::Save),
                            if self.dirty() { "Save*" } else { "Save" },
                            palette,
                        )
                        .compact()
                        .min_size(egui::vec2(
                            save_width,
                            crate::ui_ext::COMPACT_CONTROL_HEIGHT,
                        )),
                )
                .clicked()
            {
                commands.push(EditorCommand::Save);
            }
            if ui
                .add(
                    ButtonRole::Secondary
                        .button_with_icon(Some(Icon::Pencil), "External", palette)
                        .compact(),
                )
                .on_hover_text("Save and open in your preferred external editor")
                .clicked()
            {
                commands.push(EditorCommand::ExternalEditor);
            }
            if ui
                .add(
                    clip_ui::ui_ext::icon_button(
                        Icon::RotateCw,
                        clip_ui::ui_ext::CONTROL_ICON_SIZE,
                        colors.raised,
                        None,
                        palette,
                    )
                    .compact(),
                )
                .on_hover_text("Discard draft and reload script")
                .clicked()
            {
                commands.push(EditorCommand::Reload);
            }
            if ui
                .add(
                    clip_ui::ui_ext::icon_button(
                        Icon::Search,
                        clip_ui::ui_ext::CONTROL_ICON_SIZE,
                        if self.search_open {
                            colors.accent
                        } else {
                            colors.raised
                        },
                        None,
                        palette,
                    )
                    .compact(),
                )
                .on_hover_text("Find and replace (Ctrl+F)")
                .clicked()
            {
                commands.push(EditorCommand::Search);
            }
            if ui
                .add_enabled(
                    undoer.has_undo(&before),
                    clip_ui::ui_ext::icon_button(
                        Icon::Undo,
                        clip_ui::ui_ext::CONTROL_ICON_SIZE,
                        colors.raised,
                        None,
                        palette,
                    )
                    .compact(),
                )
                .on_hover_text("Undo (Ctrl+Z)")
                .clicked()
            {
                commands.push(EditorCommand::Undo);
            }
            if ui
                .add_enabled(
                    undoer.has_redo(&before),
                    clip_ui::ui_ext::icon_button(
                        Icon::Redo,
                        clip_ui::ui_ext::CONTROL_ICON_SIZE,
                        colors.raised,
                        None,
                        palette,
                    )
                    .compact(),
                )
                .on_hover_text("Redo (Ctrl+Shift+Z / Ctrl+Y)")
                .clicked()
            {
                commands.push(EditorCommand::Redo);
            }
        });
        commands
    }

    fn apply_command(
        &mut self,
        command: EditorCommand,
        node: &mut NodeInstance,
        state: &mut egui::text_edit::TextEditState,
        config: &WorkbenchConfig,
    ) -> bool {
        match command {
            EditorCommand::Save => {
                self.status = Some(self.save(node).err().unwrap_or_else(|| "Saved".to_owned()));
                false
            }
            EditorCommand::ExternalEditor => {
                let editor = config.resolve_editor();
                self.status = Some(
                    self.open_external_with(node, &editor, |editor, path| {
                        EscapeHatchLauncher::spawn_with_fallback(editor, editor, path)
                    })
                    .unwrap_or_else(|error| error),
                );
                false
            }
            EditorCommand::Reload => {
                *self = Self::load_in(node, &self.directory);
                *state = Default::default();
                true
            }
            EditorCommand::Search => {
                self.search_open = !self.search_open;
                self.focus_find = self.search_open;
                false
            }
            EditorCommand::Undo | EditorCommand::Redo => {
                let before = (
                    state.cursor.char_range().unwrap_or_default(),
                    self.text.clone(),
                );
                let mut undoer = state.undoer();
                let result = match command {
                    EditorCommand::Undo => undoer.undo(&before),
                    _ => undoer.redo(&before),
                }
                .cloned();
                if let Some((cursor, text)) = result {
                    self.text = text;
                    state.cursor.set_char_range(Some(cursor));
                }
                state.set_undoer(undoer);
                true
            }
        }
    }

    fn render_search(&mut self, ui: &mut egui::Ui, id: Id, palette: &AppPalette) -> SearchAction {
        if !self.search_open {
            return SearchAction::None;
        }
        let colors = crate::ui_appearance::WorkbenchColors::from_palette(palette);
        let mut action = SearchAction::None;
        let find_empty = self.find.is_empty();
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(
                        !find_empty,
                        ButtonRole::Secondary.button("Next", palette).compact(),
                    )
                    .clicked()
                {
                    action = SearchAction::Next;
                }
                let count = if find_empty {
                    String::new()
                } else {
                    self.text.matches(&self.find).count().to_string()
                };
                let font = egui::FontId::monospace(crate::ui_ext::SMALL_FONT_SIZE);
                let width = ui
                    .painter()
                    .layout_no_wrap("00000000".into(), font.clone(), colors.text_muted)
                    .size()
                    .x;
                ui.add_sized(
                    [width, crate::ui_ext::COMPACT_CONTROL_HEIGHT],
                    egui::Label::new(
                        egui::RichText::new(count)
                            .font(font)
                            .color(colors.text_muted),
                    )
                    .truncate(),
                )
                .on_hover_text("Case-sensitive matches");
                let field = ui.add_sized(
                    [
                        ui.available_width().max(60.0),
                        crate::ui_ext::COMPACT_CONTROL_HEIGHT,
                    ],
                    egui::TextEdit::singleline(&mut self.find)
                        .id(id.with("find"))
                        .hint_text("Find…"),
                );
                if self.focus_find {
                    field.request_focus();
                    self.focus_find = false;
                }
                if !find_empty
                    && field.lost_focus()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                {
                    action = SearchAction::Next;
                }
            });
        });
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(
                        !find_empty,
                        ButtonRole::Secondary
                            .button("Replace All", palette)
                            .compact(),
                    )
                    .clicked()
                {
                    action = SearchAction::ReplaceAll;
                }
                if ui
                    .add_enabled(
                        !find_empty,
                        ButtonRole::Secondary.button("Replace", palette).compact(),
                    )
                    .clicked()
                {
                    action = SearchAction::Replace;
                }
                ui.add_sized(
                    [
                        ui.available_width().max(60.0),
                        crate::ui_ext::COMPACT_CONTROL_HEIGHT,
                    ],
                    egui::TextEdit::singleline(&mut self.replace)
                        .id(id.with("replace"))
                        .hint_text("Replace…"),
                );
            });
        });
        action
    }

    fn apply_search(
        &mut self,
        action: SearchAction,
        state: &mut egui::text_edit::TextEditState,
        time: f64,
    ) {
        let mut selection = state.cursor.char_range().unwrap_or_default();
        let mut undoer = state.undoer();
        undoer.add_undo(&(selection, self.text.clone()));
        if action == SearchAction::ReplaceAll && !self.find.is_empty() {
            self.text = self.text.replace(&self.find, &self.replace);
        } else if let Some((start, end)) =
            self.next_match(selection, action == SearchAction::Replace)
        {
            let end = if action == SearchAction::Replace {
                self.text.replace_range(start..end, &self.replace);
                start + self.replace.len()
            } else {
                end
            };
            selection = CCursorRange::two(
                CCursor::new(self.text[..start].chars().count()),
                CCursor::new(self.text[..end].chars().count()),
            );
        }
        undoer.feed_state(time, &(selection, self.text.clone()));
        undoer.add_undo(&(selection, self.text.clone()));
        state.cursor.set_char_range(Some(selection));
        state.set_undoer(undoer);
    }

    fn render_code(
        &mut self,
        ui: &mut egui::Ui,
        node: &NodeInstance,
        palette: &AppPalette,
        search: SearchAction,
    ) {
        let id = Id::unique(("script-code", node.id));
        let lang = if node.kind == NodeKind::PythonScript {
            "py"
        } else {
            "sh"
        };
        let color_key = palette.colors.text_primary.clone();
        if self
            .cached
            .as_ref()
            .is_none_or(|(text, colors, _)| text != &self.text || colors != &color_key)
        {
            self.cached = Some((
                self.text.clone(),
                color_key,
                build_highlighted_layout_job(&self.text, find_syntax(lang), palette, &[]),
            ));
        }
        let cached = &self.cached.as_ref().unwrap().2;
        let mut layouter = |ui: &egui::Ui, buffer: &dyn egui::TextBuffer, _: f32| {
            let text = buffer.as_str();
            let mut job = if text == cached.text {
                cached.clone()
            } else {
                build_highlighted_layout_job(text, find_syntax(lang), palette, &[])
            };
            job.wrap.max_width = f32::INFINITY;
            ui.fonts_mut(|f| f.layout_job(job))
        };
        egui::ScrollArea::both()
            .id_salt(("script-scroll", node.id))
            .show(ui, |ui| {
                let output = egui::TextEdit::multiline(&mut self.text)
                    .id(id)
                    .code_editor()
                    .desired_width(ui.available_width())
                    .desired_rows(20)
                    .layouter(&mut layouter)
                    .show(ui);
                if search != SearchAction::None {
                    output.response.request_focus();
                }
                if matches!(search, SearchAction::Next | SearchAction::Replace)
                    && let Some(cursor) = output.cursor_range
                {
                    ui.scroll_to_rect(
                        output
                            .galley
                            .pos_from_cursor(cursor.primary)
                            .translate(output.galley_pos.to_vec2()),
                        None,
                    );
                }
            });
    }

    fn next_match(
        &self,
        selection: CCursorRange,
        include_selection: bool,
    ) -> Option<(usize, usize)> {
        if self.find.is_empty() {
            return None;
        }
        let chars = selection.sorted_cursors();
        let index = if include_selection {
            chars[0].index
        } else {
            chars[1].index
        };
        let offset = self
            .text
            .char_indices()
            .nth(index.0)
            .map_or(self.text.len(), |(byte, _)| byte);
        self.text[offset..]
            .find(&self.find)
            .map(|i| offset + i)
            .or_else(|| self.text[..offset].find(&self.find))
            .map(|start| (start, start + self.find.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use little_clip_ops::pipeline::catalog::{instantiate_template, search_templates};

    fn script_node(kind: NodeKind) -> NodeInstance {
        instantiate_template(
            search_templates("", None)
                .into_iter()
                .find(|t| t.kind == kind)
                .unwrap(),
            [0.0, 0.0],
        )
    }

    fn file_editor(kind: NodeKind, path: &Path) -> (NodeInstance, ScriptEditor) {
        let mut node = script_node(kind);
        let filename = path.file_name().unwrap().to_str().unwrap();
        node.props.insert("script_file".into(), filename.into());
        let editor = ScriptEditor::load_in(&node, path.parent().unwrap());
        (node, editor)
    }

    fn assert_script_rejected(node: &mut NodeInstance, editor: &mut ScriptEditor, reason: &str) {
        assert!(editor.error.as_ref().unwrap().contains(reason));
        assert!(editor.text.is_empty());
        editor.text = "draft".into();
        assert!(editor.save(node).is_err());
    }

    #[test]
    fn invalid_recipe_filename_cannot_be_loaded_or_saved() {
        let dir = tempfile::tempdir().unwrap();
        let mut node = script_node(NodeKind::PythonScript);
        node.props
            .insert("script_file".into(), "../outside.py".into());
        let mut editor = ScriptEditor::load_in(&node, dir.path());
        assert!(editor.matches_source(&node));
        assert_script_rejected(&mut node, &mut editor, "recipes directory");
        assert_eq!(node.props["script_file"], "../outside.py");
    }

    #[test]
    fn oversized_script_is_rejected_without_loading_or_replacing_it() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("oversized.py");
        let length = 2 * 1024 * 1024 + 1;
        std::fs::File::create(&path)
            .unwrap()
            .set_len(length)
            .unwrap();
        let (mut node, mut editor) = file_editor(NodeKind::PythonScript, &path);
        assert_script_rejected(&mut node, &mut editor, "2 MiB read limit");
        assert_eq!(std::fs::metadata(path).unwrap().len(), length);
    }

    #[test]
    fn script_alias_to_kernel_content_is_rejected_before_loading() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("alias.py");
        std::os::unix::fs::symlink("/proc/uptime", &path).unwrap();
        let (mut node, mut editor) = file_editor(NodeKind::PythonScript, &path);
        assert_script_rejected(&mut node, &mut editor, "inspection-only");
        assert_eq!(std::fs::read_link(path).unwrap(), Path::new("/proc/uptime"));
    }

    #[test]
    fn script_save_rejects_a_replacement_even_with_identical_contents() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("script.py");
        std::fs::write(&path, "original").unwrap();
        let (mut node, mut editor) = file_editor(NodeKind::PythonScript, &path);
        editor.text = "draft".to_owned();
        let replacement = directory.path().join("replacement.py");
        std::fs::write(&replacement, "original").unwrap();
        std::fs::rename(replacement, &path).unwrap();
        assert!(
            editor.save(&mut node).is_err(),
            "silently overwrote a replacement file"
        );
        assert_eq!(std::fs::read_to_string(path).unwrap(), "original");
        assert!(editor.dirty());
    }

    #[test]
    fn script_save_replaces_atomically_preserving_mode_and_other_hard_links() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("script.sh");
        let link = directory.path().join("prior.sh");
        std::fs::write(&path, "original").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::hard_link(&path, &link).unwrap();
        let (mut node, mut editor) = file_editor(NodeKind::BashCommand, &path);
        editor.text = "changed".to_owned();
        editor.save(&mut node).unwrap();
        assert_eq!(std::fs::read_to_string(&link).unwrap(), "original");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "changed");
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o755
        );
        editor.text = "second save".to_owned();
        editor.save(&mut node).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "second save");
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 2);
    }

    #[test]
    fn new_script_save_does_not_clobber_a_competing_creation() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("new.py");
        let (mut node, mut first) = file_editor(NodeKind::PythonScript, &path);
        let mut second = ScriptEditor::load_in(&node, directory.path());
        assert!(first.error.is_none());
        first.text = "first".to_owned();
        second.text = "second".to_owned();
        first.save(&mut node).unwrap();
        assert!(second.save(&mut node).is_err());
        assert!(second.dirty());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "first");
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
    }

    #[test]
    fn external_editor_receives_saved_python_and_bash_files() {
        let dir = tempfile::tempdir().unwrap();
        for kind in [NodeKind::PythonScript, NodeKind::BashCommand] {
            let mut node = script_node(kind);
            let mut editor = ScriptEditor::load_in(&node, dir.path());
            editor.text = "# current draft\n".to_owned();
            let result = editor
                .open_external_with(&mut node, "preferred-editor", |command, path| {
                    assert_eq!(command, "preferred-editor");
                    assert_eq!(std::fs::read_to_string(path).unwrap(), "# current draft\n");
                    Ok("Opened".to_owned())
                })
                .unwrap();
            assert!(result.contains("Reload"));
            assert_eq!(
                editor.path.as_ref().unwrap().extension().unwrap(),
                if node.kind == NodeKind::PythonScript {
                    "py"
                } else {
                    "sh"
                }
            );
            assert!(node.props.contains_key("script_file"));
            assert!(!node.props.contains_key(ScriptEditor::inline_key(&node)));
            assert!(!editor.dirty());
            editor.text.push_str("# more edits\n");
            editor
                .open_external_with(&mut node, "preferred-editor", |_, path| {
                    assert!(
                        std::fs::read_to_string(path)
                            .unwrap()
                            .ends_with("# more edits\n")
                    );
                    Ok("Opened".to_owned())
                })
                .unwrap();
        }
    }

    #[test]
    fn external_editor_creation_failure_leaves_the_inline_draft_unchanged() {
        let temp = tempfile::tempdir().unwrap();
        let blocked = temp.path().join("not-a-directory");
        std::fs::write(&blocked, b"fixture").unwrap();
        let mut node = script_node(NodeKind::PythonScript);
        let mut editor = ScriptEditor::load_in(&node, &blocked);
        editor.text = "# draft".into();
        let error = editor.open_external_with(&mut node, "preferred-editor", |_, _| {
            panic!("must not launch without a saved script")
        });
        assert!(
            error
                .unwrap_err()
                .starts_with("Could not create script file:")
        );
        assert!(!node.props.contains_key("script_file"));
        assert_eq!(editor.text, "# draft");
        assert!(editor.dirty());
        assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 1);
    }

    #[test]
    fn external_editor_does_not_launch_when_saving_conflicts_with_disk() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("script.py");
        std::fs::write(&path, "original").unwrap();
        let (mut node, mut editor) = file_editor(NodeKind::PythonScript, &path);
        editor.text = "draft".to_owned();
        std::fs::write(&path, "external edit").unwrap();
        assert!(
            editor
                .open_external_with(&mut node, "preferred-editor", |_, _| panic!(
                    "must not launch after a failed save"
                ))
                .is_err()
        );
        assert_eq!(std::fs::read_to_string(path).unwrap(), "external edit");
    }

    #[test]
    fn search_uses_utf8_offsets_and_wraps_from_end() {
        let mut editor = ScriptEditor::load(&script_node(NodeKind::PythonScript));
        editor.text = "é猫 hit\n猫 hit".to_owned();
        editor.find = "猫".to_owned();
        assert_eq!(
            editor.next_match(CCursorRange::default(), false),
            Some((2, 5))
        );
        assert_eq!(
            editor.next_match(CCursorRange::one(CCursor::new(2)), false),
            Some((10, 13))
        );
        assert_eq!(
            editor.next_match(CCursorRange::one(CCursor::new(100)), false),
            Some((2, 5))
        );
        editor.find.clear();
        assert_eq!(editor.next_match(CCursorRange::default(), true), None);
    }

    #[test]
    fn saves_inline_python_and_bash_using_executor_properties() {
        for (kind, key) in [
            (NodeKind::PythonScript, "script"),
            (NodeKind::BashCommand, "command"),
        ] {
            let mut node = script_node(kind);
            let mut editor = ScriptEditor::load(&node);
            editor.text = "changed".to_owned();
            editor.save(&mut node).unwrap();
            assert_eq!(node.props.get(key).unwrap(), "changed");
            assert!(!editor.dirty());
        }
    }

    #[test]
    fn file_save_preserves_draft_when_disk_changes_and_reload_recovers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.py");
        std::fs::write(&path, "original").unwrap();
        let (mut node, mut editor) = file_editor(NodeKind::PythonScript, &path);
        editor.text = "draft".to_owned();
        std::fs::write(&path, "external").unwrap();
        assert!(editor.save(&mut node).is_err());
        assert_eq!(editor.text, "draft");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "external");
        editor = ScriptEditor::load_in(&node, dir.path());
        editor.text = "saved".to_owned();
        editor.save(&mut node).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "saved");
        std::fs::write(&path, "# Recipe: Changed\nsaved").unwrap();
        editor.refresh_after_recipe_save(&node);
        assert_eq!(editor.text, "# Recipe: Changed\nsaved");
        editor.text.push_str("\n# next edit");
        editor.save(&mut node).unwrap();
        assert_eq!(std::fs::read_to_string(path).unwrap(), editor.text);
    }

    #[test]
    fn code_editor_typing_undo_redo_and_search_replace_share_history() {
        let mut node = script_node(NodeKind::PythonScript);
        let mut editor = ScriptEditor::load(&node);
        editor.text = "value = 1\n".to_owned();
        editor.saved = editor.text.clone();
        let ctx = egui::Context::default();
        let palette =
            crate::ui_appearance::palette(little_clip_core::config::WorkbenchAppearance::Dark);
        let id = Id::unique(("script-code", node.id));
        let mut time = 0.0;
        let mut frame = |editor: &mut ScriptEditor, events| {
            time += 0.1;
            clip_ui::test_support::run_frame(
                &ctx,
                egui::RawInput {
                    time: Some(time),
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(600.0, 600.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    ctx.root_ui(|ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            editor.ui(ui, &mut node, &palette, &Default::default())
                        })
                    });
                },
            )
        };
        frame(&mut editor, vec![]);
        ctx.memory_mut(|m| m.request_focus(id));
        frame(&mut editor, vec![egui::Event::Text("#".to_owned())]);
        let typed = editor.text.clone();
        assert_ne!(typed, editor.saved);
        for _ in 0..15 {
            frame(&mut editor, vec![]);
        }
        let key = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        frame(
            &mut editor,
            vec![key(egui::Key::Z, egui::Modifiers::COMMAND)],
        );
        assert_eq!(editor.text, editor.saved);
        frame(
            &mut editor,
            vec![key(
                egui::Key::Z,
                egui::Modifiers {
                    shift: true,
                    ..egui::Modifiers::COMMAND
                },
            )],
        );
        assert_eq!(editor.text, typed);
        frame(
            &mut editor,
            vec![key(egui::Key::F, egui::Modifiers::COMMAND)],
        );
        assert!(editor.search_open);
        editor.find = "value".to_owned();
        editor.replace = "résultat".to_owned();
        let output = frame(&mut editor, vec![]);
        let button_pos = output
            .shapes
            .iter()
            .find_map(|clipped| {
                if let egui::epaint::Shape::Text(text) = &clipped.shape
                    && text.galley.job.text == "Replace All"
                {
                    return Some(text.galley.rect.translate(text.pos.to_vec2()).center());
                }
                None
            })
            .expect("replace-all control");
        let click = |pressed| egui::Event::PointerButton {
            pos: button_pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(&mut editor, vec![egui::Event::PointerMoved(button_pos)]);
        frame(&mut editor, vec![click(true)]);
        frame(&mut editor, vec![click(false)]);
        assert_eq!(editor.text, typed.replace("value", "résultat"));
        frame(
            &mut editor,
            vec![key(egui::Key::Z, egui::Modifiers::COMMAND)],
        );
        assert_eq!(editor.text, typed);
        frame(
            &mut editor,
            vec![key(egui::Key::Y, egui::Modifiers::COMMAND)],
        );
        assert_eq!(editor.text, typed.replace("value", "résultat"));
    }
}
