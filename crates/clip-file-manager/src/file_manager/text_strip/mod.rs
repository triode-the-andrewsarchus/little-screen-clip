//! Bounded, whole-document summaries for passive horizontal file previews.
mod analysis;
mod cells;
mod metadata;
mod raster;
pub(super) mod selection;
mod stream;
#[cfg(test)]
mod tests;
pub(super) use analysis::{Highlight, expand_tabs, is_typescript_source, known_text, load, read};
pub(super) use raster::{palette_colors, render};

use std::mem::size_of_val;
use syntect::highlighting::Color;

const COLUMNS: usize = 96;
const BINS: usize = 1024;
const EXCERPT_LINES: usize = 6;
const SHORT_FILE_LINES: u64 = 20;
const EXCERPT_COLUMNS: usize = 200;
const COLORS: [Color; 9] = [
    Color {
        r: 211,
        g: 208,
        b: 200,
        a: 255,
    },
    Color {
        r: 116,
        g: 115,
        b: 105,
        a: 255,
    },
    Color {
        r: 242,
        g: 119,
        b: 122,
        a: 255,
    },
    Color {
        r: 249,
        g: 145,
        b: 87,
        a: 255,
    },
    Color {
        r: 255,
        g: 204,
        b: 102,
        a: 255,
    },
    Color {
        r: 153,
        g: 204,
        b: 153,
        a: 255,
    },
    Color {
        r: 102,
        g: 204,
        b: 204,
        a: 255,
    },
    Color {
        r: 102,
        g: 153,
        b: 204,
        a: 255,
    },
    Color {
        r: 204,
        g: 153,
        b: 204,
        a: 255,
    },
];

#[derive(Clone)]
pub(in crate::file_manager) struct Document {
    pub lines: u64,
    pub language: String,
    pub badge: String,
    pub note: String,
    pub metadata: Option<metadata::Summary>,
    pub workflow: Option<std::sync::Arc<clip_file_formats::workflow::Graph>>,
    pub diagram: Option<super::diagram_strip::Document>,
    pub license: Option<clip_file_formats::license::Match>,
    pub markdown: Option<crate::file_source::FileSource>,
    source: crate::file_source::FileSource,
    minimap: std::sync::Arc<Minimap>,
}
struct Minimap {
    bytes: usize,
    columns: usize,
    bins: Vec<Bin>,
}
struct Bin {
    start: u64,
    end: u64,
    bytes: std::ops::Range<u64>,
    last_line: String,
    cells: cells::Cells,
    excerpt: Vec<ExcerptLine>,
}
#[derive(Clone)]
pub(super) struct ExcerptLine {
    number: u64,
    text: Box<str>,
    runs: Box<[(u16, u8)]>,
}

// Each excerpt holds at most EXCERPT_COLUMNS scalars and one ellipsis.
const _: () = assert!(4 * EXCERPT_COLUMNS + '…'.len_utf8() <= u16::MAX as usize);
const _: () = assert!(COLORS.len() <= u8::MAX as usize);

impl ExcerptLine {
    fn spans(&self) -> impl Iterator<Item = (&str, usize)> {
        let mut start = 0;
        self.runs.iter().map(move |&(end, category)| {
            let text = &self.text[start..usize::from(end)];
            start = usize::from(end);
            (text, usize::from(category))
        })
    }

    pub(super) fn layout(
        &self,
        font_id: &egui::FontId,
        weak: egui::Color32,
        palette: &little_clip_core::palette::AppPalette,
    ) -> egui::text::LayoutJob {
        let mut job = egui::text::LayoutJob::default();
        job.append(
            &format!("{:>6}  ", self.number),
            0.0,
            egui::TextFormat {
                font_id: font_id.clone(),
                color: weak,
                ..Default::default()
            },
        );
        self.append_source(&mut job, font_id, palette);
        job
    }
    fn append_source(
        &self,
        job: &mut egui::text::LayoutJob,
        font_id: &egui::FontId,
        palette: &little_clip_core::palette::AppPalette,
    ) {
        for (text, category) in self.spans() {
            job.append(
                text,
                0.0,
                egui::TextFormat {
                    font_id: font_id.clone(),
                    color: crate::text_preview::map_syntect_color_to_theme(
                        COLORS[category],
                        palette,
                    ),
                    ..Default::default()
                },
            );
        }
    }
}

impl Bin {
    fn heap_bytes(&self) -> usize {
        let mut bytes = self.last_line.capacity()
            + self.cells.heap_bytes()
            + self.excerpt.capacity() * size_of::<ExcerptLine>();
        for line in &self.excerpt {
            bytes += line.text.len() + size_of_val(&*line.runs);
        }
        bytes
    }
}

impl Document {
    pub(super) fn inline(&self) -> bool {
        (1..=3).contains(&self.lines) && self.diagram.is_none()
    }

