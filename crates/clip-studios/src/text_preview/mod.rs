//! Rich interactive text and code preview workbench view.
//!
//! Provides syntax-highlighted code inspection, rendered Markdown viewing, text selection and copying,
//! toggleable line-wrapping, line numbers gutter, regex find toolbar, and external editor escape hatches.

mod markdown;
#[cfg(feature = "obsidian-bases")]
pub use markdown::BasePreview;
pub use markdown::{
    MarkdownAssetScope, MarkdownExcerptData, MarkdownExcerptView, MarkdownNavigation,
    render_lines as render_markdown_lines,
};
mod minimap;
mod raw_code;
mod search;
mod studio;

use minimap::*;
pub use raw_code::build_highlighted_layout_job;
use search::*;

use crate::icons::Icon;
use crate::shell::{EscapeHatch, EscapeHatchLauncher, StudioShell};
use crate::ui_ext::{BODY_FONT_SIZE, MONO_FONT_SIZE};
use crate::{hex_to_c32, hex_to_c32_alpha};
use egui::{self, Color32, CornerRadius, FontId, Stroke, Vec2};
use little_clip_core::config::AppConfig;
use little_clip_core::palette::AppPalette;
use little_clip_core::syntax::detect_language;
use little_clip_core::{BackgroundJobs, JobError, JobTicket};
use regex::RegexBuilder;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, mpsc::Receiver};
use std::time::{Duration, Instant};
use syntect::easy::HighlightLines;
use syntect::parsing::SyntaxReference;

/// Maps syntax highlighting hues into the fixed application palette harmonies.
pub fn map_syntect_color_to_theme(
    style_fg: syntect::highlighting::Color,
    palette: &AppPalette,
) -> Color32 {
    let surface = hex_to_c32(&palette.colors.surface_recessed);
    let readable =
        |preferred| crate::ui_ext::contrast_text_c32_on(surface, surface, Some(preferred), palette);
    let hex = palette.map_syntax_color_hex(style_fg.r, style_fg.g, style_fg.b);
    readable(hex_to_c32(hex))
}

pub use little_clip_core::syntax::SYNTAX_WITH_NEWLINES as SYNTAX_SET;
pub use little_clip_core::syntax::THEME_SET;

const MINIMAP_COLUMNS: usize = 96;
const MINIMAP_WIDTH: f32 = 112.0;
/// Maximum source bytes laid out in one editor fragment. Oversized logical
/// lines are presented as continuation rows so no single egui layout job can
/// shape megabytes of text synchronously.
const MAX_CODE_FRAGMENT_BYTES: usize = 4 * 1024;
const MINIMAP_RETAINED_LINES: usize = 4096;
const MINIMAP_CANCELLATION_CHECK_BYTES: usize = 64 * 1024;
const MINIMAP_SCRATCH_REUSE_LIMIT: usize = 64 * 1024;
const MINIMAP_MAX_SYNTAX_LINE_BYTES: usize = 1024 * 1024;
const MINIMAP_NEUTRAL_COLOR: syntect::highlighting::Color = syntect::highlighting::Color {
    r: 128,
    g: 128,
    b: 128,
    a: 255,
};
const CODE_ROW_HEIGHT_BLOCK_SIZE: usize = 32;
static NEXT_INLINE_TEXT_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy)]
struct CodeFragment {
    start_byte: usize,
    end_byte: usize,
}

/// Immutable text and layout facts that can be reused by independent viewers.
pub struct TextPreviewData {
    content: Arc<String>,
    character_count: usize,
    markdown: Arc<OnceLock<markdown::Document>>,
    language: &'static str,
    is_markdown: bool,
    subtitles: Option<Arc<little_clip_core::subtitles::Document>>,
    subtitle_error: Option<String>,
    code_fragments: Arc<Vec<CodeFragment>>,
    line_first_fragment: Arc<Vec<usize>>,
}

type HighlightSpans = Vec<(usize, usize, Color32)>;

const SYNTAX_CHECKPOINT_STRIDE: usize = 128;
const MAX_SYNTAX_LINE_BYTES: usize = 64 * 1024;

#[derive(Default)]
struct SyntaxStateCache {
    syntax_name: Option<String>,
    checkpoints: Vec<(
        syntect::highlighting::HighlightState,
        syntect::parsing::ParseState,
    )>,
    scratch: String,
    active_line: Option<usize>,
    active_spans: HighlightSpans,
}

