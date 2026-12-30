//! Read-only comparison of guarded file snapshots and captured waveform summaries.
mod artwork;
mod cad;
mod eda_fields;
mod facts;
mod firmware;
mod fonts;
use super::{boot_view, profile_view, reference::probe};
mod raw;
mod records;
mod tag_memory;
use super::{
    navigation::{self, Wheel},
    preview_job::Task,
    scope_view,
    shelf::preview,
    tags_view,
};
use crate::file_source::{FileSource, ReadCheck};
use clip_studios::binary_diff_view::BinaryDiffViewState;
use egui::{FontId, Rect, Sense, Ui, pos2, vec2};
use egui_extras::{Column, TableBuilder};
use facts::Facts;
use little_clip_core::{
    BackgroundJobs,
    eda::{EdaFormat, read_document_with_source},
    engineering::{
        scope::Channel,
        tags::{Document, Memory},
        waveforms::{Peak, display_value, time_span},
    },
    file_format::{Format, recognize_engineering},
    palette::AppPalette,
};
use std::{
    collections::BTreeSet,
    fs::File,
    io::{Read, Seek, SeekFrom},
    ops::Range,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

pub(super) const MAX_SOURCES: usize = 8;
const WINDOW: u64 = 64 * 1024;
const FIND_BYTES: u64 = 32 * 1024 * 1024;

struct Input {
    title: String,
    detail: String,
    size: u64,
    file: FileSource,
    waveform: Option<Arc<scope_view::strip::Preview>>,
    tag: Option<Arc<tags_view::strip::Preview>>,
    facts: Facts,
    font: Option<fonts::Font>,
    cad: Option<cad::Snapshot>,
    firmware: Option<clip_file_formats::inspection::firmware::Image>,
    indexes: records::Indexes,
    decoded_fields: bool,
    eda: Option<little_clip_core::eda::EdaFormat>,
}

pub(super) struct Viewer {
    sources: Arc<Vec<Input>>,
    base: usize,
    other: usize,
    offset: u64,
    scanned_to: u64,
    note: Option<String>,
    task: Option<Task<Result<Action, String>>>,
    diff: Option<BinaryDiffViewState>,
    waveform: Range<f64>,
    waveform_end: f64,
    channel: usize,
    mode: Mode,
    show_matches: bool,
    keys: Vec<String>,
    hotspots: profile_view::View,
    builds: Vec<Option<boot_view::Diff>>,
    flash: Vec<Option<firmware::Diff>>,
    tags: Option<tag_memory::View>,
    models: cad::View,
    artwork: artwork::View,
    raw: raw::View,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Models,
    Sources,
    Fields,
    Memory,
    Firmware,
    Boot,
    Hotspots,
    Artwork,
    Waveforms,
}

enum Action {
    Bytes {
        offset: u64,
        pair: Box<[Vec<u8>; 2]>,
    },
    Found(Option<u64>, u64),
}

fn profile_pair(
    sources: &[Input],
    other: usize,
) -> Option<[&clip_file_formats::inspection::profile::Profile; 2]> {
    Some([
        sources[0].indexes.profile.as_deref()?,
        sources[other].indexes.profile.as_deref()?,
    ])
}

fn initial_mode(sources: &[Input], has_build: bool, has_flash: bool) -> Mode {
    match (sources[0].eda, sources[1].eda) {
        (Some(a), Some(b)) if a == b => preview_mode(a).unwrap_or_else(|| {
            if eda_fields::supported(a) {
                Mode::Fields
            } else {
                Mode::Sources
            }
        }),
        _ if profile_pair(sources, 1).is_some() => Mode::Hotspots,
        _ if has_build => Mode::Boot,
        _ if has_flash => Mode::Firmware,
        _ if sources[0].font.is_some() && sources[1].font.is_some() => Mode::Fields,
        _ if cad::available(sources, 0, 1) => Mode::Models,
        _ if sources[0].decoded_fields && sources[1].decoded_fields => Mode::Fields,
        _ => Mode::Sources,
    }
}

impl Viewer {
    pub fn load(paths: Vec<PathBuf>, cancel: &AtomicBool) -> Result<Self, String> {
        if !(2..=MAX_SOURCES).contains(&paths.len()) {
            return Err(format!(
                "Select between two and {MAX_SOURCES} ordinary files to compare."
            ));
        }
        let sources = paths
            .into_iter()
            .map(|path| Input::load(path, cancel))
            .collect::<Result<Vec<_>, String>>()?;
        let waveform_end = sources
            .iter()
            .filter_map(|input| input.waveform.as_ref())
            .map(|wave| waveform_duration(&wave.overview().channels))
            .fold(1e-12_f64, f64::max);
        let keys = diff_keys(&sources[0].facts, &sources[1].facts, false);
        let tags = tag_memory::View::compare([sources[0].memory(), sources[1].memory()]);
        // Firmware pairs always use the first source as the base. Build
        // the compact range indices here, off the UI thread.
        let flash = (0..sources.len())
            .map(|i| {
                if i == 0 {
                    return Ok(None);
                }
                firmware::pair(&sources, 0, i)
                    .map(|images| firmware::Diff::new(images, cancel))
                    .transpose()
            })
            .collect::<Result<Vec<_>, String>>()?;
        let mut builds = vec![None];
        for other in &sources[1..] {
            builds.push(
                match (
                    sources[0].indexes.boot.as_deref(),
                    other.indexes.boot.as_deref(),
                ) {
                    (Some(a), Some(b)) => boot_view::Diff::new(a, b, cancel)?,
                    _ => None,
                },
            );
        }
        let mode = initial_mode(&sources, builds[1].is_some(), flash[1].is_some());
        Ok(Self {
            sources: Arc::new(sources),
            base: 0,
            other: 1,
            offset: 0,
            scanned_to: 0,
            note: None,
            task: None,
            diff: None,
            waveform: 0.0..waveform_end,
            waveform_end,
            channel: 0,
            mode,
            show_matches: false,
            keys,
            tags,
            flash,
            hotspots: Default::default(),
            builds,
            models: cad::View::default(),
            artwork: artwork::View::new(),
            raw: raw::View::default(),
        })
    }

    fn mode_controls(&mut self, ui: &mut Ui, preview: Option<Mode>) {
        let mut modes = [
            (Mode::Sources, "Sources", true),
            (
                Mode::Models,
                "Geometry",
                cad::available(&self.sources, self.base, self.other),
            ),
            (
                Mode::Firmware,
                "Addresses",
                self.flash[self.other].is_some(),
            ),
            (
                Mode::Boot,
                "Build changes",
                self.builds[self.other].is_some(),
            ),
            (
                Mode::Hotspots,
                "Hotspot changes",
                profile_pair(&self.sources, self.other).is_some(),
            ),
            (Mode::Fields, "Decoded fields", true),
            (Mode::Artwork, "Artwork", preview == Some(Mode::Artwork)),
            (
                Mode::Waveforms,
                "Waveforms",
                preview == Some(Mode::Waveforms),
            ),
            (Mode::Memory, "Memory map", self.tags.is_some()),
        ];
        if ui.layout().prefer_right_to_left() {
            modes.reverse();
        }
        for (mode, label, available) in modes {
            if available {
                clip_ui::buttons::choice(ui, &mut self.mode, mode, label);
            }
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, close: &mut bool, palette: &AppPalette) {
        self.poll(ui);
        let format = self.pair_format();
        let preview = format.and_then(preview_mode);
        let has_diff = self.diff.is_some();
        let modes_in_header = !has_diff && ui.available_width() >= 760.0;
        let mut back = false;
        crate::shell::StudioShell::new(
            "Compare files",
            crate::icons::Icon::BinaryDiff,
            palette,
            close,
        )
        .render_header(ui, |ui| {
            if has_diff {
                back = ui
                    .add(
                        clip_ui::buttons::ButtonRole::Secondary
                            .button("Back to comparison", palette),
                    )
                    .clicked();
            } else if modes_in_header {
                self.mode_controls(ui, preview);
            }
        });
        if let Some(diff) = &mut self.diff {
            if !back {
                let ctx = ui.ctx().clone();
                diff.tick(&ctx);
                diff.render_ui(ui, &ctx, palette, &mut back);
            }
            if back {
                self.diff = None;
            }
            return;
        }
        self.toolbar(ui);
        if let Some(note) = &self.note {
            ui.label(note);
        }
        if !modes_in_header {
            ui.separator();
            ui.horizontal_wrapped(|ui| self.mode_controls(ui, preview));
        }
        if self.mode != Mode::Artwork {
            self.artwork.cancel_pending();
        }
        if self.mode != Mode::Waveforms {
            self.raw.cancel_pending();
        }
        self.show_mode(ui, palette);
    }

    fn show_mode(&mut self, ui: &mut Ui, palette: &AppPalette) {
        let pair = [&self.sources[self.base], &self.sources[self.other]];
        match self.mode {
            Mode::Models => self
                .models
                .ui(ui, palette, &self.sources, [self.base, self.other]),
            Mode::Sources => self.summaries(ui),
            Mode::Fields => self.fields(ui),
            Mode::Artwork => {
                if let Some(format) = self.pair_format() {
                    self.artwork.ui(
                        ui,
                        [self.base, self.other],
                        pair.map(|input| &input.file),
                        pair.map(|input| input.title.as_str()),
                        format,
                    );
                }
            }
            Mode::Waveforms => self.raw.ui(
                ui,
                [self.base, self.other],
                pair.map(|input| &input.file),
                pair.map(|input| input.title.as_str()),
                crate::ui_appearance::WorkbenchColors::from_palette(palette),
            ),
            Mode::Hotspots => {
                if let Some([a, b]) = profile_pair(&self.sources, self.other) {
                    self.hotspots
                        .show(ui, a, Some(b), pair.iter().any(|s| s.indexes.limited));
                }
            }
            Mode::Boot => {
                if let (Some(diff), [Some(a), Some(b)]) = (
                    &mut self.builds[self.other],
                    pair.map(|s| s.indexes.boot.as_deref()),
                ) {
                    diff.show(ui, a, b);
                }
            }
            Mode::Firmware => {
                if let (Some(diff), Some(images)) = (
                    &mut self.flash[self.other],
                    firmware::pair(&self.sources, self.base, self.other),
                ) {
                    diff.show(ui, images, pair.map(|source| source.title.as_str()));
                }
            }
            Mode::Memory => {
                if let Some(tags) = &mut self.tags {
                    let names =
                        [self.base, self.other].map(|index| self.sources[index].title.as_str());
                    tags.ui(
                        ui,
                        names,
                        crate::ui_appearance::WorkbenchColors::from_palette(palette),
                    );
                }
            }
        }
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            if matches!(self.mode, Mode::Boot | Mode::Hotspots) {
                ui.strong(format!("A · {}", self.sources[self.base].title));
                if self.sources.len() == 2 {
                    ui.strong(format!("B · {}", self.sources[self.other].title));
                }
            } else if self.mode == Mode::Fields
                && ui
                    .checkbox(&mut self.show_matches, "Show matching fields")
                    .changed()
            {
                self.refresh_fields();
            }
            if self.sources.len() > 2 && self.task.is_none() {
                self.select_pair(ui);
            }
            if matches!(
                self.mode,
                Mode::Models
                    | Mode::Artwork
                    | Mode::Waveforms
                    | Mode::Firmware
                    | Mode::Boot
                    | Mode::Hotspots
            ) {
                return;
            }
            let max = self.sources[self.base]
                .size
                .max(self.sources[self.other].size);
            let offset_label = ui.label("Byte offset");
            if ui
                .add_enabled(
                    self.task.is_none(),
                    egui::DragValue::new(&mut self.offset).range(0..=max.saturating_sub(1)),
                )
                .labelled_by(offset_label.id)
                .changed()
            {
                self.scanned_to = self.offset;
            }
            if ui
                .add_enabled(self.task.is_none(), egui::Button::new("Compare bytes"))
                .clicked()
            {
                self.start(ui, false);
            }
            if ui
                .add_enabled(
                    self.task.is_none(),
                    egui::Button::new("Find next difference"),
                )
                .clicked()
            {
                self.start(ui, true);
            }
            if ui
                .add_enabled(
                    self.task.is_none(),
                    egui::Button::new("Next window").small(),
                )
                .clicked()
            {
                self.offset = (self.offset + WINDOW).min(max.saturating_sub(1));
                self.scanned_to = self.offset;
            }
            clip_ui::ui_ext::loading_icon_slot(
                ui,
                ui.scope_id().with("compare"),
                self.task.is_some(),
                "Comparing files…",
            );
        });
    }

    fn select_pair(&mut self, ui: &mut Ui) {
        let before = [self.base, self.other];
        let graphical = self
            .sources
            .iter()
            .all(|source| source.cad.is_some() || source.eda.and_then(preview_mode).is_some());
        if graphical {
            select_source(ui, "A", &self.sources, &mut self.base, self.other);
        }
        select_source(ui, "B", &self.sources, &mut self.other, self.base);
        if before == [self.base, self.other] {
            return;
        }
        self.offset = 0;
        self.scanned_to = 0;
        self.note = None;
        self.refresh_fields();
        self.models = cad::View::default();
        self.hotspots = Default::default();
        let pair = [self.base, self.other].map(|index| &self.sources[index]);
        self.tags = tag_memory::View::compare(pair.map(Input::memory));
        self.mode = match self.mode {
            Mode::Firmware if self.flash[self.other].is_none() => Mode::Fields,
            Mode::Hotspots if profile_pair(&self.sources, self.other).is_none() => Mode::Fields,
            Mode::Boot if self.builds[self.other].is_none() => Mode::Fields,
            Mode::Memory if self.tags.is_none() => Mode::Sources,
            mode => mode,
        };
        if matches!(self.mode, Mode::Models | Mode::Artwork | Mode::Waveforms)
            || graphical && self.mode == Mode::Sources
        {
            self.mode = self
                .pair_format()
                .and_then(preview_mode)
                .or_else(|| {
                    cad::available(&self.sources, self.base, self.other).then_some(Mode::Models)
                })
                .unwrap_or(Mode::Sources);
        }
    }

    fn pair_format(&self) -> Option<EdaFormat> {
        self.sources[self.base]
            .eda
            .filter(|format| Some(*format) == self.sources[self.other].eda)
    }

    fn poll(&mut self, ui: &Ui) {
        if let Some(result) = self.task.as_ref().and_then(Task::poll) {
            self.task = None;
            match result
                .map_err(|err| err.to_string())
                .and_then(|value| value)
            {
                Ok(Action::Bytes { offset, pair }) => {
                    let labels = [self.base, self.other]
                        .map(|index| format!("{} · from 0x{offset:X}", self.sources[index].title));
                    let [a, b] = *pair;
                    let [left, right] = labels;
                    self.diff = Some(BinaryDiffViewState::new(left, a, right, b));
                }
                Ok(Action::Found(Some(offset), _)) => {
                    self.offset = offset;
                    self.scanned_to = offset.saturating_add(1);
                    self.note = Some(format!("Difference at byte {offset} (0x{offset:X})"));
                }
                Ok(Action::Found(None, end)) => {
                    let start = self.scanned_to.max(self.offset);
                    self.scanned_to = end;
                    self.note = Some(format!("Bytes {start} through {end} match · end exclusive"));
                }
                Err(error) => self.note = Some(error),
            }
        }
        if self.task.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(33));
        }
    }

    fn start(&mut self, ui: &Ui, find: bool) {
        let sources = self.sources.clone();
        let [base, other] = [self.base, self.other];
        let start = if find {
            self.scanned_to.max(self.offset)
        } else {
            self.offset
        };
        let repaint = ui.ctx().clone();
        self.task = Some(Task::start(
            BackgroundJobs::global(),
            Duration::from_secs(45),
            move |cancel| {
                let result = compare(&sources[base], &sources[other], start, find, cancel);
                repaint.request_repaint();
                result
            },
        ));
    }

    fn refresh_fields(&mut self) {
        self.keys = diff_keys(
            &self.sources[self.base].facts,
            &self.sources[self.other].facts,
            self.show_matches,
        );
    }

    fn fields(&self, ui: &mut Ui) {
        if let (Some(a), Some(b)) = (
            &self.sources[self.base].font,
            &self.sources[self.other].font,
        ) {
            fonts::samples(ui, [a, b]);
        }
        if self.sources[self.base].eda == Some(little_clip_core::eda::EdaFormat::SpiceRaw)
            && self.sources[self.other].eda == self.sources[self.base].eda
        {
            ui.weak("Sweeps are matched by source order within each analysis and signal. Values summarize retained samples.");
        }
        if self.keys.is_empty() {
            ui.weak("No differences in the decoded fields shown here.");
            return;
        }
        let a = &self.sources[self.base];
        let b = &self.sources[self.other];
        let row_height = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
        let width = ui.available_width();
        TableBuilder::new(ui)
            .id_salt("compared fields")
            .striped(true)
            .auto_shrink([false, false])
            .columns(Column::exact(width * 0.32).clip(true), 2)
            .column(Column::remainder().clip(true))
            .header(row_height, |mut row| {
                for title in ["Field", &a.title, &b.title] {
                    row.col(|ui| {
                        ui.add(egui::Label::new(egui::RichText::new(title).strong()).truncate());
                    });
                }
            })
            .body(|body| {
                body.rows(row_height, self.keys.len(), |mut row| {
                    let key = &self.keys[row.index()];
                    let left = a.facts.0.get(key);
                    let right = b.facts.0.get(key);
                    row.col(|ui| {
                        ui.add(egui::Label::new(key).truncate()).on_hover_text(key);
                    });
                    for value in [left, right] {
                        let text = value.map_or("—", String::as_str);
                        row.col(|ui| {
                            ui.add(egui::Label::new(text).truncate())
                                .on_hover_text(text);
                        });
                    }
                });
            });
    }

    fn summaries(&mut self, ui: &mut Ui) {
        let channels = self
            .sources
            .iter()
            .filter_map(|source| source.waveform.as_ref())
            .map(|wave| wave.overview().channels.len())
            .max()
            .unwrap_or(0);
        if channels > 0 {
            ui.horizontal(|ui| {
                let channel_label = ui.label("Channel");
                ui.add(
                    egui::DragValue::new(&mut self.channel)
                        .range(0..=channels - 1)
                        .custom_formatter(|n, _| format!("{}", n as usize + 1)),
                )
                .labelled_by(channel_label.id);
                if ui
                    .add(clip_ui::buttons::ButtonRole::Secondary.for_ui(ui, "Fit waveforms"))
                    .clicked()
                {
                    self.waveform = 0.0..self.waveform_end;
                }
                ui.weak("Shared time from the start of each recording");
            });
        }
        let mut zoom = None;
        egui::ScrollArea::vertical()
            .id_salt("compared files")
            .show(ui, |ui| {
                let mut previous = None;
                for (index, source) in self.sources.iter().enumerate() {
                    if previous.is_some() {
                        ui.separator();
                    }
                    previous = Some(index);
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(&source.title)
                            .on_hover_text(source.file.path().display().to_string());
                        ui.weak(format!("{} bytes", source.size));
                        ui.label(&source.detail);
                        if let Some(wave) = &source.waveform
                            && ui
                                .add(
                                    clip_ui::buttons::ButtonRole::Secondary
                                        .for_ui(ui, "Fit recording")
                                        .small(),
                                )
                                .clicked()
                        {
                            zoom = Some(0.0..waveform_duration(&wave.overview().channels));
                        }
                    });
                    if let Some(wave) = &source.waveform {
                        let overview = wave.overview();
                        if let Some(channel) = overview.channels.get(self.channel) {
                            let (area, response) = ui.allocate_exact_size(
                                vec2(ui.available_width(), 92.0),
                                Sense::hover(),
                            );
                            let plot = Rect::from_min_max(
                                pos2(area.left() + 55.0, area.top() + 8.0),
                                pos2(area.right() - 4.0, area.bottom() - 16.0),
                            );
                            if !plot.is_positive() {
                                continue;
                            }
                            let painter = ui.painter_at(area);
                            painter.rect_filled(plot, 3.0, ui.visuals().extreme_bg_color);
                            let bounds = self.common_scale(&channel.unit);
                            let mut relative_channel = channel.clone();
                            relative_channel.start_seconds -= time_span(&overview.channels).start;
                            let envelope = &overview.envelopes[self.channel];
                            scope_view::plot::draw_envelope(
                                &painter.with_clip_rect(plot),
                                plot,
                                &self.waveform,
                                &relative_channel,
                                envelope,
                                bounds,
                                scope_view::plot::color(index),
                            );
                            scope_view::plot::axes(
                                &painter,
                                plot,
                                &self.waveform,
                                ui.visuals().weak_text_color(),
                            );
                            for (point, value) in [
                                (plot.left_top(), bounds.max),
                                (plot.left_bottom(), bounds.min),
                            ] {
                                painter.text(
                                    point - vec2(3.0, 0.0),
                                    egui::Align2::RIGHT_CENTER,
                                    display_value(f64::from(value), &channel.unit),
                                    FontId::monospace(9.0),
                                    ui.visuals().text_color(),
                                );
                            }
                            if let Some((point, scroll)) =
                                navigation::hover_wheel(ui.ctx(), plot, &response, Wheel::Vertical)
                                && scroll.y != 0.0
                            {
                                let at = scope_view::plot::at(plot, &self.waveform, point.x);
                                zoom = Some(navigation::zoom_span(
                                    &self.waveform,
                                    &(0.0..self.waveform_end),
                                    channel.interval_seconds,
                                    at,
                                    f64::from((-0.01 * scroll.y).exp()),
                                    0.0,
                                ));
                            }
                        }
                    }
                }
            });
        if let Some(span) = zoom {
            self.waveform = span;
        }
    }

    fn common_scale(&self, unit: &str) -> Peak {
        let mut bounds = Peak::default();
        for source in &*self.sources {
            if let Some(wave) = &source.waveform {
                let overview = wave.overview();
                if overview
                    .channels
                    .get(self.channel)
                    .is_some_and(|channel| channel.unit == unit)
                {
                    bounds.merge(overview.envelopes[self.channel].extrema());
                }
            }
        }
        bounds
    }
}

