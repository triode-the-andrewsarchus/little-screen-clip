use super::{
    Document, Relation,
    cache::{self, RefreshPolicy},
    details, jobs,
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
    history: Vec<(Document, Option<String>, details::View)>,
    view: details::View,
    automatic: bool,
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
            view: details::View::new(&document),
            document,
            history: Vec::new(),
            automatic: false,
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
        self.automatic = policy == RefreshPolicy::Inspector;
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
                        self.view.comparison.interrupt();
                        self.history.push((
                            self.document.clone(),
                            self.error.clone(),
                            std::mem::replace(&mut self.view, details::View::new(&document)),
                        ));
                        if self.history.len() > 64 {
                            self.history.remove(0);
                        }
                    } else {
                        self.view.comparison.refresh(&self.document, &document);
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
                    self.view.comparison.interrupt();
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
        if !self.view.paused
            && self.pending.is_none()
            && self.browsing.is_none()
            && self.browser_target.is_none()
            && self.refreshed.elapsed() >= self.next_delay
        {
            self.request(self.document.path.clone(), RefreshPolicy::Inspector);
        }
        ctx.request_repaint_after(Duration::from_secs(1));
    }
    fn header(&mut self, ui: &mut egui::Ui, palette: &AppPalette) {
        let doc = &self.document;
        let colors = crate::ui_appearance::WorkbenchColors::from_palette(palette);
        let age = Duration::from_millis(super::model::now_ms().saturating_sub(doc.observed_ms));
        let time = details::local_time(doc.observed_ms);
        let status = doc
            .observation_status(age, Duration::from_secs(2))
            .or_else(|| doc.has_retained_values().then_some("Includes last values"));
        let color = if self.view.paused || status.is_some() {
            colors.warning
        } else {
            colors.text_secondary
        };
        let label = match (self.view.paused, status) {
            (true, Some("Last observation") | None) => "Paused".into(),
            (true, Some(warning)) => format!("Paused · {warning}"),
            (false, warning) => warning.unwrap_or("Read-only").to_owned(),
        };
        let stamp = format!("{label} · {time} · {}s ago", age.as_secs());
        // Keep the row height and the namespace button steady as the reading
        // ages. Otherwise a transient warning can move the target of a click.
        let width = ui.available_width();
        let inline = width >= 552.;
        let reserve = (width - 196.).clamp(356., 510.);
        let path_width = if inline { width - reserve } else { width };
        let status_width = if inline {
            reserve - ui.spacing().item_spacing.x
        } else {
            width
        };
        ui.horizontal_wrapped(|ui| {
            ui.allocate_ui(egui::vec2(path_width, 22.), |ui| {
                ui.set_width(path_width);
                ui.horizontal(|ui| {
                    if let Some(exact) = doc.path.to_str() {
                        details::copy(ui, exact, "Copy path", palette);
                    }
                    details::path_label(ui, &super::super::display_path(&doc.path), false);
                });
            });
            ui.allocate_ui_with_layout(
                egui::vec2(status_width, 22.),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    clip_ui::buttons::toggle(ui, &mut self.view.namespace, "Namespace view")
                        .on_hover_text("Mount, process, network and cgroup namespace IDs");
                    ui.add(egui::Label::new(egui::RichText::new(&stamp).color(color)).truncate())
                        .on_hover_text(format!(
                            "{stamp}\nObservation time on this computer. Inspection is read-only."
                        ));
                },
            );
        });
    }

    fn observation_info(&mut self, ui: &mut egui::Ui, palette: &AppPalette) {
        let doc = &self.document;
        if self.view.namespace {
            namespace_info(ui, doc);
        }
        if self.view.scope == details::Scope::Changes {
            self.view.compare_controls(ui, doc);
        }
        super::trend::panel(ui, &mut self.view.comparison, palette);
    }

    fn actions(&mut self, ui: &mut egui::Ui, palette: &AppPalette) {
        let narrow = ui.available_width() < 540.0;
        if !self.history.is_empty()
            && ui
                .add(
                    ButtonRole::Secondary
                        .button(if narrow { "Back" } else { "Back in inspector" }, palette),
                )
                .clicked()
        {
            self.pending = None;
            self.browsing = None;
            self.console = Default::default();
            (self.document, self.error, self.view) = self.history.pop().unwrap();
            self.refreshed = std::time::Instant::now();
            self.next_delay = Duration::from_secs(1);
        }
        if ui
            .add(ButtonRole::Secondary.button("Refresh", palette))
            .clicked()
        {
            self.request(self.document.path.clone(), RefreshPolicy::Manual);
        }
        let label = if self.view.paused { "Resume" } else { "Pause" };
        if ui
            .add(ButtonRole::Secondary.button(label, palette))
            .on_hover_text("Pause or resume automatic refresh for this object")
            .clicked()
        {
            self.view.paused = !self.view.paused;
            if self.view.paused {
                self.view.comparison.interrupt();
            }
            if self.view.paused && self.automatic {
                self.pending = None;
            }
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
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, close: &mut bool, palette: &AppPalette) {
        crate::shell::StudioShell::new(
            self.document.title.clone(),
            crate::icons::Icon::Info,
            palette,
            close,
        )
        .with_session_title()
        .render_header(ui, |ui| self.actions(ui, palette));
        let was_visible = self.view.namespace;
        self.header(ui, palette);
        self.body(ui, close, palette, self.view.namespace && !was_visible);
    }

    /// The guides share the desktop controls for inspecting a fixed observation.
    /// They have no refresh loop, namespace monitor or live navigation targets.
    #[cfg(feature = "docs")]
    pub(in crate::file_manager) fn example_ui(&mut self, ui: &mut egui::Ui, palette: &AppPalette) {
        crate::shell::StudioShell::new(
            self.document.title.clone(),
            crate::icons::Icon::Info,
            palette,
            &mut false,
        )
        .with_session_title()
        .render_header(ui, |ui| {
            ui.weak("Fixed example");
        });
        details::path_label(ui, &super::super::display_path(&self.document.path), false);
        self.body(ui, &mut false, palette, false);
    }

    fn body(
        &mut self,
        ui: &mut egui::Ui,
        close: &mut bool,
        palette: &AppPalette,
        show_namespace: bool,
    ) {
        let reset = self.view.controls(ui, &self.document, close) || show_namespace;
        // Leave the tabs and search pinned. In short windows the optional
        // details and chart can otherwise consume the entire scroll viewport.
        let scroll_info = ui.available_height() < 360.;
        if !scroll_info {
            self.observation_info(ui, palette);
        }
        ui.separator();
        let split = self.view.overview()
            && !self.document.panoramic()
            && ui.available_width() >= 890.0
            && !self.document.relations.is_empty();
        let scroll = |name: &str| {
            let area = egui::ScrollArea::vertical()
                .id_salt((
                    name,
                    &self.document.path,
                    self.document.identity.get(..3),
                    self.view.scope,
                ))
                .auto_shrink([false, false]);
            if reset {
                area.vertical_scroll_offset(0.0)
            } else {
                area
            }
        };
        let main = scroll("system-inspector-document");
        let links = scroll("system-inspector-links");
        let mut focus = super::overview::Focus::default();
        let action = if split {
            let size = ui.available_size();
            let right = (size.x * 0.36).clamp(330.0, 470.0);
            let left = size.x - right - 2.0 * ui.spacing().item_spacing.x - 2.0;
            let column = egui::Layout::top_down(egui::Align::Min);
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(egui::vec2(left, size.y), column, |ui| {
                    ui.set_width(left);
                    main.show(ui, |ui| self.contents(ui, palette, &mut focus, scroll_info));
                });
                ui.separator();
                ui.allocate_ui_with_layout(egui::vec2(right, size.y), column, |ui| {
                    ui.set_width(right);
                    links.show(ui, |ui| self.relations_ui(ui, palette)).inner
                })
                .inner
            })
            .inner
        } else {
            main.show(ui, |ui| {
                self.contents(ui, palette, &mut focus, scroll_info);
                self.relations_ui(ui, palette)
            })
            .inner
        };
        if !focus.query.is_empty() {
            self.view.query = focus.query;
            ui.ctx().request_repaint();
        }
        match action.or_else(|| focus.inspect.map(RelationAction::Inspect)) {
            Some(RelationAction::Inspect(relation)) => self.request_relation(
                relation.target.clone(),
                Some(relation),
                RefreshPolicy::Manual,
            ),
            Some(RelationAction::Browse(relation)) => self.browse(relation),
            None => {}
        }
    }

    fn contents(
        &mut self,
        ui: &mut egui::Ui,
        palette: &AppPalette,
        focus: &mut super::overview::Focus,
        scroll_info: bool,
    ) {
        if scroll_info {
            self.observation_info(ui, palette);
            // A search can leave every match below the graph. Only move on
            // a new query or tab so live refreshes respect manual scrolling.
            if self.view.reveal_matches {
                ui.scroll_to_cursor_animation(
                    Some(egui::Align::Min),
                    egui::style::ScrollAnimation::none(),
                );
            }
        }
        let colors = crate::ui_appearance::WorkbenchColors::from_palette(palette);
        if let Some(error) = &self.error {
            ui.colored_label(colors.warning, format!("Observation incomplete · {error}"));
        }
        let doc = &self.document;
        let count = self.view.facts(ui, doc, palette, |ui| {
            ui.push_id(&doc.path, |ui| {
                let summarized =
                    super::overview::inspector(ui, doc, palette, focus, &self.view.comparison);
                self.console.show(ui, doc, palette);
                summarized
            })
            .inner
        });
        let related = self
            .document
            .relations
            .iter()
            .any(|r| self.view.relation(r));
        let topology = self.view.show_topology() && doc.topology.is_some();
        if count == 0 && !related && !topology {
            ui.label(self.view.empty_message());
        }
    }
    fn topology_ui(
        &self,
        ui: &mut egui::Ui,
        topology: &super::buses::Topology,
        palette: &AppPalette,
        presented: &mut std::collections::BTreeSet<usize>,
    ) -> Option<RelationAction> {
        let colors = crate::ui_appearance::WorkbenchColors::from_palette(palette);
        let links: std::collections::BTreeMap<_, _> = self
            .document
            .relations
            .iter()
            .enumerate()
            .rev()
            .map(|(i, r)| ((&r.label, &r.target), i))
            .collect();
        let mut action = None;
        let mut draw = |ui: &mut egui::Ui| {
            super::buses::inspector(ui, topology, colors, |ui, node| {
                if let Some(&index) = links.get(&(&node.label, &node.path)) {
                    presented.insert(index);
                    if let Some(next) = relation_row(
                        ui,
                        &self.document,
                        &self.document.relations[index],
                        if self.view.overview() {
                            RelationFormat::Branch(node_title(node, &self.document))
                        } else {
                            RelationFormat::List { repeated: false }
                        },
                        palette,
                    ) {
                        action = Some(next);
                    }
                } else {
                    let title = node_title(node, &self.document);
                    let caption = if self.document.path == node.path {
                        egui::RichText::new(title).strong().color(colors.accent)
                    } else {
                        egui::RichText::new(title)
                    };
                    ui.add(egui::Label::new(caption).wrap())
                        .on_hover_text(super::super::display_path(&node.path));
                }
            });
        };
        if self.view.overview() && self.document.summarizes_topology() {
            if topology.nodes.len() <= 1 {
                return None;
            }
            let tree =
                egui::CollapsingHeader::new(format!("Object hierarchy · {}", topology.nodes.len()))
                    .id_salt((&self.document.path, "endpoints"))
                    .show(ui, draw);
            // Other links stay on screen. Nodes in the folded tree are already
            // accessible from the primary diagram and the Related tab.
            if tree.body_returned.is_none() {
                presented.extend(
                    topology
                        .nodes
                        .iter()
                        .filter_map(|n| links.get(&(&n.label, &n.path))),
                );
            }
        } else {
            if !self.view.overview() {
                ui.label(&topology.summary);
            }
            draw(ui);
        }
        action
    }

    fn relations_ui(&self, ui: &mut egui::Ui, palette: &AppPalette) -> Option<RelationAction> {
        if self.view.overview() && self.document.panoramic() {
            return None;
        }
        let mut action = None;
        let mut presented = std::collections::BTreeSet::new();
        if self.view.show_topology()
            && let Some(topology) = &self.document.topology
        {
            action = self.topology_ui(ui, topology, palette, &mut presented);
        }
        let mut remaining = self
            .document
            .relations
            .iter()
            .enumerate()
            .filter(|(index, r)| !presented.contains(index) && self.view.relation(r))
            .peekable();
        if remaining.peek().is_some() {
            clip_ui::ui_ext::section_header(ui, "Related kernel objects", palette);
        }
        let mut counts = std::collections::BTreeMap::new();
        for (_, relation) in remaining.clone() {
            *counts.entry(&relation.label).or_insert(0) += 1;
        }
        for (index, relation) in remaining {
            let row = ui.push_id(("relation", index, &relation.target), |ui| {
                relation_row(
                    ui,
                    &self.document,
                    relation,
                    RelationFormat::List {
                        repeated: counts[&relation.label] > 1,
                    },
                    palette,
                )
            });
            if row.inner.is_some() {
                action = row.inner;
            }
        }
        action
    }
}

