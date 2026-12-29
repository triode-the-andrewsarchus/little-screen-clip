mod arrays;
mod artwork;
mod blocks;
mod graph;
mod levels;
mod paging;
mod visual;
mod voxel;
use super::{AppPalette, Ready, WorkbenchColors};
use clip_file_formats::inspection::{Report, Visual};
use egui::{Align2, Color32, FontId, Rect, Ui, pos2, vec2};

#[derive(Default)]
pub(in crate::file_manager) struct Inspector {
    offline: super::Offline,
    graph: graph::View,
    pager: paging::Reader,
    artwork: artwork::State,
    arrays: arrays::State,
    voxel: voxel::State,
    blocks: blocks::State,
    levels: levels::State,
    asset: visual::State,
    query: String,
    matches: Vec<usize>,
    selected: usize,
    seek: bool,
    zoom: f32,
    stretch: f32,
    sky: Option<egui::TextureHandle>,
}

impl Inspector {
    fn select(&mut self, i: usize) {
        self.selected = i;
        self.seek = true
    }
    pub(in crate::file_manager) fn show(
        &mut self,
        ui: &mut Ui,
        ready: &Ready,
        doc: &Report,
        palette: &AppPalette,
    ) {
        let c = WorkbenchColors::from_palette(palette);
        if let Some(source) = &doc.offline
            && self.offline.show(ui, source)
        {
            return;
        }
        if doc.navigation.is_some() {
            let mut pager = std::mem::take(&mut self.pager);
            pager.show(self, ui, doc, c);
            self.pager = pager;
            return;
        }
        self.selected = self.selected.min(doc.rows.len().saturating_sub(1));
        self.matches.retain(|i| *i < doc.rows.len());
        self.controls(ui, doc, c);
        if !doc.summary.is_empty() {
            ui.horizontal_wrapped(|ui| {
                if matches!(doc.visual, Visual::Graph(_))
                    && let Some(tex) = &ready.texture
                {
                    ui.add(egui::Image::new(tex).max_size(vec2(48., 48.)));
                }
                ui.label(&doc.summary);
            });
        }
        let height = (ui.available_height() * 0.43).max(30.);
        let selected = match &doc.visual {
            Visual::Artwork(data) => self.artwork.show(ui, doc, data, height, c, self.selected),
            Visual::Arrays(data) => self.arrays.show(ui, doc, data, height, c, self.selected),
            Visual::Blocks(data) => self.blocks.show(ui, doc, data, height, c, self.selected),
            Visual::Voxel(data) => self.voxel.show(ui, doc, data, height, c, self.selected),
            Visual::Levels(levels) => self.levels.show(
                ui,
                doc,
                levels,
                (height * 1.25).min(ui.available_height()),
                c,
                self.selected,
            ),
            Visual::Graph(g) => self.graph.show(ui, doc, g, height, c, self.selected),
            Visual::Asset(asset) => self.asset.show(ui, self.selected, asset, height, c),
            _ => {
                self.show_record(ui, ready, doc, height, c);
                None
            }
        };
        if let Some(index) = selected {
            self.select(index);
        }
        self.records(ui, doc);
    }

    fn show_record(
        &mut self,
        ui: &mut Ui,
        ready: &Ready,
        doc: &Report,
        height: f32,
        c: WorkbenchColors,
    ) {
        match &doc.visual {
            Visual::Table(rows) => self.table(ui, doc, rows, height),
            Visual::Sky {
                width,
                height: h,
                samples,
            } => self.sky(ui, *width, *h, samples, height),
            Visual::List => {
                if let Some(texture) = &ready.texture {
                    ui.add(egui::Image::new(texture).max_size(vec2(ui.available_width(), height)));
                }
            }
            _ => {
                let (rect, response) = ui.allocate_exact_size(
                    vec2(ui.available_width().max(1.), height),
                    egui::Sense::click(),
                );
                let hits = draw(
                    ui,
                    rect,
                    doc,
                    c,
                    self.selected,
                    self.zoom.max(1.),
                    response.interact_pointer_pos(),
                );
                if response.clicked()
                    && let Some(i) = hits
                {
                    self.select(i);
                }
            }
        }
    }

