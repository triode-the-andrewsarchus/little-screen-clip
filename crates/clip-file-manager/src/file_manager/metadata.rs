//! Small revision-checked summaries for grouped List columns; no waveform or cover decoding.
use super::{
    filesystem::{Directory, Entry},
    preview_job::Task,
    search::PreviewContext,
    sorting::{self, Category},
};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::OnceLock,
    time::Duration,
};

mod columns;
pub(super) use columns::{Choices, ColumnEdit};
mod identify;
#[cfg(test)]
pub(super) use identify::candidate as can_refine;
mod read;

const CAPACITY: usize = 8192;
type Key = (PathBuf, u64, Option<u64>);
type ResultSummary = Result<Summary, String>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Field {
    Artist,
    Album,
    Genre,
    Duration,
    Modules,
    Cables,
    Rows,
    Width,
    Height,
    Pixels,
    Codec,
    Title,
    Author,
    Pages,
    BrushCount,
    Console,
    Creator,
    Greetings,
    Lore,
    Nodes,
    Links,
    Instruments,
    Regions,
    TrackStart,
    TrackEnd,
    Latitude,
    Longitude,
    Positions,
    Shapes,
    Rate,
    Channels,
    Fps,
    Captured,
    Camera,
    Focal,
    Market,
    Maker,
    Distance,
    Body,
    Layers,
    Language,
    Datasets,
    Shape,
    Elements,
    Dtype,
    Forecast,
    Variable,
    Level,
    Target,
    Exposure,
    Filter,
    Telescope,
    Pitch,
    Wavelength,
    Exposures,
    OpticKind,
    Slices,
    Frames,
    Spacing,
    Topics,
    Messages,
    Bands,
    Filename,
}
impl Field {
    pub fn width(self) -> f32 {
        match self {
            Self::TrackStart | Self::TrackEnd => 186.0,
            Self::Title | Self::Author | Self::Album | Self::Artist => 140.0,
            Self::Latitude | Self::Longitude | Self::Distance => 100.0,
            Self::Body => 112.0,
            Self::Camera => 138.0,
            Self::Captured => 168.0,
            Self::Language => 104.0,
            Self::Pitch => 106.0,
            Self::Wavelength => 113.0,
            Self::Elements => 116.0,
            Self::Dtype => 125.0,
            Self::Telescope => 128.0,
            Self::Level => 130.0,
            Self::Variable => 136.0,
            Self::Target => 139.0,
            Self::Shape => 152.0,
            Self::Forecast => 174.0,
            Self::OpticKind => 128.0,
            Self::Spacing => 184.0,
            _ => (self.label().len() as f32 * 7.0 + 32.0).max(70.0),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Artist => "Artist",
            Self::Album => "Album",
            Self::Genre => "Genre",
            Self::Duration => "Duration",
            Self::Modules => "Modules",
            Self::Cables => "Cables",
            Self::Rows => "Rows",
            Self::Width => "Width",
            Self::Height => "Height",
            Self::Pixels => "Megapixels",
            Self::Codec => "Codec",
            Self::Title => "Title",
            Self::Author => "Author",
            Self::Pages => "Pages",
            Self::BrushCount => "Brush count",
            Self::Console => "Console",
            Self::Creator => "Creator",
            Self::Greetings => "Greetings",
            Self::Lore => "Lore entries",
            Self::Nodes => "Nodes",
            Self::Links => "Links",
            Self::Instruments => "Instruments",
            Self::Regions => "Regions",
            Self::TrackStart => "Start time",
            Self::TrackEnd => "End time",
            Self::Latitude => "Lat",
            Self::Longitude => "Lon",
            Self::Positions => "Positions",
            Self::Shapes => "Features",
            Self::Rate => "Sample rate",
            Self::Channels => "Channels",
            Self::Fps => "Frame rate",
            Self::Captured => "Captured",
            Self::Camera => "Camera",
            Self::Focal => "Focal length",
            Self::Market => "Region",
            Self::Maker => "Publisher code",
            Self::Distance => "Distance",
            Self::Body => "Body",
            Self::Layers => "Layers",
            Self::Language => "Language",
            Self::Datasets => "Datasets",
            Self::Shape => "Dimensions",
            Self::Elements => "Elements",
            Self::Dtype => "Data type",
            Self::Forecast => "Forecast time",
            Self::Variable => "Variable",
            Self::Level => "Level",
            Self::Target => "Target",
            Self::Exposure => "Exposure",
            Self::Filter => "Filter",
            Self::Telescope => "Telescope",
            Self::Pitch => "Pixel pitch",
            Self::Wavelength => "Wavelength",
            Self::Exposures => "Exposures",
            Self::OpticKind => "Optical format",
            Self::Slices => "Slices",
            Self::Frames => "Frames",
            Self::Spacing => "Voxel spacing",
            Self::Topics => "Topics",
            Self::Messages => "Messages",
            Self::Bands => "Bands",
            Self::Filename => "Filename",
        }
    }
}
mod values;
use values::Summary;
#[cfg(test)]
use values::Value;