impl SyntaxStateCache {
    fn reset_if_needed(
        &mut self,
        syntax: &'static SyntaxReference,
        syn_theme: &'static syntect::highlighting::Theme,
    ) {
        if self.syntax_name.as_deref() != Some(&syntax.name) || self.checkpoints.is_empty() {
            self.syntax_name = Some(syntax.name.clone());
            self.checkpoints.clear();
            let initial = HighlightLines::new(syntax, syn_theme);
            self.checkpoints.push(initial.state());
            self.active_line = None;
            self.active_spans.clear();
        }
    }

    fn normalized_line_input<'a>(
        content: &'a str,
        line_start: usize,
        raw_end: usize,
        scratch: &'a mut String,
    ) -> &'a str {
        let raw = &content[line_start..raw_end];
        if raw.ends_with('\n') && !raw.ends_with("\r\n") {
            raw
        } else {
            scratch.clear();
            scratch.push_str(raw.trim_end_matches(['\r', '\n']));
            scratch.push('\n');
            scratch.as_str()
        }
    }

    fn line_raw_bounds(
        content: &str,
        code_fragments: &[CodeFragment],
        line_first_fragment: &[usize],
        source_line: usize,
    ) -> (usize, usize, usize) {
        let first_frag = line_first_fragment[source_line];
        let line_start = code_fragments[first_frag].start_byte;
        let next_line_start = line_first_fragment
            .get(source_line + 1)
            .map_or(content.len(), |&next| code_fragments[next].start_byte);
        let trimmed_end = line_start
            + content[line_start..next_line_start]
                .trim_end_matches(['\r', '\n'])
                .len();
        (line_start, trimmed_end, next_line_start)
    }

    fn highlighter_at_line(
        &mut self,
        content: &str,
        code_fragments: &[CodeFragment],
        line_first_fragment: &[usize],
        syntax: &'static SyntaxReference,
        source_line: usize,
    ) -> HighlightLines<'static> {
        let syn_theme = &THEME_SET.themes["base16-eighties.dark"];
        self.reset_if_needed(syntax, syn_theme);

        let target_checkpoint = source_line / SYNTAX_CHECKPOINT_STRIDE;
        while self.checkpoints.len() <= target_checkpoint {
            let start_line = (self.checkpoints.len() - 1) * SYNTAX_CHECKPOINT_STRIDE;
            let end_line = start_line + SYNTAX_CHECKPOINT_STRIDE;
            let (hl_state, parse_state) = self.checkpoints.last().unwrap().clone();
            let mut highlighter = HighlightLines::from_state(syn_theme, hl_state, parse_state);
            for line_idx in start_line..end_line {
                let (line_start, trimmed_end, next_line_start) =
                    Self::line_raw_bounds(content, code_fragments, line_first_fragment, line_idx);
                if trimmed_end - line_start > MAX_SYNTAX_LINE_BYTES {
                    let _ = highlighter.highlight_line("\n", &SYNTAX_SET);
                } else {
                    let input = Self::normalized_line_input(
                        content,
                        line_start,
                        next_line_start,
                        &mut self.scratch,
                    );
                    let _ = highlighter.highlight_line(input, &SYNTAX_SET);
                    if self.scratch.capacity() > MAX_SYNTAX_LINE_BYTES {
                        self.scratch = String::new();
                    }
                }
            }
            self.checkpoints.push(highlighter.state());
        }

        let base_line = target_checkpoint * SYNTAX_CHECKPOINT_STRIDE;
        let (hl_state, parse_state) = self.checkpoints[target_checkpoint].clone();
        let mut highlighter = HighlightLines::from_state(syn_theme, hl_state, parse_state);
        for line_idx in base_line..source_line {
            let (line_start, trimmed_end, next_line_start) =
                Self::line_raw_bounds(content, code_fragments, line_first_fragment, line_idx);
            if trimmed_end - line_start > MAX_SYNTAX_LINE_BYTES {
                let _ = highlighter.highlight_line("\n", &SYNTAX_SET);
            } else {
                let input = Self::normalized_line_input(
                    content,
                    line_start,
                    next_line_start,
                    &mut self.scratch,
                );
                let _ = highlighter.highlight_line(input, &SYNTAX_SET);
                if self.scratch.capacity() > MAX_SYNTAX_LINE_BYTES {
                    self.scratch = String::new();
                }
            }
        }
        highlighter
    }

    pub(super) fn highlight_visible_rows(
        &mut self,
        content: &str,
        code_fragments: &[CodeFragment],
        line_first_fragment: &[usize],
        rows: std::ops::Range<usize>,
        syntax: &'static SyntaxReference,
        palette: &AppPalette,
    ) -> Vec<(usize, HighlightSpans)> {
        if rows.is_empty() || code_fragments.is_empty() || line_first_fragment.is_empty() {
            return Vec::new();
        }
        let first_source_line = line_first_fragment
            .partition_point(|first_frag| *first_frag <= rows.start)
            .saturating_sub(1);
        let mut highlighter = self.highlighter_at_line(
            content,
            code_fragments,
            line_first_fragment,
            syntax,
            first_source_line,
        );
        let fallback_color = hex_to_c32(&palette.colors.text_primary);
        self.active_line = None;
        self.active_spans.clear();

        let mut results = Vec::with_capacity(rows.len());
        let mut current_line = first_source_line;
        let mut line_computed = false;
        for row in rows {
            let fragment = code_fragments[row];
            let source_line = line_first_fragment
                .partition_point(|first_frag| *first_frag <= row)
                .saturating_sub(1);
            if !line_computed || source_line != current_line {
                while current_line + 1 < source_line {
                    current_line += 1;
                    let (ls, te, nls) = Self::line_raw_bounds(
                        content,
                        code_fragments,
                        line_first_fragment,
                        current_line,
                    );
                    if te - ls > MAX_SYNTAX_LINE_BYTES {
                        let _ = highlighter.highlight_line("\n", &SYNTAX_SET);
                    } else {
                        let input =
                            Self::normalized_line_input(content, ls, nls, &mut self.scratch);
                        let _ = highlighter.highlight_line(input, &SYNTAX_SET);
                    }
                }
                current_line = source_line;
                let (line_start, trimmed_end, next_line_start) = Self::line_raw_bounds(
                    content,
                    code_fragments,
                    line_first_fragment,
                    source_line,
                );
                self.active_spans.clear();
                if trimmed_end - line_start > MAX_SYNTAX_LINE_BYTES {
                    let _ = highlighter.highlight_line("\n", &SYNTAX_SET);
                    self.active_spans
                        .push((line_start, trimmed_end, fallback_color));
                } else {
                    let input = Self::normalized_line_input(
                        content,
                        line_start,
                        next_line_start,
                        &mut self.scratch,
                    );
                    let mut cursor = line_start;
                    for (style, token) in highlighter
                        .highlight_line(input, &SYNTAX_SET)
                        .unwrap_or_default()
                    {
                        let remaining = trimmed_end.saturating_sub(cursor);
                        if remaining == 0 {
                            break;
                        }
                        let take = token.len().min(remaining);
                        if take > 0 {
                            let fg = map_syntect_color_to_theme(style.foreground, palette);
                            self.active_spans.push((cursor, cursor + take, fg));
                            cursor += take;
                        }
                    }
                    if cursor < trimmed_end {
                        self.active_spans
                            .push((cursor, trimmed_end, fallback_color));
                    }
                }
                if self.scratch.capacity() > MAX_SYNTAX_LINE_BYTES {
                    self.scratch = String::new();
                }
                self.active_line = Some(source_line);
                line_computed = true;
            }

            let mut frag_spans = Vec::new();
            for &(s_start, s_end, fg) in &self.active_spans {
                if s_end <= fragment.start_byte {
                    continue;
                }
                if s_start >= fragment.end_byte {
                    break;
                }
                frag_spans.push((
                    s_start.max(fragment.start_byte),
                    s_end.min(fragment.end_byte),
                    fg,
                ));
            }
            results.push((row, frag_spans));
        }
        results
    }
}

