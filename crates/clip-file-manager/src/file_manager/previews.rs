//! Visible listing previews reuse the Shelf decoder and cancellable cache.
use super::{
    content::Payload,
    filesystem::Entry,
    shelf::preview::{PREVIEW_WORKERS, Previews, Source},
};
use little_clip_core::catalog_metadata::CatalogEntryStatus;
use std::collections::{BTreeMap, BTreeSet};

/// One-based item ordinals with a middle ellipsis when a strip is full.
pub(super) fn strip_slots(count: usize, capacity: usize) -> Vec<Option<usize>> {
    let capacity = capacity.max(3);
    if count <= capacity {
        return (1..=count).map(Some).collect();
    }
    let first = capacity / 2;
    let last = capacity - first - 1;
    (1..=first)
        .map(Some)
        .chain(std::iter::once(None))
        .chain((count - last + 1..=count).map(Some))
        .collect()
}
type EntryRevision = (u64, Option<u64>, Option<u64>);

pub(super) fn with_listing_revision(
    path: &std::path::Path,
    revision: u64,
    icon: crate::icons::Icon,
    load: impl FnOnce() -> super::media::PreviewData,
) -> super::media::PreviewData {
    let check = || super::filesystem::check_revision(path, revision);
    check()
        .and_then(|()| {
            let preview = load();
            check().map(|()| preview)
        })
        .unwrap_or_else(|error| super::media::PreviewData::new(String::new(), error, icon))
}

fn entry_revision(entry: &Entry) -> EntryRevision {
    (
        entry.revision,
        entry.minecraft_world,
        entry.sigmf_pair_revision(),
    )
}

type RasterCacheKey = (u32, u32, Vec<[u8; 3]>);

#[derive(Default)]
pub(super) struct EntryPreviews {
    #[cfg(feature = "docs")]
    pub(super) system_example: Option<super::shelf::preview::Ready>,
    context: super::search::PreviewContext,
    cache: Previews,
    pub(super) multisample: super::multisample::Preview,
    audio_spectrum: bool,
    audio_dadaspec: bool,
    identities: BTreeMap<std::path::PathBuf, (EntryRevision, uuid::Uuid, bool)>,
    gallery_sizes: BTreeMap<std::path::PathBuf, u32>,
    rasters: Previews,
    raster_sizes: BTreeMap<uuid::Uuid, (RasterCacheKey, uuid::Uuid)>,
    image_hover: super::image_strip::Hover,
    vcv_hover: super::vcv_strip::Hover,
    markdown_hover: super::markdown_hover::Hover,
    scenes: super::scene_strip::Previews,
    materials: super::material_strip::Previews,
    brushes: super::brush_strip::Previews,
    pub(super) pdf_pages: super::pdf_strip::Pages,
    pub(super) geography: super::geography::Strips,
    system_refresh: BTreeMap<uuid::Uuid, (u64, std::time::Instant, u32)>,
    pub(super) scope_selection: Option<super::scope_view::strip::Selection>,
    pub(super) text_selection: super::text_strip::selection::Selection,
    text_status: BTreeMap<std::path::PathBuf, (u64, bool)>,
    strip_profiles: BTreeMap<std::path::PathBuf, (u64, super::strip_height::StripProfile)>,
}
impl EntryPreviews {
    #[cfg(feature = "docs")]
    pub(super) fn benchmark_scene(
        &self,
        path: &std::path::Path,
    ) -> Option<(bool, usize, Option<&str>)> {
        self.scenes.benchmark(path)
    }

    #[cfg(feature = "docs")]
    pub(super) fn benchmark_raster_ready(&self, entry: &Entry) -> bool {
        let Some((_, id, _)) = self.identities.get(&entry.path) else {
            return true;
        };
        // Only some rows request a separate, size-dependent raster. Those
        // need an uploaded texture before counting as displayed.
        self.raster_sizes.get(id).is_none_or(|(_, raster)| {
            self.rasters
                .get(*raster)
                .is_some_and(|ready| ready.texture.is_some())
        })
    }

    #[cfg(feature = "docs")]
    pub(super) fn benchmark_busy(&self) -> bool {
        self.has_pending()
            || self.rasters.has_pending()
            || self.pdf_pages.benchmark_busy()
            || self.brushes.benchmark_busy()
            || self.materials.benchmark_busy()
    }

    pub fn set_context(&mut self, context: &super::search::PreviewContext) {
        if self.context.replace(context) {
            self.retire();
            self.text_status.clear();
            self.strip_profiles.clear();
            self.scope_selection = None;
            self.text_selection = Default::default();
            self.multisample.context = context.clone();
            self.pdf_pages.context = context.clone();
            self.image_hover.context = context.clone();
            self.scenes.set_context(context);
            self.materials.context = context.clone();
            self.brushes.context = context.clone();
        }
    }
    pub(super) fn cached_dhash(&self, entry: &Entry) -> Option<u64> {
        let (revision, id, _) = self.identities.get(&entry.path)?;
        if *revision != entry_revision(entry) {
            return None;
        }
        let ready = self.cache.get(*id)?;
        super::image_strip::parse_dhash(&ready.data.photo.as_ref()?.perceptual)
    }
    pub fn audio_dadaspec(&self) -> bool {
        self.audio_dadaspec
    }
    pub fn set_audio_dadaspec(&mut self, enabled: bool) {
        if self.audio_dadaspec != enabled {
            self.retire();
            self.audio_dadaspec = enabled;
        }
    }
    pub fn audio_spectrum(&self) -> bool {
        self.audio_spectrum
    }
    pub fn set_audio_spectrum(&mut self, spectrum: bool) {
        if self.audio_spectrum != spectrum {
            self.retire();
            self.audio_spectrum = spectrum;
        }
    }

    // The list polls once before requesting any rows. Polling here could
    // start a waiting resolution upgrade ahead of the next blank row.
    pub fn music(
        &mut self,
        entry: &Entry,
        pixel_width: u32,
    ) -> Option<&super::shelf::preview::Ready> {
        if !self.audio_dadaspec {
            if !self.audio_spectrum
                && !self.context.active()
                && self.cache.music_busy()
                && !little_clip_core::audio::needs_audio_preparation(&entry.path)
                && entry
                    .catalog_status
                    .and_then(CatalogEntryStatus::special_kind)
                    .is_none()
            {
                let id = self.identity(entry);
                if self.cache.needs(id) {
                    self.cache.request(id, Source::Waveform(entry.path.clone()));
                }
                return self.cache.get(id);
            }
            return self.listing(entry);
        }
        let id = self.identity(entry);
        // Grow in bounded buckets, retaining a ready strip while a larger one
        // loads. Existing request admission and identity checks own the refresh.
        let width = pixel_width.clamp(256, 4096).div_ceil(256) * 256;
        let source = Source::Dadaspec {
            path: entry.path.clone(),
            width,
        }
        .checked(&entry.path, &self.context);
        match self.cache.get(id) {
            None => {
                self.cache.request(id, source);
            }
            Some(ready)
                if ready
                    .data
                    .spectrum
                    .as_ref()
                    .is_some_and(|image| image.width < width) =>
            {
                self.cache.refresh(id, source);
            }
            _ => {}
        }
        self.cache.get(id)
    }

    /// Fill spare slots with details only after every visible waveform has
    /// had a chance to request work. Hidden rows lose their partial results.
    pub fn finish_music(&mut self, visible: &BTreeSet<std::path::PathBuf>) {
        self.retain(visible);
        for (path, (_, id, _)) in &self.identities {
            if !self.cache.is_pending(*id)
                && let Some(row) = self.cache.get(*id)
                && row.data.music.as_ref().is_some_and(|m| m.source.is_none())
                && !row.data.waveform.is_empty()
            {
                let source = Source::Music(path.clone(), false).checked(path, &self.context);
                if !self.cache.refresh_now(*id, source) {
                    break;
                }
            }
        }
    }