#[derive(Default)]
pub(super) struct Metadata {
    /// Frozen for one layout, including its sorting, headers and hit targets.
    pub(super) families: Vec<Category>,
    family_dirty: bool,
    /// Some image strips (e.g. CorelDRAW) need readers unavailable to the gallery.
    pub(super) has_non_photo_image: bool,
    path: PathBuf,
    context: PreviewContext,
    values: HashMap<Key, ResultSummary>,
    pending: Vec<(Entry, Task<ResultSummary>)>,
    sorts: HashMap<Category, (Field, bool)>,
    choices: Choices,
    present: HashSet<(Category, Field)>,
    total: usize,
    progress: HashMap<Category, (usize, usize)>,
    candidates: Vec<usize>,
    cursor: usize,
    order_dirty: bool,
    last_order: Option<std::time::Instant>,
}
fn eligible(entry: &Entry) -> bool {
    can_read(entry) && read::supported(entry)
}
fn can_read(entry: &Entry) -> bool {
    (entry.regular_file || (entry.directory && entry.package_revision().is_some()))
        && entry.system.is_none()
        && !entry.symlink
        && entry.identity.is_some()
}
fn key(entry: &Entry) -> Key {
    (
        entry.path.clone(),
        entry.revision,
        entry.package_revision().or(entry.minecraft_world),
    )
}
fn jobs() -> &'static little_clip_core::BackgroundJobs {
    static JOBS: OnceLock<little_clip_core::BackgroundJobs> = OnceLock::new();
    JOBS.get_or_init(|| {
        little_clip_core::BackgroundJobs::shared(little_clip_core::jobs::Pool::Io, 2, 4)
    })
}
impl Metadata {
    pub fn retire(&mut self) {
        self.pending.clear();
        self.cursor = 0;
    }
    pub fn configure(&mut self, path: &std::path::Path, context: &PreviewContext) -> bool {
        let changed = self.context.replace(context) || self.path != path;
        if changed {
            self.retire();
            self.values.clear();
            self.present.clear();
            self.cursor = 0;
            for progress in self.progress.values_mut() {
                progress.0 = 0;
            }
            self.order_dirty = false;
            self.family_dirty = false;
            self.last_order = None;
            self.path = path.into();
        }
        changed
    }
    pub fn classify(&mut self, directory: &Directory) {
        self.families.clear();
        self.families.extend(directory.entries.iter().map(|entry| {
            (!self.values.is_empty() && self.path == directory.path)
                .then(|| self.values.get(&key(entry))?.as_ref().ok()?.family)
                .flatten()
                .unwrap_or_else(|| sorting::family(entry))
        }));
        self.family_dirty = false;
    }