// A class registration may use its parent's name (for example hci0 and
// hci0/rfkill0). Keep the registration recognizable without repeating paths.
fn node_title(node: &super::buses::Node, doc: &Document) -> String {
    let mut caption = node.label.clone();
    if let Some(name) = node.path.file_name() {
        let name = super::super::display_path(name.as_ref());
        if !caption.split_whitespace().any(|word| word == name)
            && !caption.ends_with(&format!("/{name}"))
        {
            caption.push_str(" · ");
            caption.push_str(&name);
        }
    }
    if doc.path == node.path {
        format!("Selected · {caption}")
    } else {
        caption
    }
}

enum RelationFormat {
    Branch(String),
    List { repeated: bool },
}

fn relation_link(
    ui: &mut egui::Ui,
    relation: &Relation,
    format: RelationFormat,
    button: f32,
) -> egui::Response {
    let width = ui.available_width();
    let branch = matches!(format, RelationFormat::Branch(_));
    let link_width = if (width >= 315.0 || branch) && relation.process_start.is_none() {
        (width - button - ui.spacing().item_spacing.x - 2.0).max(1.0)
    } else {
        width
    };
    ui.allocate_ui_with_layout(
        egui::vec2(link_width, 24.0),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_width(link_width);
            let path = super::super::display_path(&relation.target);
            let compact = width < 530.0;
            let title = match format {
                RelationFormat::Branch(title) => title,
                _ if !compact => format!("{} → {path}", relation.label),
                RelationFormat::List { repeated: true }
                    if let Some(name) = relation.target.file_name() =>
                {
                    format!(
                        "{} · {}",
                        relation.label,
                        super::super::display_path(name.as_ref())
                    )
                }
                _ => relation.label.clone(),
            };
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
            ui.style_mut().interaction.selectable_labels = false;
            let link = ui
                .add_enabled(relation.identity.is_some(), egui::Link::new(title))
                .interact(egui::Sense::click_and_drag());
            if compact && !branch {
                details::path_label(ui, &path, true);
            }
            link.on_hover_text(path)
        },
    )
    .inner
}