    fn identity(&mut self, entry: &Entry) -> uuid::Uuid {
        let revision = entry_revision(entry);
        let candidate = text_candidate(entry);
        let (version, id, text_cand) = self
            .identities
            .entry(entry.path.clone())
            .or_insert_with(|| (revision, uuid::Uuid::new_v4(), candidate));
        *text_cand = candidate;
        if *version != revision {
            self.cache.invalidate(*id);
            if let Some((_, raster)) = self.raster_sizes.remove(id) {
                self.rasters.invalidate(raster);
            }
            *version = revision;
            self.system_refresh.remove(id);
            if entry.is_brush() {
                self.brushes.forget(*id);
            }
            if entry.is_vcv_patch() || entry.is_brush() {
                *id = uuid::Uuid::new_v4();
            }
        }
        // A failed first collection has no Document, but still needs bounded
        // visible retries. Classification owns scheduling, not successful data.
        if entry.system.is_some() {
            self.system_refresh.entry(*id).or_insert_with(|| {
                (
                    super::system::event_revision(),
                    std::time::Instant::now(),
                    0,
                )
            });
        }
        *id
    }
    pub fn poll(&mut self, ctx: &egui::Context) -> bool {
        self.geography.poll(ctx);
        self.rasters.poll(ctx);
        self.pdf_pages.poll(ctx);
        self.image_hover.poll(ctx);
        self.vcv_hover.poll(ctx);
        self.markdown_hover.poll(ctx);
        self.scenes.poll(ctx);
        self.materials.poll(ctx);
        self.brushes.poll(ctx);
        let now = std::time::Instant::now();

        let systems = self
            .identities
            .iter()
            .filter_map(|(path, (_, id, _))| {
                self.system_refresh.contains_key(id).then_some(())?;
                self.cache.get(*id).map(|ready| {
                    let failed = ready
                        .data
                        .system
                        .as_ref()
                        .is_none_or(|document| document.last_error.is_some());
                    (path.clone(), *id, failed)
                })
            })
            .collect::<Vec<_>>();
        let event = if systems.is_empty() {
            0
        } else {
            super::system::event_revision()
        };
        self.refresh_systems(ctx, now, event, systems);
        let (changed, evicted) = self.cache.poll_evicting(ctx);
        if !evicted.is_empty() {
            let evicted_set: BTreeSet<_> = evicted.into_iter().collect();
            self.gallery_sizes.retain(|path, _| {
                self.identities
                    .get(path)
                    .is_some_and(|(_, id, _)| !evicted_set.contains(id))
            });
        }
        let mut layout_changed = false;
        if changed {
            for (path, (revision, id, is_text_cand)) in &self.identities {
                if !*is_text_cand {
                    continue;
                }
                if let Some(ready) = self.cache.get(*id)
                    && !ready.data.transient_error
                {
                    let new_text = ready.data.reference().is_some()
                        || ready.data.document.is_some()
                        || ready.data.binary().is_some()
                        || ready.data.multisample().is_some()
                        || ready.data.solar_trajectory;
                    let prev_text = self
                        .text_status
                        .get(path)
                        .filter(|(rev, _)| *rev == revision.0)
                        .map_or_else(
                            || {
                                super::reference::probe::candidate(path)
                                    || super::text_strip::known_text(path)
                                    || super::binary_strip::known(path)
                                    || little_clip_core::diagram::Format::from_path(path).is_some()
                            },
                            |(_, known)| *known,
                        );
                    self.text_status
                        .insert(path.clone(), (revision.0, new_text));
                    if new_text != prev_text {
                        layout_changed = true;
                    }

                    let new_profile = super::strip_height::StripProfile::from_ready(ready);
                    let prev_profile = self
                        .strip_profiles
                        .get(path)
                        .filter(|(rev, _)| *rev == revision.0)
                        .map_or_else(
                            || super::strip_height::StripProfile::from_text_path_hint(path),
                            |(_, profile)| *profile,
                        );
                    self.strip_profiles
                        .insert(path.clone(), (revision.0, new_profile));
                    if new_profile != prev_profile {
                        layout_changed = true;
                    }
                }
            }
        }
        layout_changed
    }
    pub(super) fn reconcile_entries(&mut self, entries: &[Entry]) {
        let live: BTreeSet<&std::path::Path> =
            entries.iter().map(|entry| entry.path.as_path()).collect();
        self.text_status
            .retain(|path, _| live.contains(path.as_path()));
        self.strip_profiles
            .retain(|path, _| live.contains(path.as_path()));
    }
    fn refresh_systems(
        &mut self,
        ctx: &egui::Context,
        now: std::time::Instant,
        event: u64,
        systems: Vec<(std::path::PathBuf, uuid::Uuid, bool)>,
    ) {
        for (path, id, failed) in systems {
            let previous = self.system_refresh.entry(id).or_insert((event, now, 0));
            if !failed {
                previous.2 = 0;
            }
            let elapsed = now.duration_since(previous.1);
            if elapsed >= std::time::Duration::from_secs(5)
                && (previous.0 != event
                    || elapsed
                        >= std::time::Duration::from_secs((5_u64 << previous.2.min(3)).min(30)))
                && self.cache.refresh_now(id, Source::System(path))
            {
                *previous = (
                    event,
                    now,
                    if failed {
                        previous.2.saturating_add(1)
                    } else {
                        0
                    },
                );
            }
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }
    }
    pub fn retain(&mut self, visible: &BTreeSet<std::path::PathBuf>) {
        if self
            .scope_selection
            .as_ref()
            .is_some_and(|selection| !visible.contains(&selection.path))
        {
            self.scope_selection = None;
        }
        if visible.is_empty() {
            self.text_status.clear();
            self.strip_profiles.clear();
            self.geography.suspend();
        }
        self.multisample.retain(visible);
        self.pdf_pages.retain(visible);
        self.image_hover.retain(visible);
        self.scenes.finish_frame(visible);
        let ids: BTreeSet<_> = self
            .identities
            .iter()
            .filter(|(path, _)| visible.contains(*path))
            .map(|(_, (_, id, _))| *id)
            .collect();
        let recent_brushes = self.brushes.retain(&ids);
        self.identities
            .retain(|_, (_, id, _)| ids.contains(id) || recent_brushes.contains(id));
        self.gallery_sizes.retain(|path, _| visible.contains(path));
        // The final slot stays usable while other workers read PDF headers.
        let headers = self
            .identities
            .iter()
            .filter(|(path, (_, id, _))| {
                self.cache.get(*id).is_none() && little_clip_core::pdf::is_pdf_path(path)
            })
            .take(PREVIEW_WORKERS - 1)
            .count();
        self.cache.first_pages = headers + self.pdf_pages.first_pages();
        self.cache
            .retain_with_ready(&ids, |id| recent_brushes.contains(&id));
        self.vcv_hover.retain(&ids);
        self.materials.retain(&ids);
        self.markdown_hover.retain(&ids);
        self.system_refresh.retain(|id, _| ids.contains(id));
        self.raster_sizes.retain(|id, _| ids.contains(id));
        self.rasters
            .retain(&self.raster_sizes.values().map(|(_, id)| *id).collect());
    }
    pub fn is_binary(&self, entry: &Entry) -> bool {
        entry.regular_file
            && !little_clip_core::document::is_office_document(&entry.path)
            && (super::binary_strip::known(&entry.path)
                && !super::reference::probe::specialized(&entry.path)
                || self
                    .cached(entry)
                    .is_some_and(|ready| ready.data.binary().is_some()))
    }
    pub(super) fn cached(&self, entry: &Entry) -> Option<&super::shelf::preview::Ready> {
        self.identities
            .get(&entry.path)
            .filter(|(revision, _, _)| *revision == entry_revision(entry))
            .and_then(|(_, id, _)| self.cache.get(*id))
    }
    pub fn is_multisample(&self, entry: &Entry) -> bool {
        entry.is_multisample()
            || self
                .cached(entry)
                .is_some_and(|ready| ready.data.multisample().is_some())
    }
    pub fn license(&self, entry: &Entry) -> Option<&clip_file_formats::license::Match> {
        self.cached(entry)?.data.document.as_ref()?.license.as_ref()
    }
    pub fn has_workflow(&self, entry: &Entry) -> bool {
        self.cached(entry)
            .and_then(|ready| ready.data.document.as_ref())
            .is_some_and(|doc| doc.workflow.is_some())
    }
    pub fn solar_trajectory(&self, entry: &Entry) -> Option<&super::shelf::preview::Ready> {
        self.cached(entry)
            .filter(|ready| ready.data.solar_trajectory)
    }
    pub fn is_text(&self, entry: &Entry) -> bool {
        if !text_candidate(entry) {
            return false;
        }
        let known = self
            .text_status
            .get(&entry.path)
            .filter(|(revision, _)| *revision == entry.revision);
        known.map_or_else(
            || {
                super::reference::probe::candidate(&entry.path)
                    || super::text_strip::known_text(&entry.path)
                    || super::binary_strip::known(&entry.path)
                    || little_clip_core::diagram::Format::from_path(&entry.path).is_some()
            },
            |(_, text)| *text,
        )
    }
    pub(super) fn strip_profile(&self, entry: &Entry) -> super::strip_height::StripProfile {
        if entry.is_minecraft()
            || matches!(
                entry.document_format(),
                Some(
                    super::document_format::Format::JsonCanvas
                        | super::document_format::Format::Flowgraph
                )
            )
        {
            return super::strip_height::StripProfile::from_path_hint(entry);
        }
        if text_candidate(entry) {
            return self
                .strip_profiles
                .get(&entry.path)
                .filter(|(revision, _)| *revision == entry.revision)
                .map_or_else(
                    || super::strip_height::StripProfile::from_path_hint(entry),
                    |(_, profile)| *profile,
                );
        }
        super::strip_height::StripProfile::STANDARD
    }
    #[cfg(test)]
    pub(super) fn record_strip_profile_for_test(
        &mut self,
        path: std::path::PathBuf,
        revision: u64,
        profile: super::strip_height::StripProfile,
    ) {
        self.strip_profiles.insert(path, (revision, profile));
    }
    /// Stop hidden preview work without changing this folder's row geometry.
    pub fn retire(&mut self) {
        self.geography.clear();
        self.multisample.clear();
        self.cache.clear();
        self.pdf_pages.clear();
        self.image_hover.clear();
        self.vcv_hover.clear();
        self.markdown_hover.clear();
        self.scenes.clear();
        self.materials.clear();
        self.brushes.clear();
        self.identities.clear();
        self.gallery_sizes.clear();
        self.rasters.clear();
        self.raster_sizes.clear();
        self.system_refresh.clear();
    }
    pub fn listing(&mut self, entry: &Entry) -> Option<&super::shelf::preview::Ready> {
        if entry
            .catalog_status
            .and_then(CatalogEntryStatus::special_kind)
            .is_some()
        {
            return None;
        }
        let id = self.identity(entry);
        if self.cache.needs(id) {
            self.cache.request(
                id,
                (if entry.system.is_some() {
                    Source::System(entry.path.clone())
                } else if entry.is_minecraft() {
                    Source::Minecraft(entry.path.clone(), entry.revision)
                } else if entry.regular_file && entry.is_photo() {
                    Source::Photo {
                        path: entry.path.clone(),
                        revision: entry.revision,
                    }
                } else if let Some(source) = document_source(entry) {
                    source
                } else if entry.is_blend() {
                    Source::Blend(entry.path.clone())
                } else if entry.is_brush() {
                    Source::Brush {
                        path: entry.path.clone(),
                        revision: entry.revision,
                    }
                } else if entry.is_material() {
                    Source::Material(super::material_strip::Request::Library(entry.path.clone()))
                } else if super::midi_strip::is_midi(&entry.path) {
                    Source::Midi(entry.path.clone())
                } else if little_clip_core::audio::is_audio_path(&entry.path) {
                    if self.audio_dadaspec {
                        Source::Dadaspec {
                            path: entry.path.clone(),
                            width: 1024,
                        }
                    } else {
                        Source::Music(entry.path.clone(), self.audio_spectrum)
                    }
                } else if super::binary_strip::known(&entry.path) && entry.regular_file {
                    Source::Binary(entry.path.clone())
                } else if little_clip_core::notebook::is_candidate_path(&entry.path) {
                    Source::Handwritten(entry.path.clone())
                } else if text_candidate(entry) {
                    Source::Text(entry.path.clone())
                } else {
                    Source::Payload(Payload::Files {
                        paths: vec![entry.path.clone()],
                        cut: false,
                    })
                })
                .checked(&entry.path, &self.context),
            );
        } else {
            self.cache.request_spice_artwork(id, entry, &self.context);
        }
        self.cache.get(id)
    }
    pub fn show_scene(
        &mut self,
        ui: &mut egui::Ui,
        row: egui::Rect,
        entry: &Entry,
        columns: Option<super::ui::ListColumns>,
        colors: crate::ui_appearance::WorkbenchColors,
        palette: &little_clip_core::palette::AppPalette,
    ) {
        self.scenes.show(ui, row, entry, columns, colors, palette);
    }
    #[expect(
        clippy::too_many_arguments,
        reason = "Shared row geometry and responses stay with the caller"
    )]
    pub fn show_document(
        &mut self,
        ui: &mut egui::Ui,
        row: egui::Rect,
        entry: &Entry,
        columns: super::ui::ListColumns,
        colors: crate::ui_appearance::WorkbenchColors,
        palette: &little_clip_core::palette::AppPalette,
        response: &mut egui::Response,
    ) -> (Option<super::DocumentPosition>, bool) {
        if let Some(format) = entry
            .document_format()
            .filter(|format| format.is_engineering())
        {
            return self.show_engineering(ui, row, entry, columns, colors, format, response);
        }
        let position = if entry.is_spreadsheet() {
            let ready = self.listing(entry);
            if let Some(trajectory) = ready.filter(|ready| ready.data.solar_trajectory) {
                show_trajectory_strip(ui, row, entry, Some(columns), colors, trajectory);
                return (None, false);
            }
            super::spreadsheet_strip::show(ui, row, entry, columns, colors, palette, ready)
                .map(super::DocumentPosition::SpreadsheetSheet)
        } else if entry.is_subtitles() {
            super::subtitle_strip::show_list(ui, row, entry, columns, self.listing(entry), colors)
                .map(super::DocumentPosition::SubtitleCue)
        } else if self.is_multisample(entry) {
            let ready = self.listing(entry);
            let document = ready.and_then(|r| r.data.multisample()).cloned();
            let rect = super::ui::information_strip(
                ui,
                row,
                entry,
                record_detail(ready, columns),
                Some(columns),
                colors,
            );
            self.multisample
                .show(ui, rect, entry, document.as_deref(), palette)
                .map(|(instrument, region)| {
                    super::DocumentPosition::SampleRegion(instrument, region)
                })
        } else if entry.is_vcv_patch() {
            let id = self.identity(entry);
            self.listing(entry);
            let ready = self.cache.get(id);
            super::vcv_strip::show_list(
                ui,
                row,
                entry,
                columns,
                id,
                ready,
                &mut self.vcv_hover,
                colors,
            );
            None
        } else if entry.document_format() == Some(super::document_format::Format::Embroidery) {
            super::embroidery::show_strip(ui, row, entry, columns, self.listing(entry), colors);
            None
        } else if entry.is_eda() {
            super::eda::show_list(ui, row, entry, Some(columns), self.listing(entry), colors);
            None
        } else if entry.is_toolpath() {
            super::gcode::show_list(ui, row, entry, columns, self.listing(entry), colors)
                .map(super::DocumentPosition::ToolpathLine)
        } else if entry.is_geography() {
            let id = self.identity(entry);
            self.listing(entry);
            super::geography::show_list(
                ui,
                row,
                entry,
                columns,
                self.cache.get(id),
                &mut self.geography,
                colors,
            )
            .map(super::DocumentPosition::GeographicFeature)
        } else if let Some(position) = self.show_record_document(ui, row, entry, columns, colors) {
            position
        } else if entry.is_paged_document()
            || self
                .listing(entry)
                .is_some_and(|ready| ready.data.handwritten_info().is_some())
        {
            let (page, engaged) = self.show_pdf(ui, row, entry, colors, palette, response);
            return (
                Some(super::DocumentPosition::PdfPage(page.unwrap_or(1))),
                engaged,
            );
        } else {
            let (line, engaged) =
                self.show_listing(ui, row, entry, Some(columns), colors, palette, response);
            return (line.map(super::DocumentPosition::TextLine), engaged);
        };
        (position, false)
    }
    #[expect(
        clippy::too_many_arguments,
        reason = "Engineering strips use shared list geometry"
    )]
    fn show_engineering(
        &mut self,
        ui: &mut egui::Ui,
        row: egui::Rect,
        entry: &Entry,
        columns: super::ui::ListColumns,
        colors: crate::ui_appearance::WorkbenchColors,
        format: super::document_format::Format,
        response: &mut egui::Response,
    ) -> (Option<super::DocumentPosition>, bool) {
        let id = self.identity(entry);
        self.listing(entry);
        Self::paint_engineering(
            ui,
            row,
            entry,
            columns,
            colors,
            format,
            self.cache.get(id),
            &mut self.scope_selection,
            response,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Shared engineering strip geometry and interaction state"
    )]
    pub(super) fn paint_engineering(
        ui: &mut egui::Ui,
        row: egui::Rect,
        entry: &Entry,
        columns: super::ui::ListColumns,
        colors: crate::ui_appearance::WorkbenchColors,
        format: super::document_format::Format,
        ready: Option<&super::shelf::preview::Ready>,
        selection: &mut Option<super::scope_view::strip::Selection>,
        response: &mut egui::Response,
    ) -> (Option<super::DocumentPosition>, bool) {
        use super::document_format::Format;
        type Strip = fn(
            &mut egui::Ui,
            egui::Rect,
            &Entry,
            super::ui::ListColumns,
            crate::ui_appearance::WorkbenchColors,
            Option<&super::shelf::preview::Ready>,
            &mut egui::Response,
        ) -> (Option<super::DocumentPosition>, bool);
        let show: Strip = match format {
            Format::AnalysisSession => {
                let detail = ready.map_or("Analysis session", |ready| ready.data.detail.as_str());
                super::ui::information_strip(ui, row, entry, detail, Some(columns), colors);
                return (None, false);
            }
            Format::Oscilloscope | Format::PowerRecording => {
                return super::scope_view::strip::show(
                    ui, row, entry, columns, colors, ready, selection, response,
                );
            }
            Format::Touchstone => super::touchstone_view::strip::show,
            Format::LogicCapture => super::logic_view::strip::show,
            Format::PacketCapture => super::packets_view::strip::show,
            Format::CanCapture => super::can_view::strip::show,
            Format::PulseSignals => super::pulse_view::strip::show,
            Format::TagCapture | Format::OneWire => super::tags_view::strip::show,
            Format::RadioProgramming => super::radio_view::strip::show,
            Format::Flowgraph => super::flowgraph_view::strip::show,
            Format::IqCapture => super::iq_view::strip::show,
            _ => return (None, false),
        };
        show(ui, row, entry, columns, colors, ready, response)
    }

    // These data-only documents expose a row or record which can be opened
    // directly from the strip. The outer Option means this strip handled it.
    fn show_record_document(
        &mut self,
        ui: &mut egui::Ui,
        row: egui::Rect,
        entry: &Entry,
        columns: super::ui::ListColumns,
        colors: crate::ui_appearance::WorkbenchColors,
    ) -> Option<Option<super::DocumentPosition>> {
        entry.document_format()?;
        Self::paint_record(ui, row, entry, columns, colors, self.listing(entry))
    }

    pub(super) fn paint_record(
        ui: &mut egui::Ui,
        row: egui::Rect,
        entry: &Entry,
        columns: super::ui::ListColumns,
        colors: crate::ui_appearance::WorkbenchColors,
        ready: Option<&super::shelf::preview::Ready>,
    ) -> Option<Option<super::DocumentPosition>> {
        use super::{DocumentPosition, document_format::Format};
        let position = match entry.document_format()? {
            Format::Reference => {
                let detail = ready.map_or("Loading preview…", |r| &r.data.detail);
                let strip =
                    super::ui::information_strip(ui, row, entry, detail, Some(columns), colors);
                if let Some(ready) = ready {
                    super::reference::paint(ui, strip, ready, colors);
                }
                None
            }
            format @ (Format::JsonCanvas | Format::ObsidianBase | Format::Cartridge) => {
                let strip = super::ui::information_strip(
                    ui,
                    row,
                    entry,
                    record_detail(ready, columns),
                    Some(columns),
                    colors,
                );
                if format == Format::Cartridge {
                    super::cartridge::show_list(ui, strip, &entry.path, ready, colors);
                    None
                } else if let Some(base) = ready.and_then(|r| r.data.obsidian_base()) {
                    super::bases::show_list(ui, strip, base, colors);
                    None
                } else {
                    ready
                        .and_then(|r| r.data.canvas())
                        .and_then(|canvas| super::canvas::show_list(ui, strip, canvas, colors))
                        .map(DocumentPosition::CanvasNode)
                }
            }
            Format::Database => super::database::show_list(ui, row, entry, columns, ready, colors)
                .map(DocumentPosition::DatabaseTable),
            Format::Calendar => super::calendar::show_list(ui, row, entry, columns, ready, colors)
                .map(DocumentPosition::CalendarEvent),
            Format::Mail => super::mail::show_list(ui, row, entry, columns, ready, colors)
                .map(DocumentPosition::MailAttachment),
            Format::Book => super::ebook::show_list(ui, row, entry, columns, ready, colors)
                .map(DocumentPosition::BookChapter),
            Format::Notebook => super::notebook::show_list(ui, row, entry, columns, ready, colors)
                .map(DocumentPosition::NotebookCell),
            _ => return None,
        };
        Some(position)
    }

    pub fn show_visual(
        &mut self,
        ui: &mut egui::Ui,
        row: egui::Rect,
        entry: &Entry,
        columns: Option<super::ui::ListColumns>,
        colors: crate::ui_appearance::WorkbenchColors,
        palette: &little_clip_core::palette::AppPalette,
    ) {
        #[cfg(feature = "docs")]
        if let Some(example) = &self.system_example {
            super::system::show(ui, row, entry, columns, Some(example), colors, palette);
            return;
        }
        let id = self.identity(entry);
        self.listing(entry);
        if entry.system.is_some() {
            super::system::show(ui, row, entry, columns, self.cache.get(id), colors, palette);
        } else if super::font_strip::known(&entry.path) {
            let document = self.cache.get(id).and_then(|r| r.data.font().cloned());
            let strip =
                super::font_strip::show(ui, row, entry, columns, self.cache.get(id), colors);
            if let Some(document) = document {
                let (width, height) = raster_dimensions(ui, strip);
                let strip = super::font_strip::sample_rect(strip, width, height);
                let color = [
                    colors.text_primary.r(),
                    colors.text_primary.g(),
                    colors.text_primary.b(),
                ];
                let source = Source::FontRaster {
                    document,
                    width,
                    height,
                    color,
                };
                self.paint_raster(ui, strip, id, (width, height, vec![color]), source);
            }
        } else if entry.is_blend() {
            super::blend_preview::show(ui, row, entry, columns, self.cache.get(id), colors);
        } else if entry.is_brush() {
            let ready = self.cache.get(id);
            if ready.is_some_and(|r| r.data.eda().is_some()) {
                super::eda::show_list(ui, row, entry, columns, ready, colors);
            } else {
                self.brushes
                    .show(ui, row, entry, columns, id, ready, colors);
            }
        } else if entry.is_material() {
            self.materials
                .show(ui, row, entry, columns, id, self.cache.get(id), colors);
        } else if self.cache.get(id).is_some_and(|r| r.data.eda().is_some()) {
            super::eda::show_list(ui, row, entry, columns, self.cache.get(id), colors);
        } else {
            super::image_strip::show(
                ui,
                row,
                entry,
                columns,
                id,
                self.cache.get(id),
                &mut self.image_hover,
                colors,
            );
        }
    }
    pub fn show_midi(
        &mut self,
        ui: &egui::Ui,
        rect: egui::Rect,
        entry: &Entry,
        palette: &little_clip_core::palette::AppPalette,
    ) -> Option<std::sync::Arc<super::midi_strip::Document>> {
        let id = self.identity(entry);
        let document = self.listing(entry)?.data.midi_document.clone()?;
        let (width, height) = raster_dimensions(ui, rect);
        let colors: Vec<_> = document
            .groups
            .iter()
            .map(|(track, channel)| {
                let color = crate::midi_view::get_track_color(
                    *track,
                    *channel,
                    document.data.track_count,
                    palette,
                );
                [color.r(), color.g(), color.b()]
            })
            .collect();
        let source = Source::MidiRaster {
            document: document.clone(),
            width,
            height,
            colors: colors.clone(),
        };
        self.paint_raster(ui, rect, id, (width, height, colors), source);
        Some(document)
    }
    fn paint_raster(
        &mut self,
        ui: &egui::Ui,
        rect: egui::Rect,
        id: uuid::Uuid,
        key: RasterCacheKey,
        source: Source,
    ) {
        if self
            .raster_sizes
            .get(&id)
            .is_some_and(|(previous, _)| *previous != key)
            && let Some((_, raster)) = self.raster_sizes.remove(&id)
        {
            self.rasters.invalidate(raster);
        }
        let (_, raster) = self
            .raster_sizes
            .entry(id)
            .or_insert_with(|| (key, uuid::Uuid::new_v4()));
        if self.rasters.needs(*raster) {
            self.rasters.request(*raster, source);
        } else if let Source::TextRaster { document, .. } = &source
            && let Some(previous) = self
                .rasters
                .get(*raster)
                .and_then(|ready| ready.data.document.as_ref())
            && !std::sync::Arc::ptr_eq(previous, document)
        {
            // The color pass changes the document, not its layout. Keep the
            // plain strip in place until its highlighted replacement is ready.
            self.rasters.refresh(*raster, source);
        }
        if let Some(texture) = self
            .rasters
            .get(*raster)
            .and_then(|ready| ready.texture.as_ref())
        {
            ui.painter().image(
                texture.id(),
                rect,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        }
    }
    fn show_pdf(
        &mut self,
        ui: &mut egui::Ui,
        row: egui::Rect,
        entry: &Entry,
        colors: crate::ui_appearance::WorkbenchColors,
        palette: &little_clip_core::palette::AppPalette,
        response: &mut egui::Response,
    ) -> (Option<usize>, bool) {
        let id = self.identity(entry);
        let (pdf_count, notebook) = self
            .listing(entry)
            .map(|ready| {
                (
                    ready.data.pdf_info().map(|info| info.page_count),
                    ready.data.handwritten_info().cloned(),
                )
            })
            .unwrap_or_default();
        let count = pdf_count.or_else(|| notebook.as_ref().map(|info| info.pages.len()));
        let notice = notebook.filter(|info| !info.warnings.is_empty());
        let mut preview_row = row;
        if notice.is_some() {
            preview_row.max.x -= 152.0;
        }
        let selected = self
            .pdf_pages
            .show(ui, preview_row, entry, id, count, colors, response);
        if let Some(info) = notice {
            let rect = egui::Rect::from_min_size(
                row.right_top() + egui::vec2(-148.0, 32.0),
                egui::vec2(146.0, 20.0),
            );
            let accent = ui.visuals().warn_fg_color;
            ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                crate::ui_ext::badge_pill(ui, "Paper unavailable", Some(accent), palette)
            })
            .response
            .on_hover_text(info.warnings.join("\n"));
        }
        selected
    }
    #[expect(
        clippy::too_many_arguments,
        reason = "The strip preserves the row response for non-range actions"
    )]
    fn show_listing(
        &mut self,
        ui: &mut egui::Ui,
        row: egui::Rect,
        entry: &Entry,
        columns: Option<super::ui::ListColumns>,
        colors: crate::ui_appearance::WorkbenchColors,
        palette: &little_clip_core::palette::AppPalette,
        response: &mut egui::Response,
    ) -> (Option<usize>, bool) {
        let id = self.identity(entry);
        self.listing(entry);
        if let Some(ready) = self.solar_trajectory(entry) {
            show_trajectory_strip(ui, row, entry, columns, colors, ready);
            return (None, false);
        }
        if self.is_binary(entry) {
            let document = self
                .cache
                .get(id)
                .and_then(|ready| ready.data.binary().cloned());
            let strip =
                super::binary_strip::show(ui, row, entry, columns, self.cache.get(id), colors);
            if let Some(document) = document {
                let (width, height) = raster_dimensions(ui, strip);
                let source = Source::BinaryRaster {
                    document,
                    width,
                    height,
                };
                self.paint_raster(ui, strip, id, (width, height, Vec::new()), source);
            }
            return (None, false);
        }
        if row.height() <= 28.0 {
            self.show(
                ui,
                egui::Rect::from_min_size(row.min + egui::vec2(6.0, 4.0), egui::vec2(20.0, 20.0)),
                entry,
            );
            return (None, false);
        }
        if let Some(ready) = self.listing(entry).filter(|r| r.data.reference().is_some()) {
            let rect =
                super::ui::information_strip(ui, row, entry, &ready.data.detail, columns, colors);
            super::reference::paint(ui, rect, ready, colors);
            return (None, false);
        }
        if let Some(graph) = self
            .listing(entry)
            .and_then(|r| r.data.document.as_ref()?.workflow.as_ref())
        {
            let rect = super::ui::information_strip(
                ui,
                row,
                entry,
                if graph.limited {
                    "ComfyUI · partial graph"
                } else {
                    "ComfyUI"
                },
                columns,
                colors,
            );
            super::reference::graph(ui, rect, graph, colors);
            return (None, false);
        }
        if let Some(license) = self.license(entry) {
            super::license_strip::show(ui, row, entry, columns, colors, license);
            return (None, false);
        }
        let has_tall_profile =
            self.strip_profile(entry).height != super::strip_height::StripHeight::Standard;
        let ready = self.cache.get(id);
        let is_diagram_row = row.height() > super::VIDEO_ROW_HEIGHT
            && (ready.is_some_and(|r| r.data.rendered_diagram || r.data.transient_error)
                || (ready.is_none() && has_tall_profile));
        if is_diagram_row {
            let strip = egui::Rect::from_min_max(
                row.min + egui::vec2(6.0, 32.0),
                row.max - egui::vec2(6.0, 10.0),
            );
            ui.painter().rect_filled(strip, 3.0, colors.recessed);
            if let Some(ready) = ready {
                if !super::diagram_strip::show(ui, strip, id, ready) {
                    paint_diagram_unavailable(
                        ui,
                        strip,
                        egui::Id::unique(("diagram_strip_unavailable_hover", id)),
                        ready,
                        colors,
                    );
                }
            } else {
                let message = if little_clip_core::diagram::Format::from_path(&entry.path).is_some()
                {
                    "Loading diagram…"
                } else {
                    "Loading preview…"
                };
                ui.painter().text(
                    strip.center(),
                    egui::Align2::CENTER_CENTER,
                    message,
                    egui::FontId::proportional(13.0),
                    ui.visuals().weak_text_color(),
                );
            }
            return (None, false);
        }
        let badge = self
            .listing(entry)
            .and_then(|ready| ready.data.document.as_ref())
            .map(|document| document.badge.clone())
            .unwrap_or_else(|| {
                entry
                    .path
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .unwrap_or("TXT")
                    .to_uppercase()
            });
        let icon = egui::Rect::from_min_size(
            row.min + egui::vec2(6.0, 32.0),
            egui::vec2(64.0, row.height() - 42.0),
        );
        crate::icons::Icon::Text.paint(
            ui.painter(),
            egui::Rect::from_center_size(
                icon.center() - egui::vec2(0.0, 9.0),
                egui::vec2(26.0, 26.0),
            ),
            colors.text_secondary,
        );
        ui.painter().text(
            icon.center() + egui::vec2(0.0, 18.0),
            egui::Align2::CENTER_CENTER,
            badge,
            egui::FontId::monospace(12.0),
            colors.text_secondary,
        );
        let strip = egui::Rect::from_min_max(
            egui::pos2(icon.right() + 8.0, icon.top()),
            egui::pos2(row.right() - 6.0, icon.bottom()),
        );
        ui.painter().rect_filled(strip, 3.0, colors.recessed);
        let (clicked_line, engaged) = self.text_strip(ui, strip, entry, palette, response);
        if super::ui::preview_hovered(ui, row)
            && ui
                .ctx()
                .pointer_hover_pos()
                .is_some_and(|point| !strip.contains(point))
            && self
                .cache
                .get(id)
                .is_some_and(|ready| ready.data.document.is_some())
        {
            egui::Tooltip::always_open(
                ui.ctx().clone(),
                ui.layer_id(),
                egui::Id::unique(("text_strip_hover", &entry.path)),
                egui::PopupAnchor::Pointer,
            )
            .show(|ui| self.text_hover(ui, id, 0.0, usize::MAX, palette));
        }
        (clicked_line, engaged)
    }
    pub(super) fn show_diagram_card(
        &mut self,
        ui: &mut egui::Ui,
        body: egui::Rect,
        entry: &Entry,
        colors: crate::ui_appearance::WorkbenchColors,
    ) -> Option<String> {
        let id = self.identity(entry);
        self.listing(entry);
        ui.painter().rect_filled(body, 3.0, colors.recessed);
        let ready = self.cache.get(id);
        let detail = ready
            .and_then(|ready| ready.data.document.as_ref())
            .map(|document| {
                document.diagram.as_ref().map_or_else(
                    || format!("{} lines", document.lines),
                    |diagram| diagram.format.name().to_owned(),
                )
            });
        let Some(ready) = ready else {
            ui.painter().text(
                body.center(),
                egui::Align2::CENTER_CENTER,
                "Loading diagram…",
                egui::FontId::proportional(13.0),
                ui.visuals().weak_text_color(),
            );
            return None;
        };
        if !super::diagram_strip::show(ui, body, id, ready) {
            paint_diagram_unavailable(
                ui,
                body,
                egui::Id::unique(("diagram_card_hover", id)),
                ready,
                colors,
            );
        }
        detail
    }
    fn text_strip(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        entry: &Entry,
        palette: &little_clip_core::palette::AppPalette,
        response: &mut egui::Response,
    ) -> (Option<usize>, bool) {
        let id = self.identity(entry);
        let Some(document) = self
            .cache
            .get(id)
            .and_then(|ready| ready.data.document.clone())
        else {
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                if self.cache.get(id).is_some() {
                    "Text preview unavailable"
                } else {
                    "Loading text preview…"
                },
                egui::FontId::proportional(14.0),
                ui.visuals().weak_text_color(),
            );
            return (None, false);
        };
        if let Some(ready) = self.cache.get(id)
            && super::diagram_strip::show(ui, rect, id, ready)
        {
            return (None, false);
        }
        let rect = document.metadata.as_ref().map_or(rect, |metadata| {
            metadata.show(
                ui,
                rect,
                egui::Id::unique(("frontmatter_strip", id)),
                palette,
            )
        });
        let (rect, width) = if document.inline() {
            (
                document.paint_inline(ui, rect, palette),
                document.lines as u32,
            )
        } else {
            let (width, height) = raster_dimensions(ui, rect);
            let colors = super::text_strip::palette_colors(palette);
            let source = Source::TextRaster {
                document: document.clone(),
                width,
                height,
                colors,
            };
            self.paint_raster(ui, rect, id, (width, height, colors.to_vec()), source);
            (rect, width)
        };
        if document.diagram.is_some() {
            crate::icons::Icon::Alert.paint(
                ui.painter(),
                egui::Rect::from_min_size(
                    rect.right_top() + egui::vec2(-18.0, 2.0),
                    egui::vec2(16.0, 16.0),
                ),
                ui.visuals().error_fg_color,
            );
        }
        let engaged = document.diagram.is_none()
            && self.text_selection.show(
                ui,
                rect,
                width as usize,
                entry,
                &document,
                response,
                &self.context,
            );
        // Use the same painted band for hover, double-click and drag, even
        // when a single screen pixel covers several source lines.
        let line = ui
            .ctx()
            .pointer_interact_pos()
            .filter(|point| {
                ui.is_enabled()
                    && document.diagram.is_none()
                    && rect.intersect(ui.clip_rect()).contains(*point)
            })
            .map(|point| document.line_at(document.fraction(rect, point), width as usize));
        let hovered = !engaged && !document.inline() && super::ui::preview_hovered(ui, rect);
        if hovered {
            let point = ui.ctx().pointer_hover_pos().unwrap_or(rect.min);
            let fraction = document.fraction(rect, point);
            ui.painter().line_segment(
                [
                    egui::pos2(point.x, rect.top()),
                    egui::pos2(point.x, rect.bottom()),
                ],
                egui::Stroke::new(1.0_f32, ui.visuals().selection.stroke.color),
            );
            egui::Tooltip::always_open(
                ui.ctx().clone(),
                ui.layer_id(),
                egui::Id::unique(("text_strip_hover", id)),
                egui::PopupAnchor::Pointer,
            )
            .show(|ui| {
                self.text_hover(ui, id, fraction, width as usize, palette);
                if document.diagram.is_none() && document.lines > 0 {
                    ui.small("Double-click to open here · Drag to select lines");
                }
            });
        }
        (line, engaged)
    }
    fn text_hover(
        &mut self,
        ui: &mut egui::Ui,
        id: uuid::Uuid,
        fraction: f32,
        width: usize,
        palette: &little_clip_core::palette::AppPalette,
    ) {
        let Some(ready) = self.cache.get(id) else {
            return;
        };
        if super::diagram_strip::hover(ui, ready) {
            return;
        }
        let Some(document) = ready.data.document.clone() else {
            return;
        };
        if let Some(source) = &document.markdown
            && self.markdown_hover.show(
                ui,
                id,
                source,
                document.line_at(fraction, width),
                &self.context,
                palette,
            )
        {
            return;
        }
        document.excerpt_ui(ui, fraction, width, palette);
    }
    pub fn show(&mut self, ui: &mut egui::Ui, rect: egui::Rect, entry: &Entry) {
        self.show_inner(ui, rect, entry, false);
    }
    pub fn is_ready(&mut self, entry: &Entry) -> bool {
        let id = self.identity(entry);
        self.cache.get(id).is_some()
    }
    pub fn has_pending(&self) -> bool {
        self.cache.has_pending()
    }

    pub const MIN_GALLERY_EDGE: u32 = 64;
    pub const MAX_GALLERY_EDGE: u32 = 1024;
    pub const GALLERY_EDGE_STEP: u32 = 64;

    pub fn gallery_size(&self, path: &std::path::Path) -> u32 {
        self.gallery_sizes.get(path).copied().unwrap_or(0)
    }

    pub(super) fn invalidate_gallery_rating(&mut self, path: &std::path::Path) {
        self.gallery_sizes.remove(path);
        if let Some((_, id, _)) = self.identities.get(path) {
            self.cache.invalidate(*id);
        }
    }

    pub fn request_gallery(&mut self, entry: &Entry, edge: u32, orientation: Option<u8>) {
        let id = self.identity(entry);
        let edge = edge
            .clamp(Self::MIN_GALLERY_EDGE, Self::MAX_GALLERY_EDGE)
            .div_ceil(Self::GALLERY_EDGE_STEP)
            * Self::GALLERY_EDGE_STEP;
        let previous = self.gallery_sizes.entry(entry.path.clone()).or_default();
        let downgrade = edge * 2 <= *previous && !self.cache.is_pending(id);
        let refresh = edge > *previous || downgrade;
        if !refresh && !self.cache.needs(id) {
            return;
        }
        let source = Source::Gallery {
            path: entry.path.clone(),
            revision: entry.revision,
            edge,
            orientation,
            animate: false,
        }
        .checked(&entry.path, &self.context);
        let started = if refresh {
            self.cache.refresh(id, source)
        } else {
            self.cache.request(id, source)
        };
        if started {
            *previous = edge;
        }
    }
    pub fn show_gallery(&mut self, ui: &mut egui::Ui, rect: egui::Rect, entry: &Entry) {
        self.show_inner(ui, rect, entry, true);
        let id = self.identity(entry);
        if let Some(ready) = self.cache.get(id) {
            let rating = ready.data.photo_rating;
            if rating > 0 {
                let badge = egui::Rect::from_min_size(
                    rect.left_bottom() + egui::vec2(4.0, -20.0),
                    egui::vec2(rating as f32 * 13.0 + 8.0, 16.0),
                );
                super::photo_ratings::paint_badge(ui, badge, rating);
            }
        }
    }
    fn show_inner(&mut self, ui: &mut egui::Ui, rect: egui::Rect, entry: &Entry, gallery: bool) {
        if entry
            .catalog_status
            .and_then(CatalogEntryStatus::special_kind)
            .is_some()
        {
            super::ui::entry_icon(entry).paint(ui.painter(), rect, ui.visuals().text_color());
            return;
        }
        if entry.system.is_none()
            && entry.document_format() == Some(super::document_format::Format::Cartridge)
        {
            super::cartridge::paint_icon(ui, rect, &entry.path, self.listing(entry));
            return;
        }
        let id = self.identity(entry);
        if gallery {
            self.cache.touch(id);
        }
        if !gallery && self.cache.needs(id) {
            self.cache.request(
                id,
                Source::Payload(Payload::Files {
                    paths: vec![entry.path.clone()],
                    cut: false,
                })
                .checked(&entry.path, &self.context),
            );
        }
        if let Some(ready) = self.cache.get(id) {
            if let Some(texture) = &ready.texture {
                let size = texture.resolution_vec2();
                let full_uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
                let (destination, uv) = if gallery {
                    let scale = (rect.width() / size.x).max(rect.height() / size.y);
                    let extent = rect.size() / (size * scale);
                    (
                        rect,
                        egui::Rect::from_center_size(egui::pos2(0.5, 0.5), extent),
                    )
                } else {
                    (
                        egui::Rect::from_center_size(
                            rect.center(),
                            size * (rect.width() / size.x).min(rect.height() / size.y),
                        ),
                        full_uv,
                    )
                };
                ui.painter()
                    .image(texture.id(), destination, uv, egui::Color32::WHITE);
            } else {
                ready
                    .data
                    .icon
                    .paint(ui.painter(), rect, ui.visuals().text_color());
            }
            if !gallery && !entry.is_video() && !super::ui::popup_open(ui.ctx()) {
                ui.interact(
                    rect,
                    egui::Id::unique(("listing_preview", id)),
                    egui::Sense::hover(),
                )
                .on_hover_ui(|ui| {
                    preview_tooltip(ui, ready);
                });
            }
        } else {
            let icon = if gallery {
                crate::icons::Icon::Image
            } else {
                super::ui::entry_icon(entry)
            };
            icon.paint(ui.painter(), rect, ui.visuals().text_color());
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(50));
        }
    }
}