    /// Use a complete line per band. The same bands drive opening and selection.
    pub(super) fn paint_inline(
        &self,
        ui: &egui::Ui,
        rect: egui::Rect,
        palette: &little_clip_core::palette::AppPalette,
    ) -> egui::Rect {
        let h = (rect.height() / self.lines as f32).clamp(1., 20.);
        let area = egui::Rect::from_center_size(
            rect.center(),
            egui::vec2(rect.width(), h * self.lines as f32),
        );
        let painter = ui.painter_at(rect);
        let font = egui::FontId::monospace((h - 3.).clamp(9., 14.));
        for (i, line) in self
            .minimap
            .bins
            .iter()
            .flat_map(|b| &b.excerpt)
            .enumerate()
        {
            let mut job = egui::text::LayoutJob::default();
            line.append_source(&mut job, &font, palette);
            job.wrap = egui::text::TextWrapping::truncate_at_width((rect.width() - 16.).max(1.));
            let galley = painter.layout_job(job);
            let top = area.top() + i as f32 * h + (h - galley.size().y) * 0.5;
            painter.galley(
                egui::pos2(rect.left() + 8., top),
                galley,
                ui.visuals().text_color(),
            );
        }
        area
    }

    pub(super) fn fraction(&self, rect: egui::Rect, pos: egui::Pos2) -> f32 {
        if self.inline() {
            ((pos.y - rect.top()) / rect.height()).clamp(0., 1.)
        } else {
            ((pos.x - rect.left()) / rect.width()).clamp(0., 1.)
        }
    }

    pub(super) fn excerpt(&self, count: usize) -> Vec<ExcerptLine> {
        self.minimap
            .bins
            .iter()
            .flat_map(|bin| &bin.excerpt)
            .take(count)
            .cloned()
            .collect()
    }

    pub(super) fn retained_bytes(&self) -> usize {
        size_of::<Self>()
            + self.workflow.as_ref().map_or(0, |g| g.heap_bytes())
            + self.language.capacity()
            + self.badge.capacity()
            + self.note.capacity()
            + self.minimap.bytes
    }

    pub(super) fn line_at(&self, fraction: f32, width: usize) -> usize {
        self.minimap.bins[self.display_range(fraction, width).start].start as usize + 1
    }
    fn display_range(&self, fraction: f32, width: usize) -> std::ops::Range<usize> {
        let width = width.clamp(1, 2048);
        let columns = width.min(self.minimap.bins.len());
        let pixel = ((fraction.clamp(0.0, 1.0) * width as f32) as usize).min(width - 1);
        let x = ((pixel + 1) * columns).div_ceil(width) - 1;
        x * self.minimap.bins.len() / columns..(x + 1) * self.minimap.bins.len() / columns
    }
    fn display_extent(&self, bins: &std::ops::Range<usize>, width: usize) -> (f32, f32) {
        let columns = width.min(self.minimap.bins.len());
        let slot = |bin: usize| ((bin + 1) * columns).div_ceil(self.minimap.bins.len()) - 1;
        let edge = |x| (x * width / columns) as f32 / width as f32;
        (edge(slot(bins.start)), edge(slot(bins.end - 1) + 1))
    }
    pub(super) fn excerpt_ui(
        &self,
        ui: &mut egui::Ui,
        fraction: f32,
        width: usize,
        palette: &little_clip_core::palette::AppPalette,
    ) {
        let short_file = self.lines <= SHORT_FILE_LINES;
        let range = if short_file {
            0..self.minimap.bins.len()
        } else {
            self.display_range(fraction, width)
        };
        let start = range.start;
        let first = self.minimap.bins[start].start + 1;
        let last = self.minimap.bins[range.end - 1].end;
        if self.lines == 0 {
            ui.label("Empty text file");
            return;
        }
        ui.label(format!(
            "{} · {} lines · lines {first}–{last}",
            self.language, self.lines
        ));
        if !self.note.is_empty() {
            ui.label(&self.note);
        }
        let width = (ui.ctx().content_rect().width() - 40.0).clamp(160.0, 760.0);
        ui.set_width(width);
        let font_id = egui::FontId::monospace(14.0);
        let mut remaining = if short_file {
            let screen = ui.ctx().content_rect();
            let pointer_y = ui.ctx().pointer_hover_pos().map_or(screen.top(), |p| p.y);
            let content_top = ui.cursor().top().max(pointer_y + 16.0);
            // Reserve frame padding and the heading inside the one-third-window
            // budget, and shrink further when hovering near the bottom edge.
            let height = (screen.height() / 3.0 - 40.0)
                .min(screen.bottom() - content_top - 12.0)
                .max(0.0);
            let row_height =
                ui.fonts_mut(|fonts| fonts.row_height(&font_id)) + ui.spacing().item_spacing.y;
            (height / row_height).floor() as usize
        } else {
            EXCERPT_LINES
        };
        for line in self.minimap.bins[start..]
            .iter()
            .flat_map(|bin| &bin.excerpt)
        {
            if remaining == 0 {
                break;
            }
            remaining -= 1;
            let mut job = line.layout(&font_id, ui.visuals().weak_text_color(), palette);
            job.wrap.max_width = width;
            job.wrap.max_rows = 1;
            job.wrap.break_anywhere = true;
            ui.add(egui::Label::new(job).selectable(false));
        }
    }
}
