//! Explicit browser searches share one parsed query and background-only admission.
mod actions;
use clip_search::answer;
mod columns;
mod columns_ui;
mod completion;
mod controls;
use clip_search::explanation;
mod explanation_ui;
mod image_order;
use clip_search::policy;
pub(super) use clip_search::query;
use clip_search::reader;
use clip_search::service;
mod settings;
use clip_search::store;
mod ui;

pub(crate) use answer::extraction::run as run_extraction;
pub(crate) use reader::run as run_reader;

use super::{FileManager, filesystem::Directory};
use query::{Operator, Query, Scope, SortField};

pub(super) use actions::{PreviewContext, SourceGuard};

use clip_search::results::Results;

#[derive(Default)]
pub(super) struct Search {
    pub open: bool,
    pub automatic: bool,
    pub literal: bool,
    controls: controls::Controls,
    completion: completion::State,
    pub edit_at: Option<f64>,
    pub draft: String,
    pub focus: bool,
    pub error: Option<String>,
    pub applied: Option<Query>,
    pub(super) here: Option<clip_search::here::HereScope>,
    here_entries: Vec<super::filesystem::Entry>,
    restore: Option<super::Location>,
    restore_sort: Option<super::sorting::Sort>,
    restore_directory: Option<Directory>,
    pub service: Option<service::Service>,
    notifier: Option<clip_search::ChangeNotifier>,
    pub settings: little_clip_core::config::FileSearchConfig,
    pub preferences: settings::Settings,
    request_id: u64,
    pending: bool,
    submitted_at: Option<std::time::Instant>,
    query_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    pub message: String,
    result_order: std::collections::HashMap<std::path::PathBuf, usize>,
    result_pages: usize,
    sources: Option<std::sync::Arc<Vec<reader::SourceRoot>>>,
    preview_context: PreviewContext,
    explanations: explanation::Explanations,
    explanation_id: Option<u64>,
    source_check_started_at: Option<std::time::Instant>,
    matching_count: usize,
    pub images: image_order::ImageOrder,
    pub answers: columns::Columns,
}
impl Search {
    pub(in crate::file_manager) fn is_offline(&self, path: &std::path::Path) -> bool {
        self.sources.is_some()
            && self
                .explanations
                .get(path)
                .is_some_and(|detail| detail.unavailable)
    }
    pub(in crate::file_manager) fn has_offline_results(&self) -> bool {
        self.sources.is_some() && self.explanations.values().any(|detail| detail.unavailable)
    }
    pub(super) fn has_result_sources(&self) -> bool {
        self.sources.is_some()
    }

    pub(super) fn open(&mut self, draft: String) {
        self.open = true;
        self.automatic = false;
        self.literal = false;
        self.edit_at = None;
        self.focus = true;
        self.draft = draft;
        self.error = None;
    }
    fn parse_draft(&self) -> Result<Query, String> {
        if self.automatic {
            Ok(Query::navigation(self.draft.clone()))
        } else if self.literal {
            Query::literal(&self.draft)
        } else {
            Query::parse(&self.draft)
        }
    }
    fn edited(&mut self, now: f64) {
        self.edit_at = Some(now + 0.25);
        self.error = None;
        self.retire_request();
    }

    fn retire_request(&mut self) {
        self.request_id = self.request_id.wrapping_add(1);
        self.pending = false;
        self.submitted_at = None;
        if let Some(cancel) = self.query_cancel.take() {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }

    fn live_submission(&mut self, ctx: &egui::Context) -> bool {
        let Some(deadline) = self.edit_at else {
            return false;
        };
        let delay = deadline - ctx.input(|input| input.time);
        if delay > 0.0 {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(delay));
            return false;
        }
        self.edit_at = None;
        true
    }

    pub(super) fn paginate(&mut self, visible: &mut Vec<usize>) {
        self.matching_count = visible.len();
        if self
            .applied
            .as_ref()
            .is_some_and(|query| matches!(query.operator, Operator::Embedding(_)))
        {
            visible.truncate(self.result_pages.saturating_add(1).saturating_mul(100));
        }
    }

