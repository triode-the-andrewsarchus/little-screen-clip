mod arrays;
mod artwork;
pub(in crate::file_manager) mod binary;
mod blocks;
mod graph;
mod layers;
mod levels;
mod lightburn;
pub(super) mod materials;
mod medical;
mod outline;
mod paging;
mod raster_gis;
mod refinement;
mod register;
mod robotics;
mod sidecar;
mod storage;
mod visual;
mod voxel;
use super::{AppPalette, Ready, WorkbenchColors};
use clip_file_formats::inspection::{Report, Visual};
use egui::{Align2, Color32, FontId, Rect, Ui, pos2, vec2};

#[derive(Default)]
pub(in crate::file_manager) struct Inspector {
    profile: crate::file_manager::profile_view::View,
    boot: crate::file_manager::boot_view::View,
    offline: super::Offline,
    graph: graph::View,
    storage: storage::State,
    pager: paging::Reader,
    artwork: artwork::State,
    arrays: arrays::State,
    sidecar: sidecar::State,
    raster: raster_gis::State,
    recording: robotics::State,
    medical: medical::State,
    layers: layers::State,
    voxel: voxel::State,
    blocks: blocks::State,
    levels: levels::State,
    lightburn: lightburn::State,
    asset: visual::State,
    query: String,
    matches: Vec<usize>,
    selected: usize,
    initialized: bool,
    reading: bool,
    page: usize,
    seek: bool,
    zoom: f32,
    stretch: f32,
    sky: Option<egui::TextureHandle>,
}

fn panes(ui: &Ui) -> (Rect, Rect) {
    let size = ui.available_size();
    let compact = size.x < 450.;
    let mut area = Rect::from_min_size(ui.next_widget_position(), size);
    let mut sidebar = area;
    if compact {
        sidebar.max.y = area.top() + size.y * 0.34;
        area.min.y = sidebar.bottom() + 6.;
    } else {
        sidebar.max.x = area.left() + (size.x * 0.26).clamp(185., 275.);
        area.min.x = sidebar.right() + 8.;
    }
    (sidebar, area)
}

fn matching_rows(doc: &Report, needle: &str) -> Vec<usize> {
    let details = !doc.reading_order.is_empty()
        || !doc.branches.is_empty()
        || doc.storage.map.is_some()
        || matches!(doc.visual, Visual::Binary(_) | Visual::Graph(_));
    doc.rows
        .iter()
        .enumerate()
        .filter_map(|(i, r)| {
            (r.name.to_lowercase().contains(needle)
                || r.value.to_lowercase().contains(needle)
                || details && r.detail.to_lowercase().contains(needle))
            .then_some(i)
        })
        .collect()
}

impl Inspector {
    fn select(&mut self, i: usize) {
        // An explicit jump from the diagram or dataset picker can leave the filtered list.
        if !self.query.is_empty() && self.matches.binary_search(&i).is_err() {
            self.query.clear();
            self.matches.clear();
        }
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
        if let Some(profile) = doc.profile.as_deref()
            && self.profile.inspect(ui, profile, doc.limited)
        {
            return;
        }
        if let Some(index) = doc.boot.as_deref()
            && self.boot.show(ui, index, None)
        {
            return;
        }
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
        match &doc.visual {
            Visual::Volume(Some(study)) => self.medical.show(ui, study),
            Visual::Recording(recording) => self.recording.show(ui, doc, recording),
            Visual::Raster(raster) => self.raster.show(ui, ready.texture.as_ref(), doc, raster),
            Visual::Photo(photo) => self.sidecar.show(ui, ready.texture.as_ref(), doc, photo, c),
            Visual::LightBurn(project) => {
                self.lightburn
                    .show(ui, ready.texture.as_ref(), doc, project)
            }
            _ => self.show_records(ui, ready, doc, c),
        }
    }

    fn show_records(&mut self, ui: &mut Ui, ready: &Ready, doc: &Report, c: WorkbenchColors) {
        self.prepare_selection(doc);
        if self.collection(ui, ready, doc, c) {
            return;
        }
        if self.document_text(ui, doc, c) {
            return;
        }
        if !self.controls(ui, doc, c) {
            return;
        }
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
        if let Some(index) = self.visualization(ui, ready, doc, c, height) {
            self.select(index);
        }
        self.records(ui, doc);
    }