/// Compact, virtualized text preview for embedding in another view.
///
/// Each instance has its own scroll identity while sharing immutable source
/// data with sibling previews.
pub struct InlineTextPreview {
    data: Arc<TextPreviewData>,
    host_size: Vec2,
    id: egui::Id,
    scroll_offset: f32,
    syntax_cache: SyntaxStateCache,
}

impl InlineTextPreview {
    /// Creates a compact preview with a fixed finite host size.
    pub fn new(data: Arc<TextPreviewData>, host_size: Vec2) -> Self {
        assert!(
            host_size.x.is_finite()
                && host_size.y.is_finite()
                && host_size.x > 0.0
                && host_size.y > 0.0,
            "inline text preview requires a positive finite host size"
        );
        Self {
            data,
            host_size,
            id: egui::Id::unique((
                "inline-text-preview",
                NEXT_INLINE_TEXT_ID.fetch_add(1, Ordering::Relaxed),
            )),
            scroll_offset: 0.0,
            syntax_cache: SyntaxStateCache::default(),
        }
    }

    pub fn preferred_height(&self, ui: &egui::Ui, min_rows: usize, max_rows: usize) -> f32 {
        let row_height = ui.fonts_mut(|fonts| fonts.row_height(&FontId::monospace(MONO_FONT_SIZE)));
        let rows = self.data.code_fragments.len().clamp(min_rows, max_rows);
        rows as f32 * (row_height + ui.spacing().item_spacing.y) + 2.0 * crate::ui_ext::SPACE_SM
    }