    pub fn reconcile(&mut self, directory: &Directory, visible: &[usize]) {
        let mut candidates = Vec::new();
        self.total = 0;
        self.progress.clear();
        self.present.clear();
        self.has_non_photo_image = false;
        for &index in visible {
            self.has_non_photo_image |=
                self.families[index] == Category::Image && !directory.entries[index].is_photo();
            let group = self.progress.entry(self.families[index]).or_default();
            if eligible(&directory.entries[index]) {
                self.total += 1;
                group.1 += 1;
                if candidates.len() < CAPACITY {
                    candidates.push(index);
                }
            }
        }
        let live: HashSet<_> = candidates
            .iter()
            .map(|&index| key(&directory.entries[index]))
            .collect();
        let previous = self.values.len() + self.pending.len();
        self.values.retain(|key, _| live.contains(key));
        self.pending.retain(|(entry, _)| live.contains(&key(entry)));
        if self.candidates != candidates || self.values.len() + self.pending.len() != previous {
            self.cursor = 0;
        }
        for &index in &candidates {
            let entry = &directory.entries[index];
            self.count_ready(self.families[index], &key(entry));
        }
        self.candidates = candidates;
    }
    fn count_ready(&mut self, family: Category, key: &Key) {
        let Some(result) = self.values.get(key) else {
            return;
        };
        self.progress.entry(family).or_default().0 += 1;
        if let Ok(summary) = result {
            self.present
                .extend(summary.fields().map(|field| (family, field)));
        }
    }
    pub fn step(&mut self, ctx: &egui::Context, directory: &Directory) -> bool {
        self.order_dirty |= self.poll();
        while self.pending.len() < 2 && self.cursor < self.candidates.len() {
            let entry = &directory.entries[self.candidates[self.cursor]];
            self.cursor += 1;
            if self.values.contains_key(&key(entry))
                || self
                    .pending
                    .iter()
                    .any(|(pending, _)| key(pending) == key(entry))
            {
                continue;
            }
            let source = entry.clone();
            let context = self.context.clone();
            self.pending.push((
                entry.clone(),
                Task::start(jobs(), Duration::from_secs(15), move |cancel| {
                    context.read(&source.path, cancel, || read::load(&source, cancel))
                }),
            ));
        }
        // Tags can finish in small batches. Paint them immediately, but coalesce
        // sorting so large listings do not rebuild on every completed header.
        let needs_order = self.family_dirty || (!self.sorts.is_empty() && self.order_dirty);
        let reorder = needs_order
            && self
                .last_order
                .is_none_or(|at| at.elapsed() >= Duration::from_millis(200));
        if reorder {
            self.order_dirty = false;
            self.last_order = Some(std::time::Instant::now());
        }
        if !self.pending.is_empty() || needs_order {
            ctx.request_repaint_after(Duration::from_millis(30));
        }
        reorder
    }
    fn poll(&mut self) -> bool {
        let mut changed = false;
        for index in (0..self.pending.len()).rev() {
            if let Some(result) = self.pending[index].1.poll() {
                let (entry, _) = self.pending.swap_remove(index);
                if matches!(result, Err(little_clip_core::JobError::QueueFull)) {
                    self.cursor = 0;
                    continue;
                }
                let summary = result
                    .map_err(|error| format!("{error:?}"))
                    .and_then(|value| value);
                self.family_dirty |= summary.as_ref().is_ok_and(|data| data.family.is_some());
                let old = self.values.insert(key(&entry), summary);
                if old.is_none() {
                    self.count_ready(sorting::family(&entry), &key(&entry));
                }
                changed = true;
            }
        }
        changed
    }
    pub fn status(&self, family: Category) -> String {
        let (finished, total) = self.progress.get(&family).copied().unwrap_or_default();
        format!(
            "Metadata {}/{}{}",
            finished,
            total,
            if self.values.len() >= CAPACITY && self.total > CAPACITY && finished < total {
                " · summary limit reached; remaining files unanalyzed"
            } else {
                ""
            }
        )
    }
    #[cfg(test)]
    pub fn cell(&self, entry: &Entry, field: Field) -> &str {
        self.cell_text(entry, self.values.get(&key(entry)), field)
    }
    fn cell_text<'a>(
        &self,
        entry: &Entry,
        result: Option<&'a ResultSummary>,
        field: Field,
    ) -> &'a str {
        match result {
            Some(Ok(summary)) => match summary.cell(field) {
                "" => "—",
                value => value,
            },
            Some(Err(_)) => "Unavailable",
            None if !can_read(entry) => "—",
            None if self.values.len() >= CAPACITY => "Not analyzed",
            None => "Pending",
        }
    }
    pub fn sort(&self, family: Category) -> Option<(Field, bool)> {
        self.sorts.get(&family).copied()
    }
    pub fn toggle_sort(&mut self, family: Category, field: Field) {
        if field == Field::Filename {
            self.sorts.remove(&family);
            return;
        }
        let descending = self
            .sort(family)
            .is_some_and(|sort| sort.0 == field && !sort.1);
        self.sorts.insert(family, (field, descending));
        self.order_dirty = false;
        self.last_order = Some(std::time::Instant::now());
    }
    pub fn order(&self, directory: &Directory, visible: &mut [usize]) {
        for group in visible.chunk_by_mut(|a, b| self.families[*a] == self.families[*b]) {
            let Some(&(field, descending)) = self.sorts.get(&self.families[group[0]]) else {
                continue;
            };
            let mut keys = group
                .iter()
                .map(|&index| {
                    let value = self
                        .values
                        .get(&key(&directory.entries[index]))
                        .and_then(|summary| summary.as_ref().ok())
                        .and_then(|summary| summary.value(field));
                    (index, value)
                })
                .collect::<Vec<_>>();
            keys.sort_by(|a, b| sorting::available(a.1, b.1, descending));
            for (slot, (index, _)) in group.iter_mut().zip(keys) {
                *slot = index;
            }
        }
    }
}