    fn prepare_selection(&mut self, doc: &Report) {
        if !self.initialized {
            self.initialized = true;
            self.reading = !doc.reading_order.is_empty() && matches!(doc.visual, Visual::List);
            if let Visual::Graph(g) = &doc.visual
                && let Some(root) = g.nodes.iter().position(|node| node.sheet == 0)
            {
                let first_register = doc
                    .register_bits
                    .iter()
                    .position(|r| r.width > 0 && r.bits.is_empty());
                self.select(first_register.unwrap_or(root));
            }
        }
        self.selected = self.selected.min(doc.rows.len().saturating_sub(1));
        self.matches.retain(|i| *i < doc.rows.len());
    }

    fn visualization(
        &mut self,
        ui: &mut Ui,
        ready: &Ready,
        doc: &Report,
        c: WorkbenchColors,
        height: f32,
    ) -> Option<usize> {
        if let Some(selection) = self.storage.show(ui, doc, c, height, self.selected) {
            return selection;
        }
        match &doc.visual {
            Visual::Artwork(data) => self.artwork.show(ui, doc, data, height, c, self.selected),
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
            Visual::Binary(profile) => binary::show(ui, doc, profile, height, c, self.selected),
            Visual::Graph(g) => {
                let (used, clicked) = register::show(ui, doc, g, c, self.selected, height);
                self.graph
                    .show(ui, doc, g, (height - used).max(40.), c, self.selected)
                    .or(clicked)
            }
            Visual::Asset(asset) => self.asset.show(ui, self.selected, asset, height, c),
            _ => {
                self.show_record(ui, ready, doc, height, c);
                None
            }
        }
    }