    pub fn resize(&mut self, size: Vec2) {
        self.host_size = size.max(Vec2::splat(1.0)).min(Vec2::splat(16384.0));
    }

    /// Renders only visible bounded source fragments inside the allocated host.
    pub fn show(&mut self, ui: &mut egui::Ui, palette: &AppPalette) -> egui::Response {
        let (rect, response) = ui.allocate_exact_size(self.host_size, egui::Sense::hover());
        if !ui.is_rect_visible(rect) {
            return response;
        }

        let syntax = find_syntax(self.data.language);
        let data = Arc::clone(&self.data);
        let id = self.id;
        let scroll_offset = self.scroll_offset;
        let syntax_cache = &mut self.syntax_cache;
        let output = ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
            egui::Frame::NONE
                .fill(hex_to_c32(&palette.colors.surface_recessed))
                .stroke(Stroke::new(
                    1.0_f32,
                    hex_to_c32(&palette.colors.surface_panel),
                ))
                .corner_radius(CornerRadius::from(crate::ui_ext::PANEL_CORNER_RADIUS))
                .inner_margin(egui::Margin::from(crate::ui_ext::SPACE_SM))
                .show(ui, |ui| {
                    let fragments = &data.code_fragments;
                    let row_height =
                        ui.fonts_mut(|fonts| fonts.row_height(&FontId::monospace(MONO_FONT_SIZE)));
                    let row_pitch = row_height + ui.spacing().item_spacing.y;
                    // Fragments are single source lines. Keep a fixed row height and clip long
                    // lines to the host width instead of wrapping them.
                    let output = egui::ScrollArea::vertical()
                        .id_salt(id)
                        .auto_shrink([false, false])
                        .vertical_scroll_offset(scroll_offset)
                        .show_rows(ui, row_height, fragments.len(), |ui, rows| {
                            let viewport_origin = ui.max_rect().min;
                            let row_width = ui.available_width();
                            let first_row = rows.start;
                            let row_spans = syntax_cache.highlight_visible_rows(
                                &data.content,
                                fragments,
                                &data.line_first_fragment,
                                rows.clone(),
                                syntax,
                                palette,
                            );
                            for (row, spans) in row_spans {
                                let fragment = fragments[row];
                                let mut job = raw_code::build_fragment_layout_job(
                                    &data.content,
                                    fragment.start_byte,
                                    fragment.end_byte,
                                    &spans,
                                    palette,
                                    &[],
                                );
                                job.wrap.max_width = f32::INFINITY;
                                let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
                                let row_rect = egui::Rect::from_min_size(
                                    egui::pos2(
                                        viewport_origin.x,
                                        viewport_origin.y + (row - first_row) as f32 * row_pitch,
                                    ),
                                    Vec2::new(row_width, row_height),
                                );
                                ui.painter().with_clip_rect(row_rect).galley(
                                    row_rect.min,
                                    galley,
                                    hex_to_c32(&palette.colors.text_primary),
                                );
                            }
                        });
                    output.state.clamped_offset().y
                })
                .inner
        });
        self.scroll_offset = output.inner;
        response
    }
}

impl TextPreviewData {
    fn prepare_markdown(content: &str, is_markdown: bool) -> Arc<OnceLock<markdown::Document>> {
        if is_markdown {
            Arc::new(OnceLock::from(markdown::parse_blocks(content)))
        } else {
            Arc::default()
        }
    }

    /// Prepares shared source data from in-memory text using the preview's normal format detection.
    pub fn from_text(content: Arc<String>) -> Arc<Self> {
        let content = if content.starts_with('\u{feff}') {
            Arc::new(content[char::len_utf8('\u{feff}')..].to_owned())
        } else {
            content
        };
        let line_starts = line_start_offsets(&content);
        let (code_fragments, line_first_fragment) = code_fragments(&content, &line_starts);
        let is_markdown = detect_markdown_text(&content);
        let language = if is_markdown {
            "md"
        } else {
            detect_language(&content, None)
        };

        Arc::new(Self {
            character_count: content.chars().count(),
            markdown: Self::prepare_markdown(&content, is_markdown),
            content,
            language,
            is_markdown,
            subtitles: None,
            subtitle_error: None,
            code_fragments: Arc::new(code_fragments),
            line_first_fragment: Arc::new(line_first_fragment),
        })
    }