fn folder_button(
    ui: &mut egui::Ui,
    relation: &Relation,
    branch: bool,
    button: f32,
    palette: &AppPalette,
) -> egui::Response {
    let label = if relation.directory {
        "Browse folder"
    } else {
        "Reveal in folder"
    };
    let control = if branch {
        let c = crate::ui_appearance::WorkbenchColors::from_palette(palette);
        clip_ui::ui_ext::icon_button(
            crate::icons::Icon::Folder,
            clip_ui::ui_ext::CONTROL_ICON_SIZE,
            c.panel,
            Some(c.text_secondary),
            palette,
        )
    } else {
        ButtonRole::Secondary.button(label, palette)
    };
    let browse = ui.add_enabled(
        relation.identity.is_some(),
        control.small().min_size(egui::vec2(button, 24.0)),
    );
    if branch {
        let hint = format!("{label} · {}", super::super::display_path(&relation.target));
        browse
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, browse.enabled(), &hint));
        return browse.on_hover_text(hint);
    }
    browse
}

fn relation_row(
    ui: &mut egui::Ui,
    doc: &Document,
    relation: &Relation,
    format: RelationFormat,
    palette: &AppPalette,
) -> Option<RelationAction> {
    if let Some(reason) = relation.attachment_warning(doc) {
        let colors = crate::ui_appearance::WorkbenchColors::from_palette(palette);
        ui.colored_label(colors.warning, format!("{reason} · refresh to verify"));
        details::path_label(ui, &super::super::display_path(&relation.target), true);
        return None;
    }
    let plain = ui.input(|i| !i.modifiers.ctrl && !i.modifiers.shift && !i.modifiers.command);
    let branch = matches!(format, RelationFormat::Branch(_));
    let button = if branch {
        clip_ui::ui_ext::CONTROL_ICON_SIZE + 2.0 * ui.spacing().button_padding.x
    } else {
        clip_ui::ui_ext::equal_button_width(ui, &["Reveal in folder", "Browse folder"], false)
    };
    let mut action = None;
    ui.horizontal_wrapped(|ui| {
        let response = relation_link(ui, relation, format, button);
        if response.drag_started() && relation.identity.is_some() {
            response.dnd_set_drag_payload(crate::file_manager::transfers::FileDrag {
                paths: vec![relation.target.clone()],
                copy_only: true,
                context: Default::default(),
            });
        }
        if response.clicked() && plain && relation.identity.is_some() {
            action = Some(if relation.system {
                RelationAction::Inspect(relation.clone())
            } else {
                RelationAction::Browse(relation.clone())
            });
        }
        if relation.identity.is_none() {
            response.on_disabled_hover_text(
                "Target identity is unavailable. Refresh before navigating.",
            );
        }
        // A process link rechecks the start tick. A plain folder navigation
        // cannot provide this guarantee, so it is not offered here.
        if relation.process_start.is_some() {
            return;
        }
        let browse = folder_button(ui, relation, branch, button, palette);
        if browse.clicked() && plain {
            action = Some(RelationAction::Browse(relation.clone()));
        }
    });
    action
}

