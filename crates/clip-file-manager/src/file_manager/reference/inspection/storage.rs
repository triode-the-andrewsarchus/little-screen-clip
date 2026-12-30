//! Storage diagrams share the inspector's record selection. A layout uses
//! offsets from the reader; the treemap uses only declared member sizes.
use super::*;
use clip_file_formats::inspection::storage::{Layout, Region, Tile};
use clip_ui::buttons::choice;
use egui::{Pos2, Sense, Stroke, StrokeKind};
use little_clip_core::file_inventory::format_size;

#[derive(Default, Clone, Copy, PartialEq)]
enum Mode {
    #[default]
    Layout,
    Size,
    Tree,
}

#[derive(Default)]
pub(super) struct State {
    mode: Mode,
    folder: Option<usize>,
    window: Window,
}

#[derive(Default)]
struct Window {
    zoom: f64,
    center: f64,
    linear: bool,
}

fn domain(map: &Layout) -> (u64, f64) {
    let origin = if map.unit == "address" {
        map.ranges.iter().map(|r| r.start).min().unwrap_or(0)
    } else {
        0
    };
    (origin, (map.size - origin).max(1) as f64)
}

// Sparse address spaces may separate the executable, libraries, stack and
// kernel by multiple enormous holes. Subtract gaps as integers before scaling
// so page-sized regions near the end of a 64-bit space remain visible.
#[derive(Debug, PartialEq)]
struct Gap {
    start: u64,
    end: u64,
    removed: u64,
}
fn bank_gaps(map: &Layout, window: &Window) -> Vec<Gap> {
    if map.unit != "address" || window.linear || window.zoom > 1. {
        return Vec::new();
    }
    let mut ranges: Vec<_> = map.ranges.iter().map(|r| (r.start, r.end)).collect();
    ranges.sort_unstable();
    let mut end = domain(map).0;
    let mut mapped = 0u64;
    let mut gaps = vec![];
    for (a, b) in ranges {
        if a > end {
            gaps.push(Gap {
                start: end,
                end: a,
                removed: 0,
            });
        }
        mapped += b.saturating_sub(a.max(end));
        end = end.max(b);
    }
    let mut removed = 0;
    gaps.retain_mut(|g| {
        let length = g.end - g.start;
        if length <= mapped.saturating_mul(3) {
            return false;
        }
        removed += length;
        g.removed = removed;
        true
    });
    gaps
}

impl Window {
    fn visible(&self, map: &Layout) -> (f64, f64) {
        let (_, span) = domain(map);
        let width = (span / self.zoom.max(1.)).max(1.);
        let start = (self.center * span - width / 2.).clamp(0., span - width);
        (start, start + width)
    }
    fn fit(&mut self, map: &Layout, region: &Region) {
        let (origin, span) = domain(map);
        self.zoom = (span / (region.end - region.start) as f64 * 0.9).clamp(1., Self::limit(map));
        self.center = ((region.start - origin) as f64 + (region.end - origin) as f64) / (2. * span);
    }
    fn limit(map: &Layout) -> f64 {
        if map.unit == "address" {
            domain(map).1.max(2.)
        } else {
            65536.
        }
    }
    fn controls(&mut self, ui: &mut Ui, map: &Layout, selected: usize) {
        if self.zoom < 1. {
            self.center = 0.5;
            self.zoom = 1.;
        }
        ui.add(
            egui::Slider::new(&mut self.zoom, 1.0..=Self::limit(map))
                .logarithmic(true)
                .suffix("×")
                .max_decimals(1)
                .text("Zoom"),
        );
        if ui.button("Fit all").clicked() {
            self.zoom = 1.;
            self.center = 0.5;
        }
        if map.unit == "address" && self.zoom <= 1. {
            ui.checkbox(&mut self.linear, "True scale")
                .on_hover_text("Keep all gaps between distant address ranges");
        }
        let target = map.ranges.iter().find(|r| r.row == selected);
        if ui
            .add_enabled(target.is_some(), egui::Button::new("Fit selection"))
            .clicked()
            && let Some(region) = target
        {
            self.fit(map, region);
        }
    }
}