    pub fn from_source(content: Arc<String>, extension: Option<&str>) -> Arc<Self> {
        let line_starts = line_start_offsets(&content);
        let (code_fragments, line_first_fragment) = code_fragments(&content, &line_starts);
        let format = extension.and_then(little_clip_core::subtitles::Format::from_extension);
        let (subtitles, subtitle_error) = if let Some(format) = format {
            match little_clip_core::subtitles::Document::parse(
                &content,
                format,
                &AtomicBool::new(false),
            ) {
                Ok(document) => (Some(Arc::new(document)), None),
                Err(error) => (None, Some(error)),
            }
        } else {
            (None, None)
        };
        let language = if format.is_some() {
            "txt"
        } else {
            detect_language(&content, extension)
        };
        let is_markdown =
            extension.and_then(little_clip_core::syntax::map_extension_to_language) == Some("md");

        Arc::new(Self {
            character_count: content.chars().count(),
            markdown: Self::prepare_markdown(&content, is_markdown),
            content,
            language,
            is_markdown,
            subtitles,
            subtitle_error,
            code_fragments: Arc::new(code_fragments),
            line_first_fragment: Arc::new(line_first_fragment),
        })
    }
}

fn code_fragments(text: &str, line_starts: &[usize]) -> (Vec<CodeFragment>, Vec<usize>) {
    let mut fragments = Vec::new();
    let mut line_first_fragment = Vec::with_capacity(line_starts.len());
    for (source_line, &start) in line_starts.iter().enumerate() {
        line_first_fragment.push(fragments.len());
        let end = line_starts
            .get(source_line + 1)
            .copied()
            .unwrap_or(text.len())
            .min(text.len());
        let end = start + text[start..end].trim_end_matches(['\r', '\n']).len();
        if end <= start {
            fragments.push(CodeFragment {
                start_byte: start,
                end_byte: end,
            });
            continue;
        }

        let mut fragment_start = start;
        while fragment_start < end {
            let mut fragment_end = (fragment_start + MAX_CODE_FRAGMENT_BYTES).min(end);
            while !text.is_char_boundary(fragment_end) {
                fragment_end -= 1;
            }
            // UTF-8 characters are at most four bytes, so this only applies
            // when a boundary falls inside one character.
            if fragment_end == fragment_start {
                fragment_end = text[fragment_start..end]
                    .char_indices()
                    .nth(1)
                    .map(|(offset, _)| fragment_start + offset)
                    .unwrap_or(end);
            }
            fragments.push(CodeFragment {
                start_byte: fragment_start,
                end_byte: fragment_end,
            });
            fragment_start = fragment_end;
        }
    }
    (fragments, line_first_fragment)
}

/// Cumulative row heights, updated through a block Fenwick tree as wrapping is
/// measured. Unmeasured rows start at one font row; only heights are retained.
#[derive(Default)]
struct CodeRowHeights {
    key: Option<(f32, f32, f32)>,
    heights: Vec<f32>,
    /// Fenwick sums over fixed-size blocks, not individual rows.
    sums: Vec<f64>,
    next_measurement: usize,
}

impl CodeRowHeights {
    fn reset(&mut self, count: usize, width: f32, height: f32, pixels_per_point: f32) {
        let key = (width, height, pixels_per_point);
        if self.key == Some(key) && self.heights.len() == count {
            return;
        }
        self.key = Some(key);
        self.heights = vec![height; count];
        let block_count = count.div_ceil(CODE_ROW_HEIGHT_BLOCK_SIZE);
        self.sums = vec![0.0; block_count + 1];
        for block in 0..block_count {
            let start = block * CODE_ROW_HEIGHT_BLOCK_SIZE;
            let end = (start + CODE_ROW_HEIGHT_BLOCK_SIZE).min(count);
            self.sums[block + 1] = (end - start) as f64 * height as f64;
        }
        for index in 1..=block_count {
            let parent = index + index.isolate_lowest_one();
            if parent <= block_count {
                self.sums[parent] += self.sums[index];
            }
        }
        self.next_measurement = 0;
    }

    fn set_height(&mut self, row: usize, height: f32) {
        let delta = height as f64 - self.heights[row] as f64;
        self.heights[row] = height;
        let mut index = row / CODE_ROW_HEIGHT_BLOCK_SIZE + 1;
        while index < self.sums.len() {
            self.sums[index] += delta;
            index += index.isolate_lowest_one();
        }
    }

    fn offset(&self, row: usize) -> f32 {
        let row = row.min(self.heights.len());
        let mut block = row / CODE_ROW_HEIGHT_BLOCK_SIZE;
        let mut sum = 0.0_f64;
        while block > 0 {
            sum += self.sums[block];
            block &= block - 1;
        }
        let block_start = (row / CODE_ROW_HEIGHT_BLOCK_SIZE) * CODE_ROW_HEIGHT_BLOCK_SIZE;
        for height in &self.heights[block_start..row] {
            sum += *height as f64;
        }
        sum as f32
    }