    fn controls(&mut self, ui: &mut Ui, doc: &Report, c: WorkbenchColors) {
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(
                    egui::TextEdit::singleline(&mut self.query)
                        .desired_width(175.)
                        .hint_text("Filter records"),
                )
                .changed()
            {
                let needle = self.query.to_lowercase();
                self.matches = doc
                    .rows
                    .iter()
                    .enumerate()
                    .filter_map(|(i, r)| {
                        (r.name.to_lowercase().contains(&needle)
                            || r.value.to_lowercase().contains(&needle))
                        .then_some(i)
                    })
                    .collect();
                if let Some(i) = self.matches.first() {
                    self.select(*i);
                }
            }
            let count = if self.query.is_empty() {
                doc.rows.len()
            } else {
                self.matches.len()
            };
            ui.weak(format!("{count} records"));
            if doc.limited {
                ui.colored_label(c.warning, "Partial preview");
            }
            if !doc.rows.is_empty() {
                let mut i = self.selected + 1;
                if ui.button("◀").clicked() {
                    i = i.saturating_sub(1).max(1);
                }
                ui.add(egui::DragValue::new(&mut i).range(1..=doc.rows.len()));
                if ui.button("▶").clicked() {
                    i = (i + 1).min(doc.rows.len());
                }
                if i != self.selected + 1 {
                    self.select(i - 1);
                }
            }
            if matches!(doc.visual, Visual::Timeline { .. }) {
                self.zoom = self.zoom.max(1.);
                ui.add(
                    egui::Slider::new(&mut self.zoom, 1.0..=32.0)
                        .logarithmic(true)
                        .text("Zoom"),
                );
            }
        });
    }

    fn records(&mut self, ui: &mut Ui, doc: &Report) {
        if let Some(r) = doc.rows.get(self.selected) {
            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt("detail")
                .max_height((ui.available_height() * 0.4).max(22.))
                .min_scrolled_height(0.)
                .show(ui, |ui| {
                    ui.strong(format!("{}   {}", r.name, r.value));
                    if !r.detail.is_empty() {
                        if doc.title.ends_with("bibliography")
                            && ui.small_button("Copy citation").clicked()
                        {
                            ui.ctx()
                                .copy_text(r.detail.lines().next().unwrap_or_default().to_string());
                        }
                        if ui.small_button("Copy details").clicked() {
                            ui.ctx().copy_text(r.detail.clone());
                        }
                        ui.label(&r.detail);
                    }
                });
        }
        ui.separator();
        let filtered = !self.query.is_empty();
        let n = if filtered {
            self.matches.len()
        } else {
            doc.rows.len()
        };
        if n == 0 {
            ui.weak("No matching records");
            return;
        }
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt("records")
            .min_scrolled_height(0.);
        let h = ui.spacing().interact_size.y;
        if std::mem::take(&mut self.seek) {
            let pos = if filtered {
                self.matches
                    .binary_search(&self.selected)
                    .unwrap_or_default()
            } else {
                self.selected
            };
            scroll = scroll.vertical_scroll_offset(
                pos.saturating_sub(2) as f32 * (h + ui.spacing().item_spacing.y),
            );
        }
        scroll.show_rows(ui, h, n, |ui, range| {
            for pos in range {
                let i = if filtered { self.matches[pos] } else { pos };
                let r = &doc.rows[i];
                let button = egui::Button::selectable(
                    i == self.selected,
                    format!("{}   {}      {}", i + 1, r.name, r.value),
                )
                .truncate();
                if ui.add_sized([ui.available_width(), h], button).clicked() {
                    self.selected = i;
                }
            }
        });
    }

    fn table(&mut self, ui: &mut Ui, doc: &Report, rows: &[Vec<String>], height: f32) {
        egui::ScrollArea::both()
            .id_salt("sample")
            .max_height(height)
            .min_scrolled_height(0.)
            .show_rows(ui, 20., rows.len() + 1, |ui, range| {
                for i in range {
                    ui.horizontal(|ui| {
                        ui.monospace(if i == 0 {
                            "   #".to_owned()
                        } else {
                            format!(
                                "{:>4}",
                                doc.navigation.as_ref().map_or(0, |n| n.at.page * 128) + i
                            )
                        });
                        for j in 0..doc
                            .navigation
                            .as_ref()
                            .map_or(doc.rows.len(), |nav| {
                                nav.columns.saturating_sub(nav.at.column * 32)
                            })
                            .min(32)
                        {
                            let text = if i == 0 {
                                &doc.rows[j].name
                            } else {
                                let Some(v) = rows[i - 1].get(j) else { break };
                                v
                            };
                            if i == 0 {
                                if ui
                                    .add_sized(
                                        [132., 20.],
                                        egui::Button::selectable(j == self.selected, text)
                                            .truncate(),
                                    )
                                    .clicked()
                                {
                                    self.select(j);
                                }
                            } else {
                                ui.add_sized([132., 20.], egui::Label::new(text).truncate())
                                    .on_hover_text(text);
                            }
                        }
                    });
                }
            });
    }
    fn sky(&mut self, ui: &mut Ui, w: usize, h: usize, samples: &[f32], height: f32) {
        self.stretch = self.stretch.max(1.);
        if ui
            .add(
                egui::Slider::new(&mut self.stretch, 1.0..=500.0)
                    .logarithmic(true)
                    .text("Shadow stretch"),
            )
            .changed()
        {
            self.sky = None;
        }
        let texture = self.sky.get_or_insert_with(|| {
            let pixels = samples
                .iter()
                .map(|s| {
                    Color32::from_gray(
                        (255. * (s * self.stretch).asinh() / self.stretch.asinh()) as u8,
                    )
                })
                .collect();
            ui.ctx().load_texture(
                "sky",
                egui::ColorImage::new([w, h], pixels),
                egui::TextureOptions::LINEAR,
            )
        });
        ui.add(egui::Image::new(&*texture).max_size(vec2(ui.available_width(), height)));
    }
}