/// Don't repeat values from the adjacent sort columns. A failed read has
/// no payload, so its error remains visible in either layout.
fn record_detail(
    ready: Option<&super::shelf::preview::Ready>,
    columns: super::ui::ListColumns,
) -> &str {
    use super::metadata::Field;

    let Some(ready) = ready else {
        return "Loading preview…";
    };
    let fields = columns.metadata_fields();
    if fields.contains(&Field::Console) && ready.data.cartridge().is_some() {
        ""
    } else if fields.contains(&Field::Regions) && ready.data.multisample().is_some() {
        "Partial mapping preview"
    } else {
        &ready.data.detail
    }
}

fn preview_tooltip(ui: &mut egui::Ui, ready: &super::shelf::preview::Ready) {
    ui.label(&ready.data.detail);
    if let Some(texture) = &ready.texture {
        ui.image((texture.id(), texture.resolution_vec2()));
    }
    if !ready.data.text.is_empty() {
        ui.label(&ready.data.text);
    }
    if !ready.data.waveform.is_empty() {
        let (wave, _) = ui.allocate_exact_size(egui::vec2(180.0, 40.0), egui::Sense::hover());
        let step = wave.width() / ready.data.waveform.len() as f32;
        for (i, level) in ready.data.waveform.iter().enumerate() {
            let x = wave.left() + i as f32 * step;
            let amp = level * wave.height() / 2.0;
            ui.painter().line_segment(
                [
                    egui::pos2(x, wave.center().y - amp),
                    egui::pos2(x, wave.center().y + amp),
                ],
                egui::Stroke::new(
                    1.0_f32,
                    ready
                        .data
                        .waveform_colors
                        .get(i)
                        .map_or(ui.visuals().text_color(), |rgb| {
                            egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2])
                        }),
                ),
            );
        }
    }
}
fn paint_diagram_unavailable(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    tooltip_id: egui::Id,
    ready: &super::shelf::preview::Ready,
    colors: crate::ui_appearance::WorkbenchColors,
) {
    crate::icons::Icon::Alert.paint(
        ui.painter(),
        egui::Rect::from_center_size(
            rect.center() - egui::vec2(0.0, 12.0),
            egui::vec2(20.0, 20.0),
        ),
        ui.visuals().error_fg_color,
    );
    let label = if ready.data.transient_error {
        "Preview unavailable"
    } else {
        "Diagram preview unavailable"
    };
    ui.painter().text(
        rect.center() + egui::vec2(0.0, 12.0),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional(12.0),
        colors.text_secondary,
    );
    if super::ui::preview_hovered(ui, rect) {
        egui::Tooltip::always_open(
            ui.ctx().clone(),
            ui.layer_id(),
            tooltip_id,
            egui::PopupAnchor::Pointer,
        )
        .show(|ui| {
            if let Some(diagram) = ready
                .data
                .document
                .as_ref()
                .and_then(|doc| doc.diagram.as_ref())
            {
                ui.label(diagram.format.name());
            }
            if !ready.data.detail.is_empty() {
                ui.label(&ready.data.detail);
            }
            if ready.data.transient_error && !ready.data.text.is_empty() {
                ui.small(&ready.data.text);
            }
        });
    }
}