impl State {
    /// None delegates to the existing file tree. Some(None) means the
    /// storage view drew without a change in selection.
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        doc: &Report,
        c: WorkbenchColors,
        height: f32,
        selected: usize,
    ) -> Option<Option<usize>> {
        let map = doc.storage.map.as_ref();
        let tree = &doc.storage.tree;
        if map.is_none() && tree.is_empty() {
            return None;
        }
        self.toolbar(ui, doc, selected);
        if self.mode == Mode::Tree {
            return None;
        }
        let (rect, response) = ui.allocate_exact_size(
            vec2(
                ui.available_width(),
                height.min((ui.available_height() * 0.58).max(22.)),
            ),
            Sense::click_and_drag(),
        );
        let mut plot = Plot {
            ui,
            doc,
            c,
            pointer: response.hover_pos(),
            selected: Some(selected),
            hit: None,
        };
        if let Some(layout) = map.filter(|_| self.mode == Mode::Layout) {
            plot.layout(rect, layout, &self.window);
            if response.dragged() {
                let delta = f64::from(response.drag_delta().x / rect.width().max(1.));
                let pad = 0.5 / self.window.zoom;
                self.window.center = (self.window.center.clamp(pad, 1. - pad)
                    - delta / self.window.zoom)
                    .clamp(pad, 1. - pad);
            }
        } else {
            plot.folder(rect, self.folder.unwrap_or(doc.rows.len()));
        }
        Some(self.interact(doc, plot.hit, response))
    }

    fn toolbar(&mut self, ui: &mut Ui, doc: &Report, selected: usize) {
        let map = doc.storage.map.as_ref();
        let tree = &doc.storage.tree;
        let hardware = matches!(&doc.visual,Visual::Graph(g) if g.inventory_start.is_none());
        if map.is_none() && self.mode == Mode::Layout {
            self.mode = if hardware { Mode::Tree } else { Mode::Size };
            self.folder = initial_folder(doc);
        }
        ui.horizontal_wrapped(|ui| {
            if let Some(map) = map {
                let label = match (map.piece, map.unit.as_str()) {
                    (Some(_), _) => "Pieces",
                    (_, "frames") => "Tracks",
                    (_, "address") => "Addresses",
                    (_, "bytes")
                        if doc.title.contains("FPGA")
                            || doc.title.starts_with("Linux kernel")
                            || doc.title.starts_with("U-Boot") =>
                    {
                        "File layout"
                    }
                    _ => "Disk layout",
                };
                choice(ui, &mut self.mode, Mode::Layout, label);
            }
            if !tree.is_empty() {
                choice(ui, &mut self.mode, Mode::Size, "Sizes");
            }
            if matches!(doc.visual, Visual::Graph(_)) {
                choice(
                    ui,
                    &mut self.mode,
                    Mode::Tree,
                    if hardware { "Hardware" } else { "File tree" },
                );
            }
            match self.mode {
                Mode::Layout => {
                    if let Some(map) = map {
                        self.window.controls(ui, map, selected);
                    }
                }
                Mode::Size => self.breadcrumb(ui, doc),
                Mode::Tree => (),
            }
        });
    }

    fn interact(
        &mut self,
        doc: &Report,
        hit: Option<usize>,
        response: egui::Response,
    ) -> Option<usize> {
        let tree = &doc.storage.tree;
        if let Some(index) = hit {
            let row = &doc.rows[index];
            let clicked = response.clicked();
            response.on_hover_text(format!("{} · {}\n{}", row.name, row.value, row.detail));
            if clicked {
                if self.mode == Mode::Size && !tree[index].children.is_empty() {
                    self.folder = Some(index);
                }
                return Some(index);
            }
        }
        None
    }

    fn breadcrumb(&mut self, ui: &mut Ui, doc: &Report) {
        let root = doc.rows.len();
        if ui
            .add_enabled(self.folder.is_some(), egui::Button::new("All files"))
            .clicked()
        {
            self.folder = None;
        }
        if let Some(index) = self.folder
            && let Visual::Graph(g) = &doc.visual
            && ui.button("Up").clicked()
        {
            self.folder = g.nodes[index].parent;
        }
        let total = doc.storage.tree[self.folder.unwrap_or(root)].total;
        let label = self.folder.map_or("listed", |i| doc.rows[i].name.as_str());
        ui.add(egui::Label::new(format!("{} · {label}", format_size(total))).truncate());
    }
}