fn facts<'a>(
    ui: &Ui,
    rect: Rect,
    title: &str,
    rows: impl Iterator<Item = &'a clip_file_formats::inspection::Row>,
    c: WorkbenchColors,
) {
    let p = ui.painter_at(rect);
    let mut y = rect.top() + 2.;
    let x = rect.left() + 8.;
    if !title.is_empty() {
        p.text(
            pos2(x, y),
            Align2::LEFT_TOP,
            title,
            FontId::proportional(13.),
            c.link,
        );
        y += 18.;
    }
    for row in rows.take(8) {
        if y + 13. > rect.bottom() {
            break;
        }
        let name = p.text(
            pos2(x, y),
            Align2::LEFT_TOP,
            &row.name,
            FontId::proportional(12.),
            c.text_primary,
        );
        p.text(
            pos2(name.right() + 10., y),
            Align2::LEFT_TOP,
            &row.value,
            FontId::proportional(12.),
            c.text_secondary,
        );
        y += 16.;
    }
}

fn with_summary(ui: &Ui, rect: Rect, doc: &Report, c: WorkbenchColors) -> Rect {
    if rect.width() < 480. || rect.width() < rect.height() * 3. {
        return rect;
    }
    let (art, info) = rect.split_left_right_at_fraction(0.48);
    facts(ui, info, &doc.summary, doc.rows.iter(), c);
    art
}

pub(super) fn strip(ui: &Ui, rect: Rect, doc: &Report, c: WorkbenchColors) {
    if !rect.is_positive() {
        return;
    }
    let n = match &doc.visual {
        Visual::Artwork(data) => return artwork::strip(ui, rect, doc, data, c),
        Visual::Arrays(data) => return arrays::strip(ui, rect, data, c),
        Visual::Voxel(data) => return voxel::strip(ui, rect, data, c),
        Visual::Blocks(data) => return blocks::strip(ui, with_summary(ui, rect, doc, c), data, c),
        Visual::Levels(levels) => return levels::strip(ui, rect, levels, c),
        Visual::Graph(g) => return graph::strip(ui, rect, doc, g, c),
        Visual::Frames(_) if doc.navigation.as_ref().is_some_and(|nav| nav.is_resin()) => {
            return facts(ui, rect, &doc.summary, doc.rows.iter(), c);
        }
        Visual::Frames(frames) => {
            let mut details = rect;
            if frames.fps > 0. {
                let (art, rest) = rect.split_left_right_at_fraction(0.42);
                paging::strip(ui, art, frames);
                details = rest;
            }
            ui.painter_at(details).text(
                details.left_center(),
                Align2::LEFT_CENTER,
                &doc.summary,
                FontId::proportional(13.),
                c.text_primary,
            );
            return;
        }
        Visual::Asset(asset) => return visual::strip(ui, rect, asset, c),
        Visual::Board(_) => doc.rows.len().saturating_sub(1),
        Visual::Score(_) | Visual::Family(_) | Visual::Bits(_) | Visual::Timeline { .. } => 0,
        _ => return facts(ui, rect, "", doc.rows.iter(), c),
    };
    draw(ui, rect, doc, c, n, 1., None);
}