    fn total_height(&self) -> f32 {
        self.offset(self.heights.len())
    }

    fn row_at(&self, offset: f32) -> usize {
        let block_count = self.heights.len().div_ceil(CODE_ROW_HEIGHT_BLOCK_SIZE);
        if block_count == 0 {
            return 0;
        }
        let mut block = 0;
        let mut sum = 0.0;
        let mut step = block_count.checked_next_power_of_two().unwrap_or(0);
        while step > 0 {
            let next = block + step;
            if next <= block_count && sum + self.sums[next] <= offset as f64 {
                block = next;
                sum += self.sums[next];
            }
            step >>= 1;
        }
        let start = (block * CODE_ROW_HEIGHT_BLOCK_SIZE).min(self.heights.len());
        let end = (start + CODE_ROW_HEIGHT_BLOCK_SIZE).min(self.heights.len());
        for row in start..end {
            if sum + self.heights[row] as f64 > offset as f64 {
                return row;
            }
            sum += self.heights[row] as f64;
        }
        self.heights.len().saturating_sub(1)
    }
}

/// A syntax-colored, character-free slice of one source line for the minimap.
#[derive(Debug, Clone, PartialEq)]
struct MinimapSegment {
    start_column: usize,
    end_column: usize,
    color: syntect::highlighting::Color,
}

#[derive(Debug, Clone, Default)]
struct MinimapLine {
    segments: Vec<MinimapSegment>,
}

enum MinimapResult {
    Lines(Vec<(usize, MinimapLine)>),
    Cancelled,
}

#[derive(Default)]
struct MinimapCache {
    lines: Vec<(usize, MinimapLine)>,
    job: Option<(JobTicket, Receiver<Result<MinimapResult, JobError>>)>,
    cancelled: Option<Arc<AtomicBool>>,
    started: bool,
    ready: bool,
    failed: bool,
}

/// View mode for markdown vs raw code inspection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextViewMode {
    /// Raw text / code with syntax highlighting and line numbers.
    Raw,
    /// Rendered Markdown with rich formatting.
    RenderedMarkdown,
    /// Subtitle cue timeline and selected caption.
    SubtitleTimeline,
}

/// A matched range in the text for Find navigation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchMatch {
    pub start_byte: usize,
    pub end_byte: usize,
    pub line: usize,
}

/// Interactive UI state for the Big Text Preview modal.
pub struct TextPreviewState {
    pub title: String,
    pub content: Arc<String>,
    character_count: usize,
    markdown: Arc<OnceLock<markdown::Document>>,
    diagram_previews: markdown::Previews,
    md_images: Box<markdown::ImageCache>,
    markdown_view_id: u64,
    markdown_byte: usize,
    markdown_jump: Option<usize>,
    markdown_heading_jump: Option<String>,
    markdown_navigation: markdown::Navigation,
    pub path: Option<PathBuf>,
    pub language: &'static str,
    pub is_markdown: bool,
    pub view_mode: TextViewMode,
    subtitle_view: Option<crate::subtitle_view::Viewer>,
    subtitle_error: Option<String>,
    pub wrap_lines: bool,
    pub show_line_numbers: bool,
    pub editor_cmd: String,

    // Find state
    pub show_find: bool,
    pub find_query: String,
    pub is_regex: bool,
    pub case_sensitive: bool,
    matches: Option<SearchMatchSpool>,
    match_count: u64,
    pub active_match_idx: u64,
    pub regex_error: Option<String>,
    search_error: Option<String>,
    search_revision: u64,
    search_pending: bool,
    search_debounce_until: Option<Instant>,
    search_retry_at: Option<Instant>,
    search_job: Option<SearchMatchJob>,
    pub focus_find_input: bool,

    // Status / Toast notification
    pub status_toast: crate::ui_ext::StatusToast,

    // Scroll state
    pub scroll_to_line: Option<usize>,
    /// One-based source line to center when opening from a file preview.
    pub(crate) center_source_line: Option<usize>,
    /// Exact pixel offset requested by minimap navigation.
    scroll_to_offset: Option<f32>,
    code_fragments: Arc<Vec<CodeFragment>>,
    line_first_fragment: Arc<Vec<usize>>,
    syntax_cache: SyntaxStateCache,
    code_rows: CodeRowHeights,
    code_scroll_offset: f32,
    code_selection: Option<(usize, usize)>,
    code_selection_dragging: bool,
    pub minimap_fraction: f32,
    minimap_view_fraction: f32,
    minimap_content_height: f32,
    minimap_viewport_height: f32,
    minimap_lines: MinimapCache,
    minimap_overflows: bool,
}