pub(super) fn strip(ui: &Ui, rect: Rect, doc: &Report, c: WorkbenchColors) {
    let mut plot = Plot {
        ui,
        doc,
        c,
        pointer: None,
        selected: None,
        hit: None,
    };
    if let Some(layout) = &doc.storage.map {
        plot.layout(rect, layout, &Window::default());
    } else {
        plot.folder(rect, initial_folder(doc).unwrap_or(doc.rows.len()));
    }
}

fn initial_folder(doc: &Report) -> Option<usize> {
    let mut parent = doc.rows.len();
    while let [child] = doc.storage.tree[parent].children.as_slice() {
        if doc.storage.tree[child.row].children.is_empty() {
            break;
        }
        parent = child.row;
    }
    (parent != doc.rows.len()).then_some(parent)
}

// Use a dark fill and light type on each tile in either application theme.
const COLORS: [Color32; 8] = [
    Color32::from_rgb(25, 111, 112),
    Color32::from_rgb(57, 91, 157),
    Color32::from_rgb(141, 79, 57),
    Color32::from_rgb(106, 76, 147),
    Color32::from_rgb(52, 104, 136),
    Color32::from_rgb(141, 61, 98),
    Color32::from_rgb(77, 109, 62),
    Color32::from_rgb(128, 94, 32),
];

struct Plot<'a> {
    ui: &'a Ui,
    doc: &'a Report,
    c: WorkbenchColors,
    pointer: Option<Pos2>,
    selected: Option<usize>,
    hit: Option<usize>,
}

fn color(kind: &str, index: usize) -> Color32 {
    match kind {
        "Uninspected" | "Unknown" | "External" => Color32::from_rgb(78, 71, 76),
        "Unmapped" | "Sparse" => Color32::from_rgb(58, 68, 85),
        "Allocated" | "In use" => COLORS[0],
        "Free" => Color32::from_rgb(58, 68, 85),
        "Bad cluster" => COLORS[5],
        "Backing" => COLORS[3],
        "Compressed" => COLORS[1],
        "Zero" => COLORS[4],
        _ => COLORS[index % COLORS.len()],
    }
}