impl super::FileManager {
    pub(super) fn tick_metadata(&mut self, ctx: &egui::Context) {
        if !(self.single_family.is_some() || self.grouped_by_type())
            || self.search.has_offline_results()
            || self.pending.is_some()
        {
            self.metadata.retire();
            return;
        }
        let Some(directory) = &self.directory else {
            return;
        };
        let context = self.search_preview_context();
        let reset = self.metadata.configure(&directory.path, &context);
        if self.metadata.step(ctx, directory) | reset {
            let anchor = self.list_anchor();
            self.rebuild_visible();
            self.restore_list_anchor(anchor);
        }
    }
}

impl Metadata {
    pub fn paint_header(
        &self,
        ui: &mut egui::Ui,
        columns: super::ui::ListColumns,
        row: egui::Rect,
        family: Category,
        colors: crate::ui_appearance::WorkbenchColors,
    ) -> Option<Field> {
        let mut clicked = None;
        for (index, field) in columns.metadata_fields().iter().copied().enumerate() {
            let Some(cell) = columns.metadata_cell(row, index) else {
                break;
            };
            let active = self.sort(family).filter(|sort| sort.0 == field);
            let response = super::ui::sort_heading(ui, cell, ui.make_persistent_id(("metadata_sort", family, field)), field.label(), active.map(|sort| sort.1), true, colors)
                .on_hover_text(format!("Sort this family by {}; missing values stay last. Right-click for filename order. {}", field.label(), self.status(family)));
            if response.clicked() {
                clicked = Some(field);
            }
            response.context_menu(|ui| {
                if ui.button("Filename order").clicked() {
                    clicked = Some(Field::Filename);
                    ui.close();
                }
            });
        }
        clicked
    }
    pub fn paint_cells(
        &self,
        ui: &egui::Ui,
        columns: super::ui::ListColumns,
        row: egui::Rect,
        entry: &Entry,
        colors: crate::ui_appearance::WorkbenchColors,
    ) {
        if columns.metadata_fields().is_empty() {
            return;
        }
        let result = self.values.get(&key(entry));
        let error = result.and_then(|r| r.as_ref().err()).map(String::as_str);
        for (index, field) in columns.metadata_fields().iter().copied().enumerate() {
            let Some(cell) = columns.metadata_cell(row, index) else {
                break;
            };
            let text = self.cell_text(entry, result, field);
            super::ui::paint_text(
                ui,
                cell,
                5.0,
                cell.width() - 10.0,
                text,
                colors.text_secondary,
            );
            ui.interact(
                cell,
                ui.make_persistent_id(("metadata_cell", &entry.path, field)),
                egui::Sense::hover(),
            )
            .on_hover_text(error.unwrap_or(text));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    fn fixture() -> (tempfile::TempDir, Directory) {
        let folder = tempfile::tempdir().unwrap();
        for name in [
            "alpha.wav",
            "blank.wav",
            "failed.wav",
            "omega.mp3",
            "tie.wav",
            "photo.png",
        ] {
            std::fs::write(folder.path().join(name), "fixture").unwrap();
        }
        let directory =
            super::super::filesystem::read_directory(folder.path(), &AtomicBool::new(false))
                .unwrap();
        (folder, directory)
    }
    fn summaries(directory: &Directory) -> Metadata {
        let mut state = Metadata::default();
        for entry in &directory.entries {
            let artist = match entry.name.as_str() {
                "alpha.wav" | "tie.wav" => "Álpha",
                "omega.mp3" => "Zulu",
                "failed.wav" => {
                    state.values.insert(key(entry), Err("bad header".into()));
                    continue;
                }
                _ => "",
            };
            let mut summary = Summary::default();
            summary.text(Field::Artist, artist);
            state.values.insert(key(entry), Ok(summary));
        }
        state
    }
    #[test]
    fn family_metadata_sorts_stably_and_keeps_missing_failures_and_other_families_last() {
        let (_folder, directory) = fixture();
        let mut state = summaries(&directory);
        state.classify(&directory);
        for &field in Category::Audio.fields() {
            state.toggle_sort(Category::Audio, field);
            for descending in [false, true] {
                if descending {
                    state.toggle_sort(Category::Audio, field);
                }
                let mut visible = (0..directory.entries.len()).collect::<Vec<_>>();
                sorting::Sort {
                    column: sorting::Column::Type,
                    descending: false,
                }
                .apply(&directory, &mut visible, Some(&state.families));
                state.order(&directory, &mut visible);
                let names = visible
                    .iter()
                    .map(|&i| directory.entries[i].name.as_str())
                    .collect::<Vec<_>>();
                assert_eq!(names.last(), Some(&"photo.png"));
                if field == Field::Artist {
                    assert_eq!(&names[3..5], ["blank.wav", "failed.wav"]);
                    assert!(
                        names.iter().position(|name| *name == "alpha.wav")
                            < names.iter().position(|name| *name == "tie.wav")
                    );
                    assert_eq!(names[0], if descending { "alpha.wav" } else { "omega.mp3" });
                }
            }
        }
    }
    #[test]
    fn numeric_duration_and_casefolded_tags_are_typed_and_missing_is_not_zero() {
        let mut summary = Summary::default();
        summary.text(Field::Artist, "Artist");
        summary.number(Field::Duration, 123_456);
        assert!(summary.value(Field::Artist) == Some(&Value::Text("artist".into())));
        assert!(summary.value(Field::Duration) == Some(&Value::Number(123_456)));
        assert!(summary.value(Field::Genre).is_none());
        assert_eq!(summary.cell(Field::Duration), "2:03");
    }
    #[test]
    fn changed_files_and_search_contexts_retire_old_summaries() {
        let (_folder, mut directory) = fixture();
        let mut state = summaries(&directory);
        state.configure(&directory.path, &PreviewContext::default());
        assert!(state.values.is_empty());
        state = summaries(&directory);
        state.classify(&directory);
        let stale = directory.entries[0].clone();
        directory.entries[0].revision = stale.revision.wrapping_add(1);
        state.reconcile(
            &directory,
            &(0..directory.entries.len()).collect::<Vec<_>>(),
        );
        assert!(!state.values.contains_key(&key(&stale)));
        state.configure(&directory.path, &PreviewContext::empty_results());
        assert!(state.values.is_empty());
        let error = read::load(&stale, &AtomicBool::new(false)).err();
        // The original revision remains current on disk, but a replacement
        // observation must be rejected before reading any payload.
        assert!(error.is_none());
        assert!(read::load(&directory.entries[0], &AtomicBool::new(false)).is_err());
    }
    #[test]
    fn metadata_reorder_preserves_the_scroll_anchor_and_selected_file() {
        let (_folder, directory) = fixture();
        let mut manager = super::super::FileManager::new(directory.path.clone());
        manager.pending = None;
        manager.commit(directory.clone(), super::super::Navigation::New);
        manager.sort_by(sorting::Column::Type);
        manager.metadata = summaries(&directory);
        let selected = directory.path.join("omega.mp3");
        manager.select(selected.clone());
        manager.location_mut().unwrap().scroll = manager.list_offsets[1] + 13.0;
        let anchor = manager.list_anchor();
        manager.metadata.toggle_sort(Category::Audio, Field::Artist);
        manager.rebuild_visible();
        manager.restore_list_anchor(anchor.clone());
        assert_eq!(manager.list_anchor(), anchor);
        assert_eq!(
            manager.location().unwrap().selected.as_ref(),
            Some(&selected)
        );
    }
    #[test]
    fn summary_budget_is_explicit_and_retirement_keeps_completed_values_retryable() {
        let (_folder, mut directory) = fixture();
        let original = directory
            .entries
            .iter()
            .find(|entry| entry.name == "alpha.wav")
            .unwrap()
            .clone();
        directory.entries = (0..CAPACITY + 3)
            .map(|index| {
                let mut entry = original.clone();
                entry.path = directory.path.join(format!("{index}.wav"));
                entry.name = format!("{index}.wav");
                entry
            })
            .collect();
        let visible = (0..directory.entries.len()).collect::<Vec<_>>();
        let mut state = Metadata::default();
        for entry in directory.entries.iter().take(CAPACITY) {
            state.values.insert(key(entry), Ok(Summary::default()));
        }
        state.classify(&directory);
        state.reconcile(&directory, &visible);
        assert_eq!(state.candidates.len(), CAPACITY);
        assert_eq!(state.total, CAPACITY + 3);
        assert!(
            state
                .status(Category::Audio)
                .contains("remaining files unanalyzed")
        );
        assert_eq!(
            state.cell(&directory.entries[CAPACITY], Field::Artist),
            "Not analyzed"
        );
        state.cursor = 2;
        state.retire();
        assert_eq!(state.cursor, 0);
        assert_eq!(state.values.len(), CAPACITY);
        state.classify(&directory);
        state.reconcile(&directory, &[CAPACITY]);
        assert!(state.values.is_empty());
        assert_eq!(state.total, 1);
        assert_eq!(state.candidates, [CAPACITY]);
    }

    #[test]
    fn family_fields_sort_exact_pixels_and_pages_and_keep_independent_progress() {
        let (_folder, mut directory) = fixture();
        directory.entries.truncate(3);
        let mut state = Metadata::default();
        for (index, entry) in directory.entries.iter_mut().enumerate() {
            entry.path.set_extension("png");
            entry.name = format!("picture-{index}.png");
            let mut summary = Summary::default();
            summary.dimensions([10, 2, 3][index], 10);
            state.values.insert(key(entry), Ok(summary));
        }
        let mut visible = vec![0, 1, 2];
        state.classify(&directory);
        state.reconcile(&directory, &visible);
        assert!(state.status(Category::Image).starts_with("Metadata 3/3"));
        assert!(state.status(Category::Audio).starts_with("Metadata 0/0"));
        for descending in [false, true] {
            state.toggle_sort(Category::Image, Field::Pixels);
            state.order(&directory, &mut visible);
            assert_eq!(
                visible,
                if descending {
                    vec![0, 2, 1]
                } else {
                    vec![1, 2, 0]
                }
            );
        }
        state.toggle_sort(Category::Document, Field::Pages);
        state.toggle_sort(Category::Image, Field::Filename);
        assert!(state.sort(Category::Image).is_none());
        assert_eq!(state.sort(Category::Document), Some((Field::Pages, false)));
        let mut summary = Summary::default();
        summary.dimensions(u32::MAX, u32::MAX);
        summary.number(Field::Pages, 10);
        summary.number(Field::Duration, 305);
        assert!(summary.value(Field::Pixels) == Some(&Value::Number(u64::from(u32::MAX).pow(2))));
        assert!(summary.value(Field::Pages) == Some(&Value::Number(10)));
        assert_eq!(summary.cell(Field::Duration), "305 ms");
        assert_eq!(
            Category::Document.fields(),
            [Field::Title, Field::Author, Field::Pages]
        );
        assert_eq!(
            Category::VcvRack.fields(),
            [Field::Modules, Field::Cables, Field::Rows]
        );
        assert!(Category::Folder.fields().is_empty());
    }

    #[test]
    fn vcv_rack_fields_display_counts_and_sort_numerically_with_failures_last() {
        let folder = tempfile::tempdir().unwrap();
        let make_patch = |modules: usize, cables: usize, row_count: i32| {
            let mut mods = Vec::new();
            for index in 0..modules {
                let row = if row_count > 0 {
                    index as i32 % row_count
                } else {
                    0
                };
                mods.push(serde_json::json!({
                    "id": index + 1,
                    "plugin": "Fundamental",
                    "model": "VCO",
                    "pos": [index * 10, row],
                }));
            }
            let cbs = (0..cables)
                .map(|index| {
                    serde_json::json!({
                        "id": index + 1,
                        "outputModuleId": 1,
                        "outputId": 0,
                        "inputModuleId": 1,
                        "inputId": 0,
                    })
                })
                .collect::<Vec<_>>();
            serde_json::to_vec(&serde_json::json!({
                "version": "2.6.0",
                "modules": mods,
                "cables": cbs,
            }))
            .unwrap()
        };

        std::fs::write(folder.path().join("sparse.vcv"), make_patch(2, 12, 1)).unwrap();
        std::fs::write(folder.path().join("dense.vcv"), make_patch(10, 3, 2)).unwrap();
        std::fs::write(
            folder.path().join("chain.vcvss"),
            serde_json::to_vec(&serde_json::json!({
                "stripVersion": 1,
                "leftModules": [
                    { "id": 1, "plugin": "Fundamental", "model": "VCO" }
                ],
                "rightModules": [
                    { "id": 2, "plugin": "Fundamental", "model": "VCF" },
                    { "id": 3, "plugin": "Fundamental", "model": "VCA-1" }
                ],
                "cables": [
                    { "outputModuleId": 1, "outputId": 0, "inputModuleId": 2, "inputId": 0 },
                    { "outputModuleId": 2, "outputId": 0, "inputModuleId": 3, "inputId": 0 }
                ],
                "version": "2.6.0"
            }))
            .unwrap(),
        )
        .unwrap();
        std::fs::write(folder.path().join("broken.vcv"), b"not json").unwrap();

        let directory =
            super::super::filesystem::read_directory(folder.path(), &AtomicBool::new(false))
                .unwrap();
        let mut state = Metadata::default();
        for entry in &directory.entries {
            state
                .values
                .insert(key(entry), read::load(entry, &AtomicBool::new(false)));
        }

        let by_name = |name: &str| {
            directory
                .entries
                .iter()
                .find(|entry| entry.name == name)
                .unwrap()
        };
        assert_eq!(state.cell(by_name("sparse.vcv"), Field::Modules), "2");
        assert_eq!(state.cell(by_name("sparse.vcv"), Field::Cables), "12");
        assert_eq!(state.cell(by_name("sparse.vcv"), Field::Rows), "1");
        assert_eq!(state.cell(by_name("dense.vcv"), Field::Modules), "10");
        assert_eq!(state.cell(by_name("dense.vcv"), Field::Cables), "3");
        assert_eq!(state.cell(by_name("dense.vcv"), Field::Rows), "2");
        assert_eq!(state.cell(by_name("chain.vcvss"), Field::Modules), "3");
        assert_eq!(state.cell(by_name("chain.vcvss"), Field::Cables), "2");
        assert_eq!(state.cell(by_name("chain.vcvss"), Field::Rows), "0");
        assert_eq!(
            state.cell(by_name("broken.vcv"), Field::Modules),
            "Unavailable"
        );

        let visible_all = (0..directory.entries.len()).collect::<Vec<_>>();
        state.classify(&directory);
        state.reconcile(&directory, &visible_all);
        assert!(state.status(Category::VcvRack).starts_with("Metadata 4/4"));
        assert!(state.status(Category::Audio).starts_with("Metadata 0/0"));

        let ordered = |state: &mut Metadata, field: Field, descending: bool| {
            state.toggle_sort(Category::VcvRack, Field::Filename);
            state.toggle_sort(Category::VcvRack, field);
            if descending {
                state.toggle_sort(Category::VcvRack, field);
            }
            let mut visible = (0..directory.entries.len()).collect::<Vec<_>>();
            sorting::Sort {
                column: sorting::Column::Type,
                descending: false,
            }
            .apply(&directory, &mut visible, Some(&state.families));
            state.order(&directory, &mut visible);
            visible
                .iter()
                .map(|&index| directory.entries[index].name.clone())
                .collect::<Vec<_>>()
        };

        assert_eq!(
            ordered(&mut state, Field::Modules, false),
            ["sparse.vcv", "chain.vcvss", "dense.vcv", "broken.vcv"]
        );
        assert_eq!(
            ordered(&mut state, Field::Modules, true),
            ["dense.vcv", "chain.vcvss", "sparse.vcv", "broken.vcv"]
        );
        assert_eq!(
            ordered(&mut state, Field::Cables, false),
            ["chain.vcvss", "dense.vcv", "sparse.vcv", "broken.vcv"]
        );
        assert_eq!(
            ordered(&mut state, Field::Cables, true),
            ["sparse.vcv", "dense.vcv", "chain.vcvss", "broken.vcv"]
        );
        assert_eq!(
            ordered(&mut state, Field::Rows, false),
            ["chain.vcvss", "sparse.vcv", "dense.vcv", "broken.vcv"]
        );
        assert_eq!(
            ordered(&mut state, Field::Rows, true),
            ["dense.vcv", "sparse.vcv", "chain.vcvss", "broken.vcv"]
        );
    }

    #[test]
    fn native_tag_summary_reads_genre_and_duration_without_preview_artifacts() {
        use little_clip_core::process::CommandRequest;
        let (_source_directory, source) =
            crate::audio_preview::test_support::generate_fixture_wav("tags", 0.3);
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("tagged.wav");
        let output = CommandRequest::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(source.as_os_str())
            .args([
                "-metadata",
                "artist=Artist",
                "-metadata",
                "album=Album",
                "-metadata",
                "genre=Jazz",
                "-c:a",
                "pcm_s16le",
            ])
            .arg(path.as_os_str())
            .timeout(Duration::from_secs(5))
            .run()
            .unwrap();
        assert!(output.status.success(), "{}", output.stderr_lossy());
        let directory =
            super::super::filesystem::read_directory(folder.path(), &AtomicBool::new(false))
                .unwrap();
        let summary = read::load(&directory.entries[0], &AtomicBool::new(false)).unwrap();
        assert_eq!(summary.cell(Field::Artist), "Artist");
        assert_eq!(summary.cell(Field::Album), "Album");
        assert_eq!(summary.cell(Field::Genre), "Jazz");
        assert!(matches!(
            summary.value(Field::Duration),
            Some(&Value::Number(250..=350))
        ));
        assert!(matches!(
            summary.value(Field::Rate),
            Some(&Value::Number(1..))
        ));
        assert!(matches!(
            summary.value(Field::Channels),
            Some(&Value::Number(1..))
        ));
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);
    }
}