fn show_trajectory_strip(
    ui: &mut egui::Ui,
    row: egui::Rect,
    entry: &Entry,
    columns: Option<super::ui::ListColumns>,
    colors: crate::ui_appearance::WorkbenchColors,
    ready: &super::shelf::preview::Ready,
) {
    let strip = super::ui::information_strip(ui, row, entry, &ready.data.detail, columns, colors);
    let texture = ready.texture.as_ref();
    let ratio = texture.map_or(1.0, |image| {
        let [width, height] = image.resolution();
        width as f32 / height as f32
    });
    let thumbnail = egui::Rect::from_min_size(
        strip.min,
        egui::vec2((strip.height() * ratio).min(strip.width()), strip.height()),
    );
    super::ui::model_thumbnail(ui, thumbnail, texture, colors);
    let caption = egui::pos2(thumbnail.right() + 10.0, strip.center().y);
    ui.painter_at(strip).text(
        caption,
        egui::Align2::LEFT_CENTER,
        &ready.data.text,
        egui::TextStyle::Body.resolve(ui.style()),
        colors.text_secondary,
    );
}

fn raster_dimensions(ui: &egui::Ui, rect: egui::Rect) -> (u32, u32) {
    (
        (rect.width() * ui.ctx().pixels_per_point())
            .ceil()
            .clamp(1.0, 2048.0) as u32,
        (rect.height() * ui.ctx().pixels_per_point())
            .ceil()
            .clamp(1.0, 128.0) as u32,
    )
}