fn waveform_duration(channels: &[Channel]) -> f64 {
    let origin = time_span(channels).start;
    // Compute duration on the relative axis so a short span isn't rounded
    // away when the capture uses a large absolute time origin.
    channels
        .iter()
        .map(|channel| {
            (channel.sample_count as f64)
                .mul_add(channel.interval_seconds, channel.start_seconds - origin)
        })
        .filter(|end| end.is_finite())
        .fold(1e-12, f64::max)
}

fn select_source(ui: &mut Ui, side: &str, sources: &[Input], selected: &mut usize, exclude: usize) {
    egui::ComboBox::from_label(side)
        .selected_text(&sources[*selected].title)
        .show_ui(ui, |ui| {
            for (index, source) in sources
                .iter()
                .enumerate()
                .filter(|(index, _)| *index != exclude)
            {
                ui.selectable_value(selected, index, &source.title)
                    .on_hover_text(super::display_path(source.file.path()));
            }
        });
}

fn engineering_format(path: &Path, cancel: &AtomicBool) -> Option<Format> {
    recognize_engineering(path, cancel)
        .or_else(|| Format::for_path(path))
        .filter(|format| format.is_engineering())
}

pub(super) fn supports_semantic_comparison(path: &Path, cancel: &AtomicBool) -> bool {
    super::binary_strip::raw(path)
        || records::candidate(path, cancel)
        || fonts::candidate(path, cancel)
        || cad::model(path)
        || engineering_format(path, cancel).is_some()
        || super::eda::identified(path, cancel)
        || (little_clip_core::model3d::saved::candidate(path)
            && ReadCheck::default()
                .open(path, None, cancel)
                .is_ok_and(|(file, _)| cad::saved_document(path, &file)))
}