    pub(super) fn uses_worker(&self, query: &Query) -> bool {
        query.scope != Scope::Here
            || self.here.is_some()
            || matches!(
                query.operator,
                Operator::Content(_) | Operator::Embedding(_)
            )
    }
    fn worker_query(&self) -> Option<Query> {
        self.applied
            .as_ref()
            .filter(|query| self.uses_worker(query))
            .cloned()
    }
    fn accept_here_sources(&mut self, sources: &[reader::SourceRoot]) {
        if self
            .applied
            .as_ref()
            .is_some_and(|query| query.scope == Scope::Here)
            && let Some(here) = &mut self.here
        {
            here.accept(sources);
        }
    }
    pub(super) fn filter(
        &self,
        directory: &Directory,
        visible: &mut Vec<usize>,
        families: &[super::sorting::Category],
    ) {
        let Some(query) = &self.applied else { return };
        visible.retain(|index| query.local_rank(&directory.entries[*index]).is_some());
        if let Some(sort) = query
            .sort
            .filter(|sort| matches!(sort.field, SortField::Dhash | SortField::Similarity))
        {
            self.images.order(directory, visible, sort.descending);
        } else if let Some(sort) = super::sorting::for_query(query) {
            sort.apply(directory, visible, Some(families));
        } else if !self.result_order.is_empty() {
            visible.sort_by_key(|index| {
                self.result_order
                    .get(&directory.entries[*index].path)
                    .copied()
                    .unwrap_or(usize::MAX)
            });
        } else {
            visible.sort_by_key(|index| {
                query
                    .local_rank(&directory.entries[*index])
                    .unwrap_or((u8::MAX, usize::MAX))
            });
        }
    }
}
impl FileManager {
    pub(in crate::file_manager) fn apply_search(&mut self) {
        let result = self.search.parse_draft();
        match result {
            Ok(mut query) => {
                if matches!(query.operator, Operator::Answer(_)) {
                    self.add_answer_column(query);
                    return;
                }
                if let Err(error) = self.capture_here_search() {
                    self.search.error = Some(error);
                    return;
                }
                let source = self
                    .search
                    .restore_directory
                    .as_ref()
                    .or(self.directory.as_ref());
                let directory = source.expect("search location validated before query assembly");
                query.resolve_navigation_entries(
                    directory
                        .entries
                        .iter()
                        .chain(self.search.here_entries.iter()),
                    self.show_hidden,
                );
                let selected = self
                    .location()
                    .map(|location| location.selection.clone())
                    .unwrap_or_default();
                if let Err(error) = self.search.images.begin(
                    &query,
                    directory
                        .entries
                        .iter()
                        .chain(self.search.here_entries.iter()),
                    &selected,
                ) {
                    self.search.error = Some(error);
                    return;
                }
                self.search.answers.cancel_pending();
                if query.sort.is_some()
                    && let Some(folder) = self.search.answers.current_mut()
                {
                    folder.sort = None;
                }
                self.search.retire_request();
                self.search.result_order.clear();
                self.search.result_pages = 0;
                if self.search.restore.is_none() {
                    self.search.restore = self.location().cloned();
                    self.search.restore_sort = Some(self.sort);
                }
                if let Some(sort) = super::sorting::for_query(&query) {
                    self.sort = sort;
                }
                let remote = self.search.uses_worker(&query);
                if remote {
                    if self.search.restore_directory.is_none() {
                        self.search.restore_directory = self.directory.clone();
                    }
                    if let Err(error) = self.submit_search(&query) {
                        self.search.error = Some(error);
                        return;
                    }
                } else {
                    self.search.sources = None;
                    self.search.explanations.clear();
                    self.search.message.clear();
                    if let Some(directory) = self.search.restore_directory.take() {
                        self.directory = Some(directory);
                    }
                }
                self.search.applied = Some(query);
                self.search.error = None;
                self.error = None;
                self.failed = None;
                self.rebuild_visible();
                self.select_navigation_result();
                self.restore_scroll = true;
            }
            Err(error) => self.search.error = Some(error),
        }
    }
    /// Refresh accepted results without adopting an unfinished or invalid draft.
    pub(in crate::file_manager) fn refresh_search_results(&mut self) -> bool {
        let Some(query) = self.search.worker_query() else {
            return false;
        };
        self.error = None;
        self.failed = None;
        self.search.retire_request();
        if let Err(error) = self.submit_search(&query) {
            self.search.error = Some(error);
        }
        true
    }

    pub(super) fn refresh_search_policy(&mut self, available: bool) -> bool {
        let Some(query) = self.search.worker_query() else {
            return false;
        };
        self.search.retire_request();
        self.search.result_order.clear();
        self.search.explanations.clear();
        self.search.explanation_id = None;
        self.search.source_check_started_at = None;
        self.open_file = None;
        if self.search.parse_draft().is_ok() {
            self.search.error = None;
        }
        // Keep the empty result view guarded until the search repopulates it.
        self.search.sources = Some(std::sync::Arc::new(Vec::new()));
        self.set_search_entries(Vec::new());
        self.sync_preview_context();
        self.rebuild_visible();
        self.search.message = "Waiting for a current drive indexing policy.".into();
        if available && let Err(error) = self.submit_search(&query) {
            self.search.message.clear();
            self.search.error = Some(error);
        }
        true
    }

    fn set_search_entries(&mut self, entries: Vec<super::filesystem::Entry>) {
        self.directory = Some(Directory {
            object: None,
            mount: self
                .search
                .restore_directory
                .as_ref()
                .filter(|directory| directory.path == self.path())
                .and_then(|directory| directory.mount),
            entries,
            system: false,
            path: self.path().into(),
            skipped: 0,
            signature: 0,
        });
    }