    fn document_text(&mut self, ui: &mut Ui, doc: &Report, c: WorkbenchColors) -> bool {
        // Keep layout bounded even when paragraphs contain a lot of text.
        const PER_PAGE: usize = 12;
        if doc.reading_order.is_empty() {
            return false;
        }
        let count = doc.reading_order.len().div_ceil(PER_PAGE);
        self.page = self.page.min(count - 1);
        ui.horizontal_wrapped(|ui| {
            clip_ui::buttons::choice(ui, &mut self.reading, false, "Inspect");
            clip_ui::buttons::choice(ui, &mut self.reading, true, "Read text");
            if self.reading {
                ui.label(&doc.summary);
                if doc.limited {
                    ui.colored_label(c.warning, "Partial preview");
                }
                if count > 1 {
                    if ui
                        .add_enabled(self.page > 0, egui::Button::new("Previous"))
                        .clicked()
                    {
                        self.page -= 1;
                    }
                    ui.label(format!("{}/{count}", self.page + 1));
                    if ui
                        .add_enabled(self.page + 1 < count, egui::Button::new("Next"))
                        .clicked()
                    {
                        self.page += 1;
                    }
                }
            }
        });
        if self.reading {
            egui::ScrollArea::vertical()
                .id_salt(("text", self.page))
                .show(ui, |ui| {
                    ui.set_max_width(ui.available_width().min(840.));
                    for &index in doc
                        .reading_order
                        .iter()
                        .skip(self.page * PER_PAGE)
                        .take(PER_PAGE)
                    {
                        let row = &doc.rows[index];
                        ui.add_space(8.);
                        if ui
                            .small_button(&row.name)
                            .on_hover_text("Inspect this record")
                            .clicked()
                        {
                            self.select(index);
                            self.reading = false;
                        }
                        let text = if row.detail.is_empty() {
                            &row.value
                        } else {
                            &row.detail
                        };
                        ui.add(egui::Label::new(text).wrap().selectable(true));
                    }
                });
        }
        self.reading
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
            Visual::Family(links) => {
                let family = Family::new(links, self.selected);
                let rows = family.levels.iter().map(Vec::len).max().unwrap_or(1);
                let content_height = (rows as f32 * 24.).max(height);
                if content_height > height {
                    let hidden: usize = family
                        .levels
                        .iter()
                        .map(|level| level.len().saturating_sub((height / 24.) as usize))
                        .sum();
                    ui.weak(format!(
                        "{hidden} additional family records · scroll to explore"
                    ));
                }
                egui::ScrollArea::vertical()
                    .id_salt(("family", self.selected))
                    .max_height(height)
                    .min_scrolled_height(0.)
                    .show(ui, |ui| {
                        let (rect, response) = ui.allocate_exact_size(
                            vec2(ui.available_width().max(1.), content_height),
                            egui::Sense::click(),
                        );
                        let pointer = response
                            .clicked()
                            .then(|| response.interact_pointer_pos())
                            .flatten();
                        if let Some(i) = family.paint(ui, rect, doc, pointer, c) {
                            self.select(i);
                        }
                    });
            }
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
                let height = if matches!(doc.visual, Visual::Timeline { .. }) {
                    let lanes = doc
                        .rows
                        .iter()
                        .filter_map(|r| r.span)
                        .map(|s| s.lane + 1)
                        .max()
                        .unwrap_or(1);
                    height.min(20. + 42. * lanes as f32)
                } else {
                    height
                };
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
                    response
                        .hover_pos()
                        .or_else(|| response.interact_pointer_pos()),
                );
                if let Some(i) = hits {
                    if response.clicked() {
                        self.select(i);
                    }
                    if doc.profile.is_some()
                        && let Some(row) = doc.rows.get(i)
                    {
                        response
                            .on_hover_text(format!("{} · {}\n{}", row.name, row.value, row.detail));
                    }
                }
            }
        }
    }

    fn filter(&mut self, ui: &mut Ui, doc: &Report, hint: &str) -> usize {
        if ui
            .add(
                egui::TextEdit::singleline(&mut self.query)
                    .desired_width(ui.available_width().min(175.))
                    .hint_text(hint),
            )
            .changed()
        {
            let needle = self.query.to_lowercase();
            self.matches = matching_rows(doc, &needle);
            if let Some(i) = self.matches.first() {
                self.select(*i);
            }
        }

        if self.query.is_empty() {
            doc.rows.len()
        } else {
            self.matches.len()
        }
    }

    fn controls(&mut self, ui: &mut Ui, doc: &Report, c: WorkbenchColors) -> bool {
        ui.horizontal_wrapped(|ui| {
            let count = self.filter(ui, doc, "Filter records");
            ui.weak(format!(
                "{count} record{}",
                if count == 1 { "" } else { "s" }
            ));
            if doc.limited {
                ui.colored_label(c.warning, "Partial preview");
            }
            if !doc.rows.is_empty() {
                self.navigation(ui, count);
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
        if !self.query.is_empty() && self.matches.is_empty() {
            ui.weak("No matching records");
            return false;
        }
        true
    }

    fn navigation(&mut self, ui: &mut Ui, count: usize) {
        let filtered = !self.query.is_empty();
        let position = if filtered {
            self.matches
                .binary_search(&self.selected)
                .unwrap_or_default()
        } else {
            self.selected
        };
        let mut number = (position + 1).min(count);
        if ui.add_enabled(number > 1, egui::Button::new("◀")).clicked() {
            number -= 1;
        }
        ui.add_enabled(
            count > 0,
            egui::DragValue::new(&mut number).range(usize::from(count > 0)..=count),
        );
        if ui
            .add_enabled(number < count, egui::Button::new("▶"))
            .clicked()
        {
            number += 1;
        }
        if number > 0 {
            let index = if filtered {
                self.matches[number - 1]
            } else {
                number - 1
            };
            if self.selected != index {
                self.select(index);
            }
        }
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
        self.record_list(ui, doc, None);
    }

    fn record_list(&mut self, ui: &mut Ui, doc: &Report, sidebar: Option<WorkbenchColors>) {
        let filtered = !self.query.is_empty();
        let n = if filtered {
            self.matches.len()
        } else {
            doc.rows.len()
        };

        let mut scroll = egui::ScrollArea::vertical()
            .id_salt("records")
            .min_scrolled_height(0.);
        let h = if sidebar.is_some() {
            44.
        } else {
            ui.spacing().interact_size.y
        };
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
                let active = i == self.selected;
                let response = if let Some(colors) = sidebar {
                    ui.horizontal(|ui| {
                        self.layers.visibility(ui, i, &r.name);
                        outline::row(ui, h, i, r, active, colors)
                    })
                    .inner
                } else {
                    let button = egui::Button::selectable(
                        active,
                        format!("{}   {}      {}", i + 1, r.name, r.value),
                    )
                    .truncate();
                    ui.add_sized([ui.available_width(), h], button)
                };
                if response.clicked() {
                    self.selected = i;
                }
            }
        });
    }

    fn table(&mut self, ui: &mut Ui, doc: &Report, rows: &[Vec<Option<String>>], height: f32) {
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
                            if i == 0 {
                                let text = &doc.rows[j].name;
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
                            } else if let Some(value) = rows[i - 1].get(j) {
                                let (label, tip) = match value {
                                    Some(text) => (
                                        egui::RichText::new(text.replace('\n', "↵")),
                                        text.as_str(),
                                    ),
                                    None => {
                                        (egui::RichText::new("NULL").weak().italics(), "Null value")
                                    }
                                };
                                ui.add_sized([132., 20.], egui::Label::new(label).truncate())
                                    .on_hover_text(tip);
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

// Artwork fills its node even at overview zoom. The focused viewer retains
// the source records and navigation, which a narrow card would clip.
pub(in crate::file_manager) fn canvas_image(ui: &Ui, rect: Rect, ready: &Ready) -> bool {
    let content = ready.data.reference().map(AsRef::as_ref);
    if let Some(art @ (super::Content::Sprite(_) | super::Content::Chart)) = content {
        super::artwork(ui, rect, ready, art, None);
        return true;
    }
    let Some(super::Content::Inspection(report)) = content else {
        return false;
    };
    match (&report.visual, &ready.texture) {
        (
            Visual::Artwork(_)
            | Visual::LightBurn(_)
            | Visual::Raster(_)
            | Visual::Recording(_)
            | Visual::Volume(_),
            Some(texture),
        ) => paint_picture(ui, rect, texture),
        (Visual::Frames(frames), _) if frames.fps > 0. => paging::strip(ui, rect, frames),
        _ => return false,
    }
    true
}

fn paint_picture(ui: &Ui, rect: Rect, tex: &egui::TextureHandle) {
    let size = tex.resolution_vec2();
    let fitted = size * (rect.size() / size).min_elem();
    ui.painter_at(rect).image(
        tex.id(),
        Rect::from_center_size(rect.center(), fitted),
        Rect::from_min_max(egui::Pos2::ZERO, pos2(1., 1.)),
        Color32::WHITE,
    );
}

pub(super) fn strip(ui: &Ui, rect: Rect, doc: &Report, c: WorkbenchColors) {
    if !rect.is_positive() {
        return;
    }
    if doc.storage.map.is_some()
        || (!doc.storage.tree.is_empty()
            && matches!(&doc.visual, Visual::Graph(g) if g.inventory_start.is_some()))
    {
        return storage::strip(ui, with_summary(ui, rect, doc, c), doc, c);
    }
    if matches!(doc.visual, Visual::List) && !doc.reading_order.is_empty() {
        return facts(
            ui,
            rect,
            &doc.summary,
            doc.reading_order.iter().map(|&i| &doc.rows[i]),
            c,
        );
    }
    let n = match &doc.visual {
        Visual::Binary(profile) => {
            return binary::ribbon(ui, with_summary(ui, rect, doc, c), profile, c);
        }
        Visual::LightBurn(_)
        | Visual::Photo(_)
        | Visual::Raster(_)
        | Visual::Recording(_)
        | Visual::Volume(_) => {
            return facts(ui, rect, &doc.summary, doc.rows.iter(), c);
        }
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
                let (art, rest) = crate::file_manager::ui::split_image_strip(rect);
                paging::strip(ui, art, frames);
                details = rest;
            }
            super::animation_caption(ui, details, &doc.summary, c);
            return;
        }
        Visual::Asset(asset) => return visual::strip(ui, rect, asset, doc, c),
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
        Visual::Family(links) => {
            return Family::new(links, selected).paint(ui, rect, doc, pointer, c);
        }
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
struct Family {
    levels: Vec<Vec<usize>>,
    edges: Vec<(usize, usize)>,
}
impl Family {
    fn new(links: &[Vec<usize>], selected: usize) -> Self {
        let mut levels = vec![vec![selected]];
        let mut seen = std::collections::HashSet::from([selected]);
        let mut edges = Vec::new();
        for layer in 0..2 {
            let mut next = Vec::new();
            for &parent in &levels[layer] {
                for &i in &links[parent] {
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
        Self { levels, edges }
    }

    fn paint(
        self,
        ui: &Ui,
        rect: Rect,
        doc: &Report,
        pointer: Option<egui::Pos2>,
        c: WorkbenchColors,
    ) -> Option<usize> {
        let Self { levels, edges } = self;
        let selected = levels[0][0];
        let width = rect.width() / levels.len() as f32;
        let limit = (rect.height() / 23.).floor().max(1.) as usize;
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 3., c.recessed);
        let mut positions = std::collections::BTreeMap::new();
        for (col, level) in levels.iter().enumerate() {
            let count = level.len().min(limit);
            let mut area = rect;
            let x = rect.left() + width * (col as f32 + 0.5);
            if count < level.len() {
                p.text(
                    pos2(x, rect.bottom()),
                    Align2::CENTER_BOTTOM,
                    format!("+{} more", level.len() - count),
                    FontId::proportional(11.),
                    c.text_secondary,
                );
                area.max.y -= 14.;
            }
            let step = area.height().max(4.) / count as f32;
            for (row, &id) in level.iter().take(count).enumerate() {
                let mut center = pos2(x, area.top() + step * (row as f32 + 0.5));
                if count == 1 {
                    center.y = p.clip_rect().center().y;
                }
                positions.insert(
                    id,
                    Rect::from_center_size(
                        center,
                        vec2((width - 18.).max(12.), step.min(30.) - 1.),
                    ),
                );
            }
        }
        for (a, b) in edges {
            let (Some(a), Some(b)) = (positions.get(&a), positions.get(&b)) else {
                continue;
            };
            let (from, to) = (a.right_center(), b.left_center());
            if !b.intersects(p.clip_rect()) {
                continue;
            }
            let x = (from.x + to.x) / 2.;
            p.add(egui::Shape::line(
                vec![from, pos2(x, from.y), pos2(x, to.y), to],
                egui::Stroke::new(1.3, c.text_secondary),
            ));
        }
        for (i, box_rect) in positions {
            if !p.clip_rect().intersects(box_rect) {
                continue;
            }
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
fn bit_map(
    p: &egui::Painter,
    rect: Rect,
    c: WorkbenchColors,
    bits: &[clip_file_formats::inspection::SignalLayout],
    selected: usize,
) {
    if let Some(active) = bits.get(selected) {
        if !(1..=64).contains(&active.payload_bytes) {
            p.text(
                rect.center(),
                Align2::CENTER_CENTER,
                format!("{} bytes · no supported CAN layout", active.payload_bytes),
                FontId::proportional(13.),
                c.text_secondary,
            );
            return;
        }
        let bytes = active.payload_bytes as usize;
        let cell = vec2(rect.width() / 8., rect.height() / bytes as f32);
        for n in 0..bytes * 8 {
            let r = Rect::from_min_size(
                rect.min + vec2((7 - n % 8) as f32 * cell.x, (n / 8) as f32 * cell.y),
                cell,
            )
            .shrink(0.6_f32.min(cell.y * 0.12));
            let on = active.bits.contains(&(n as u16));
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
    let flame = doc
        .profile
        .as_deref()
        .is_some_and(|profile| profile.sampled());
    let mut hit = None;
    for (i, r) in doc.rows.iter().enumerate() {
        let Some(s) = r.span else { continue };
        if s.end < left || s.start > left + width {
            continue;
        }
        let lane = if flame { lanes - 1 - s.lane } else { s.lane };
        let y = top + lane as f32 * height;
        let block = Rect::from_min_max(
            pos2(x(s.start), y),
            pos2(
                (x(s.end) - 1.).max(x(s.start) + 1.5),
                y + (height * 0.85).max(1.),
            ),
        )
        .intersect(rect);
        if !block.is_positive() {
            continue;
        }
        let color = doc
            .lane_colors
            .get(&s.lane)
            .map(|&[r, g, b]| Color32::from_rgb(r, g, b))
            .unwrap_or_else(|| {
                let key = if flame {
                    egui::Id::unique(&r.name).value() as usize
                } else {
                    s.lane
                };
                colors[key % colors.len()]
            });
        p.rect_filled(block, 1.5, color);
        if selected == i {
            p.rect_stroke(block, 1.5, (2., c.text_primary), egui::StrokeKind::Inside);
        }
        if pointer.is_some_and(|v| block.contains(v)) {
            hit = Some(i);
        }
        if block.width() > 54. && height > 17. {
            p.with_clip_rect(block).text(
                block.left_center() + vec2(3., 0.),
                Align2::LEFT_CENTER,
                &r.name,
                FontId::proportional(11.),
                clip_ui::ui_ext::trace_ink(color, c.canvas),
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
    let mut file = std::fs::File::open(&path).unwrap();
    let token = &false.into();
    let ext = little_clip_core::file_format::inspection_extension(&path);
    let tag = clip_file_formats::inspection::probe::recognize(&file, &path, token)
        .or(ext.as_deref())
        .unwrap_or_else(|| path.extension().unwrap().to_str().unwrap());
    clip_file_formats::inspection::read(&mut file, tag, token)
        .unwrap_or_else(|e| panic!("{name}: {e}"))
        .report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filtered_navigation_uses_result_positions_and_hides_unmatched_details() {
        let doc = fixture("harbor.wad");
        let ctx = egui::Context::default();
        let mut inspector = Inspector {
            query: "example".into(),
            matches: vec![1, 4],
            selected: 1,
            ..Default::default()
        };
        let draw = |inspector: &mut Inspector, events| {
            ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    let colors = WorkbenchColors::from_palette(&AppPalette::default());
                    if inspector.controls(ui, &doc, colors) {
                        inspector.records(ui, &doc);
                    }
                },
            )
        };
        let output = draw(&mut inspector, vec![]);
        let pos = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == "▶" => {
                    Some(t.visual_bounding_rect().center())
                }
                _ => None,
            })
            .unwrap();
        output.drop_without_applying_deltas();
        let click = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        for _ in 0..2 {
            draw(
                &mut inspector,
                vec![egui::Event::PointerMoved(pos), click(true), click(false)],
            )
            .drop_without_applying_deltas();
            assert_eq!(inspector.selected, 4);
        }
        inspector.matches.clear();
        let output = draw(&mut inspector, vec![]);
        let has = |name: &str| {
            output
                .shapes
                .iter()
                .any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text()==name))
        };
        assert!(has("No matching records"));
        assert!(!has("Copy details"));
        output.drop_without_applying_deltas();
    }

    #[test]
    fn nested_patch_opens_at_the_root_and_allows_subpatch_selection() {
        use std::io::{Seek, Write};
        let mut source = tempfile::Builder::new().suffix(".pd").tempfile().unwrap();
        let file = source.as_file_mut();
        file.write_all(b"#N canvas 0 0 500 300 10;\n#N canvas 0 0 20 20 sub 0;\n#X obj 1 2 outlet;\n#X restore 8 100 pd sub;\n").unwrap();
        file.rewind().unwrap();
        let ready = Ready::new(
            super::super::inspect(file, "pd", &std::sync::atomic::AtomicBool::new(false), None)
                .unwrap(),
        );
        let clip_file_formats::reference::Content::Inspection(report) =
            ready.data.reference().unwrap().as_ref()
        else {
            panic!()
        };
        let mut inspector = Inspector::default();
        let ctx = egui::Context::default();
        for expected in [1, 0] {
            ctx.run_ui(Default::default(), |ui| {
                inspector.show(ui, &ready, report, &AppPalette::default())
            })
            .drop_without_applying_deltas();
            assert_eq!(inspector.selected, expected);
            inspector.select(0);
        }
    }

    #[test]
    fn pedigree_retains_large_families_and_deduplicates_cycles() {
        let mut links = vec![vec![0]; 32];
        links[0] = (1..32).collect();
        let family = Family::new(&links, 0);
        assert_eq!(family.levels.len(), 2);
        assert_eq!(family.levels[1].len(), 31);
        assert_eq!(family.edges.len(), 31);
    }
}