impl Input {
    fn load(path: PathBuf, cancel: &AtomicBool) -> Result<Self, String> {
        let (mut handle, file) = ReadCheck::default().open(&path, None, cancel)?;
        let size = handle.metadata().map_err(error)?.len();
        let format = engineering_format(&path, cancel);
        let data = format.map(|format| preview::load_engineering(format, &path, cancel));
        let mut facts = data
            .as_ref()
            .map(|data| Facts::prepare(data, &path, cancel))
            .unwrap_or_default();
        let eda = if format.is_none() {
            Self::eda_document(&path, &file, &mut facts, cancel)?
        } else {
            None
        };
        let font = fonts::load(&path, &mut handle, cancel, &mut facts);
        let (cad, saved_cad) = cad::load(&path, &handle, cancel, &mut facts);
        let firmware = firmware::load(&path, &mut handle, cancel, &mut facts);
        let (decoded_fields, indexes) = records::load(
            &path,
            &mut handle,
            cancel,
            &mut facts,
            format.is_none(),
            firmware.is_some() || saved_cad,
        )?;
        if cancel.load(Ordering::Relaxed) {
            return Err("Comparison cancelled".into());
        }
        facts.add("File size (bytes)", size);
        let (detail, waveform, tag) = data.map_or_else(
            || (String::new(), None, None),
            |data| {
                let waveform = data.scope().cloned();
                let tags = data.tags().cloned();
                (data.detail, waveform, tags)
            },
        );
        file.check_file(&handle)?;
        file.check()?;
        Ok(Self {
            title: path.file_name().map_or_else(
                || super::display_path(&path),
                |name| name.to_string_lossy().into_owned(),
            ),
            detail,
            size,
            file,
            waveform,
            tag,
            facts,
            font,
            cad,
            firmware,
            indexes,
            decoded_fields,
            eda,
        })
    }

