//! Source positions and viewer handoff for Markdown links.
use super::*;
use little_clip_core::{
    jobs::task::Task,
    markdown_assets::{document_link_fragment, resolve_document_link},
};
use little_clip_render::markdown::MarkdownDocBlock;
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
enum Position {
    Byte(usize),
    Heading(String),
}

#[derive(Clone, Debug, PartialEq)]
struct Location {
    path: Option<PathBuf>,
    position: Position,
}

/// A Markdown destination and the history to transfer with it to another viewer.
#[derive(Clone, Debug, PartialEq)]
pub struct MarkdownNavigation {
    pub path: PathBuf,
    position: Position,
    history: Vec<Location>,
}

impl MarkdownNavigation {
    /// Destination for the Back action when a linked non-text preview is open.
    pub fn previous(&self) -> Option<Self> {
        let (location, history) = self.history.split_last()?;
        Some(Self {
            path: location.path.clone()?,
            position: location.position.clone(),
            history: history.to_vec(),
        })
    }

    pub fn back_activated(ui: &mut egui::Ui, palette: &AppPalette) -> bool {
        ui.add(clip_ui::buttons::ButtonRole::Secondary.button("Back to document", palette))
            .on_hover_text("Return to the previous reading position [Alt+Left]")
            .clicked()
            || (ui.is_enabled()
                && ui.input_mut(|input| {
                    input.consume_key(egui::Modifiers::ALT, egui::Key::ArrowLeft)
                }))
    }
}

impl From<PathBuf> for MarkdownNavigation {
    fn from(path: PathBuf) -> Self {
        Self {
            path,
            position: Position::Byte(0),
            history: Vec::new(),
        }
    }
}

#[derive(Default)]
pub(in crate::text_preview) struct Navigation {
    history: Vec<Location>,
    job: Option<Task<Result<Location, String>>>,
    pending: Option<MarkdownNavigation>,
}

impl Navigation {
    pub(in crate::text_preview) fn cancel_lookup(&mut self) {
        self.job = None;
        self.pending = None;
    }
}

impl TextPreviewState {
    /// Transfers the destination to the host's normal file-opening route.
    pub fn take_pending_navigation(&mut self) -> Option<MarkdownNavigation> {
        self.markdown_navigation.pending.take()
    }

    /// Restores the linked or previously visited position after the host opens the file.
    pub fn apply_markdown_navigation(&mut self, navigation: MarkdownNavigation) {
        self.markdown_navigation.history = navigation.history;
        if self.is_markdown {
            self.view_mode = TextViewMode::RenderedMarkdown;
            self.jump_to_markdown_position(navigation.position);
        }
    }

    fn jump_to_markdown_position(&mut self, position: Position) {
        self.markdown_heading_jump = None;
        let byte = match position {
            Position::Byte(byte) => byte,
            Position::Heading(fragment) => {
                let document = self.markdown.get_or_init(|| parse_blocks(&self.content));
                let Some(byte) = document.anchors.get(&fragment).copied() else {
                    self.markdown_error(format!("Section not found: #{fragment}"));
                    return;
                };
                self.markdown_heading_jump = Some(fragment);
                byte
            }
        };
        self.markdown_jump = Some(byte);
    }

    pub(in crate::text_preview) fn markdown_error(&mut self, error: String) {
        self.status_toast.set(
            crate::ui_ext::StatusMessage::error(error),
            crate::ui_ext::feedback_time(),
        );
    }

    pub(in crate::text_preview) fn activate_markdown_link(&mut self, reference: String) {
        self.markdown_navigation.job = None;
        self.status_toast.clear();
        let position =
            document_link_fragment(&reference).map_or(Position::Byte(0), Position::Heading);
        if reference.starts_with('#') {
            self.follow_markdown_location(Location {
                path: self.path.clone(),
                position,
            });
        } else if let Some(path) = self.path.clone() {
            let scope = self.md_images.scope.clone();
            self.markdown_navigation.job = Some(Task::start(
                BackgroundJobs::global(),
                Duration::from_secs(10),
                move |cancel| {
                    if cancel.load(Ordering::Relaxed) {
                        return Err("Link lookup cancelled".into());
                    }
                    scope.verify_origin(&path, cancel)?;
                    let target = resolve_document_link(&path, &reference).ok_or_else(|| {
                        format!(
                            "Linked file not found: {}",
                            reference.chars().take(240).collect::<String>()
                        )
                    })?;
                    scope.verify_origin(&path, cancel)?;
                    let path = if std::fs::canonicalize(&path)
                        .ok()
                        .zip(std::fs::canonicalize(&target).ok())
                        .is_some_and(|(source, target)| source == target)
                    {
                        path
                    } else {
                        target
                    };
                    Ok(Location {
                        path: Some(path),
                        position,
                    })
                },
            ));
        }
    }