    fn capture_here_search(&mut self) -> Result<(), String> {
        let directory = self
            .search
            .restore_directory
            .as_ref()
            .or(self.directory.as_ref())
            .ok_or("Open a folder before searching")?;
        if self.search.has_result_sources() {
            return Ok(());
        }
        let (scope, entries) = self
            .containers
            .search_scope(directory, self.show_hidden)?
            .map_or((None, Vec::new()), |(scope, entries)| {
                (Some(scope), entries)
            });
        self.search.here = scope;
        self.search.here_entries = entries;
        Ok(())
    }
    fn submit_search(&mut self, query: &Query) -> Result<(), String> {
        let submitted_at = std::time::Instant::now();
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.search.query_cancel = Some(cancel.clone());
        let command = service::Command::Search {
            id: self.search.request_id,
            path: self.path().into(),
            query: query.clone(),
            here: (query.scope == Scope::Here)
                .then(|| self.search.here.clone())
                .flatten(),
            hidden: self.show_hidden,
            cancel,
        };
        self.search_service()?.send(command)?;
        self.search.pending = true;
        self.search.submitted_at = Some(submitted_at);
        self.search.message = "Searching…".into();
        Ok(())
    }

    fn add_answer_column(&mut self, query: Query) {
        let result = self
            .directory
            .as_ref()
            .ok_or_else(|| "Open a folder before adding an answer column".to_owned())
            .and_then(|directory| self.search.answers.submit(directory, &self.visible, query));
        if result.is_ok() {
            self.set_view(super::BrowserView::List);
        }
        self.search.error = result.err();
    }
    pub(in crate::file_manager) fn close_search(&mut self) {
        if let Some(cancel) = self.search.query_cancel.take() {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        let restore = self.search.restore.take();
        if let Some(sort) = self.search.restore_sort.take() {
            self.sort = sort;
        }
        if let Some(directory) = self.search.restore_directory.take() {
            self.directory = Some(directory);
        }
        self.search.images.retire();
        self.search = Search {
            images: std::mem::take(&mut self.search.images),
            answers: std::mem::take(&mut self.search.answers),
            service: self.search.service.take(),
            settings: self.search.settings.clone(),
            preferences: std::mem::take(&mut self.search.preferences),
            request_id: self.search.request_id.wrapping_add(1),
            ..Default::default()
        };
        if let (Some(restore), Some(location)) = (restore, self.location_mut())
            && restore.path == location.path
        {
            *location = restore;
        }
        self.rebuild_visible();
        if let Some(anchor) = self.location().and_then(|l| l.scroll_anchor.clone()) {
            self.restore_list_anchor(Some(anchor));
        }
        self.restore_scroll = true;
    }
    pub(in crate::file_manager) fn search_service(&mut self) -> Result<&service::Service, String> {
        if self.search.service.is_none() {
            self.search.service = Some(service::Service::start(
                &self.home,
                self.search.settings.clone(),
            )?);
        }
        Ok(self.search.service.as_ref().unwrap())
    }
    pub(in crate::file_manager) fn tick_search(&mut self, jobs: &little_clip_core::BackgroundJobs) {
        self.tick_answer_columns();
        let clear_results = if let Some(service) = &self.search.service {
            let mut snapshot = service.snapshot();
            self.search.settings = snapshot.settings.clone();
            snapshot.clear_results.take()
        } else {
            None
        };
        match clear_results {
            Some(service::ResultReset::Scope) => {
                self.search.answers.invalidate();
                self.stop_previews();
                self.close_search();
            }
            Some(service::ResultReset::Semantic)
                if self
                    .search
                    .applied
                    .as_ref()
                    .is_some_and(|query| matches!(query.operator, Operator::Embedding(_))) =>
            {
                self.close_search();
            }
            _ => {}
        }
        if let Some(directory) = &self.directory {
            let origin = self.search.restore_directory.as_ref().unwrap_or(directory);
            let (changed, error) = self.search.images.tick(
                directory,
                origin.entries.iter().chain(self.search.here_entries.iter()),
                &self.visible,
                &self.previews,
                jobs,
            );
            if let Some(error) = error {
                self.search.error = Some(error);
            }
            if changed {
                let anchor = self.list_anchor();
                self.rebuild_visible();
                self.restore_list_anchor_smooth(anchor);
            }
        }
        let result = self
            .search
            .service
            .as_ref()
            .and_then(|service| service.snapshot().result.take());
        let Some(result) = result else { return };
        if result.id != self.search.request_id || !self.search.pending {
            return;
        }
        self.search.pending = !result.complete;
        let succeeded = result.result.is_ok();
        match result.result {
            Ok(Results {
                entries,
                message,
                sources,
                explanations,
            }) => {
                self.search.accept_here_sources(&sources);
                self.search.explanations = explanations;
                self.search.explanation_id = Some(result.id);
                self.search.source_check_started_at = self.search.submitted_at;
                self.search.sources = Some(std::sync::Arc::new(sources));
                if self.search.has_offline_results() {
                    self.search.images.retire();
                }
                self.search.result_order = entries
                    .iter()
                    .enumerate()
                    .map(|(i, entry)| (entry.path.clone(), i))
                    .collect();
                self.search.message = message;
                self.set_search_entries(entries);
                self.rebuild_visible();
                self.select_navigation_result();
                self.restore_scroll = true;
            }
            Err(error) => self.search.error = Some(error),
        }
        // Only diagnostic counts/timings: never log query text, answers or paths.
        // Measure through UI acceptance and sorting, not GPU frame presentation.
        if let Some(submitted_at) = self.search.submitted_at {
            tracing::debug!(target: "little_clip_search_timing",
                request_id = result.id,
                complete = result.complete,
                succeeded,
                elapsed_ms = submitted_at.elapsed().as_secs_f64() * 1000.0,
                entries = self.directory.as_ref().map_or(0, |directory| directory.entries.len()),
                "search results accepted");
        }
        if result.complete {
            self.search.submitted_at = None;
        }
    }
    fn select_navigation_result(&mut self) {
        if !self.search.automatic {
            return;
        }
        let first = self.directory.as_ref().and_then(|directory| {
            self.visible
                .first()
                .map(|index| directory.entries[*index].path.clone())
        });
        if let Some(path) = first {
            self.select(path);
            self.reveal_selection = true;
        }
    }

    fn tick_answer_columns(&mut self) {
        let (results, pipeline) = self
            .search
            .service
            .as_ref()
            .map(|service| {
                let mut snapshot = service.snapshot();
                (
                    snapshot.answers.drain(..).collect::<Vec<_>>(),
                    snapshot.answer_pipeline.clone(),
                )
            })
            .unwrap_or_default();
        let mut changed = self.search.answers.observe_pipeline(pipeline);
        for result in results {
            changed |= self.search.answers.accept(result);
        }
        if changed {
            let anchor = self.list_anchor();
            self.rebuild_visible();
            self.restore_list_anchor_smooth(anchor);
        }
        if self.pending.is_some()
            || self.search.pending
            || self
                .search
                .service
                .as_ref()
                .is_some_and(service::Service::maintenance_busy)
        {
            self.search.answers.cancel_pending();
            return;
        }
        let Some(directory) = &self.directory else {
            return;
        };
        if let Some(job) = self.search.answers.next(directory)
            && let Err(error) = self
                .search_service()
                .and_then(|service| service.send(service::Command::Answer(Box::new(job))))
        {
            self.search.answers.cancel_pending();
            self.search.error = Some(error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_manager::{Navigation, filesystem::read_directory};
    use std::sync::atomic::AtomicBool;

    use clip_search::service::{Command, SearchProgress, test_support::queued_service};
    use std::{
        path::PathBuf,
        sync::{Arc, atomic::AtomicU64},
    };
    #[test]
    fn pending_search_paints_progress_only_for_its_current_request() {
        let (service, _receiver) = queued_service();
        service.snapshot().progress = Some(SearchProgress {
            id: 7,
            checked: Arc::new(AtomicU64::new(4500)),
        });
        let directory = tempfile::tempdir().unwrap();
        let mut manager = crate::file_manager::FileManager::new(directory.path().into());
        manager.search.service = Some(service);
        manager.search.open = true;
        manager.search.draft = ":emb:\"abstract meaning\"".into();
        let ctx = egui::Context::default();
        for (request, pending, expected) in [(7, true, true), (8, true, false), (7, false, false)] {
            manager.search.request_id = request;
            manager.search.pending = pending;
            let output = clip_ui::test_support::run_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280.0, 800.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    ctx.root_ui(|ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            manager.search_ui(ui, &little_clip_core::palette::AppPalette::default())
                        })
                    });
                },
            );
            let painted = output.shapes.iter().any(|shape| matches!(&shape.shape,
                egui::Shape::Text(text) if text.galley.text().contains("4500 indexed parts checked")));
            assert_eq!(painted, expected, "request {request}, pending {pending}");
        }
    }

    #[test]
    fn accepted_maintenance_blocks_close_before_worker_dispatch() {
        let (service, _receiver) = queued_service();
        service
            .send(Command::Backup(PathBuf::from("/unused/backup.sqlite")))
            .unwrap();
        assert!(service.maintenance_busy());
        assert!(service.send(Command::Clear).is_err());
        let directory = tempfile::tempdir().unwrap();
        let mut manager = crate::file_manager::FileManager::new(directory.path().into());
        manager.search.service = Some(service);
        assert!(manager.filesystem_busy());
    }
    #[test]
    fn partial_answer_sort_keeps_selection_counts_and_prior_ties_as_cells_complete() {
        let root = tempfile::tempdir().unwrap();
        for name in ["a.txt", "b.txt", "c.txt", "d.txt"] {
            std::fs::write(root.path().join(name), "Fixture text.").unwrap();
        }
        let directory = read_directory(root.path(), &AtomicBool::new(false)).unwrap();
        let mut manager = FileManager::new(root.path().into());
        manager.pending = None;
        manager.commit(directory, Navigation::New);
        let selected = root.path().join("c.txt");
        manager.select(selected.clone());
        manager.search.draft = ":q:\"Does this mention a fixture?\";type:boolean".into();
        manager.apply_search();
        assert!(manager.search.error.is_none());
        let id = manager.search.answers.current().unwrap().columns[0].id;
        manager.search.answers.current_mut().unwrap().sort = Some((id, false));
        let directory = manager.directory.as_ref().unwrap();
        manager.search.answers.priority = ["b.txt", "a.txt", "c.txt", "d.txt"]
            .map(|name| {
                directory
                    .entries
                    .iter()
                    .position(|entry| entry.name == name)
                    .unwrap()
            })
            .to_vec();
        for (finished, state) in [
            answer::State::Value(answer::Value::Boolean(false), "false".into()),
            answer::State::Value(answer::Value::Boolean(true), "true".into()),
            answer::State::NotApplicable,
            answer::State::Value(answer::Value::Boolean(false), "false".into()),
        ]
        .into_iter()
        .enumerate()
        {
            let job = manager
                .search
                .answers
                .next(manager.directory.as_ref().unwrap())
                .unwrap();
            assert!(manager.search.answers.accept(service::AnswerResult {
                id: job.id,
                answer: answer::Answer::status(state, "Fixture"),
            }));
            manager.rebuild_visible();
            let column = &manager.search.answers.current().unwrap().columns[0];
            assert_eq!((column.finished, column.total), (finished + 1, 4));
            assert_eq!(
                manager.location().unwrap().selected.as_ref(),
                Some(&selected)
            );
            assert!(manager.location().unwrap().selection.contains(&selected));
            let names = crate::file_manager::tests::visible_names(&manager);
            assert_eq!(
                names,
                if finished == 3 {
                    vec!["b.txt", "d.txt", "a.txt", "c.txt"]
                } else {
                    vec!["b.txt", "a.txt", "c.txt", "d.txt"]
                }
            );
        }
        for (descending, expected) in [
            (true, ["a.txt", "b.txt", "d.txt", "c.txt"]),
            (false, ["b.txt", "d.txt", "a.txt", "c.txt"]),
        ] {
            manager.search.answers.current_mut().unwrap().sort = Some((id, descending));
            manager.rebuild_visible();
            let names = crate::file_manager::tests::visible_names(&manager);
            assert_eq!(names, expected);
            assert_eq!(
                manager.location().unwrap().selected.as_ref(),
                Some(&selected)
            );
        }
    }
    #[test]
    fn refresh_repeats_accepted_remote_query_without_adopting_invalid_draft() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("notes.txt"), "hello").unwrap();
        let directory = read_directory(folder.path(), &AtomicBool::new(false)).unwrap();
        let mut manager = FileManager::new(folder.path().into());
        manager.pending = None;
        manager.commit(directory, Navigation::New);
        manager.search.draft = ":*.txt notes;scope:recursive".into();
        manager.apply_search();
        let previous = manager.search.query_cancel.as_ref().unwrap().clone();
        let request_id = manager.search.request_id;
        manager.search.draft = ":invalid:".into();
        manager.search.error = Some("Invalid draft".into());
        manager.error = Some("An earlier launch failed".into());
        manager.refresh();
        assert!(manager.error.is_none());
        assert!(previous.load(std::sync::atomic::Ordering::Relaxed));
        assert!(manager.search.request_id > request_id);
        assert!(manager.search.pending);
        assert!(manager.search.submitted_at.is_some());
        assert!(
            manager.pending.is_none(),
            "must not submit an ordinary directory read"
        );
        assert_eq!(manager.search.applied.as_ref().unwrap().name, "notes");
        assert_eq!(
            manager.search.applied.as_ref().unwrap().scope,
            Scope::Recursive
        );
        assert_eq!(manager.search.draft, ":invalid:");
        assert_eq!(manager.search.error.as_deref(), Some("Invalid draft"));
        manager.close_search();
        assert!(manager.search.submitted_at.is_none());
    }

    #[test]
    fn drive_policy_refresh_retires_old_results_and_resumes_the_accepted_query() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("notes.txt");
        std::fs::write(&path, "owned content").unwrap();
        let original = read_directory(folder.path(), &AtomicBool::new(false)).unwrap();
        let entry = original.entries[0].clone();
        let root = reader::SourceRoot::capture(folder.path()).unwrap();
        let mut manager = FileManager::new(folder.path().into());
        manager.pending = None;
        manager.commit(original, Navigation::New);
        manager.select(path.clone());
        let (service, commands) = queued_service();
        manager.search.service = Some(service);
        manager.search.open = true;
        manager.search.draft = ":*.txt notes;scope:recursive".into();
        manager.apply_search();
        let Command::Search {
            id: old, cancel, ..
        } = commands.try_recv().unwrap()
        else {
            panic!("expected the original search request");
        };
        let result = |id, entries: Vec<super::super::filesystem::Entry>| {
            let explanations = entries
                .iter()
                .map(|entry| {
                    (
                        entry.path.clone(),
                        explanation::Explanation {
                            passages: vec![explanation::Passage {
                                kind: "Literal".into(),
                                location: "Line 1".into(),
                                text: "owned content".into(),
                            }],
                            ..Default::default()
                        },
                    )
                })
                .collect();
            service::SearchResult {
                id,
                complete: true,
                result: Ok(Results {
                    entries,
                    explanations,
                    sources: vec![root.clone()],
                    message: "Owned fixture".into(),
                }),
            }
        };
        let jobs = little_clip_core::BackgroundJobs::new(1, 2);
        let snapshot = manager.search.service.as_ref().unwrap().snapshot.clone();
        snapshot.lock().unwrap().result = Some(result(old, vec![entry.clone()]));
        manager.tick_search(&jobs);
        manager.sync_preview_context();
        assert!(manager.search.explanations.contains_key(&path));
        assert!(manager.search_source_guard(&path).is_some());
        manager.open_file = Some(path.clone());
        manager.search.draft = ":invalid:".into();
        manager.search.error = Some("Invalid draft".into());

        assert!(manager.refresh_search_policy(false));
        assert!(cancel.load(std::sync::atomic::Ordering::Relaxed));
        assert!(manager.visible.is_empty());
        assert!(manager.search.explanations.is_empty());
        assert!(manager.search_source_guard(&path).is_none());
        assert!(manager.open_file.is_none());
        assert!(!manager.search.pending);
        assert!(commands.try_recv().is_err());

        assert!(manager.refresh_search_policy(true));
        let Command::Search {
            id: current, query, ..
        } = commands.try_recv().unwrap()
        else {
            panic!("expected the replacement search request");
        };
        assert_ne!(current, old);
        assert_eq!(query.name, "notes");
        assert_eq!(query.scope, Scope::Recursive);
        assert_eq!(manager.search.draft, ":invalid:");
        assert_eq!(manager.search.error.as_deref(), Some("Invalid draft"));
        snapshot.lock().unwrap().result = Some(result(old, vec![entry]));
        manager.tick_search(&jobs);
        assert!(manager.search.pending);
        assert!(manager.visible.is_empty());
        assert!(manager.search.explanations.is_empty());

        snapshot.lock().unwrap().result = Some(result(current, Vec::new()));
        manager.tick_search(&jobs);
        assert!(!manager.search.pending);
        assert!(manager.visible.is_empty());
        manager.close_search();
        assert_eq!(manager.location().unwrap().selected.as_ref(), Some(&path));
        assert_eq!(manager.visible.len(), 1);
    }

    #[test]
    fn named_search_controls_submit_and_clear_a_filename_filter() {
        use egui_kittest::{Harness, kittest::Queryable};

        let folder = tempfile::tempdir().unwrap();
        for name in ["Alpha.txt", "Beta.txt"] {
            std::fs::write(folder.path().join(name), "Owned fixture.").unwrap();
        }
        let mut manager = FileManager::new(folder.path().into());
        manager.pending = None;
        manager.commit(
            read_directory(folder.path(), &AtomicBool::new(false)).unwrap(),
            Navigation::New,
        );
        manager.search.open = true;

        let palette = little_clip_core::palette::AppPalette::default();
        let mut harness = Harness::builder()
            .with_size([900.0, 480.0])
            .with_context_setup(clip_ui::ui_ext::configure_workbench_style)
            .build_ui_state(|ui, manager| manager.search_ui(ui, &palette), manager);

        harness
            .get_by_role_and_label(egui::Role::TextInput, "Find")
            .click();
        harness.event(egui::Event::Paste("Alpha".into()));
        harness.run();
        harness.get_by_label("Search").click();
        harness.run();
        assert_eq!(harness.state().visible.len(), 1);
        assert_eq!(
            harness.state().search.applied.as_ref().unwrap().name,
            "Alpha"
        );
        assert!(harness.state().search.service.is_none());

        harness.get_by_label("Close").click();
        harness.run();
        assert!(!harness.state().search.open);
        assert_eq!(harness.state().visible.len(), 2);
    }

    #[test]
    fn find_paste_and_enter_in_one_frame_submit_new_and_replacement_queries() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["Alpha.txt", "Beta.txt"] {
            std::fs::write(folder.path().join(name), "Owned fixture.").unwrap();
        }
        let mut manager = FileManager::new(folder.path().into());
        manager.pending = None;
        manager.commit(
            read_directory(folder.path(), &AtomicBool::new(false)).unwrap(),
            Navigation::New,
        );
        let ctx = egui::Context::default();
        let key = |key, mut modifiers: egui::Modifiers| {
            modifiers.command = modifiers.ctrl; // Native Linux clipboard/select-all mapping.
            egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }
        };
        for name in ["Alpha", "Beta"] {
            let command = format!(":*.txt {name}");
            let _ = clip_ui::test_support::run_frame(
                &ctx,
                egui::RawInput {
                    events: vec![
                        key(egui::Key::F, egui::Modifiers::CTRL),
                        key(egui::Key::A, egui::Modifiers::CTRL),
                        egui::Event::Paste(command.clone()),
                        key(egui::Key::Enter, egui::Modifiers::NONE),
                    ],
                    ..Default::default()
                },
                |ctx| {
                    ctx.memory_mut(|memory| {
                        memory.request_focus(crate::file_manager::ui::list_id())
                    });
                    assert!(manager.search_navigation_keys(ctx));
                    ctx.root_ui(|ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            manager.search_ui(ui, &little_clip_core::palette::AppPalette::default())
                        })
                    });
                },
            );
            assert_eq!(manager.search.draft, command);
            assert_eq!(manager.search.applied.as_ref().unwrap().name, name);
            assert_eq!(manager.visible.len(), 1);
            assert!(
                manager.search.service.is_none(),
                "Name search must not create an index service"
            );
        }
    }

    #[test]
    fn explicit_find_reenters_command_mode_from_automatic_input_but_not_other_editors() {
        let folder = tempfile::tempdir().unwrap();
        let mut manager = FileManager::new(folder.path().into());
        let ctx = egui::Context::default();
        for (focus, allowed) in [
            (ui::input_id(), true),
            (egui::Id::unique("other-editor"), false),
        ] {
            manager.search.open = true;
            manager.search.automatic = true;
            manager.search.focus = false;
            manager.search.draft = "ordinary literal".into();
            let _ = clip_ui::test_support::run_frame(
                &ctx,
                egui::RawInput {
                    events: [egui::Event::ModifiersChanged(egui::Modifiers::CTRL)]
                        .into_iter()
                        .chain(vec![egui::Event::Key {
                            key: egui::Key::F,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: egui::Modifiers::CTRL,
                        }])
                        .collect(),
                    ..Default::default()
                },
                |ctx| {
                    ctx.memory_mut(|memory| memory.request_focus(focus));
                    assert_eq!(manager.search_navigation_keys(ctx), allowed);
                },
            );
            assert_eq!(manager.search.automatic, !allowed);
            assert_eq!(manager.search.draft, "ordinary literal");
            assert!(
                manager.search.service.is_none(),
                "Focusing search must not execute it"
            );
        }
    }

    #[test]
    fn metadata_search_keeps_invalid_drafts_and_restores_browser_selection() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("Foo_2.jpg"), vec![0; 1500]).unwrap();
        std::fs::write(folder.path().join("old_foo.jpg"), vec![0; 1500]).unwrap();
        std::fs::write(folder.path().join("foo_10.svg"), vec![0; 1500]).unwrap();
        std::fs::create_dir(folder.path().join("folder")).unwrap();
        let directory = read_directory(folder.path(), &AtomicBool::new(false)).unwrap();
        let mut manager = FileManager::new(folder.path().into());
        manager.commit(directory, Navigation::New);
        manager.select(folder.path().join("foo_10.svg"));
        manager.location_mut().unwrap().scroll = 170.0;
        manager.search.draft = ":1KB-2KiB,image,!*.svg foo".into();
        manager.apply_search();
        assert!(manager.search.error.is_none());
        let names = || {
            manager
                .visible
                .iter()
                .map(|&i| manager.directory.as_ref().unwrap().entries[i].name.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(names(), ["Foo_2.jpg", "old_foo.jpg"]);
        manager.search.draft = ":unknown".into();
        manager.apply_search();
        assert!(manager.search.error.is_some());
        assert_eq!(manager.visible.len(), 2);
        manager.close_search();
        assert_eq!(manager.visible.len(), 4);
        assert_eq!(
            manager.location().unwrap().selected,
            Some(folder.path().join("foo_10.svg"))
        );
        assert_eq!(manager.location().unwrap().scroll, 170.0);
    }

    #[test]
    fn changing_automatic_query_cancels_its_previous_work_and_restores_selection() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("report.txt");
        std::fs::write(&path, "text").unwrap();
        let directory = read_directory(folder.path(), &AtomicBool::new(false)).unwrap();
        let mut manager = FileManager::new(folder.path().into());
        manager.commit(directory, Navigation::New);
        manager.select(path.clone());
        manager.search.open("reprot".into());
        manager.search.automatic = true;
        let cancel = std::sync::Arc::new(AtomicBool::new(false));
        manager.search.query_cancel = Some(cancel.clone());
        manager.apply_search();
        assert!(cancel.load(std::sync::atomic::Ordering::Relaxed));
        assert_eq!(manager.search.applied.as_ref().unwrap().scope, Scope::Here);
        assert_eq!(manager.location().unwrap().selected, Some(path.clone()));
        let close_cancel = std::sync::Arc::new(AtomicBool::new(false));
        manager.search.query_cancel = Some(close_cancel.clone());
        manager.close_search();
        assert!(close_cancel.load(std::sync::atomic::Ordering::Relaxed));
        assert_eq!(manager.location().unwrap().selected, Some(path));
    }

    #[test]
    fn live_edit_retires_pending_result_before_debounced_submission() {
        let cancel = std::sync::Arc::new(AtomicBool::new(false));
        let mut search = Search {
            automatic: true,
            request_id: 42,
            pending: true,
            query_cancel: Some(cancel.clone()),
            ..Search::default()
        };
        search.edited(10.0);
        assert!(cancel.load(std::sync::atomic::Ordering::Relaxed));
        assert!(!search.pending);
        assert_eq!(search.request_id, 43);
        search.edited(10.1);
        let ctx = egui::Context::default();
        for (time, expected) in [(10.3, false), (10.36, true), (10.4, false)] {
            let _ = clip_ui::test_support::run_frame(
                &ctx,
                egui::RawInput {
                    time: Some(time),
                    ..Default::default()
                },
                |ctx| {
                    assert_eq!(search.live_submission(ctx), expected);
                },
            );
        }
    }

    #[test]
    fn unknown_creation_time_and_directory_sizes_do_not_match_negations() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("foo.txt"), "hello").unwrap();
        let mut directory = read_directory(folder.path(), &AtomicBool::new(false)).unwrap();
        let entry = &mut directory.entries[0];
        entry.created_time = None;
        for command in [":created:>=2020-01-01", ":!created:>=2020-01-01"] {
            assert!(!Query::parse(command).unwrap().metadata_matches(entry));
        }
        entry.directory = true;
        assert!(!Query::parse(":!>=1KB").unwrap().metadata_matches(entry));

        // A broken target gives real unknown metadata. Its basename remains
        // known, but neither a family nor its negation can classify it.
        std::os::unix::fs::symlink("missing-target", folder.path().join("broken.jpg")).unwrap();
        let directory = read_directory(folder.path(), &AtomicBool::new(false)).unwrap();
        let broken = directory
            .entries
            .iter()
            .find(|entry| entry.name == "broken.jpg")
            .unwrap();
        assert!(broken.warning.is_some());
        for family in [
            "image", "audio", "video", "document", "pdf", "folder", "file",
        ] {
            for prefix in ["", "!"] {
                assert!(
                    !Query::parse(&format!(":{prefix}{family}"))
                        .unwrap()
                        .metadata_matches(broken)
                );
            }
        }
        assert!(Query::parse(":*.jpg").unwrap().metadata_matches(broken));
    }
    #[test]
    fn semantic_pages_follow_whole_window_sort_and_other_searches_stay_unpaged() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("seed.txt"), "text").unwrap();
        let mut directory = read_directory(folder.path(), &AtomicBool::new(false)).unwrap();
        let seed = directory.entries[0].clone();
        directory.entries = (0..205)
            .map(|i| {
                let mut entry = seed.clone();
                entry.name = format!("file{i}.txt");
                entry.path = folder.path().join(&entry.name);
                entry.size_bytes = i;
                entry
            })
            .collect();
        let mut manager = FileManager::new(folder.path().into());
        manager.commit(directory, Navigation::New);
        manager.search.applied = Some(Query::parse(r#":emb:"test""#).unwrap());
        manager.search.result_order = (0..205)
            .map(|i| (folder.path().join(format!("file{i}.txt")), 204 - i))
            .collect();
        manager.rebuild_visible();
        assert_eq!(manager.visible.len(), 100);
        assert_eq!(manager.search.matching_count, 205);
        assert_eq!(
            manager.directory.as_ref().unwrap().entries[manager.visible[0]].name,
            "file204.txt"
        );
        manager.search.result_pages = 1;
        manager.rebuild_visible();
        assert_eq!(manager.visible.len(), 200);
        manager.search.result_pages = 2;
        manager.rebuild_visible();
        assert_eq!(manager.visible.len(), 205);
        manager.search.result_pages = 0;
        manager.search.applied = Some(Query::parse(r#":emb:"test";sort:size:asc"#).unwrap());
        manager.rebuild_visible();
        assert_eq!(manager.visible.len(), 100);
        let directory = manager.directory.as_ref().unwrap();
        assert_eq!(directory.entries[manager.visible[0]].size_bytes, 0);
        assert_eq!(
            directory.entries[*manager.visible.last().unwrap()].size_bytes,
            99
        );
        manager.search.applied = Some(Query::parse("file").unwrap());
        manager.rebuild_visible();
        assert_eq!(manager.visible.len(), 205);
    }

    #[test]
    fn semantic_order_survives_rebuild_and_closing_cancels_the_request() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["a.txt", "z.txt"] {
            std::fs::write(folder.path().join(name), "text").unwrap();
        }
        let directory = read_directory(folder.path(), &AtomicBool::new(false)).unwrap();
        let mut manager = FileManager::new(folder.path().into());
        manager.commit(directory.clone(), Navigation::New);
        manager.search.restore_directory = Some(directory);
        manager.search.applied = Some(Query::parse(":emb:\"test\"").unwrap());
        manager
            .search
            .result_order
            .insert(folder.path().join("z.txt"), 0);
        manager
            .search
            .result_order
            .insert(folder.path().join("a.txt"), 1);
        let cancel = std::sync::Arc::new(AtomicBool::new(false));
        manager.search.query_cancel = Some(cancel.clone());
        manager.rebuild_visible();
        assert_eq!(
            manager.directory.as_ref().unwrap().entries[manager.visible[0]].name,
            "z.txt"
        );
        manager.sort_by(crate::file_manager::sorting::Column::Name);
        assert!(
            !manager.sort.descending,
            "The first header click replaces relevance with ascending name order"
        );
        assert_eq!(
            manager.directory.as_ref().unwrap().entries[manager.visible[0]].name,
            "a.txt"
        );
        manager.close_search();
        assert!(cancel.load(std::sync::atomic::Ordering::Relaxed));
        assert_eq!(
            manager.directory.as_ref().unwrap().entries[manager.visible[0]].name,
            "a.txt"
        );
    }
    #[test]
    fn expanded_search_without_a_location_reports_an_error_before_service_admission() {
        let mut manager = FileManager::default();
        manager.search.open(":*.txt;scope:here".into());
        manager.apply_search();
        assert!(
            manager
                .search
                .error
                .as_deref()
                .unwrap()
                .contains("Open a folder")
        );
        assert!(manager.search.service.is_none());
        assert!(manager.search.applied.is_none());
    }
}