fn line_start_offsets(text: &str) -> Vec<usize> {
    let mut starts = vec![0];
    starts.extend(text.bytes().enumerate().filter_map(|(index, byte)| {
        let ends_line =
            byte == b'\n' || (byte == b'\r' && text.as_bytes().get(index + 1) != Some(&b'\n'));
        ends_line.then_some(index + 1)
    }));
    starts
}

pub use little_clip_core::syntax::detect_markdown_text;

#[cfg(any(test, feature = "test-support"))]
pub fn update_search_matches_and_wait(state: &mut TextPreviewState) {
    state.update_search_matches();
    state.search_debounce_until = Some(Instant::now());
    let context = egui::Context::default();
    let deadline = Instant::now() + Duration::from_secs(10);
    while state.search_pending && Instant::now() < deadline {
        state.service_search_jobs(&context, BackgroundJobs::global(), Instant::now());
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(
        !state.search_pending,
        "search job did not finish before timeout"
    );
}

impl TextPreviewState {
    /// Requests centering on a one-based source line when the host reveals a match.
    pub fn center_on_source_line(&mut self, line: usize) {
        if self.is_markdown {
            let fragment = self
                .line_first_fragment
                .get(line.saturating_sub(1))
                .or_else(|| self.line_first_fragment.last())
                .copied();
            if let Some(fragment) = fragment.and_then(|idx| self.code_fragments.get(idx)) {
                self.markdown_byte = fragment.start_byte;
                if self.view_mode == TextViewMode::RenderedMarkdown {
                    self.markdown_jump = Some(fragment.start_byte);
                    return;
                }
            }
        }
        self.center_source_line = Some(line);
    }

    fn switch_view_mode(&mut self, mode: TextViewMode) {
        if self.is_markdown && self.view_mode != mode {
            match mode {
                TextViewMode::RenderedMarkdown => {
                    self.show_find = false;
                    self.focus_find_input = false;
                    self.markdown_jump = Some(self.markdown_byte);
                }
                TextViewMode::Raw => {
                    let line = self.line_first_fragment.partition_point(|&row| {
                        self.code_fragments
                            .get(row)
                            .is_some_and(|part| part.start_byte <= self.markdown_byte)
                    });
                    self.center_source_line = Some(line.max(1));
                }
                _ => {}
            }
        }
        self.view_mode = mode;
    }

    pub fn select_subtitle(&mut self, cue: usize) {
        if let Some(viewer) = &mut self.subtitle_view {
            viewer.select(cue);
            self.view_mode = TextViewMode::SubtitleTimeline;
        }
    }

    /// Restricts dependent images to the host's observed source context.
    pub fn set_markdown_asset_scope(&mut self, scope: MarkdownAssetScope) {
        self.md_images.clear();
        self.markdown_navigation.cancel_lookup();
        self.md_images.scope = scope;
    }

    pub(crate) fn relocate_markdown_source(&mut self, source: crate::file_source::FileSource) {
        let mut scope = self.md_images.scope.clone();
        scope.replace_source(Some(source));
        self.set_markdown_asset_scope(scope);
    }

    pub(crate) fn inherit_markdown_asset_scope(
        &mut self,
        previous: &Self,
        source: Option<crate::file_source::FileSource>,
    ) {
        self.md_images.scope = previous.md_images.scope.clone();
        self.md_images.scope.replace_source(source);
    }

    fn show_subtitle_source(&mut self) {
        self.center_source_line = self
            .subtitle_view
            .as_ref()
            .and_then(|viewer| viewer.source_line());
        self.view_mode = TextViewMode::Raw;
    }

    /// Creates a new text preview from in-memory text.
    pub fn from_text(text: String, title: Option<String>, config: &AppConfig) -> Self {
        Self::from_data(TextPreviewData::from_text(Arc::new(text)), title, config)
    }

    /// Creates an independent view state from reusable immutable text data.
    pub fn from_data(
        data: Arc<TextPreviewData>,
        title: Option<String>,
        config: &AppConfig,
    ) -> Self {
        let title = title.unwrap_or_else(|| {
            if data.is_markdown {
                "Markdown Preview".to_string()
            } else if data.language != "txt" {
                format!("{} Code Preview", data.language.to_uppercase())
            } else {
                "Text Preview".to_string()
            }
        });
        let show_line_numbers = data.language != "txt" && !data.is_markdown;
        let view_mode = if data.subtitles.is_some() {
            TextViewMode::SubtitleTimeline
        } else if data.is_markdown {
            TextViewMode::RenderedMarkdown
        } else {
            TextViewMode::Raw
        };

        Self::from_data_with_path(data, title, None, config, show_line_numbers, view_mode)
    }

    fn from_data_with_path(
        data: Arc<TextPreviewData>,
        title: String,
        path: Option<PathBuf>,
        config: &AppConfig,
        show_line_numbers: bool,
        view_mode: TextViewMode,
    ) -> Self {
        Self {
            title,
            content: Arc::clone(&data.content),
            character_count: data.character_count,
            markdown: Arc::clone(&data.markdown),
            diagram_previews: Default::default(),
            md_images: Default::default(),
            markdown_view_id: NEXT_INLINE_TEXT_ID.fetch_add(1, Ordering::Relaxed),
            markdown_byte: 0,
            markdown_jump: None,
            markdown_heading_jump: None,
            markdown_navigation: Default::default(),
            path,
            language: data.language,
            is_markdown: data.is_markdown,
            view_mode,
            subtitle_view: data
                .subtitles
                .clone()
                .map(crate::subtitle_view::Viewer::new),
            subtitle_error: data.subtitle_error.clone(),
            wrap_lines: true,
            show_line_numbers,
            editor_cmd: config.text.resolve_editor(),
            show_find: false,
            find_query: String::new(),
            is_regex: false,
            case_sensitive: false,
            matches: None,
            match_count: 0,
            active_match_idx: 0,
            regex_error: None,
            search_error: None,
            search_revision: 0,
            search_pending: false,
            search_debounce_until: None,
            search_retry_at: None,
            search_job: None,
            focus_find_input: false,
            status_toast: crate::ui_ext::StatusToast::new(),
            scroll_to_line: None,
            center_source_line: None,
            scroll_to_offset: None,
            code_fragments: Arc::clone(&data.code_fragments),
            line_first_fragment: Arc::clone(&data.line_first_fragment),
            syntax_cache: SyntaxStateCache::default(),
            code_rows: CodeRowHeights::default(),
            code_scroll_offset: 0.0,
            code_selection: None,
            code_selection_dragging: false,
            minimap_fraction: 0.0,
            minimap_view_fraction: 1.0,
            minimap_content_height: 1.0,
            minimap_viewport_height: 1.0,
            minimap_lines: MinimapCache::default(),
            minimap_overflows: false,
        }
    }

    /// Creates a new text preview from a file on disk.
    pub fn from_file<P: AsRef<Path>>(path: P, config: &AppConfig) -> Option<Self> {
        let path_ref = path.as_ref();
        let ext =
            little_clip_core::diagram::Format::source_extension_hint(path_ref).or_else(|| {
                path_ref
                    .extension()
                    .is_none()
                    .then(|| {
                        path_ref
                            .file_name()
                            .and_then(|name| name.to_str())
                            .map(|name| name.trim_start_matches('.'))
                    })
                    .flatten()
            });
        let source = ext
            .and_then(little_clip_core::syntax::map_extension_to_language)
            .filter(|language| *language == "md")
            .map(|_| crate::file_source::FileSource::capture(path_ref))
            .transpose()
            .ok()?;
        let content = if little_clip_core::subtitles::is_subtitle_path(path_ref) {
            String::from_utf8(
                crate::file_source::read_file_snapshot(
                    path_ref,
                    little_clip_core::subtitles::MAX_BYTES,
                )
                .ok()?,
            )
            .ok()?
        } else {
            little_clip_ops::read_text_file_preview(path_ref, 2 * 1024 * 1024)?
        };
        let data = TextPreviewData::from_source(Arc::new(content), ext);
        let title = path_ref
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "Text file".to_string());
        let show_line_numbers = data.language != "txt" && !data.is_markdown;
        let view_mode = if data.subtitles.is_some() {
            TextViewMode::SubtitleTimeline
        } else if data.is_markdown {
            TextViewMode::RenderedMarkdown
        } else {
            TextViewMode::Raw
        };
        let mut state = Self::from_data_with_path(
            data,
            title,
            Some(path_ref.to_path_buf()),
            config,
            show_line_numbers,
            view_mode,
        );
        if let Some(source) = source {
            if crate::file_source::FileSource::capture(path_ref).ok()? != source {
                return None;
            }
            state.set_markdown_asset_scope(MarkdownAssetScope::for_source(source));
        }
        Some(state)
    }

    fn display_row_for_byte(&self, byte: usize) -> usize {
        self.code_fragments
            .partition_point(|fragment| fragment.start_byte <= byte)
            .saturating_sub(1)
            .min(self.code_fragments.len().saturating_sub(1))
    }
}

/// Helper to find syntax definition for language string.
pub fn find_syntax(lang: &str) -> &'static SyntaxReference {
    little_clip_core::syntax::highlight_syntax(lang, true)
}
#[cfg(test)]
mod tests;