    pub(in crate::text_preview) fn poll_markdown_link(&mut self, ctx: &egui::Context) {
        let Some(task) = &self.markdown_navigation.job else {
            return;
        };
        let Some(result) = task.poll() else {
            ctx.request_repaint_after(Duration::from_millis(40));
            return;
        };
        self.markdown_navigation.job = None;
        match result {
            Ok(Ok(location)) => self.follow_markdown_location(location),
            Ok(Err(error)) => self.markdown_error(error),
            Err(error) => self.markdown_error(format!("Could not follow link: {error}")),
        }
        ctx.request_repaint();
    }

    fn follow_markdown_location(&mut self, target: Location) {
        if let Position::Heading(fragment) = &target.position
            && self.path == target.path
            && !self
                .markdown
                .get_or_init(|| parse_blocks(&self.content))
                .anchors
                .contains_key(fragment)
        {
            self.markdown_error(format!("Section not found: #{fragment}"));
            return;
        }
        let mut history = self.markdown_navigation.history.clone();
        const MAX_HISTORY: usize = 32;
        if history.len() >= MAX_HISTORY {
            history.remove(0);
        }
        history.push(Location {
            path: self.path.clone(),
            position: Position::Byte(self.markdown_byte),
        });
        self.navigate_markdown(target, history);
    }

    fn navigate_markdown(&mut self, target: Location, history: Vec<Location>) {
        if self.path == target.path {
            self.markdown_navigation.history = history;
            self.switch_view_mode(TextViewMode::RenderedMarkdown);
            self.jump_to_markdown_position(target.position);
        } else if let Some(path) = target.path {
            self.markdown_navigation.pending = Some(MarkdownNavigation {
                path,
                position: target.position,
                history,
            });
        }
    }

    pub(in crate::text_preview) fn resolving_markdown_link(&self) -> bool {
        self.markdown_navigation.job.is_some()
    }

    pub(in crate::text_preview) fn can_go_back_in_markdown(&self) -> bool {
        !self.markdown_navigation.history.is_empty()
    }

    pub(in crate::text_preview) fn go_back_in_markdown(&mut self) {
        self.markdown_navigation.job = None;
        let mut history = self.markdown_navigation.history.clone();
        if let Some(target) = history.pop() {
            self.status_toast.clear();
            self.navigate_markdown(target, history);
        }
    }
}

pub(super) fn heading_offsets(
    located: &mut [little_clip_render::markdown::LocatedBlock],
) -> HashMap<String, usize> {
    fn collect(
        block: &mut MarkdownDocBlock,
        byte: usize,
        offsets: &mut HashMap<String, usize>,
        suffixes: &mut HashMap<String, usize>,
    ) {
        if let MarkdownDocBlock::Heading { id, text, .. } = block {
            let base = id.take().unwrap_or_else(|| {
                text.chars()
                    .flat_map(char::to_lowercase)
                    .filter_map(|ch| match ch {
                        '-' | '_' => Some(ch),
                        ch if ch.is_whitespace() => Some('-'),
                        ch if ch.is_alphanumeric() => Some(ch),
                        _ => None,
                    })
                    .collect::<String>()
                    .trim_matches('-')
                    .to_owned()
            });
            let mut key = base.clone();
            if offsets.contains_key(&key) {
                let index = suffixes.entry(base.clone()).or_default();
                while offsets.contains_key(&key) {
                    *index += 1;
                    key = format!("{base}-{index}");
                }
            }
            offsets.insert(key.clone(), byte);
            *id = Some(key);
            return;
        }
        match block {
            MarkdownDocBlock::List { items, .. } => {
                for inner in items.iter_mut().flat_map(|item| &mut item.blocks) {
                    collect(inner, byte, offsets, suffixes);
                }
            }
            MarkdownDocBlock::Tabs { tabs } => {
                for inner in tabs.iter_mut().flat_map(|tab| &mut tab.blocks) {
                    collect(inner, byte, offsets, suffixes);
                }
            }
            MarkdownDocBlock::Columns { columns, .. } => {
                for inner in columns.iter_mut().flatten() {
                    collect(inner, byte, offsets, suffixes);
                }
            }
            MarkdownDocBlock::Details { blocks, .. }
            | MarkdownDocBlock::StyledContainer { blocks, .. }
            | MarkdownDocBlock::Quote { blocks, .. }
            | MarkdownDocBlock::Footnote { blocks, .. }
            | MarkdownDocBlock::PullQuote { blocks, .. } => {
                for inner in blocks {
                    collect(inner, byte, offsets, suffixes);
                }
            }
            _ => {}
        }
    }
    let mut offsets = HashMap::new();
    let mut suffixes = HashMap::new();
    for item in located {
        collect(
            &mut item.block,
            item.source.start,
            &mut offsets,
            &mut suffixes,
        );
    }
    offsets
}