    fn eda_document(
        path: &Path,
        file: &FileSource,
        facts: &mut Facts,
        cancel: &AtomicBool,
    ) -> Result<Option<EdaFormat>, String> {
        let mut eda = None;
        if super::eda::identified(path, cancel) {
            match read_document_with_source(path, cancel) {
                Ok((document, observed)) => {
                    if &observed != file {
                        return Err("Comparison source changed".into());
                    }
                    eda = Some(document.format());
                    facts.eda(&document);
                    eda_fields::prepare(facts, &document);
                }
                Err(error) => facts.add("EDA preview unavailable", error),
            }
        }
        Ok(eda)
    }

    fn memory(&self) -> Option<&Memory> {
        match self.tag.as_ref()?.document() {
            Document::Memory(memory) => Some(memory),
            _ => None,
        }
    }

    fn open_at(&self, offset: u64, cancel: &AtomicBool) -> Result<File, String> {
        let (mut handle, _) =
            ReadCheck::default().open(self.file.path(), Some(&self.file), cancel)?;
        handle
            .seek(SeekFrom::Start(offset.min(self.size)))
            .map_err(error)?;
        Ok(handle)
    }

    fn check(&self, handle: &File) -> Result<(), String> {
        self.file.check_file(handle)?;
        self.file.check()
    }
}