fn draw(
    ui: &Ui,
    rect: Rect,
    doc: &Report,
    c: WorkbenchColors,
    selected: usize,
    zoom: f32,
    pointer: Option<egui::Pos2>,
) -> Option<usize> {
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 3., c.recessed);
    match &doc.visual {
        Visual::Score(measures) => {
            if let Some(notes) = measures.get(selected) {
                super::staff(ui, rect, notes, c.text_primary);
            } else if let Some(row) = doc.rows.get(selected) {
                p.text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    &row.value,
                    FontId::proportional(18.),
                    c.text_primary,
                );
            }
        }
        Visual::Family(links) => return family(ui, rect, doc, links, selected, pointer, c),
        Visual::Board(positions) => board(ui, rect, c, doc, positions, selected),
        Visual::Bits(bits) => bit_map(&p, rect, c, bits, selected),
        Visual::Timeline { unit } => {
            return timeline(&p, rect, c, doc, unit, (selected, zoom), pointer);
        }
        _ => {}
    }
    None
}

// Show a local three-column pedigree. Navigation changes the root, so cycles
// and missing references cannot cause a recursive walk or a runaway layout.
fn family(
    ui: &Ui,
    rect: Rect,
    doc: &Report,
    links: &[Vec<usize>],
    selected: usize,
    pointer: Option<egui::Pos2>,
    c: WorkbenchColors,
) -> Option<usize> {
    let mut levels = vec![vec![selected]];
    let mut seen = std::collections::HashSet::from([selected]);
    let limit = (rect.height() / 23.).clamp(1., 16.) as usize;
    let mut edges = Vec::new();
    for layer in 0..2 {
        let mut next = Vec::new();
        for &parent in &levels[layer] {
            for &i in &links[parent] {
                if next.len() == limit {
                    break;
                }
                if seen.insert(i) {
                    edges.push((parent, i));
                    next.push(i);
                }
            }
        }
        if next.is_empty() {
            break;
        }
        levels.push(next);
    }
    let width = rect.width() / levels.len() as f32;
    let mut positions = std::collections::BTreeMap::new();
    for (col, level) in levels.iter().enumerate() {
        let step = rect.height() / level.len() as f32;
        for (row, &id) in level.iter().enumerate() {
            let center = rect.min + vec2(width * (col as f32 + 0.5), step * (row as f32 + 0.5));
            positions.insert(
                id,
                Rect::from_center_size(center, vec2((width - 18.).max(12.), step.min(30.) - 1.)),
            );
        }
    }
    let p = ui.painter_at(rect);
    for (a, b) in edges {
        let (from, to) = (positions[&a].right_center(), positions[&b].left_center());
        let x = (from.x + to.x) / 2.;
        p.add(egui::Shape::line(
            vec![from, pos2(x, from.y), pos2(x, to.y), to],
            egui::Stroke::new(1.3, c.text_secondary),
        ));
    }
    for (i, box_rect) in positions {
        let active = i == selected;
        p.rect_filled(box_rect, 4., if active { c.hover } else { c.raised });
        p.with_clip_rect(box_rect.intersect(rect)).text(
            box_rect.left_center() + vec2(4., 0.),
            Align2::LEFT_CENTER,
            &doc.rows[i].name,
            FontId::proportional(12.),
            if active { c.link } else { c.text_primary },
        );
        if pointer.is_some_and(|pos| box_rect.contains(pos)) {
            return Some(i);
        }
    }
    None
}