pub(super) fn contains_heading(blocks: &[MarkdownDocBlock], fragment: &str) -> bool {
    blocks.iter().any(|block| match block {
        MarkdownDocBlock::Heading { id, .. } => id.as_deref() == Some(fragment),
        MarkdownDocBlock::List { items, .. } => items
            .iter()
            .any(|item| contains_heading(&item.blocks, fragment)),
        MarkdownDocBlock::Tabs { tabs } => tabs
            .iter()
            .any(|tab| contains_heading(&tab.blocks, fragment)),
        MarkdownDocBlock::Columns { columns, .. } => columns
            .iter()
            .any(|column| contains_heading(column, fragment)),
        MarkdownDocBlock::Details { blocks, .. }
        | MarkdownDocBlock::StyledContainer { blocks, .. }
        | MarkdownDocBlock::Quote { blocks, .. }
        | MarkdownDocBlock::Footnote { blocks, .. }
        | MarkdownDocBlock::PullQuote { blocks, .. } => contains_heading(blocks, fragment),
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_headings_skip_existing_ids() {
        let doc = parse_blocks("# Ferry\n\n## Info {#ferry-1}\n\n## Ferry\n\n## Ferry");
        for (i, id) in ["ferry", "ferry-1", "ferry-2", "ferry-3"]
            .iter()
            .enumerate()
        {
            assert_eq!(doc.anchors[*id], doc.ranges[i].start);
        }
    }

    #[test]
    fn same_page_heading_preserves_the_origin_for_back() {
        let source = "# Start\n\nOpening\n\n## Café kiosk {#Kiosk}\n\nTarget\n";
        let mut state = TextPreviewState::from_data(
            TextPreviewData::from_source(Arc::new(source.into()), Some("md")),
            None,
            &AppConfig::default(),
        );
        state.path = Some("sample.md".into());
        state.markdown_byte = source.find("Opening").unwrap();
        state.activate_markdown_link("#Kiosk".into());
        assert_eq!(state.markdown_jump, source.find("## Café"));
        assert!(state.take_pending_navigation().is_none());
        state.go_back_in_markdown();
        assert_eq!(state.markdown_jump, source.find("Opening"));
        assert!(!state.can_go_back_in_markdown());
    }

    #[test]
    fn clipboard_headings_and_back_need_no_file_path() {
        let source = "# First\n\n[Next](#second)\n\n## Second";
        let mut state = TextPreviewState::from_text(source.into(), None, &AppConfig::default());
        assert!(state.is_markdown);
        assert!(
            LinkPolicy {
                active: true,
                local: false
            }
            .target("#second", Color32::WHITE)
            .is_some()
        );
        state.activate_markdown_link("#second".into());
        assert_eq!(state.markdown_jump, source.find("## Second"));
        state.go_back_in_markdown();
        assert_eq!(state.markdown_jump, Some(0));
        assert!(state.take_pending_navigation().is_none());
    }

    #[test]
    fn markdown_view_switches_reuse_a_single_source_anchor() {
        let source = "# Start\n\nOpening paragraph.\n\n## Last section\n\nEnding.\n";
        let mut state = TextPreviewState::from_data(
            TextPreviewData::from_source(Arc::new(source.into()), Some("md")),
            None,
            &AppConfig::default(),
        );
        state.center_on_source_line(5);
        assert_eq!(state.markdown_jump, source.find("## Last"));
        state.switch_view_mode(TextViewMode::Raw);
        assert_eq!(state.center_source_line, Some(5));
        state.switch_view_mode(TextViewMode::RenderedMarkdown);
        assert_eq!(state.markdown_jump, source.find("## Last"));
    }

    #[test]
    fn markdown_block_paths_are_distinct_across_roots_children_and_sessions() {
        let session_a = TextPreviewState::from_text(String::new(), None, &AppConfig::default());
        let session_b = TextPreviewState::from_text(String::new(), None, &AppConfig::default());
        let root_a = session_a.markdown_view_id;
        let root_b = session_b.markdown_view_id;
        assert_ne!(root_a, root_b);
        assert_ne!(child_path(child_path(root_a, 0), 0), child_path(root_a, 1));
        assert_ne!(child_path(root_a, 0), child_path(root_b, 0));
    }
}