fn document_source(entry: &Entry) -> Option<Source> {
    if entry.regular_file
        && entry.recognized_format.is_none()
        && super::reference::probe::specialized(&entry.path)
    {
        // Use the worker's content probe before raw .bin or .img routing.
        return Some(Source::Text(entry.path.clone()));
    }
    entry
        .document_format()
        .map(|format| Source::for_document(format, entry.path.clone(), entry.revision))
}

fn text_candidate(entry: &Entry) -> bool {
    entry.regular_file
        && !entry.has_content_strip()
        && !entry
            .path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
        && !little_clip_core::document::is_office_document(&entry.path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grouped_mapping_header_keeps_the_preview_warning_and_read_errors() {
        use crate::file_manager::{
            multisample, shelf::preview::Ready, sorting::Category, ui::ListColumns,
        };
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../little-clip-core/tests/fixtures/multisample/harbor.sfz");
        let cancel = false.into();
        let plain = ListColumns::new(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1400., 24.),
        ));
        let grouped = plain.for_family(Some(Category::Multisample));
        let ready = Ready::new(multisample::load(&fixture, &cancel));
        assert!(record_detail(Some(&ready), plain).contains("3 regions"));
        assert_eq!(
            record_detail(Some(&ready), grouped),
            "Partial mapping preview"
        );
        let missing = Ready::new(multisample::load(
            &fixture.with_extension("absent.sfz"),
            &cancel,
        ));
        assert!(!missing.data.detail.is_empty());
        assert_eq!(record_detail(Some(&missing), grouped), missing.data.detail);
    }

    #[test]
    fn catalog_special_metadata_never_admits_content_preview_jobs() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("saved-node.mid"), b"not MIDI data").unwrap();
        let mut entry = single_entry(folder.path());
        entry.regular_file = false;
        entry.catalog_status = Some(
            little_clip_core::catalog_metadata::CatalogEntryStatus::MetadataOnly(
                little_clip_core::catalog_metadata::CatalogSpecialKind::Fifo,
            ),
        );
        let mut previews = EntryPreviews::default();
        assert!(previews.listing(&entry).is_none());
        assert!(!previews.has_pending());
        assert!(previews.identities.is_empty());
    }

    fn wait_for_preview(mut ready: impl FnMut() -> bool) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !ready() {
            assert!(
                std::time::Instant::now() < deadline,
                "preview worker did not complete"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    fn single_entry(folder: &std::path::Path) -> Entry {
        let mut directory = super::super::filesystem::read_directory(
            folder,
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(directory.entries.len(), 1, "fixture must contain one file");
        directory.entries.pop().unwrap()
    }

    fn await_listing<'a>(
        previews: &'a mut EntryPreviews,
        ctx: &egui::Context,
        entry: &Entry,
    ) -> &'a super::super::shelf::preview::Ready {
        previews.listing(entry);
        wait_for_preview(|| {
            previews.poll(ctx);
            previews.listing(entry).is_some()
        });
        previews.listing(entry).unwrap()
    }

    const DOCUMENT_ROW_TOP: f32 = 20.0;

    fn paint_document_row(
        ctx: &egui::Context,
        previews: &mut EntryPreviews,
        entry: &Entry,
        expected: Option<super::super::DocumentPosition>,
    ) -> egui::FullOutput {
        let palette = little_clip_core::palette::AppPalette::default();
        let colors = crate::ui_appearance::WorkbenchColors::from_palette(&palette);
        let row =
            egui::Rect::from_min_size(egui::pos2(20.0, DOCUMENT_ROW_TOP), egui::vec2(520.0, 108.0));
        clip_ui::test_support::run_frame(ctx, egui::RawInput::default(), |ctx| {
            ctx.root_ui(|ui| {
                let mut response = ui.interact(
                    row,
                    ui.scope_id().with("document_row_test"),
                    egui::Sense::click(),
                );
                let result = previews.show_document(
                    ui,
                    row,
                    entry,
                    super::super::ui::ListColumns::new(row),
                    colors,
                    &palette,
                    &mut response,
                );
                assert_eq!(result, (expected, false));
            });
        })
    }

    #[test]
    fn markdown_minimap_opens_the_first_source_line_of_the_hovered_band() {
        let folder = tempfile::tempdir().unwrap();
        let mut lines = vec![""; 872];
        lines[486] = "## Ferry";
        lines[487] = "Take the next boat.";
        std::fs::write(folder.path().join("routes.md"), lines.join("\n") + "\n").unwrap();
        let entry = single_entry(folder.path());
        let ctx = egui::Context::default();
        let mut previews = EntryPreviews::default();
        let ready = await_listing(&mut previews, &ctx, &entry);
        let document = ready.data.document.as_ref().unwrap();
        // The test row's minimap starts at x=98 and is 436 pixels wide.
        // Two lines share each pixel. Direct interpolation would give 488.
        let point = egui::pos2(341.5, DOCUMENT_ROW_TOP + 45.0);
        let line = document.line_at((point.x - 98.0) / 436.0, 436);
        assert_eq!(line, 487);
        let _ = clip_ui::test_support::run_frame(
            &ctx,
            egui::RawInput {
                events: vec![egui::Event::PointerMoved(point)],
                ..Default::default()
            },
            |_| {},
        );
        paint_document_row(
            &ctx,
            &mut previews,
            &entry,
            Some(super::super::DocumentPosition::TextLine(line)),
        );
    }

    #[test]
    fn license_strip_rechecks_changes_and_marks_modified_terms_instead_of_promising_permissions() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("COPYING.md");
        let text = include_str!("../../../little-clip-core/LICENSE-dadaspec");
        std::fs::write(&path, text).unwrap();
        let ctx = egui::Context::default();
        let mut previews = EntryPreviews::default();
        let entry = single_entry(folder.path());
        await_listing(&mut previews, &ctx, &entry);
        assert_eq!(previews.license(&entry).unwrap().template.id, "MIT");
        let frame = paint_document_row(&ctx, &mut previews, &entry, None);
        for heading in ["Template only", "Permissions", "Conditions", "Limitations"] {
            assert!(frame.shapes.iter().any(|shape| {
                matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text().starts_with(heading))
            }));
        }
        let restriction = "Commercial use is strictly prohibited.";
        let amended = text.replace("dadabots", &format!("dadabots · {restriction}"));
        std::fs::write(&path, &amended).unwrap();
        let modified = single_entry(folder.path());
        await_listing(&mut previews, &ctx, &modified);
        let frame = paint_document_row(&ctx, &mut previews, &modified, None);
        let labels = frame
            .shapes
            .iter()
            .filter_map(|shape| {
                if let egui::Shape::Text(text) = &shape.shape {
                    Some(text.galley.text())
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        assert!(
            labels.iter().any(|label| label.contains(restriction))
                || (labels
                    .iter()
                    .any(|label| label.starts_with("Notice differs"))
                    && !labels.iter().any(|label| label.starts_with("Permissions")))
        );
        std::fs::write(&path, format!("{text}\nAdditional terms.")).unwrap();
        let revised = single_entry(folder.path());
        assert!(previews.license(&revised).is_none());
        await_listing(&mut previews, &ctx, &revised);
        assert!(matches!(
            previews.license(&revised).unwrap().quality,
            clip_file_formats::license::Quality::Similar(_)
        ));
        let frame = paint_document_row(&ctx, &mut previews, &revised, None);
        let labels = frame
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text()),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert!(labels.iter().any(|s| s.contains("Closest template")));
        assert!(!labels.iter().any(|s| s.starts_with("Permissions")));
    }

    #[test]
    fn trajectory_csv_row_paints_an_orbit_instead_of_a_sheet() {
        let folder = tempfile::tempdir().unwrap();
        let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../docs/examples/solar-system/Example-orbit.csv");
        std::fs::copy(example, folder.path().join("orbit.csv")).unwrap();
        let entry = single_entry(folder.path());
        assert!(entry.is_spreadsheet());
        let ctx = egui::Context::default();
        let mut previews = EntryPreviews::default();
        assert!(
            await_listing(&mut previews, &ctx, &entry)
                .data
                .solar_trajectory
        );

        let frame = paint_document_row(&ctx, &mut previews, &entry, None);
        assert!(frame.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text().contains("Heliocentric CSV"))
        }));
    }

    #[test]
    fn spreadsheet_row_paints_table_values_and_retires_revised_sources() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("plan.CSV");
        std::fs::write(&path, "Project,Owner\nGarden,Ada\n").unwrap();
        let entry = single_entry(folder.path());
        assert!(entry.has_content_strip());
        let ctx = egui::Context::default();
        let mut previews = EntryPreviews::default();
        let ready = await_listing(&mut previews, &ctx, &entry);
        assert_eq!(ready.data.icon, crate::icons::Icon::Spreadsheet);
        assert!(ready.data.document.is_none());
        assert!(ready.data.spreadsheet().is_some());

        let output = paint_document_row(
            &ctx,
            &mut previews,
            &entry,
            Some(super::super::DocumentPosition::SpreadsheetSheet(0)),
        );
        let painted: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.pos.y >= DOCUMENT_ROW_TOP + 32.0 => {
                    Some(text.galley.text())
                }
                _ => None,
            })
            .collect();
        assert_eq!(painted, ["Project", "Owner", "Garden", "Ada"]);

        std::fs::write(&path, "Changed,Owner\nNew project,Grace\n").unwrap();
        let revised = single_entry(folder.path());
        assert_ne!(entry.revision, revised.revision);
        assert!(previews.cached(&revised).is_none());
        let updated = await_listing(&mut previews, &ctx, &revised);
        assert_eq!(updated.data.spreadsheet().unwrap().cell(0, 0), "Changed");
        previews.retain(&BTreeSet::new());
        assert!(previews.cached(&revised).is_none());
    }

    #[test]
    fn spice_strip_keeps_counts_while_its_circuit_artwork_loads() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("divider.sp");
        std::fs::write(
            &path,
            "Divider\nV1 vin 0 5\nR1 vin out 1k\nC1 out 0 1u\n.end\n",
        )
        .unwrap();
        let entry = single_entry(root.path());
        let ctx = egui::Context::default();
        let mut previews = EntryPreviews::default();
        let ready = await_listing(&mut previews, &ctx, &entry);
        assert!(ready.data.detail.contains("3 nodes"));
        assert!(ready.texture.is_none());
        wait_for_preview(|| {
            previews.poll(&ctx);
            previews
                .listing(&entry)
                .is_some_and(|ready| ready.texture.is_some())
        });
        let ready = previews.cached(&entry).unwrap();
        let image = ready.data.image.as_ref().unwrap();
        assert!(
            image
                .premultiplied_rgba
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[1] > 100 && pixel[1] > pixel[2])
        );
        assert!(ready.data.spice_layout.is_none());
        let texture = ready.texture.as_ref().unwrap().id();
        let row = paint_document_row(&ctx, &mut previews, &entry, None);
        assert!(row.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Mesh(mesh) if mesh.texture_id == texture)
        }));
        previews.retain(&BTreeSet::new());
        assert!(previews.cached(&entry).is_none());
    }

    #[test]
    fn positively_identified_ltspice_drawing_uses_the_eda_strip() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(
            folder.path().join("circuit.asc"),
            "Version 4\nSHEET 1 880 680\nWIRE 0 0 120 0\nWIRE 120 0 120 60\n",
        )
        .unwrap();
        let entry = single_entry(folder.path());
        assert!(entry.is_eda());
        assert!(entry.has_content_strip());
        let ctx = egui::Context::default();
        let mut previews = EntryPreviews::default();
        let texture = await_listing(&mut previews, &ctx, &entry)
            .texture
            .as_ref()
            .unwrap()
            .id();
        let frame = paint_document_row(&ctx, &mut previews, &entry, None);
        assert!(frame.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Mesh(mesh) if mesh.texture_id == texture)
        }));
        assert!(frame.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text().contains("2 wires"))
        }));
    }

    #[test]
    fn embroidery_rows_reuse_the_timeline_texture_until_retired() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("Wildflower.VP3");
        std::fs::copy(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../little-clip-core/tests/fixtures/embroidery/Wildflower.vp3"),
            &path,
        )
        .unwrap();
        let entry = single_entry(root.path());
        assert!(entry.has_content_strip());
        let ctx = egui::Context::default();
        let mut previews = EntryPreviews::default();
        let ready = await_listing(&mut previews, &ctx, &entry);
        let layout = ready.data.embroidery().unwrap();
        let complete = layout.frame(1.0);
        assert_ne!(layout.uv(layout.frame(0.5)), layout.uv(complete));
        assert_eq!(layout.stitches_at(complete), 553);
        let texture = ready.texture.as_ref().unwrap().id();
        assert_eq!(
            previews
                .listing(&entry)
                .unwrap()
                .texture
                .as_ref()
                .unwrap()
                .id(),
            texture
        );
        previews.retain(&BTreeSet::new());
        assert!(previews.cached(&entry).is_none());
    }

    #[test]
    fn deferred_music_details_keep_peaks_and_retire_with_the_visible_row() {
        let (directory, _) =
            crate::audio_preview::test_support::generate_fixture_wav("staged", 0.2);
        let entry = single_entry(directory.path());
        let ctx = egui::Context::default();
        let mut previews = EntryPreviews::default();
        let id = previews.identity(&entry);
        assert!(
            previews
                .cache
                .request(id, Source::Waveform(entry.path.clone()))
        );
        wait_for_preview(|| {
            previews.poll(&ctx);
            !previews.cache.is_pending(id)
        });
        let first = &previews.cached(&entry).unwrap().data;
        assert!(first.music.as_ref().unwrap().source.is_none());
        let peaks = first.waveform.clone();
        assert_eq!(peaks.len(), 512);
        let visible = BTreeSet::from([entry.path.clone()]);
        previews.finish_music(&visible);
        assert!(previews.cache.is_pending(id));
        assert_eq!(previews.cached(&entry).unwrap().data.waveform, peaks);
        wait_for_preview(|| {
            previews.poll(&ctx);
            previews.finish_music(&visible);
            !previews.cache.is_pending(id)
        });
        let ready = &previews.cached(&entry).unwrap().data;
        assert!(ready.music.as_ref().unwrap().source.is_some());
        assert_eq!(ready.waveform, peaks);
        previews.finish_music(&BTreeSet::new());
        assert!(previews.cached(&entry).is_none() && !previews.has_pending());
    }

    #[test]
    fn dadaspec_grows_to_physical_width_while_retaining_the_ready_strip_and_read_guard() {
        let (directory, _) =
            crate::audio_preview::test_support::generate_fixture_wav("resolution", 0.2);
        let entry = single_entry(directory.path());
        let ctx = egui::Context::default();
        let mut previews = EntryPreviews::default();
        previews.set_audio_dadaspec(true);
        wait_for_preview(|| {
            previews.poll(&ctx);
            previews.music(&entry, 512).is_some()
        });
        let ready = previews.music(&entry, 512).unwrap();
        let texture = ready.spectrum_texture.as_ref().unwrap().id();
        assert_eq!(ready.data.spectrum.as_ref().unwrap().width, 512);
        // Growing starts a refresh without discarding the displayed texture.
        let ready = previews.music(&entry, 1400).unwrap();
        assert_eq!(ready.spectrum_texture.as_ref().unwrap().id(), texture);
        wait_for_preview(|| {
            previews.poll(&ctx);
            previews
                .music(&entry, 1400)
                .unwrap()
                .data
                .spectrum
                .as_ref()
                .unwrap()
                .width
                == 1536
        });
        assert_eq!(
            previews
                .music(&entry, 300)
                .unwrap()
                .data
                .spectrum
                .as_ref()
                .unwrap()
                .width,
            1536
        );
        previews.set_context(&super::super::search::PreviewContext::empty_results());
        wait_for_preview(|| {
            previews.poll(&ctx);
            previews.music(&entry, 1024).is_some()
        });
        let denied = previews.music(&entry, 1024).unwrap();
        assert!(denied.data.spectrum.is_none());
        assert!(denied.data.detail.contains("outside the published search"));
    }

    #[test]
    fn scrolling_reuses_completed_brushes_and_retires_unseen_work() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("tip.vbr");
        std::fs::write(&path, "GIMP-VBR\n1.0\nRound\n10\n20\n0.7\n1\n0\n").unwrap();
        let entry = single_entry(folder.path());
        let ctx = egui::Context::default();
        let mut previews = EntryPreviews::default();
        let first_texture = await_listing(&mut previews, &ctx, &entry)
            .texture
            .as_ref()
            .unwrap()
            .id();
        let id = previews.identity(&entry);

        let palette = little_clip_core::palette::AppPalette::default();
        let colors = crate::ui_appearance::WorkbenchColors::from_palette(&palette);
        let _ = clip_ui::test_support::run_frame(&ctx, egui::RawInput::default(), |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let row =
                        egui::Rect::from_min_size(ui.min_rect().min, egui::vec2(400.0, 120.0));
                    previews.show_visual(ui, row, &entry, None, colors, &palette);
                })
            });
        });

        let mut pending = entry.clone();
        pending.path = folder.path().join("unseen.vbr");
        let pending_id = previews.identity(&pending);
        previews.listing(&pending);
        assert!(!previews.cache.needs(pending_id));
        let mut other = entry.clone();
        other.path = folder.path().join("other.txt");
        previews.identity(&other);
        previews.retain(&BTreeSet::from([other.path]));
        assert!(previews.cache.needs(pending_id));

        assert_eq!(previews.identity(&entry), id);
        assert_eq!(
            previews
                .listing(&entry)
                .unwrap()
                .texture
                .as_ref()
                .unwrap()
                .id(),
            first_texture
        );
        previews.retire();
        assert!(previews.cached(&entry).is_none());
    }

    #[test]
    fn changed_brush_gets_a_new_raster_identity_and_rejects_old_listing() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("tip.vbr");
        std::fs::write(&path, "GIMP-VBR\n1.5\nOld\ncircle\n10\n20\n2\n0.7\n1\n0\n").unwrap();
        let previous = single_entry(folder.path());
        let ctx = egui::Context::default();
        let mut previews = EntryPreviews::default();
        let original = previews.identity(&previous);

        std::fs::write(
            &path,
            "GIMP-VBR\n1.5\nUpdated\nsquare\n15\n24\n2\n0.9\n1\n0\n",
        )
        .unwrap();
        let stale = await_listing(&mut previews, &ctx, &previous);
        assert!(stale.data.brush().is_none());
        assert!(stale.data.detail.contains("changed"));

        let updated = single_entry(folder.path());
        assert_ne!(previews.identity(&updated), original);
        let ready = await_listing(&mut previews, &ctx, &updated);
        assert_eq!(ready.data.brush().unwrap().brushes[0].name, "Updated");
    }

    #[test]
    fn gallery_retry_still_rejects_paths_outside_search_results() {
        let folder = tempfile::tempdir().unwrap();
        image::RgbaImage::new(2, 2)
            .save(folder.path().join("photo.png"))
            .unwrap();
        let entry = single_entry(folder.path());
        let ctx = egui::Context::default();
        let mut previews = EntryPreviews::default();
        previews.set_context(&super::super::search::PreviewContext::empty_results());
        let id = previews.identity(&entry);
        for _ in 0..2 {
            previews.request_gallery(&entry, 128, None);
            wait_for_preview(|| {
                previews.poll(&ctx);
                previews.cached(&entry).is_some()
            });
            let ready = previews.cached(&entry).unwrap();
            assert!(ready.texture.is_none());
            assert!(ready.data.detail.contains("outside the published search"));
            assert_eq!(previews.gallery_size(&entry.path), 128);
            previews.cache.invalidate(id);
        }
    }

    #[test]
    fn rating_refresh_retires_only_the_changed_tile() {
        let folder = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut previews = EntryPreviews::default();
        let mut entries = Vec::new();
        for name in ["first", "second"] {
            let directory = folder.path().join(name);
            std::fs::create_dir(&directory).unwrap();
            let path = directory.join("photo.png");
            image::RgbaImage::new(2, 2).save(path).unwrap();
            let entry = single_entry(&directory);
            previews.request_gallery(&entry, 128, None);
            wait_for_preview(|| {
                previews.poll(&ctx);
                previews.cached(&entry).is_some()
            });
            entries.push(entry);
        }

        previews.invalidate_gallery_rating(&entries[0].path);
        assert!(previews.cached(&entries[0]).is_none());
        assert!(previews.cached(&entries[1]).is_some());
        assert_eq!(previews.gallery_size(&entries[0].path), 0);

        previews.request_gallery(&entries[0], 128, None);
        wait_for_preview(|| {
            previews.poll(&ctx);
            previews.cached(&entries[0]).is_some()
        });
    }

    #[test]
    fn result_context_retires_old_previews_and_survives_preview_retirement() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("note.txt"), "ordinary content").unwrap();
        let entry = single_entry(folder.path());
        let ctx = egui::Context::default();
        let mut previews = EntryPreviews::default();
        assert!(
            await_listing(&mut previews, &ctx, &entry)
                .data
                .document
                .is_some()
        );
        let context = super::super::search::PreviewContext::empty_results();
        previews.set_context(&context);
        assert!(previews.listing(&entry).is_none());
        let rejected = await_listing(&mut previews, &ctx, &entry);
        assert!(rejected.data.document.is_none());
        assert!(
            rejected
                .data
                .detail
                .contains("outside the published search")
        );
        // A view/spectrum change must not silently discard source expectations.
        previews.set_audio_spectrum(true);
        assert!(
            await_listing(&mut previews, &ctx, &entry)
                .data
                .document
                .is_none()
        );
        previews.set_context(&super::super::search::PreviewContext::default());
        assert!(
            await_listing(&mut previews, &ctx, &entry)
                .data
                .document
                .is_some()
        );
    }

    #[test]
    fn initial_system_failure_retries_and_recovery_resets_backoff() {
        use std::os::unix::fs::symlink;
        use std::time::{Duration, Instant};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("system");
        symlink("/proc/uptime", &path).unwrap();
        let entry = single_entry(dir.path());
        assert!(entry.system.is_some());
        std::fs::remove_file(&path).unwrap();
        let ctx = egui::Context::default();
        let mut previews = EntryPreviews::default();
        previews.listing(&entry);
        let id = previews.identities[&path].1;
        wait_for_preview(|| {
            previews.poll(&ctx);
            previews.cache.get(id).is_some()
        });
        assert!(previews.cache.get(id).unwrap().data.system.is_none());
        let initial = previews.system_refresh[&id];
        previews.poll(&ctx);
        assert_eq!(
            previews.system_refresh[&id], initial,
            "no immediate retry loop"
        );
        previews.system_refresh.get_mut(&id).unwrap().1 = Instant::now() - Duration::from_secs(6);
        previews.poll(&ctx);
        assert_eq!(
            previews.system_refresh[&id].2, 1,
            "first failure uses existing backoff"
        );
        for (seconds, failures) in [(10, 1), (20, 2), (30, 3), (30, 4)] {
            // Retire the previous worker so queue timing cannot decide whether
            // the next retry was admitted. Advance only the scheduling clock.
            previews.cache.invalidate(id);
            let previous = previews.system_refresh[&id];
            previews.refresh_systems(
                &ctx,
                previous.1 + Duration::from_secs(seconds - 1),
                previous.0,
                vec![(path.clone(), id, true)],
            );
            assert_eq!(
                previews.system_refresh[&id], previous,
                "backoff must hold for {seconds}s"
            );
            previews.refresh_systems(
                &ctx,
                previous.1 + Duration::from_secs(seconds),
                previous.0,
                vec![(path.clone(), id, true)],
            );
            assert_eq!(previews.system_refresh[&id].2, failures + 1);
        }
        previews.cache.invalidate(id);
        let previous = previews.system_refresh[&id];
        let changed_event = previous.0 + 1;
        previews.refresh_systems(
            &ctx,
            previous.1 + Duration::from_secs(4),
            changed_event,
            vec![(path.clone(), id, true)],
        );
        assert_eq!(
            previews.system_refresh[&id], previous,
            "events cannot exceed the five-second measurement rate"
        );
        previews.refresh_systems(
            &ctx,
            previous.1 + Duration::from_secs(5),
            changed_event,
            vec![(path.clone(), id, true)],
        );
        assert_eq!(
            previews.system_refresh[&id].0, changed_event,
            "event invalidation bypasses longer backoff after the rate limit"
        );
        previews.cache.invalidate(id);
        // Inject a successful outcome at the same scheduling boundary used by
        // poll. Unit-test executables do not dispatch the GUI's internal helper.
        let recovered = previews.system_refresh[&id].1 + Duration::from_secs(1);
        previews.refresh_systems(
            &ctx,
            recovered,
            previews.system_refresh[&id].0,
            vec![(path.clone(), id, false)],
        );
        assert_eq!(
            previews.system_refresh[&id].2, 0,
            "recovery restores normal freshness immediately"
        );
        previews.retain(&BTreeSet::new());
        assert!(previews.system_refresh.is_empty());
        assert!(previews.cache.get(id).is_none());
        previews.poll(&ctx);
        assert!(
            previews.system_refresh.is_empty(),
            "hidden rows must not restart work"
        );
    }

    #[test]
    fn vcv_preview_identity_changes_when_a_patch_is_replaced() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("patch.vcv");
        std::fs::write(&path, br#"{"modules":[]}"#).unwrap();
        let mut previews = EntryPreviews::default();
        let original = single_entry(directory.path());
        let original_id = previews.identity(&original);
        assert_eq!(previews.identity(&original), original_id);
        let ctx = egui::Context::default();
        wait_for_preview(|| {
            previews.poll(&ctx);
            previews
                .listing(&original)
                .is_some_and(|ready| ready.data.vcv().is_some())
        });
        assert!(previews.cache.get(original_id).is_some());

        let staged = tempfile::NamedTempFile::new_in(directory.path()).unwrap();
        std::fs::write(staged.path(), br#"{"modules":[],"cables":[]}"#).unwrap();
        staged.persist(&path).unwrap();
        let replacement = single_entry(directory.path());
        assert_ne!(replacement.revision, original.revision);
        assert_ne!(previews.identity(&replacement), original_id);
        assert!(previews.cache.get(original_id).is_none());
    }

    fn paint_text_row(
        previews: &mut EntryPreviews,
        ctx: &egui::Context,
        entry: &Entry,
        width: f32,
    ) {
        let palette =
            crate::ui_appearance::palette(little_clip_core::config::WorkbenchAppearance::Dark);
        let _ = clip_ui::test_support::run_frame(ctx, egui::RawInput::default(), |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let rect =
                        egui::Rect::from_min_size(egui::pos2(20.0, 20.0), egui::vec2(width, 66.0));
                    let mut response = ui.interact(
                        rect,
                        egui::Id::unique("test_text_row"),
                        egui::Sense::click(),
                    );
                    previews.text_strip(ui, rect, entry, &palette, &mut response);
                })
            });
        });
    }

    #[test]
    fn short_text_draws_without_a_minimap_job() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("steps.txt"), "First\nSecond\nThird\n").unwrap();
        let entry = single_entry(dir.path());
        let ctx = egui::Context::default();
        let mut previews = EntryPreviews::default();
        let id = previews.identity(&entry);
        await_listing(&mut previews, &ctx, &entry);
        paint_text_row(&mut previews, &ctx, &entry, 400.);
        assert!(!previews.raster_sizes.contains_key(&id));
    }

    #[test]
    fn text_highlight_refresh_keeps_the_outline_texture_until_colors_arrive() {
        use std::sync::Arc;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("staged.rs"),
            "fn staged_strip_example() -> u8 {\n    let answer = 37;\n    answer\n}\n",
        )
        .unwrap();
        let entry = single_entry(dir.path());
        let ctx = egui::Context::default();
        let mut previews = EntryPreviews::default();
        let id = previews.identity(&entry);
        wait_for_preview(|| {
            previews.poll(&ctx);
            previews.listing(&entry).is_some()
        });
        assert!(previews.cache.is_pending(id));
        paint_text_row(&mut previews, &ctx, &entry, 400.);
        let raster = previews.raster_sizes[&id].1;
        wait_for_preview(|| {
            previews.rasters.poll(&ctx);
            previews.rasters.get(raster).is_some()
        });
        let plain = previews
            .rasters
            .get(raster)
            .unwrap()
            .texture
            .as_ref()
            .unwrap()
            .id();
        wait_for_preview(|| {
            previews.poll(&ctx);
            !previews.cache.is_pending(id)
        });
        let colored = previews
            .cache
            .get(id)
            .unwrap()
            .data
            .document
            .clone()
            .unwrap();
        paint_text_row(&mut previews, &ctx, &entry, 400.);
        assert_eq!(previews.raster_sizes[&id].1, raster);
        assert!(previews.rasters.is_pending(raster));
        assert_eq!(
            previews
                .rasters
                .get(raster)
                .unwrap()
                .texture
                .as_ref()
                .unwrap()
                .id(),
            plain
        );
        wait_for_preview(|| {
            previews.poll(&ctx);
            !previews.rasters.is_pending(raster)
        });
        let completed = previews.rasters.get(raster).unwrap();
        assert!(Arc::ptr_eq(
            completed.data.document.as_ref().unwrap(),
            &colored
        ));
        assert_ne!(completed.texture.as_ref().unwrap().id(), plain);
        paint_text_row(&mut previews, &ctx, &entry, 400.);
        assert!(!previews.rasters.is_pending(raster));
    }

    #[test]
    fn text_resize_reuses_analysis_and_retirement_preserves_row_classification() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.unknown");
        std::fs::write(&path, "A walk in the garden.\n".repeat(150)).unwrap();
        let entry = single_entry(dir.path());
        let ctx = egui::Context::default();
        let mut previews = EntryPreviews::default();
        previews.listing(&entry);
        wait_for_preview(|| {
            previews.poll(&ctx);
            previews.listing(&entry).is_some()
        });
        assert!(previews.is_text(&entry));
        let id = previews.identity(&entry);
        let document = previews
            .cache
            .get(id)
            .unwrap()
            .data
            .document
            .clone()
            .unwrap();
        for width in [512.0, 256.0] {
            paint_text_row(&mut previews, &ctx, &entry, width);
            let raster = previews.raster_sizes[&id].1;
            wait_for_preview(|| {
                previews.poll(&ctx);
                previews.rasters.get(raster).is_some()
            });
            assert_eq!(
                previews
                    .rasters
                    .get(raster)
                    .unwrap()
                    .texture
                    .as_ref()
                    .unwrap()
                    .resolution()[0],
                width as usize
            );
            assert!(std::sync::Arc::ptr_eq(
                &document,
                previews
                    .cache
                    .get(id)
                    .unwrap()
                    .data
                    .document
                    .as_ref()
                    .unwrap()
            ));
        }
        // Retain another visible file: release the heavy summary and raster,
        // but keep this folder's row height stable when scrolling back.
        previews.retain(&[dir.path().join("another.txt")].into_iter().collect());
        assert!(previews.cache.get(id).is_none());
        assert!(previews.raster_sizes.is_empty());
        assert!(previews.is_text(&entry));
        previews.retire();
        assert!(previews.is_text(&entry));
        previews.retain(&Default::default());
        assert!(!previews.is_text(&entry));
    }

    #[test]
    fn arrow_selection_keeps_visible_previews_and_scroll_stable_in_list_and_columns() {
        use super::super::{BrowserView, FileManager, Navigation, filesystem};
        let root = tempfile::tempdir().unwrap();
        for index in 0..20 {
            image::RgbaImage::from_pixel(24, 24, image::Rgba([40, 100, 180, 255]))
                .save(root.path().join(format!("image-{index:02}.png")))
                .unwrap();
        }
        let directory =
            filesystem::read_directory(root.path(), &std::sync::atomic::AtomicBool::new(false))
                .unwrap();
        let palette = little_clip_core::palette::AppPalette::default();
        for view in [BrowserView::List, BrowserView::Columns] {
            let mut manager = FileManager {
                pending: None,
                ..Default::default()
            };
            manager.commit(directory.clone(), Navigation::New);
            manager.set_view(view);
            manager.shelf.open = false;
            manager.select(root.path().join("image-00.png"));
            let ctx = egui::Context::default();
            clip_ui::icons::install_image_loaders(&ctx);
            let render = |manager: &mut FileManager| {
                clip_ui::test_support::run_frame(
                    &ctx,
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1200.0, 720.0),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        ctx.root_ui(|ui| {
                            egui::CentralPanel::default().show(ui, |ui| {
                                manager.tick(little_clip_core::BackgroundJobs::global());
                                manager.ui(ui, &palette)
                            })
                        });
                    },
                )
            };
            let overlap = root.path().join("image-02.png");
            wait_for_preview(|| {
                let _ = render(&mut manager);
                manager
                    .previews
                    .identities
                    .get(&overlap)
                    .is_some_and(|(_, id, _)| {
                        manager
                            .previews
                            .cache
                            .get(*id)
                            .and_then(|ready| ready.texture.as_ref())
                            .is_some()
                    })
            });
            let id = manager.previews.identities[&overlap].1;
            let texture = manager
                .previews
                .cache
                .get(id)
                .unwrap()
                .texture
                .as_ref()
                .unwrap()
                .id();
            for step in 1..=5 {
                manager.move_selection_by(1, false);
                for _ in 0..2 {
                    let output = render(&mut manager);
                    assert!(
                        output.shapes.iter().any(|shape| matches!(
                            &shape.shape, egui::Shape::Mesh(mesh) if mesh.texture_id == texture
                        )),
                        "overlapping preview disappeared from a rendered frame"
                    );
                    let ready = manager
                        .previews
                        .cache
                        .get(id)
                        .expect("overlapping preview was discarded during arrow navigation");
                    assert_eq!(ready.texture.as_ref().unwrap().id(), texture);
                    if step <= 2 {
                        assert_eq!(
                            manager.location().unwrap().scroll,
                            0.0,
                            "already-visible selection must not scroll"
                        );
                    }
                }
            }
            let offset = manager.location().unwrap().scroll;
            assert!(
                offset > 0.0 && offset < manager.list_offsets[5],
                "bottom-edge reveal should move minimally, not align the row to the top: {view:?}, offset={offset}"
            );
            manager.move_selection_by(-1, false);
            let _ = render(&mut manager);
            assert_eq!(manager.location().unwrap().scroll, offset);
            for _ in 0..4 {
                manager.move_selection_by(-1, false);
                let _ = render(&mut manager);
            }
            assert_eq!(manager.location().unwrap().scroll, 0.0);
        }
    }

    #[test]
    fn changed_entry_replaces_its_preview_and_retired_entries_release_cached_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("note.txt");
        let ctx = egui::Context::default();
        let mut previews = EntryPreviews::default();
        let mut previous_id = None;
        for text in ["initial", "updated with more bytes"] {
            std::fs::write(&path, text).unwrap();
            let entry = single_entry(dir.path());
            let _ = clip_ui::test_support::run_frame(&ctx, egui::RawInput::default(), |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        previews.show(
                            ui,
                            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(20.0, 20.0)),
                            &entry,
                        );
                    })
                });
            });
            let id = previews.identities[&path].1;
            if let Some(previous) = previous_id {
                assert_eq!(id, previous);
                assert!(previews.cache.get(id).is_none());
            }
            previous_id = Some(id);
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while previews.cache.get(id).is_none() {
                previews.poll(&ctx);
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            assert_eq!(previews.cache.get(id).unwrap().data.text, text);
            assert_eq!(previews.identities.len(), 1);
        }
        previews.retain(&BTreeSet::new());
        assert!(previews.identities.is_empty());
        assert!(previews.cache.get(previous_id.unwrap()).is_none());
    }

    #[test]
    fn office_document_is_not_binary_and_provides_pdf_info() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("report.rtf");
        std::fs::write(
            &path,
            b"{\\rtf1\\ansi\\deff0 {\\fonttbl {\\f0 Courier;}}\\f0\\fs24 Office Document Preview Test\\par Page 1.}",
        )
        .unwrap();

        let entry = single_entry(dir.path());
        let mut previews = EntryPreviews::default();
        let ctx = egui::Context::default();

        assert!(!previews.is_binary(&entry));
        assert!(!previews.is_text(&entry));

        previews.listing(&entry);
        let id = previews.identity(&entry);

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while previews.cache.get(id).is_none() {
            previews.poll(&ctx);
            assert!(
                std::time::Instant::now() < deadline,
                "office doc preview timed out"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }

        let ready = previews.cache.get(id).unwrap();
        assert!(!previews.is_binary(&entry));
        assert!(
            ready.data.pdf_info().is_some(),
            "expected pdf_info for office doc"
        );
        assert_eq!(ready.data.pdf_info().unwrap().page_count, 1);
        assert_eq!(ready.data.icon, crate::icons::Icon::Pdf);
    }

    #[test]
    fn gallery_lru_budget_evicts_oldest_entries_and_releases_cpu_rgba() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut previews = EntryPreviews::default();
        let mut entries = Vec::new();
        for name in ["a", "b", "c"] {
            let sub = dir.path().join(name);
            std::fs::create_dir(&sub).unwrap();
            let path = sub.join("photo.png");
            image::RgbaImage::new(8, 8).save(&path).unwrap();
            entries.push(single_entry(&sub));
        }

        for entry in &entries[..2] {
            previews.request_gallery(entry, 64, None);
            wait_for_preview(|| {
                previews.poll(&ctx);
                previews.cached(entry).is_some()
            });
            let ready = previews.cached(entry).unwrap();
            assert!(ready.texture.is_some());
            assert!(
                ready.data.image.is_none(),
                "gallery preview must release duplicate CPU RGBA after GPU upload"
            );
        }

        // Touch entry 0 so entry 1 is strictly the least-recently-used.
        let id0 = previews.identity(&entries[0]);
        previews.cache.touch(id0);
        previews.cache.set_budget(2, usize::MAX);

        previews.request_gallery(&entries[2], 64, None);
        wait_for_preview(|| {
            previews.poll(&ctx);
            previews.cached(&entries[2]).is_some()
        });

        assert!(previews.cached(&entries[0]).is_some());
        assert!(previews.cached(&entries[2]).is_some());
        assert!(
            previews.cached(&entries[1]).is_none(),
            "oldest gallery entry must be evicted once LRU budget is exceeded"
        );
        assert_eq!(previews.gallery_size(&entries[1].path), 0);
    }

    #[test]
    fn poll_ignores_transient_errors_and_skips_layout_rebuild_for_non_text_previews() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let mut previews = EntryPreviews::default();

        // 1. A non-text photo completing must return `false` from `poll` so the list doesn't rebuild offsets.
        let photo_dir = dir.path().join("photo");
        std::fs::create_dir(&photo_dir).unwrap();
        let photo_path = photo_dir.join("pic.png");
        image::RgbaImage::new(8, 8).save(&photo_path).unwrap();
        let photo_entry = single_entry(&photo_dir);
        previews.request_gallery(&photo_entry, 64, None);
        let mut saw_ready = false;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            assert!(
                !previews.poll(&ctx),
                "non-text preview completion must not trigger list layout rebuilds"
            );
            if previews.cached(&photo_entry).is_some() {
                saw_ready = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(saw_ready);

        // 2. A transient worker timeout on a diagram must NOT mark it non-text or collapse it to Standard height.
        let diag_dir = dir.path().join("diag");
        std::fs::create_dir(&diag_dir).unwrap();
        std::fs::write(diag_dir.join("arch.mermaid"), "graph TD\nA-->B\n").unwrap();
        let diag_entry = single_entry(&diag_dir);
        let id = previews.identity(&diag_entry);
        previews
            .cache
            .enqueue_result_for_test(id, Err(little_clip_core::JobError::TimedOut));
        assert!(
            !previews.poll(&ctx),
            "transient worker error must not trigger list layout rebuild"
        );
        let ready = previews.cache.get(id).unwrap();
        assert!(ready.data.transient_error);
        assert!(previews.is_text(&diag_entry));
        assert_eq!(
            previews.strip_profile(&diag_entry).height,
            super::super::strip_height::StripHeight::Triple
        );
    }
}
