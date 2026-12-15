use super::{
    Document, Relation,
    cache::{self, RefreshPolicy},
    jobs,
};
use crate::file_manager::preview_job::Task;
use clip_ui::buttons::ButtonRole;
use little_clip_core::palette::AppPalette;
use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

pub(in crate::file_manager) struct Inspector {
    pub document: Document,
    history: Vec<(Document, Option<String>)>,
    pending: Option<Task<Result<Document, String>>>,
    browsing: Option<Task<Result<BrowserTarget, String>>>,
    browser_target: Option<BrowserTarget>,
    error: Option<String>,
    refreshed: std::time::Instant,
    next_delay: Duration,
    console: super::console::Capture,
}
#[derive(Clone, Debug)]
pub(in crate::file_manager) struct BrowserTarget {
    pub folder: PathBuf,
    pub reveal: Option<PathBuf>,
    relation: Relation,
    parent: Relation,
    namespace: super::identity::Namespace,
}
impl BrowserTarget {
    pub fn new(relation: Relation, cancelled: &AtomicBool) -> Result<Self, String> {
        if cancelled.load(Ordering::Relaxed) {
            return Err("Browser handoff cancelled".into());
        }
        relation.verify_metadata()?;
        if let Some(association) = &relation.loop_association {
            association.verify(None, cancelled)?;
            relation.verify_metadata()?;
        }
        let folder = if relation.directory {
            relation.target.clone()
        } else {
            relation
                .target
                .parent()
                .ok_or("Target has no parent directory")?
                .into()
        };
        Ok(Self {
            parent: Relation::new("Browser directory", folder.clone()),
            folder,
            reveal: (!relation.directory).then(|| relation.target.clone()),
            relation,
            namespace: super::identity::Namespace::current(),
        })
    }
    pub fn read_directory(
        &self,
        cancelled: &AtomicBool,
    ) -> Result<crate::file_manager::filesystem::Directory, String> {
        self.verify_metadata()?;
        let directory = crate::file_manager::filesystem::read_directory(&self.folder, cancelled)?;
        self.verify_metadata()?;
        if let Some(association) = &self.relation.loop_association {
            association.verify(None, cancelled)?;
            self.verify_metadata()?;
        }
        Ok(directory)
    }
    fn verify_metadata(&self) -> Result<(), String> {
        if !self.namespace.known() || self.namespace != super::identity::Namespace::current() {
            return Err("Namespace view changed; reopen the inspector".into());
        }
        self.parent.verify_metadata()?;
        self.relation.verify_metadata()
    }
}
impl Inspector {
    pub fn new(document: Document) -> Self {
        let error = document.last_error.clone();
        Self {
            document,
            history: Vec::new(),
            pending: None,
            browsing: None,
            browser_target: None,
            error,
            refreshed: std::time::Instant::now(),
            next_delay: Duration::from_secs(1),
            console: Default::default(),
        }
    }
    fn request(&mut self, path: PathBuf, policy: RefreshPolicy) {
        self.request_relation(path, None, policy);
    }
    fn request_relation(
        &mut self,
        path: PathBuf,
        relation: Option<Relation>,
        policy: RefreshPolicy,
    ) {
        self.refreshed = std::time::Instant::now();
        if path != self.document.path || relation.is_some() {
            self.console = Default::default();
        }
        self.browsing = None;
        let namespace = self.document.namespace.clone();
        self.pending = Some(
            Task::start(jobs(), Duration::from_secs(3), move |token| {
                if namespace != super::identity::Namespace::current() {
                    return Err("Namespace view changed; reopen the inspector".into());
                }
                if let Some(relation) = &relation {
                    relation.verify_metadata()?;
                }
                let association = relation
                    .as_ref()
                    .and_then(|relation| relation.loop_association.as_ref());
                let policy = if association.is_some() {
                    RefreshPolicy::Manual
                } else {
                    policy
                };
                let document = cache::collect_for(&path, token, policy)?;
                if let Some(association) = association {
                    association.verify(Some(&document), token)?;
                }
                if let Some(relation) = relation {
                    relation.verify_metadata()?;
                    if let Some(start) = relation.process_start
                        && document
                            .observed_raw("Process start tick")
                            .and_then(|value| value.parse::<u64>().ok())
                            != Some(start)
                    {
                        return Err(
                            "Process lifetime changed; refresh the originating device".into()
                        );
                    }
                }
                Ok(document)
            })
            .with_response_deadline(super::RESPONSE_DEADLINE),
        );
    }
    fn browse(&mut self, relation: Relation) {
        self.pending = None;
        let namespace = self.document.namespace.clone();
        self.browsing = Some(
            Task::start(jobs(), Duration::from_secs(3), move |token| {
                let target = BrowserTarget::new(relation, token)?;
                if namespace != target.namespace {
                    return Err("Namespace view changed; reopen the inspector".into());
                }
                Ok(target)
            })
            .with_response_deadline(super::RESPONSE_DEADLINE),
        );
    }
    pub fn take_browser_target(&mut self) -> Option<BrowserTarget> {
        self.browser_target.take()
    }
    pub(in crate::file_manager) fn poll(&mut self, ctx: &egui::Context) {
        if let Some(result) = self.pending.as_ref().and_then(|task| task.poll()) {
            self.pending = None;
            match result
                .map_err(|error| error.to_string())
                .and_then(std::convert::identity)
            {
                Ok(mut document) => {
                    document.inherit_retained_provenance(&self.document);
                    if document.path != self.document.path {
                        self.history
                            .push((self.document.clone(), self.error.clone()));
                        if self.history.len() > 64 {
                            self.history.remove(0);
                        }
                    }
                    if !super::identity::same_interface(&self.document, &document)
                        || self.document.namespace != document.namespace
                    {
                        self.console = Default::default();
                    }
                    self.document = document;
                    self.error = self.document.last_error.clone();
                    self.next_delay = if self.error.is_some() {
                        (self.next_delay * 2).min(Duration::from_secs(30))
                    } else {
                        Duration::from_secs(1)
                    };
                }
                Err(error) => {
                    self.error = Some(error);
                    self.next_delay = (self.next_delay * 2).min(Duration::from_secs(30));
                }
            }
        }
        if let Some(result) = self.browsing.as_ref().and_then(|task| task.poll()) {
            self.browsing = None;
            match result {
                Ok(Ok(target)) => self.browser_target = Some(target),
                Ok(Err(error)) => self.error = Some(error),
                Err(error) => self.error = Some(error.to_string()),
            }
        }
        if self.pending.is_none()
            && self.browsing.is_none()
            && self.browser_target.is_none()
            && self.refreshed.elapsed() >= self.next_delay
        {
            self.request(self.document.path.clone(), RefreshPolicy::Inspector);
        }
        ctx.request_repaint_after(Duration::from_secs(1));
    }
    fn header(&self, ui: &mut egui::Ui) {
        let age = super::model::now_ms().saturating_sub(self.document.observed_ms) / 1000;
        if let Some(status) = self
            .document
            .observation_status(Duration::from_secs(age), Duration::from_secs(2))
        {
            ui.label(format!("{status}; values may be stale."));
        }
        ui.label(super::super::display_path(&self.document.path));
        ui.label(format!(
            "Observed {} · {}s ago · read-only inspection",
            chrono::DateTime::from_timestamp_millis(self.document.observed_ms as i64)
                .map(|t| t
                    .with_timezone(&chrono::Local)
                    .format("%H:%M:%S")
                    .to_string())
                .unwrap_or_else(|| "at unknown time".into()),
            age
        ));
        ui.label(format!(
            "Namespace view: mount {}, PID {}, network {}, cgroup {} · object generation {} · {}",
            fmt_ns_id(self.document.namespace.mount),
            fmt_ns_id(self.document.namespace.pid),
            fmt_ns_id(self.document.namespace.network),
            fmt_ns_id(self.document.namespace.cgroup),
            self.document.generation,
            if super::events::available() {
                "udev monitoring plus visible revalidation"
            } else {
                "udev unavailable; visible revalidation"
            }
        ));
    }
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        close: &mut bool,
        palette: &little_clip_core::palette::AppPalette,
    ) {
        *close |= ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        crate::shell::StudioShell::new(
            self.document.title.clone(),
            crate::icons::Icon::Info,
            palette,
            close,
        )
        .with_session_title()
        .render_header(ui, |ui| {
            if ui
                .add_enabled(
                    !self.history.is_empty(),
                    ButtonRole::Secondary.button("Back in inspector", palette),
                )
                .clicked()
            {
                self.pending = None;
                self.browsing = None;
                self.console = Default::default();
                (self.document, self.error) = self.history.pop().unwrap();
                self.refreshed = std::time::Instant::now();
                self.next_delay = Duration::from_secs(1);
            }
            if ui
                .add(ButtonRole::Secondary.button("Refresh", palette))
                .clicked()
            {
                self.request(self.document.path.clone(), RefreshPolicy::Manual);
            }
            let busy = self.pending.is_some() || self.browsing.is_some();
            if busy {
                ui.ctx().request_repaint_after(Duration::from_millis(40));
            }
            clip_ui::ui_ext::loading_icon_slot(
                ui,
                ui.scope_id().with("system-inspector-busy"),
                busy,
                "Refreshing system snapshot…",
            );
        });
        self.header(ui);
        let action = egui::ScrollArea::vertical()
            .id_salt((
                "system-inspector-document",
                &self.document.path,
                self.document.generation,
            ))
            .show(ui, |ui| {
                if let Some(error) = &self.error {
                    let colors = crate::ui_appearance::WorkbenchColors::from_palette(palette);
                    ui.horizontal_wrapped(|ui| {
                        crate::icons::Icon::Alert.ui(
                            ui,
                            clip_ui::ui_ext::CONTROL_ICON_SIZE,
                            colors.warning,
                        );
                        ui.colored_label(
                            colors.warning,
                            format!("Observation incomplete; available values retained: {error}"),
                        );
                    });
                }
                if let Some(data) = &self.document.telemetry {
                    super::telemetry::inspector(
                        ui,
                        data,
                        crate::ui_appearance::WorkbenchColors::from_palette(palette),
                        palette,
                    );
                }
                if let Some(cpu) = &self.document.cpu {
                    super::cpu::inspector(
                        ui,
                        cpu,
                        crate::ui_appearance::WorkbenchColors::from_palette(palette),
                        palette,
                    );
                }
                if let Some(storage) = &self.document.storage {
                    super::storage::inspector(ui, storage, palette);
                }
                if let Some(data) = &self.document.numa {
                    super::numa::inspector(
                        ui,
                        data,
                        crate::ui_appearance::WorkbenchColors::from_palette(palette),
                        palette,
                    );
                }
                self.console.show(ui, &self.document, palette);
                self.facts_ui(ui, palette);
                if let Some(topology) = &self.document.topology {
                    ui.heading(&topology.heading);
                    ui.label(&topology.summary);
                    ui.label(format!("Coverage: {}", topology.coverage));
                    for node in &topology.nodes {
                        let parent = node
                            .parent
                            .and_then(|index| topology.nodes.get(index))
                            .map(|node| node.label.as_str())
                            .unwrap_or("Root");
                        ui.label(format!("{parent} → {}", node.label));
                    }
                }
                self.relations_ui(ui, palette)
            })
            .inner;
        match action {
            Some(RelationAction::Inspect(relation)) => self.request_relation(
                relation.target.clone(),
                Some(relation),
                RefreshPolicy::Manual,
            ),
            Some(RelationAction::Browse(relation)) => self.browse(relation),
            None => {}
        }
    }
    fn facts_ui(&self, ui: &mut egui::Ui, palette: &AppPalette) {
        egui::Grid::new("system-facts")
            .min_col_width(0.0)
            .max_col_width(
                ((ui.available_width()
                    - clip_ui::ui_ext::equal_button_width(ui, &["Copy value"], false)
                    - 2. * ui.spacing().item_spacing.x)
                    * 0.5)
                    .max(24.),
            )
            .striped(true)
            .show(ui, |ui| {
                for fact in &self.document.facts {
                    if fact.value.is_none() && fact.outcome == super::model::Outcome::Missing {
                        continue;
                    }
                    ui.add(egui::Label::new(&fact.label).wrap());
                    let display = match &fact.value {
                        Some(value) if fact.retained => {
                            format!("{value} · {} (last observation)", fact.outcome)
                        }
                        Some(value) => value.clone(),
                        None => fact.outcome.to_string(),
                    };
                    ui.add(egui::Label::new(display).wrap())
                        .on_hover_text(format!(
                            "{}\n{} · {}\nObserved {}ms ago · generation {}{}",
                            fact.source.display(),
                            fact.origin,
                            fact.outcome,
                            super::model::now_ms().saturating_sub(fact.observed_ms),
                            fact.observed_generation.map_or_else(
                                || "unknown".into(),
                                |generation| generation.to_string()
                            ),
                            fact.error
                                .as_ref()
                                .map_or(String::new(), |e| format!("\n{e}"))
                        ));
                    if let Some(value) = &fact.value {
                        if ui
                            .add(ButtonRole::Secondary.button("Copy value", palette).small())
                            .clicked()
                        {
                            ui.ctx().copy_text(value.clone());
                        }
                    } else {
                        ui.label("");
                    }
                    ui.end_row();
                }
            });
    }
    fn relations_ui(&self, ui: &mut egui::Ui, palette: &AppPalette) -> Option<RelationAction> {
        if self.document.relations.is_empty() {
            return None;
        }
        clip_ui::ui_ext::section_header(ui, "Related kernel objects", palette);
        let plain = ui.input(|input| {
            !input.modifiers.ctrl && !input.modifiers.shift && !input.modifiers.command
        });
        let mut action = None;
        for relation in &self.document.relations {
            ui.horizontal(|ui| {
                let response = ui
                    .add_enabled_ui(relation.identity.is_some(), |ui| {
                        ui.link(format!(
                            "{} → {}",
                            relation.label,
                            super::super::display_path(&relation.target)
                        ))
                        .interact(egui::Sense::click_and_drag())
                    })
                    .inner;
                if response.drag_started() {
                    response.dnd_set_drag_payload(crate::file_manager::transfers::FileDrag {
                        paths: vec![relation.target.clone()],
                        copy_only: true,
                        context: Default::default(),
                    });
                }
                if response.clicked() && plain {
                    action = Some(if relation.system {
                        RelationAction::Inspect(relation.clone())
                    } else {
                        RelationAction::Browse(relation.clone())
                    });
                }
                if relation.identity.is_none() {
                    response
                        .on_hover_text("Target identity is unavailable; refresh before navigating");
                }
                let label = if relation.directory {
                    "Browse folder"
                } else {
                    "Reveal in folder"
                };
                if ui
                    .add_enabled(
                        relation.identity.is_some() && relation.process_start.is_none(),
                        ButtonRole::Secondary.button(label, palette),
                    )
                    .clicked()
                    && plain
                {
                    action = Some(RelationAction::Browse(relation.clone()));
                }
            });
        }
        action
    }
}