fn namespace_info(ui: &mut egui::Ui, doc: &Document) {
    let view = &doc.namespace;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 14.;
        ui.strong("Viewer");
        for (label, id, scope) in [
            ("Mount", view.mount, "Mount points and filesystems"),
            ("PID", view.pid, "Process IDs"),
            ("Network", view.network, "Interfaces and routes"),
            (
                "cgroup",
                view.cgroup,
                "Paths in the control group hierarchy",
            ),
        ] {
            let mut pair = egui::text::LayoutJob::default();
            pair.append(
                label,
                0.,
                egui::TextFormat::simple(
                    egui::TextStyle::Body.resolve(ui.style()),
                    ui.visuals().weak_text_color(),
                ),
            );
            let value = id.map_or_else(|| "—".into(), |value| value.to_string());
            pair.append(
                &value,
                5.,
                egui::TextFormat::simple(
                    egui::TextStyle::Monospace.resolve(ui.style()),
                    ui.visuals().text_color(),
                ),
            );
            ui.add(egui::Label::new(pair).extend())
                .on_hover_text(format!(
                    "{scope} visible to Files. This is the viewer’s namespace ID."
                ));
        }
    });
    let validation = if super::events::available() {
        "udev monitoring plus visible revalidation"
    } else {
        "udev unavailable, visible revalidation"
    };
    ui.label(format!(
        "Object generation {} · {validation}",
        doc.generation
    ))
    .on_hover_text("A new generation starts a fresh comparison and chart history.");
}

enum RelationAction {
    Inspect(Relation),
    Browse(Relation),
}

#[cfg(test)]
mod tests {
    use super::*;