impl Plot<'_> {
    fn tile(&mut self, area: Rect, index: usize, fill: Color32, label: &str) {
        if !area.is_positive() {
            return;
        }
        let hovered = self.pointer.is_some_and(|p| area.contains(p));
        if hovered {
            self.hit = Some(index);
        }
        let rect = if area.size().min_elem() > 4. {
            area.shrink(0.8)
        } else {
            area
        };
        let p = self.ui.painter_at(rect);
        let radius = if rect.size().min_elem() > 12. { 3 } else { 0 };
        p.rect_filled(rect, radius, fill);
        if hovered || self.selected == Some(index) {
            p.rect_stroke(
                rect,
                radius,
                Stroke::new(2., Color32::WHITE),
                StrokeKind::Inside,
            );
        }
        if rect.width() < 32. || rect.height() < 14. {
            return;
        }
        let row = &self.doc.rows[index];
        let two = rect.height() > 36.;
        let line = |text: &str, y: f32, size: f32, tint: Color32| {
            let mut job = egui::text::LayoutJob::simple_singleline(
                text.into(),
                FontId::proportional(size),
                tint,
            );
            job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width() - 12.);
            let galley = p.layout_job(job);
            p.galley(
                pos2(rect.left() + 6., y - galley.size().y / 2.),
                galley,
                tint,
            );
        };
        let y = rect.center().y;
        line(label, if two { y - 8. } else { y }, 12., Color32::WHITE);
        if two {
            line(&row.value, y + 8., 11., Color32::from_gray(230));
        }
    }

    fn folder(&mut self, rect: Rect, index: usize) {
        let entries = &self.doc.storage.tree[index].children;
        let mut pending = vec![(rect, entries.as_slice())];
        while let Some((area, tiles)) = pending.pop() {
            if area.size().min_elem() < 0.5 || tiles.is_empty() {
                continue;
            }
            if let [tile] = tiles {
                let row = tile.row;
                let entry = &self.doc.rows[row];
                let name = entry.name.rsplit('/').next().unwrap_or(&entry.name);
                let folder = !self.doc.storage.tree[row].children.is_empty();
                let label = if folder {
                    format!("{name}/")
                } else {
                    name.to_string()
                };
                self.tile(area, row, COLORS[row % COLORS.len()], &label);
            } else {
                let (at, ratio) = split(tiles);
                let (a, b) = if area.width() > area.height() {
                    area.split_left_right_at_fraction(ratio)
                } else {
                    area.split_top_bottom_at_fraction(ratio)
                };
                pending.push((b, &tiles[at..]));
                pending.push((a, &tiles[..at]));
            }
        }
    }

    fn axis(&self, rect: Rect, map: &Layout, start: f64, end: f64, origin: u64) -> Rect {
        let mut body = rect;
        let p = self.ui.painter_at(rect);
        if rect.height() > 46. && rect.width() > 110. {
            body.min.y += 19.;
            let format = |v: f64| match map.piece {
                Some(size) => format!("Piece {}", v as u64 / size),
                None if map.unit == "address" => {
                    let address = if end == domain(map).1 && v == end.ceil() - 1. {
                        map.size - 1
                    } else {
                        origin.saturating_add(v as u64)
                    };
                    format!("0x{address:08X}")
                }
                None if map.unit == "bytes" => format_size(v as u64),
                None => format!("{} {}", v as u64, map.unit),
            };
            let last = if map.piece.is_some() || map.unit == "address" {
                end.ceil() - 1.
            } else {
                end
            };
            p.text(
                rect.left_top(),
                Align2::LEFT_TOP,
                format(start),
                FontId::monospace(11.),
                self.c.text_secondary,
            );
            p.text(
                rect.right_top(),
                Align2::RIGHT_TOP,
                format(last),
                FontId::monospace(11.),
                self.c.text_secondary,
            );
        }
        body
    }

    fn layout(&mut self, rect: Rect, map: &Layout, window: &Window) {
        let (start, end) = window.visible(map);
        let (origin, _) = domain(map);
        let gaps = bank_gaps(map, window);
        let body = self.axis(rect, map, start, end, origin);
        let p = self.ui.painter_at(rect);
        p.rect_filled(body, 3, self.c.recessed);
        let x = |v: f64| body.left() + body.width() * ((v - start) / (end - start)) as f32;
        let gap_width = (0.16 / gaps.len().max(1) as f64).min(0.08);
        let visible = map.size - origin - gaps.last().map_or(0, |g| g.removed);
        let scale = (1. - gap_width * gaps.len() as f64) / visible.max(1) as f64;
        let position = |addr: u64| {
            if gaps.is_empty() {
                return x((addr - origin) as f64);
            }
            let n = gaps.partition_point(|g| g.end <= addr);
            let removed = gaps[..n].last().map_or(0, |g| g.removed);
            let t = (addr - origin - removed) as f64 * scale + n as f64 * gap_width;
            body.left() + body.width() * t as f32
        };
        for gap in &gaps {
            if gap_width * f64::from(body.width()) >= 12. {
                p.text(
                    pos2(
                        (position(gap.start) + position(gap.end)) / 2.,
                        body.center().y,
                    ),
                    Align2::CENTER_CENTER,
                    "//",
                    FontId::monospace(12.),
                    self.c.text_secondary,
                );
            }
        }
        let top = |r: &Region| matches!(r.kind.as_str(), "Partition" | "Region");
        let (upper, lower) = if map.ranges.iter().any(top) && map.ranges.iter().any(|r| !top(r)) {
            body.split_top_bottom_at_fraction(0.38)
        } else {
            (body, body)
        };
        for (i, region) in map.ranges.iter().enumerate() {
            let mut tile = if top(region) { upper } else { lower };
            tile.min.x = position(region.start).max(body.left());
            tile.max.x = position(region.end).min(body.right());
            if tile.width() <= 0. {
                continue;
            }
            let row = &self.doc.rows[region.row];
            let label = if region.kind == "File" {
                row.name.rsplit('/').next().unwrap_or_default()
            } else {
                &row.name
            };
            self.tile(tile, region.row, color(&region.kind, i), label);
        }
        if let Some(piece) = map.piece {
            // Thin markers remain readable at high piece counts by grouping.
            let step = ((end - start) / piece as f64 / f64::from((body.width() / 7.).max(1.)))
                .ceil()
                .max(1.)
                * piece as f64;
            let first = (start / step).ceil() * step;
            for i in 0..512 {
                let pos = first + f64::from(i) * step;
                if pos >= end {
                    break;
                }
                p.vline(
                    x(pos),
                    body.y_range(),
                    Stroke::new(1., Color32::from_white_alpha(70)),
                );
            }
        }
    }
}