fn preview_mode(format: EdaFormat) -> Option<Mode> {
    match format {
        EdaFormat::Drawing(_, "cells" | "rows") => None,
        EdaFormat::Drawing(..)
        | EdaFormat::Gerber
        | EdaFormat::Excellon
        | EdaFormat::KicadPcb
        | EdaFormat::KicadSchematic
        | EdaFormat::LtspiceSchematic => Some(Mode::Artwork),
        EdaFormat::SpiceRaw => Some(Mode::Waveforms),
        _ => None,
    }
}

fn compare(
    left: &Input,
    right: &Input,
    offset: u64,
    find: bool,
    cancel: &AtomicBool,
) -> Result<Action, String> {
    let mut a = left.open_at(offset, cancel)?;
    let mut b = right.open_at(offset, cancel)?;
    let result = if find {
        let limit = left
            .size
            .max(right.size)
            .saturating_sub(offset)
            .min(FIND_BYTES);
        find_difference(&mut a, &mut b, offset, limit, cancel)?
    } else {
        let read = |file: &mut File| {
            let mut bytes = Vec::new();
            file.take(WINDOW).read_to_end(&mut bytes).map_err(error)?;
            Ok::<_, String>(bytes)
        };
        Action::Bytes {
            offset,
            pair: Box::new([read(&mut a)?, read(&mut b)?]),
        }
    };
    left.check(&a)?;
    right.check(&b)?;
    Ok(result)
}