    use egui_kittest::{Harness, kittest::Queryable};
    use little_clip_core::config::WorkbenchAppearance;

    fn inspector_ui(
        inspector: Inspector,
        width: f32,
        theme: WorkbenchAppearance,
    ) -> Harness<'static, (Inspector, bool)> {
        let palette = crate::ui_appearance::palette(theme);
        Harness::builder()
            .allow_missing_glyphs()
            .with_size(egui::vec2(width, 860.0))
            .build_ui_state(
                move |ui, (viewer, close)| viewer.ui(ui, close, &palette),
                (inspector, false),
            )
    }

    #[cfg(feature = "docs")]
    #[test]
    fn guide_examples_are_fixed_readings_without_live_controls_or_targets() {
        use clip_system::examples;
        let memory = examples::memory();
        assert_eq!(memory.observed_raw("Available RAM"), Some("9437184 kB"));
        let sensors = examples::sensors();
        assert_eq!(sensors.telemetry.as_ref().unwrap().series.len(), 4);
        for doc in [examples::null_device(), memory, sensors] {
            assert!(doc.relations.is_empty());
            assert!(doc.identity.is_empty());
            let palette = crate::ui_appearance::palette(WorkbenchAppearance::Dark);
            let mut harness = Harness::builder()
                .with_size(egui::vec2(960., 720.))
                .allow_missing_glyphs()
                .build_ui_state(
                    move |ui, inspector| inspector.example_ui(ui, &palette),
                    Inspector::new(doc),
                );
            harness.run();
            harness.get_by_label("Fixed example");
            assert!(
                harness
                    .query_by_label_contains("Waiting for a comparable reading")
                    .is_none()
            );
            if harness.state().document.path == std::path::Path::new("/proc/meminfo") {
                harness.get_by_label("Free and available memory · share of total RAM");
            }
            assert!(harness.query_by_label("Refresh").is_none());
            assert!(harness.query_by_label("Namespace view").is_none());
            harness.get_by_label("Sources").click();
            harness.run();
            assert!(harness.state().pending.is_none());
        }
    }

    #[test]
    fn an_aging_reading_does_not_shift_the_controls_beneath_the_header() {
        for width in [360., 430., 580., 640., 720., 810., 1120.] {
            let mut doc = super::super::retained_provenance_fixture();
            doc.observed_ms = super::super::model::now_ms();
            let mut harness = inspector_ui(Inspector::new(doc), width, WorkbenchAppearance::Light);
            harness.run();
            let button = harness.get_by_label("Namespace view").rect();
            assert!(
                button.right() <= width,
                "Namespace button at {width}: {button:?}"
            );
            let fields = harness.get_by_label("Overview").rect();
            harness.state_mut().0.document.observed_ms -= 60_000;
            harness.run();
            harness.get_by_label_contains("Last observation");
            assert_eq!(harness.get_by_label("Namespace view").rect(), button);
            assert_eq!(harness.get_by_label("Overview").rect(), fields);
        }
    }

    #[test]
    fn failed_browser_handoff_keeps_the_console_capture_visible() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("related-file");
        std::fs::write(&path, "fixture").unwrap();
        let relation = Relation::new("Browse fixture", path.clone());
        let mut document = super::super::test_interface(&path).unwrap();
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
        let mut harness = inspector_ui(inspector, 1024.0, WorkbenchAppearance::Dark);
        harness.run();
        harness.get_by_label(capture);
        harness.get_by_label("Clear snapshot").click();
        harness.run();
        assert!(harness.query_by_label(capture).is_none());
        assert!(harness.query_by_label("Clear snapshot").is_none());
        harness.get_by_label("Capture console snapshot");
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
    fn overview_tree_distinguishes_a_named_control_and_keeps_its_action_inline() {
        use super::super::buses::{Node, Topology};
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("hci0/rfkill0");
        std::fs::create_dir_all(&path).unwrap();
        let mut doc = super::super::retained_provenance_fixture();
        doc.path = path.clone();
        doc.interface_directory = true;
        let mut tree = Topology::new("Radio hardware relationships", String::new());
        for (i, name) in ["pci", "usb", "controller", "interface", "hci0"]
            .into_iter()
            .enumerate()
        {
            tree.nodes.push(Node {
                path: root.path().join(name),
                label: name.into(),
                parent: i.checked_sub(1),
            });
        }
        tree.nodes.push(Node {
            path: path.clone(),
            label: "hci0".into(),
            parent: Some(4),
        });
        doc.relations = vec![Relation::new("hci0", path.clone())];
        doc.topology = Some(tree);
        for theme in [WorkbenchAppearance::Light, WorkbenchAppearance::Dark] {
            let palette = crate::ui_appearance::palette(theme);
            let inspector = Inspector::new(doc.clone());
            let mut h = Harness::builder()
                .allow_missing_glyphs()
                .with_context_setup(clip_ui::ui_ext::configure_workbench_style)
                .with_size(egui::vec2(350., 540.))
                .build_ui_state(
                    move |ui, action| {
                        if let Some(next) = inspector.relations_ui(ui, &palette) {
                            *action = Some(next);
                        }
                    },
                    None,
                );
            h.run();
            h.get_by_label("hci0");
            let text = h.get_by_label("Selected · hci0 · rfkill0").rect();
            let label = format!("Browse folder · {}", path.display());
            let button = h.get_by_label(&label);
            assert!(button.rect().right() <= 350.);
            assert!(button.rect().left() >= text.right());
            assert!((button.rect().center().y - text.center().y).abs() < 10.);
            button.click();
            h.run();
            assert!(matches!(h.state(), Some(RelationAction::Browse(r)) if r.target == path));
        }
    }

    #[test]
    fn unverified_backing_is_a_reported_path_without_an_action() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("reported-file");
        std::fs::write(&path, "fixture").unwrap();
        let mut doc = super::super::retained_provenance_fixture();
        doc.path = "/sys/devices/virtual/block/loop7".into();
        doc.interface_directory = true;
        doc.title = "Loop device".into();
        let file = Relation::new("Backing file", path);
        assert!(file.identity.is_some());
        doc.relations = vec![file];
        let mut harness = inspector_ui(Inspector::new(doc), 1050., WorkbenchAppearance::Light);
        harness.run();
        harness.get_by_label("Backing identity unavailable · refresh to verify");
        harness.get_by_label_contains("reported-file");
        assert!(harness.query_by_label("Reveal in folder").is_none());
    }

    #[test]
    fn relationship_drag_emits_a_reference_and_cancels_link_activation() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("related-file");
        std::fs::write(&path, "reference only").unwrap();
        let mut document = super::super::test_interface(&path).unwrap();
        document.relations = vec![Relation::new("Drag reference", path.clone())];
        let inspector = Inspector::new(document);
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .with_size(egui::vec2(680.0, 400.0))
            .build_ui_state(
                move |ui, action| {
                    if let Some(next) = inspector.relations_ui(ui, &AppPalette::default()) {
                        *action = Some(next);
                    }
                },
                None,
            );
        harness.run();
        let position = harness
            .get_by_label_contains("Drag reference")
            .rect()
            .center();
        harness.hover_at(position);
        harness.drag_at(position);
        harness.step();
        let dragged = position + egui::vec2(40.0, 0.0);
        harness.hover_at(dragged);
        harness.step();
        let payload =
            egui::DragAndDrop::payload::<crate::file_manager::transfers::FileDrag>(&harness.ctx)
                .expect("dragged relationship reference");
        assert_eq!(payload.paths, vec![path]);
        assert!(
            payload.copy_only,
            "inspector references must never advertise a move"
        );
        harness.drop_at(dragged);
        harness.run();
        assert!(harness.state().is_none(), "drag release must not navigate");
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
                super::super::test_interface(std::path::Path::new("/proc/uptime")).unwrap();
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
            let mut view = details::View::default();
            view.paused = true;
            view.scope = details::Scope::Gaps;
            inspector
                .history
                .push((previous.clone(), previous_error.clone(), view));
            let mut harness = inspector_ui(inspector, 1120.0, WorkbenchAppearance::Dark);
            harness.run();
            harness.get_by_label("Back in inspector").click();
            harness.run();
            let (inspector, close) = harness.state_mut();
            assert!(inspector.view.paused);
            assert_eq!(inspector.view.scope, details::Scope::Gaps);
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
            assert!(!*close);
        }
    }

    #[test]
    fn narrow_inspector_search_reveals_raw_matches_and_escape_first_clears_the_filter() {
        let mut doc = super::super::retained_provenance_fixture();
        let mut field =
            super::super::model::Fact::text("Polarity", "Active low", "/fixture/polarity".into());
        field.raw = Some("ACTIVE_LOW".into());
        doc.facts.push(field);
        doc.relations.clear();
        let mut harness = inspector_ui(Inspector::new(doc), 430.0, WorkbenchAppearance::Light);
        harness.run();
        let pause = harness.get_by_label("Pause");
        assert!(pause.rect().right() <= 430.0);
        pause.click();
        harness.run();
        assert!(harness.state().0.view.paused);
        harness.get_by_label("Terminal");
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::F);
        harness.step();
        harness
            .input_mut()
            .events
            .push(egui::Event::Text("active_low".into()));
        harness.run();
        harness.get_by_label("Polarity");
        harness.get_by_label_contains("Raw  ACTIVE_LOW");
        assert!(harness.query_by_label("Terminal").is_none());
        harness.key_press(egui::Key::Escape);
        harness.run();
        assert!(!harness.state().1);
        harness.get_by_label("Terminal");
        harness.get_by_label("Resume");
        harness.key_press(egui::Key::Escape);
        harness.run();
        assert!(harness.state().1);
    }

    #[test]
    fn selected_attribute_distinguishes_reported_order_from_the_original_field() {
        use super::super::model::Fact;
        use little_clip_core::kernel_interface::{Filesystem, Kind};
        let mut doc = super::super::retained_provenance_fixture();
        doc.title = "Security subsystem state".into();
        doc.path = "/sys/kernel/security/lsm".into();
        doc.kind = Kind::Kernel {
            filesystem: Filesystem::Security,
        };
        doc.relations.clear();
        let raw = "capability,landlock,lockdown,yama";
        let mut mode = Fact::text("Permissions", "0444", doc.path.clone());
        mode.interface = true;
        doc.facts = vec![
            Fact::text("Kernel-reported security modules", raw, doc.path.clone()),
            mode,
        ];
        for (width, theme) in [
            (410., WorkbenchAppearance::Dark),
            (1040., WorkbenchAppearance::Light),
        ] {
            let mut h = inspector_ui(Inspector::new(doc.clone()), width, theme);
            h.run();
            h.get_by_label("4 active security modules");
            h.get_by_label("File mode  0444");
            let first = h.get_by_label("1  capability").rect();
            let last = h.get_by_label("4  yama").rect();
            assert!(last.right() <= width);
            assert!(first.top() < last.top() || first.right() < last.left());
            h.get_by_label("2  landlock").click();
            h.run();
            h.get_by_label(raw);
            h.key_press(egui::Key::Escape);
            h.run();
            h.get_by_label_contains("Inspect Group · r--").click();
            h.run();
            h.get_by_label("Permissions");
            assert!(h.query_by_label("Check order").is_none());
        }
    }

    #[test]
    fn repeated_links_distinguish_their_targets_and_inventories_expand_in_place() {
        let root = tempfile::tempdir().unwrap();
        let mut doc = super::super::retained_provenance_fixture();
        doc.relations = ["sensor-one", "sensor-two"]
            .map(|name| {
                let path = root.path().join(name);
                std::fs::create_dir(&path).unwrap();
                Relation::new("Child device", path)
            })
            .to_vec();
        doc.facts = vec![super::super::model::Fact::text(
            "Features",
            "first\nsecond\nthird\nfourth",
            doc.path.clone(),
        )];
        doc.interface_directory = true;
        let mut harness = inspector_ui(Inspector::new(doc), 1050.0, WorkbenchAppearance::Dark);
        harness.run();
        for name in ["sensor-one", "sensor-two"] {
            harness.get_by_label(&format!("Child device · {name}"));
        }
        harness.get_by_label("Show all").click();
        harness.run();
        harness.get_by_label("Show less").click();
        harness.run();
        harness.get_by_label("Show all");
    }

    #[test]
    fn selecting_a_reading_opens_its_fields_and_escape_returns_to_the_overview() {
        let mut doc = super::super::retained_provenance_fixture();
        doc.path = "/proc/42".into();
        doc.interface_directory = true;
        for (key, value) in [("Process state", "Sleeping (S)"), ("Threads", "4")] {
            doc.facts.push(super::super::model::Fact::text(
                key,
                value,
                doc.path.join("stat"),
            ));
        }
        doc.relations.clear();
        let mut harness = inspector_ui(Inspector::new(doc), 630.0, WorkbenchAppearance::Dark);
        harness.run();
        harness.get_by_label("Inspect State · Sleeping (S)").click();
        harness.run();
        assert_eq!(harness.state().0.view.query, "Process state");
        assert!(harness.query_by_label("Terminal").is_none());
        harness.get_by_label("Process state");
        harness.key_press(egui::Key::Escape);
        harness.run();
        harness.get_by_label("Terminal");
        assert!(!harness.state().1);
    }

    #[test]
    fn changes_show_the_reference_and_latest_values_until_the_reference_is_reset() {
        let mut doc = super::super::retained_provenance_fixture();
        doc.facts[0].observed_generation = Some(doc.generation);
        let mut inspector = Inspector::new(doc.clone());
        inspector.document.facts[0].value = Some("PID 51".into());
        inspector.view.comparison.refresh(&doc, &inspector.document);
        inspector.view.paused = true;
        let mut harness = inspector_ui(inspector, 470.0, WorkbenchAppearance::Light);
        harness.run();
        harness.get_by_label("Changes 1").click();
        harness.run();
        harness.get_by_label("Earlier");
        harness.get_by_label("PID 42");
        harness.get_by_label("Now");
        harness.get_by_label("PID 51");
        harness.get_by_label("Compare from now").click();
        harness.run();
        harness.get_by_label("Changes 0");
        assert!(harness.query_by_label("PID 42").is_none());
        harness.get_by_label("Resume");
    }

    fn changing_count() -> Inspector {
        use super::super::model::{Fact, Value};
        let mut doc = super::super::retained_provenance_fixture();
        let mut count = Fact::text("Runnable tasks", "7", "/proc/loadavg".into());
        count.origin = "procfs task counts".into();
        count.semantic = Some(Value::Integer(7));
        count.observed_generation = Some(doc.generation);
        doc.facts = vec![count];
        let mut inspector = Inspector::new(doc.clone());
        inspector.document.facts[0].value = Some("10".into());
        inspector.document.facts[0].semantic = Some(Value::Integer(10));
        inspector.view.comparison.refresh(&doc, &inspector.document);
        inspector.view.scope = details::Scope::Changes;
        inspector
    }

    #[test]
    fn short_window_scrolls_past_the_chart_without_losing_the_view_controls() {
        let mut inspector = changing_count();
        inspector.view.namespace = true;
        inspector.view.comparison.track(&inspector.document, 0);
        let mut h = inspector_ui(inspector, 640., WorkbenchAppearance::Light);
        clip_ui::ui_ext::configure_workbench_style(&h.ctx);
        h.set_size(egui::vec2(640., 356.));
        h.run();
        let tab = h.get_by_label("Changes 1").rect();
        let stop = h.get_by_label("Stop tracking").rect();
        assert!(stop.bottom() < 356., "{stop:?}");
        assert!(
            h.output().shapes.iter().any(|shape| matches!(
                &shape.shape, egui::Shape::Text(text) if text.galley.text() == "First reading"
            )),
            "The selected reading should still have a plot at minimum height"
        );
        assert!(h.get_by_label("Compare from now").rect().bottom() <= stop.top());
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::F);
        h.step();
        h.event(egui::Event::Text("absent".into()));
        h.run();
        let empty = h.get_by_label("No matches in this view.").rect();
        assert!(
            empty.top() > tab.bottom() && empty.bottom() <= 356.,
            "{empty:?}"
        );
        h.state_mut().0.view.query = "runnable".into();
        h.run();
        assert!(h.get_by_label("+3").rect().bottom() <= 356.);
        h.key_press(egui::Key::Escape);
        h.run();
        assert_eq!(h.get_by_label("Stop tracking").rect(), stop);
        h.hover_at(egui::pos2(305., 328.));
        h.event(clip_ui::test_support::scroll(egui::vec2(0., -600.)));
        h.run();
        let delta = h.get_by_label("+3").rect();
        assert!(
            delta.top() > tab.bottom() && delta.bottom() <= 356.,
            "{tab:?}, {delta:?}"
        );
        assert_eq!(h.get_by_label("Changes 1").rect(), tab);
        assert!(
            h.query_by_label("Stop tracking")
                .is_none_or(|button| button.rect().top() < stop.top())
        );
    }

    #[test]
    fn changes_align_in_columns_and_preserve_signed_counts_at_narrow_widths() {
        for width in [360., 520., 640., 1000.] {
            let mut h = inspector_ui(changing_count(), width, WorkbenchAppearance::Dark);
            h.run();
            let before = h.get_by_label("7").rect();
            let now = h.get_by_label("10").rect();
            let delta = h.get_by_label("+3").rect();
            assert!(delta.right() <= width);
            if width >= 640. {
                assert!(h.get_by_label("Field").rect().right() < before.left());
            }
            if width > 420. {
                assert!(before.right() < now.left() && now.right() < delta.left());
            } else {
                assert!(before.bottom() < now.top() && now.bottom() < delta.top());
            }
            h.get_by_label("Compare from now").click();
            h.run();
            assert!(h.query_by_label("+3").is_none());
        }
    }

    #[test]
    fn a_filter_disambiguates_matching_labels_across_sections() {
        use super::super::model::Fact;
        let mut doc = super::super::retained_provenance_fixture();
        doc.facts = vec![
            Fact::text("Clock state", "On", "/one/state".into()),
            Fact::failure(
                "Clock state",
                "/two/state".into(),
                std::io::ErrorKind::NotFound.into(),
            ),
        ];
        let mut inspector = Inspector::new(doc);
        inspector.view.query = "Clock state".into();
        let mut h = inspector_ui(inspector, 890., WorkbenchAppearance::Light);
        h.run();
        h.get_by_label("/one/state");
        h.get_by_label("/two/state");
    }

    #[test]
    fn folding_an_inventory_preserves_the_complete_copy_and_gap_status() {
        let mut doc = super::super::retained_provenance_fixture();
        doc.facts[0].retained = true;
        let all = "first\nsecond\nthird\nfourth\nlast";
        doc.facts.push(super::super::model::Fact::text(
            "Ranges",
            all,
            "/fixture/ranges".into(),
        ));
        doc.facts.push(super::super::model::Fact::failure(
            "Optional",
            "/fixture/optional".into(),
            std::io::ErrorKind::NotFound.into(),
        ));
        doc.relations.clear();
        let mut harness = inspector_ui(Inspector::new(doc), 1050.0, WorkbenchAppearance::Dark);
        harness.run();
        harness.get_by_label("Show all").click();
        harness.run();
        harness.get_by_label("Show less").click();
        harness.run();
        harness.get_by_label("Show all");
        harness
            .get_all_by_label("Copy value")
            .find(|button| {
                let row = harness.get_by_label("Ranges");
                (button.rect().center().y - row.rect().center().y).abs() < 10.0
            })
            .expect("copy on folded row")
            .click();
        let mut copied = String::new();
        for _ in 0..4 {
            harness.step();
            copied.push_str(clip_ui::test_support::copied_text(
                &harness.output().platform_output,
            ));
        }
        assert_eq!(copied, all);
        harness.get_by_label("Gaps 2").click();
        harness.run();
        harness.get_by_label("Optional");
        harness.get_by_label("Terminal");
        assert!(harness.query_by_label("Ranges").is_none());
    }
}