fn board(
    ui: &Ui,
    rect: Rect,
    c: WorkbenchColors,
    doc: &Report,
    positions: &[[u8; 64]],
    selected: usize,
) {
    let p = ui.painter_at(rect);

    if let Some(board) = positions.get(selected) {
        let a = rect.height().min(rect.width()) / 8.;
        for (i, &piece) in board.iter().enumerate() {
            let (x, y) = (i % 8, i / 8);
            let square = Rect::from_min_size(rect.min + vec2(x as f32, y as f32) * a, vec2(a, a));
            p.rect_filled(
                square,
                0.,
                if (x + y) % 2 == 0 {
                    Color32::from_rgb(232, 224, 197)
                } else {
                    Color32::from_rgb(117, 154, 133)
                },
            );
            if let Some(n) = "KQRBNPkqrbnp".bytes().position(|v| v == piece) {
                let symbol = char::from_u32(0x265a + (n % 6) as u32).unwrap_or(piece as char);
                let symbol = if ui
                    .fonts_mut(|fonts| fonts.has_glyph(&FontId::proportional(a * 0.82), symbol))
                {
                    symbol
                } else {
                    piece as char
                };
                let color = if piece.is_ascii_uppercase() {
                    Color32::WHITE
                } else {
                    Color32::BLACK
                };
                p.text(
                    square.center() + vec2(0., 1.),
                    Align2::CENTER_CENTER,
                    symbol,
                    FontId::proportional(a * 0.82),
                    Color32::BLACK,
                );
                p.text(
                    square.center(),
                    Align2::CENTER_CENTER,
                    symbol,
                    FontId::proportional(a * 0.82),
                    color,
                );
            }
        }
        if rect.width() > 8. * a + 55. {
            p.text(
                rect.min + vec2(8. * a + 10., 6.),
                Align2::LEFT_TOP,
                &doc.title,
                FontId::proportional(14.),
                c.text_primary,
            );
            p.text(
                rect.min + vec2(8. * a + 10., 27.),
                Align2::LEFT_TOP,
                &doc.rows[selected].name,
                FontId::monospace(13.),
                c.link,
            );
        }
    }
}
fn bit_map(p: &egui::Painter, rect: Rect, c: WorkbenchColors, bits: &[Vec<u16>], selected: usize) {
    if let Some(active) = bits.get(selected) {
        let bytes = active.iter().copied().max().unwrap_or_default() as usize / 8 + 1;
        let cell = vec2(rect.width() / 8., rect.height() / bytes.max(8) as f32);
        for n in 0..bytes.max(8) * 8 {
            let r = Rect::from_min_size(
                rect.min + vec2((7 - n % 8) as f32 * cell.x, (n / 8) as f32 * cell.y),
                cell,
            )
            .shrink(0.6);
            let on = active.contains(&(n as u16));
            p.rect_filled(r, 1., if on { c.accent } else { c.panel });
            if cell.y > 13. && cell.x > 22. {
                p.text(
                    r.center(),
                    Align2::CENTER_CENTER,
                    n.to_string(),
                    FontId::monospace(11.),
                    if on { c.canvas } else { c.text_secondary },
                );
            }
        }
    }
}
fn timeline(
    p: &egui::Painter,
    rect: Rect,
    c: WorkbenchColors,
    doc: &Report,
    unit: &str,
    (selected, zoom): (usize, f32),
    pointer: Option<egui::Pos2>,
) -> Option<usize> {
    let (end, lanes) = doc
        .rows
        .iter()
        .filter_map(|r| r.span)
        .fold((0.001_f64, 1), |(t, l), s| {
            (t.max(s.end), l.max(s.lane + 1))
        });
    let width = end / f64::from(zoom);
    let focus = doc
        .rows
        .get(selected)
        .and_then(|r| r.span)
        .map_or(0., |s| s.start);
    let left = (focus - width * 0.25).clamp(0., (end - width).max(0.));
    let top = rect.min.y + 16.;
    let height = ((rect.height() - 16.) / lanes as f32).max(0.001);
    let x = |t: f64| rect.min.x + ((t - left) / width) as f32 * rect.width();
    p.text(
        rect.min,
        Align2::LEFT_TOP,
        format!("{left:.2} – {:.2} {unit}", left + width),
        FontId::monospace(11.),
        c.text_secondary,
    );
    let colors = [c.link, c.success, c.warning, c.accent, c.danger];
    let mut hit = None;
    for (i, r) in doc.rows.iter().enumerate() {
        let Some(s) = r.span else { continue };
        if s.end < left || s.start > left + width {
            continue;
        }
        let y = top + s.lane as f32 * height;
        let block = Rect::from_min_max(
            pos2(x(s.start), y),
            pos2(x(s.end).max(x(s.start) + 1.5), y + (height * 0.85).max(1.)),
        )
        .intersect(rect);
        if !block.is_positive() {
            continue;
        }
        let color = if selected == i {
            c.text_primary
        } else {
            doc.lane_colors
                .get(&s.lane)
                .map(|&[r, g, b]| Color32::from_rgb(r, g, b))
                .unwrap_or(colors[s.lane % colors.len()])
        };
        p.rect_filled(block, 1.5, color);
        if pointer.is_some_and(|v| block.contains(v)) {
            hit = Some(i);
        }
        if block.width() > 54. && height > 17. {
            p.with_clip_rect(block).text(
                block.left_center() + vec2(3., 0.),
                Align2::LEFT_CENTER,
                &r.name,
                FontId::proportional(11.),
                c.canvas,
            );
        }
    }
    hit
}

#[cfg(test)]
fn fixture(name: &str) -> Report {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../clip-file-formats/tests/fixtures")
        .join(name);
    let ext = path.extension().unwrap().to_str().unwrap();
    let mut file = std::fs::File::open(&path).unwrap();
    clip_file_formats::inspection::read(&mut file, ext, &std::sync::atomic::AtomicBool::new(false))
        .unwrap_or_else(|e| panic!("{name}: {e}"))
        .report
}