fn find_difference(
    a: &mut File,
    b: &mut File,
    offset: u64,
    limit: u64,
    cancel: &AtomicBool,
) -> Result<Action, String> {
    let mut a_bytes = Vec::with_capacity(WINDOW as usize);
    let mut b_bytes = Vec::with_capacity(WINDOW as usize);
    let mut scanned = 0;
    while scanned < limit {
        if cancel.load(Ordering::Relaxed) {
            return Err("Comparison cancelled".into());
        }
        a_bytes.clear();
        b_bytes.clear();
        let count = (limit - scanned).min(WINDOW);
        a.take(count).read_to_end(&mut a_bytes).map_err(error)?;
        b.take(count).read_to_end(&mut b_bytes).map_err(error)?;
        if a_bytes != b_bytes {
            let index = a_bytes
                .iter()
                .zip(&b_bytes)
                .position(|(a, b)| a != b)
                .unwrap_or(a_bytes.len().min(b_bytes.len()));
            return Ok(Action::Found(
                Some(offset + scanned + index as u64),
                offset + scanned + count,
            ));
        }
        scanned += count;
    }
    Ok(Action::Found(None, offset + scanned))
}
fn error(err: impl std::fmt::Display) -> String {
    err.to_string()
}

fn diff_keys(a: &Facts, b: &Facts, same: bool) -> Vec<String> {
    let mut keys: Vec<_> =
        a.0.keys()
            .chain(b.0.keys())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter(|key| same || a.0.get(*key) != b.0.get(*key))
            .cloned()
            .collect();
    keys.sort_by(|a, b| little_clip_core::natural_sort::natural_cmp(a, b));
    keys
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{
        Harness,
        kittest::{NodeT, Queryable},
    };

    fn compare_pair(paths: [PathBuf; 2], token: &AtomicBool) -> Viewer {
        for path in &paths {
            assert!(
                supports_semantic_comparison(path, token),
                "{}",
                path.display()
            );
        }
        Viewer::load(paths.into(), token).unwrap()
    }

    #[test]
    fn compares_saved_assignments_intervals_and_programs_without_claiming_source_code() {
        let dir = tempfile::tempdir().unwrap();
        let token = AtomicBool::new(false);
        for (suffix, contents, key) in [
            (
                "service",
                ["[Service]\nExecStart=one", "[Service]\nExecStart=two"],
                "[Service] ExecStart",
            ),
            (
                "rules",
                [
                    "SUBSYSTEM==\"usb\", MODE=\"0660\"",
                    "SUBSYSTEM==\"usb\", MODE=\"0640\"",
                ],
                "Rule",
            ),
            ("scala", ["Tuning\n1\n2/1", "Tuning\n1\n3/2"], "Degree 1"),
        ] {
            let paths = ["a", "b"].map(|stem| dir.path().join(format!("{stem}.{suffix}")));
            for (path, text) in paths.iter().zip(contents) {
                std::fs::write(path, text).unwrap();
            }
            let viewer = compare_pair(paths, &token);
            assert!(
                viewer.keys.iter().any(|k| k.starts_with(key)),
                "{suffix}: {:?}",
                viewer.keys
            );
        }
        let paths = ["a.pgm", "b.pgm"].map(|name| dir.path().join(name));
        for (path, patch) in paths.iter().zip([1, 27]) {
            std::fs::write(path, [0xc0, patch]).unwrap();
        }
        let viewer = compare_pair(paths, &token);
        assert!(viewer.keys.iter().any(|k| k.starts_with("Channel 1")));
        for (name, bytes) in [
            ("Main.scala", b"object Main".as_slice()),
            ("a.pgm", b"P5\n1 1\n255\n\xff"),
        ] {
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            assert!(!records::candidate(&path, &token));
        }
    }

    #[test]
    fn chrome_captures_open_in_hotspots_with_matching_duration_units() {
        let dir = tempfile::tempdir().unwrap();
        let paths = ["trace.json", "second.trace"].map(|name| dir.path().join(name));
        let token = AtomicBool::new(false);
        for (path, dur) in paths.iter().zip([10, 24]) {
            std::fs::write(
                path,
                format!(r#"[{{"name":"job","ts":1,"ph":"X","dur":{dur}}}]"#),
            )
            .unwrap();
        }
        let viewer = compare_pair(paths, &token);
        assert!(viewer.mode == Mode::Hotspots);
        let [a, b] = profile_pair(&viewer.sources, 1).unwrap();
        assert!(a.metrics[0].compatible(&b.metrics[0]));
        assert_eq!(
            b.metrics[0].entries["job"].value - a.metrics[0].entries["job"].value,
            14.
        );
    }

    #[test]
    fn system_maps_use_named_build_comparison_and_leave_unrelated_maps_alone() {
        let dir = tempfile::tempdir().unwrap();
        let paths = ["System.map", "System.map-6.12"].map(|name| dir.path().join(name));
        let token = AtomicBool::new(false);
        for (path, addr) in paths.iter().zip([16u64, 32]) {
            std::fs::write(path, format!("{addr:016x} T start_kernel\n")).unwrap();
        }
        let viewer = compare_pair(paths, &token);
        assert!(viewer.mode == Mode::Boot);
        assert!(viewer.builds[1].is_some());
        let unrelated = dir.path().join("System.map-other");
        std::fs::write(&unrelated, "{}").unwrap();
        assert!(!supports_semantic_comparison(&unrelated, &token));
    }

    #[test]
    fn model_comparison_opens_an_orbit_view_and_reports_a_changed_facet() {
        let root = tempfile::tempdir().unwrap();
        let paths = ["base.stl", "changed.stl"].map(|name| root.path().join(name));
        for (path, n) in paths.iter().zip([1, 2]) {
            std::fs::write(path,format!("solid part\n facet normal 0 0 1\n outer loop\n vertex 0 0 0\n vertex 1 0 0\n vertex 0 {n} 0\n endloop\n endfacet\nendsolid part\n")).unwrap();
        }
        let viewer = Viewer::load(paths.into(), &AtomicBool::new(false)).unwrap();
        assert!(viewer.mode == Mode::Models);
        assert!(viewer.keys.iter().any(|k| k == "Dimensions"));
        let palette = AppPalette::default();
        let mut h = Harness::builder()
            .allow_missing_glyphs()
            .with_size(vec2(960., 540.))
            .build_ui_state(
                move |ui, v: &mut Viewer| v.ui(ui, &mut false, &palette),
                viewer,
            );
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while h.query_by_label("1 removed").is_none() {
            assert!(std::time::Instant::now() < until);
            h.step();
            std::thread::sleep(Duration::from_millis(10));
        }
        h.get_by_label("1 added");
        h.get_by_label("Decoded fields").click();
        h.run();
        assert!(h.state().mode == Mode::Fields);
    }

    #[test]
    fn one_sample_at_a_large_time_origin_stays_visible_when_fitting() {
        let folder = tempfile::tempdir().unwrap();
        let paths = ["before.csv", "after.csv"].map(|name| folder.path().join(name));
        for path in &paths {
            std::fs::write(
                path,
                b"X,CH2,Start,Increment,\nSequence,Volt,1e12,1e-9,\n0,2,,,",
            )
            .unwrap();
        }
        let viewer = Viewer::load(paths.into(), &AtomicBool::new(false)).unwrap();
        assert!(
            viewer
                .sources
                .iter()
                .all(|source| source.waveform.is_some())
        );
        assert_eq!(viewer.waveform, 0.0..1e-9);

        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .build_ui_state(|ui, viewer: &mut Viewer| viewer.summaries(ui), viewer);
        harness.state_mut().waveform = 0.0..1e-12;
        harness.get_by_label("Fit waveforms").click();
        harness.run();
        assert_eq!(harness.state().waveform, 0.0..1e-9);
    }

    #[test]
    fn artwork_pair_keeps_the_physical_cursor_when_switching_sides() {
        let folder = tempfile::tempdir().unwrap();
        let paths = ["before.gbr", "after.PHO"].map(|name| folder.path().join(name));
        for (path, coordinate) in paths.iter().zip([4_000_000, 8_000_000]) {
            std::fs::write(
                path,
                format!("%FSLAX46Y46*%\n%MOMM*%\n%TF.FileFunction,Copper,L1,Top*%\n%ADD10C,1*%\nD10*\nX{coordinate:010}Y0000000000D03*\nM02*\n"),
            ).unwrap();
        }
        let viewer = Viewer::load(paths.into(), &AtomicBool::new(false)).unwrap();
        assert!(viewer.mode == Mode::Artwork);
        let palette =
            crate::ui_appearance::palette(little_clip_core::config::WorkbenchAppearance::Dark);
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .with_size(vec2(880.0, 550.0))
            .build_ui_state(
                move |ui, viewer: &mut Viewer| viewer.ui(ui, &mut false, &palette),
                viewer,
            );
        let deadline = std::time::Instant::now() + Duration::from_secs(4);
        while harness.query_by_label_contains("Added ").is_none() {
            assert!(
                std::time::Instant::now() < deadline,
                "artwork worker did not publish"
            );
            harness.step();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(harness.query_by_label("Added 0 mm²").is_none());
        assert!(harness.query_by_label("Removed 0 mm²").is_none());
        let totals = ["Added ", "Removed "].map(|label| {
            harness
                .get_by_label_contains(label)
                .accesskit_node()
                .value()
                .unwrap()
                .to_owned()
        });
        harness.get_by_label("A").click();
        harness.hover_at(pos2(420.0, 310.0));
        harness.run();
        let coord = harness
            .get_by_label_contains("X ")
            .accesskit_node()
            .value()
            .unwrap()
            .to_owned();
        harness.get_by_label("B").click();
        harness.hover_at(pos2(420.0, 310.0));
        harness.run();
        assert!(harness.query_by_label(&coord).is_some(), "{coord}");

        harness.event(clip_ui::test_support::scroll(vec2(0.0, 1500.0)));
        harness.step();
        assert!(harness.query_by_label_contains("Overview ").is_some());
        assert!(harness.query_by_label_contains("Added ").is_some());
        let deadline = std::time::Instant::now() + Duration::from_secs(4);
        while harness.query_by_label_contains("Detail 0.").is_none() {
            assert!(
                std::time::Instant::now() < deadline,
                "detail worker did not publish"
            );
            harness.step();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(harness.query_by_label_contains("Overview ").is_some());
        assert!(
            totals
                .iter()
                .all(|label| harness.query_by_label(label).is_some())
        );
    }
}