/// Split a sorted prefix-sum range near half its area; no scan per split.
fn split(tiles: &[Tile]) -> (usize, f32) {
    let start = tiles[0].start;
    let size = tiles[tiles.len() - 1].end - start;
    let pivot = start + size / 2;
    let at = tiles
        .partition_point(|t| t.end <= pivot)
        .clamp(1, tiles.len() - 1);
    (
        at,
        ((tiles[at - 1].end - start) as f64 / size as f64) as f32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_selection_keeps_edges_in_view() {
        let map = Layout {
            size: 1000,
            unit: "bytes".into(),
            piece: None,
            ranges: vec![],
        };
        let mut window = Window::default();
        assert_eq!(window.visible(&map), (0., 1000.));
        for start in [0, 480, 960] {
            window.fit(
                &map,
                &Region {
                    start,
                    end: start + 40,
                    row: 0,
                    kind: "Partition".into(),
                },
            );
            let (a, b) = window.visible(&map);
            assert!(a >= 0. && a <= start as f64 && b >= (start + 40) as f64 && b <= 1000.);
        }
    }

    #[test]
    fn high_absolute_addresses_and_distant_ram_are_selectable() {
        let mut window = Window::default();
        let base = 0x0800_0000;
        let ram = 0x2000_0000;
        let map = Layout {
            size: ram + 32,
            unit: "address".into(),
            piece: None,
            ranges: vec![
                Region {
                    start: ram,
                    end: ram + 32,
                    row: 1,
                    kind: "Section".into(),
                },
                Region {
                    start: base,
                    end: base + 1024,
                    row: 0,
                    kind: "Region".into(),
                },
            ],
        };
        assert_eq!(domain(&map).0, base);
        assert_eq!(
            bank_gaps(&map, &window),
            vec![Gap {
                start: base + 1024,
                end: ram,
                removed: ram - base - 1024
            }]
        );
        window.fit(&map, &map.ranges[0]);
        let (start, end) = window.visible(&map);
        assert!(start <= (ram - base) as f64 && end >= (ram + 32 - base) as f64);
        assert!(end - start < 40.);
        assert!(bank_gaps(&map, &window).is_empty());
    }

    #[test]
    fn sparse_process_addresses_keep_each_mapped_page() {
        let starts = [0x400000, 0x7fff_ee00_0000, 0xffff_ffff_ff60_0000];
        let map = Layout {
            size: starts[2] + 4096,
            unit: "address".into(),
            piece: None,
            ranges: starts
                .into_iter()
                .enumerate()
                .map(|(row, start)| Region {
                    start,
                    end: start + 4096,
                    row,
                    kind: "Mapping".into(),
                })
                .collect(),
        };
        let gaps = bank_gaps(&map, &Window::default());
        assert_eq!(gaps.len(), 2);
        assert_eq!(map.size - starts[0] - gaps[1].removed, 3 * 4096);
        assert!(
            bank_gaps(
                &map,
                &Window {
                    linear: true,
                    ..Default::default()
                }
            )
            .is_empty()
        );
    }

    #[test]
    fn proportional_split_keeps_dominant_file_and_nested_offsets() {
        let tiles = [
            Tile {
                row: 4,
                start: 100,
                end: 190,
            },
            Tile {
                row: 7,
                start: 190,
                end: 195,
            },
            Tile {
                row: 8,
                start: 195,
                end: 200,
            },
        ];
        assert_eq!(split(&tiles), (1, 0.9));
        assert_eq!(split(&tiles[1..]), (1, 0.5));
    }
}