fn fmt_ns_id(id: Option<u64>) -> String {
    id.map_or_else(|| "—".into(), |value| value.to_string())
}

enum RelationAction {
    Inspect(Relation),
    Browse(Relation),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_browser_handoff_keeps_the_console_capture_visible() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("related-file");
        std::fs::write(&path, "fixture").unwrap();
        let relation = Relation::new("Browse fixture", path.clone());
        let mut document = super::super::worker::interface(&path).unwrap();
        document.kind = little_clip_core::kernel_interface::Kind::Character { major: 7, minor: 1 };
        std::fs::remove_file(path).unwrap();
        let mut inspector = Inspector::new(document);
        let capture = "Captured fixture screen";
        inspector.console = super::super::console::Capture::with_test_snapshot(capture.as_bytes());
        inspector.next_delay = Duration::from_secs(30);
        inspector.browse(relation);

        let context = egui::Context::default();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while inspector.browsing.is_some() {
            inspector.poll(&context);
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(inspector.error.is_some());
        assert!(inspector.take_browser_target().is_none());
        let output = clip_ui::test_support::run_frame(&context, Default::default(), |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    inspector
                        .console
                        .show(ui, &inspector.document, &AppPalette::default());
                })
            });
        });
        assert!(output.shapes.iter().any(|shape| matches!(
            &shape.shape,
            egui::Shape::Text(text) if text.galley.text() == capture
        )));
    }

    #[test]
    fn refresh_completion_preserves_original_generation_of_retained_observations() {
        let previous = super::super::retained_provenance_fixture();
        let mut current = previous.clone();
        current.facts[0].retained = true;
        current.facts[0].observed_generation = None;
        current.facts[0].error = Some("refresh failed".into());
        let mut inspector = Inspector::new(previous);
        let jobs = little_clip_core::BackgroundJobs::new(1, 1);
        inspector.pending = Some(Task::start(&jobs, Duration::from_secs(3), move |_| {
            Ok(current)
        }));
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while inspector.pending.is_some() {
            inspector.poll(&egui::Context::default());
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        let fact = &inspector.document.facts[0];
        assert_eq!(fact.observed_generation, Some(40));
        assert_eq!(fact.observed_ms, 123_000);
        assert!(fact.retained);
        assert_eq!(fact.error.as_deref(), Some("refresh failed"));
    }

    #[test]
    fn relationship_drag_emits_a_reference_and_cancels_link_activation() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("related-file");
        std::fs::write(&path, "reference only").unwrap();
        let mut document = super::super::worker::interface(&path).unwrap();
        document.relations = vec![Relation::new("Drag reference", path.clone())];
        let inspector = Inspector::new(document);
        let context = egui::Context::default();
        let mut action = None;
        let mut frame = |events| {
            clip_ui::test_support::run_frame(
                &context,
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    ctx.root_ui(|ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            action = inspector.relations_ui(ui, &AppPalette::default());
                        })
                    });
                },
            )
        };
        let first = frame(vec![]);
        let position = first
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::epaint::Shape::Text(text)
                    if text.galley.text().starts_with("Drag reference") =>
                {
                    Some(text.pos + text.galley.size() * 0.5)
                }
                _ => None,
            })
            .expect("relationship link");
        frame(vec![
            egui::Event::PointerMoved(position),
            egui::Event::PointerButton {
                pos: position,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        let dragged = position + egui::vec2(40.0, 0.0);
        frame(vec![egui::Event::PointerMoved(dragged)]);
        let payload =
            egui::DragAndDrop::payload::<crate::file_manager::transfers::FileDrag>(&context)
                .expect("dragged relationship reference");
        assert_eq!(payload.paths, vec![path]);
        assert!(
            payload.copy_only,
            "inspector references must never advertise a move"
        );
        frame(vec![egui::Event::PointerButton {
            pos: dragged,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        assert!(action.is_none(), "drag release must not navigate");
    }

    #[test]
    fn browser_handoff_rejects_unknown_namespace_and_replaced_parent() {
        let temp = tempfile::tempdir().unwrap();
        let parent = temp.path().join("parent");
        std::fs::create_dir(&parent).unwrap();
        let file = parent.join("file");
        std::fs::File::create(&file).unwrap();
        let cancelled = AtomicBool::new(false);
        let target = BrowserTarget::new(Relation::new("file", file.clone()), &cancelled).unwrap();
        assert!(target.read_directory(&cancelled).is_ok());
        let mut unknown = target.clone();
        unknown.namespace.mount = None;
        assert!(unknown.verify_metadata().unwrap_err().contains("Namespace"));
        // Keep the file's inode alive while replacing only its parent directory.
        let old = temp.path().join("old-parent");
        std::fs::rename(&parent, &old).unwrap();
        std::fs::create_dir(&parent).unwrap();
        std::fs::hard_link(old.join("file"), &file).unwrap();
        assert!(target.read_directory(&cancelled).is_err());
    }

    #[test]
    fn rendered_back_restores_document_error_and_original_fact_provenance() {
        for (document_error, previous_error) in [
            (None, None),
            (
                Some("Attribute observation timed out"),
                Some("Attribute observation timed out"),
            ),
            (None, Some("Refresh response deadline exceeded")),
        ] {
            let previous_error = previous_error.map(str::to_owned);
            let mut previous =
                super::super::worker::interface(std::path::Path::new("/proc/uptime")).unwrap();
            previous.last_error = document_error.map(str::to_owned);
            previous.generation = 41;
            let mut fact = super::super::model::Fact::text(
                "Previous value",
                "retained reading",
                previous.path.clone(),
            );
            fact.observed_ms = 123;
            fact.observed_generation = Some(40);
            fact.retained = true;
            previous.facts = vec![fact];
            previous.relations.clear();
            let mut current = previous.clone();
            current.path = "/proc/version".into();
            current.last_error = Some("Different object's error".into());
            let mut inspector = Inspector::new(current);
            inspector.next_delay = Duration::from_secs(30);
            inspector
                .history
                .push((previous.clone(), previous_error.clone()));
            let context = egui::Context::default();
            let palette =
                crate::ui_appearance::palette(little_clip_core::config::WorkbenchAppearance::Dark);
            let mut close = false;
            let first =
                clip_ui::test_support::run_frame(&context, egui::RawInput::default(), |ctx| {
                    ctx.root_ui(|ui| {
                        egui::CentralPanel::default()
                            .show(ui, |ui| inspector.ui(ui, &mut close, &palette))
                    });
                });
            let position = first
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::epaint::Shape::Text(text)
                        if text.galley.text() == "Back in inspector" =>
                    {
                        Some(text.pos + text.galley.size() * 0.5)
                    }
                    _ => None,
                })
                .expect("rendered inspector Back button");
            for pressed in [true, false] {
                let _ = clip_ui::test_support::run_frame(
                    &context,
                    egui::RawInput {
                        events: vec![
                            egui::Event::PointerMoved(position),
                            egui::Event::PointerButton {
                                pos: position,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                        ..Default::default()
                    },
                    |ctx| {
                        ctx.root_ui(|ui| {
                            egui::CentralPanel::default()
                                .show(ui, |ui| inspector.ui(ui, &mut close, &palette))
                        });
                    },
                );
            }
            assert_eq!(inspector.document.path, previous.path);
            assert_eq!(inspector.error, previous_error);
            assert_eq!(inspector.document.generation, 41);
            assert_eq!(inspector.document.facts[0].observed_ms, 123);
            assert_eq!(inspector.document.facts[0].observed_generation, Some(40));
            assert!(inspector.document.facts[0].retained);
            assert!(inspector.history.is_empty());
            assert_eq!(inspector.next_delay, Duration::from_secs(1));
            assert!(inspector.pending.is_none());
            assert!(inspector.take_browser_target().is_none());
            assert!(!close);
        }
    }
}
