//! The same passive content is used in a row, on a board and in the reader.
//! Active actions live only in the reader and selected attachment controls.
mod engraving;
mod grading;
pub(super) use clip_file_formats::inspection::probe;
pub(super) fn recording_directory(
    root: &DocumentResources,
    strip: bool,
    token: &AtomicBool,
) -> Option<Result<PreviewData, String>> {
    clip_file_formats::inspection::robotics::directory(root, strip, token)
        .map(|r| r.map(preview_data))
}

pub(super) fn package_directory(
    root: &DocumentResources,
    strip: bool,
    token: &AtomicBool,
) -> Option<Result<PreviewData, String>> {
    recording_directory(root, strip, token).or_else(|| {
        little_clip_core::file_format::dicom_marker(root)?;
        Some(
            clip_file_formats::inspection::medical::directory(root, strip, token).map(preview_data),
        )
    })
}

pub(super) fn package_metadata(dir: &Path) -> Result<std::path::PathBuf, String> {
    let root = DocumentResources::in_directory(dir).map_err(|e| e.to_string())?;
    for &name in little_clip_core::file_format::package_markers(dir) {
        if let Ok(file) = root.open_reference(name) {
            let source = little_clip_core::file_source::FileSource::capture_file(&file)?;
            return Ok(source.path().to_owned());
        }
    }
    Err("Missing document package metadata".into())
}

pub(super) fn identified(
    path: &Path,
    token: &AtomicBool,
    full: bool,
) -> Option<Result<PreviewData, String>> {
    if !probe::candidate(path) {
        return None;
    }
    let mut file = little_clip_core::file_source::open_regular_file(path, true).ok()?;
    let source = little_clip_core::file_source::FileSource::capture_file(&file).ok()?;
    let ext = probe::recognize(&file, path, token)?;
    let result = if full {
        inspect_viewer(&mut file, ext, token, None)
    } else if cacheable(ext) {
        cached_report(&source, ext, token, || {
            clip_file_formats::inspection::read_strip(&mut file, ext, token).map(preview_data)
        })
    } else {
        inspect(&mut file, ext, token, None)
    };
    Some(result.and_then(|data| {
        source.check_file(&file)?;
        Ok(data)
    }))
}

pub(super) mod inspection;
pub(super) use inspection::{Inspector, canvas_image};

// Large inputs retain a much smaller sample (or just a poster) in the
// shelf and on the board. Reopen the full controls on focus in both hosts.
pub(super) fn needs_full_inspection(ext: &str) -> bool {
    matches!(ext, "mcap" | "bag" | "dcm" | "nii" | "nii.gz" | "nrrd")
}

pub(super) fn inspect_viewer(
    file: &mut std::fs::File,
    ext: &str,
    token: &AtomicBool,
    companions: Option<&DocumentResources>,
) -> Result<PreviewData, String> {
    if matches!(ext, "pxd" | "pxm" | "pxd-directory" | "pxm-directory") {
        clip_file_formats::inspection::read_layered_design(file, ext, token, companions)
            .map(preview_data)
    } else if needs_full_inspection(ext) || ext.starts_with("boot-") || ext.starts_with("capture-")
    {
        clip_file_formats::inspection::read_with_resources(file, ext, token, companions)
            .map(preview_data)
    } else {
        inspect(file, ext, token, companions)
    }
}

pub(super) fn inspect(
    file: &mut std::fs::File,
    ext: &str,
    token: &AtomicBool,
    companions: Option<&DocumentResources>,
) -> Result<PreviewData, String> {
    if ext.starts_with("boot-") {
        return clip_file_formats::inspection::boot::preview(file, ext, token).map(preview_data);
    }
    let mut doc = if needs_full_inspection(ext) {
        clip_file_formats::inspection::read_strip(file, ext, token)?
    } else {
        clip_file_formats::inspection::read_with_resources(file, ext, token, companions)?
    };
    // Strips and Canvas use the spans, not the potentially large hotspot index.
    // Keep the primary measurement to distinguish call stacks from time axes.
    if let Some(p) = doc.report.profile.as_deref_mut() {
        p.metrics.truncate(1);
        if let Some(m) = p.metrics.first_mut() {
            m.entries.clear();
        }
    }
    if let Some(root) = companions {
        doc.report.check_media(root, token);
    }
    if token.load(Ordering::Relaxed) {
        return Err("Preview cancelled".into());
    }
    Ok(preview_data(doc))
}
fn preview_data(doc: clip_file_formats::inspection::Inspection) -> PreviewData {
    let mut data = PreviewData::new(String::new(), doc.report.title.clone(), Icon::Text);
    data.image = doc.image;
    data.payload = PreviewPayload::Reference(Arc::new(Content::Inspection(Box::new(doc.report))));
    data
}
use super::{
    canvas::{Offline, Playback},
    media::{PreviewData, PreviewPayload},
    shelf::preview::{Ready, upload_texture},
};
use crate::{icons::Icon, shell::StudioShell, ui_appearance::WorkbenchColors};
use clip_file_formats::reference::{self, Content, Track};
use egui::{Align2, FontId, Rect, Ui};
pub(super) use engraving::supported as is_score;
use little_clip_core::{
    eda::CompanionScope, kernel_interface::DocumentResources, palette::AppPalette,
};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

// Source-only readers (including focused Canvas copies) cannot discover
// surrounding content. Ordinary strips may load only known local package data.
fn inspection_resources(
    resolved: &Path,
    path: &Path,
    ext: &str,
    focus: Option<CompanionScope>,
) -> Option<DocumentResources> {
    if matches!(focus, Some(CompanionScope::SourceOnly)) {
        return None;
    }
    let dir = match ext {
        "xmp" | "cos" | "aae" => {
            clip_file_formats::inspection::sidecar::resource_directory(resolved, ext)?
        }
        "dcm" | "nii" | "nii.gz" | "nrrd" if focus.is_some() => path.parent()?,
        "pxm-directory" => path.parent()?.parent()?,
        "vmt" | "zarr-directory" | "pxd-directory" => path.parent()?,
        "rpp" | "als" | "dawproject" | "tscn" | "tres" | "bwproject" | "idml" | "vpk"
            if focus.is_some() =>
        {
            path.parent()?
        }
        _ => return None,
    };
    DocumentResources::in_directory(dir).ok()
}

fn read_inspection(
    path: &Path,
    ext: &str,
    token: &AtomicBool,
    focus: Option<CompanionScope>,
) -> Result<PreviewData, String> {
    let mut file =
        little_clip_core::file_source::open_regular_file(path, true).map_err(|e| e.to_string())?;
    let source = little_clip_core::file_source::FileSource::capture_file(&file)?;
    let companions = inspection_resources(source.path(), path, ext, focus);
    let data = if focus.is_some() {
        inspect_viewer(&mut file, ext, token, companions.as_ref())?
    } else {
        inspect(&mut file, ext, token, companions.as_ref())?
    };
    source.check()?;
    Ok(data)
}
fn read(
    path: &Path,
    token: &AtomicBool,
    focus: Option<CompanionScope>,
) -> Result<(PreviewData, Option<engraving::Engraving>), String> {
    if little_clip_core::file_format::is_dicom(path) {
        return read_inspection(path, "dcm", token, focus).map(|data| (data, None));
    }
    if let Some(ext) = little_clip_core::file_format::inspection_extension(path) {
        return read_inspection(path, &ext, token, focus).map(|data| (data, None));
    }
    if let Some(result) = identified(path, token, focus.is_some()) {
        return result.map(|d| (d, None));
    }
    let (bytes, source) =
        little_clip_core::file_source::read_file_snapshot_with_source(path, 32 * 1024 * 1024)
            .map_err(|e| e.to_string())?;
    let (data, engraving) = read_snapshot(path, bytes, &source, token, focus.is_some())?;
    if token.load(Ordering::Relaxed) {
        return Err("Preview cancelled".into());
    }
    source.check()?;
    Ok((data, engraving))
}

fn read_snapshot(
    path: &Path,
    bytes: Vec<u8>,
    source: &crate::file_source::FileSource,
    token: &AtomicBool,
    full: bool,
) -> Result<(PreviewData, Option<engraving::Engraving>), String> {
    let sprite_file = path.extension().is_some_and(|e| {
        e.eq_ignore_ascii_case("aseprite")
            || e.eq_ignore_ascii_case("ase") && !bytes.starts_with(b"ASEF")
    });
    if sprite_file {
        let render = || {
            let internal = little_clip_core::process::CommandRequest::new("/proc/self/exe")
                .arg("--internal-sprite");
            reference::sprite::render(bytes, Some(internal), token).map(document_data)
        };
        let data = if full {
            render()?
        } else {
            cached_report(source, "aseprite", token, render)?
        };
        return Ok((data, None));
    }
    if full && is_score(path) && bytes.len() <= 4 << 20 {
        let preview = reference::parse(path, &bytes).unwrap_or_else(|error| reference::Preview {
            title: "Score".to_owned(),
            content: Content::Lines(vec![(
                "".to_owned(),
                format!("Excerpt unavailable · {error}"),
            )]),
            image: None,
        });
        return Ok((
            document_data(preview),
            Some(engraving::Engraving::new(path, bytes)),
        ));
    }
    Ok((document_data(reference::parse(path, &bytes)?), None))
}

fn document_data(doc: reference::Preview) -> PreviewData {
    let mut data = PreviewData::new(String::new(), doc.title, Icon::Text);
    data.payload = PreviewPayload::Reference(Arc::new(doc.content));
    data.image = doc.image;
    data
}
pub(super) fn load(path: &Path, token: &AtomicBool) -> PreviewData {
    if let Some(kind) = super::optical_view::media(path) {
        return super::optical_view::strip(path, kind, token)
            .map(document_data)
            .unwrap_or_else(|e| PreviewData::new(String::new(), e, Icon::Text));
    }
    if path.is_dir()
        && let Ok(root) = DocumentResources::in_directory(path)
        && let Some(data) = package_directory(&root, true, token)
    {
        return data.unwrap_or_else(|error| PreviewData::new(String::new(), error, Icon::Text));
    }
    let marker;
    let path = if !little_clip_core::file_format::package_markers(path).is_empty() && path.is_dir()
    {
        match package_metadata(path) {
            Ok(file) => {
                marker = file;
                &marker
            }
            Err(e) => return PreviewData::new(String::new(), e, Icon::Text),
        }
    } else {
        path
    };
    read(path, token, None)
        .map(|(data, _)| data)
        .unwrap_or_else(|e| PreviewData::new(String::new(), e, Icon::Text))
}
pub(super) fn discard_sheet_images(data: &mut PreviewData) {
    if let PreviewPayload::Reference(content) = &mut data.payload
        && let Some(Content::Inspection(report)) = Arc::get_mut(content)
        && let clip_file_formats::inspection::Visual::Artwork(art) = &mut report.visual
    {
        art.previews.clear();
    }
}

struct Strip {
    content: Arc<Content>,
    image: Option<little_clip_core::ImageThumbnail>,
    detail: String,
}

fn cacheable(ext: &str) -> bool {
    const FORMATS: &[&str] = &[
        "afdesign",
        "afphoto",
        "afpub",
        "ai",
        "appimage",
        "arrow",
        "asm",
        "bpg",
        "cab",
        "cdr",
        "cgm",
        "clip",
        "ddb",
        "deb",
        "djv",
        "djvu",
        "dmg",
        "dpx",
        "drw",
        "duckdb",
        "emf",
        "eps",
        "feather",
        "gguf",
        "grb",
        "grb2",
        "grib",
        "grib2",
        "h4",
        "h5",
        "hdf",
        "hdf4",
        "hdf5",
        "heics",
        "heifs",
        "img",
        "iso",
        "jxr",
        "key",
        "lottie",
        "mat",
        "nc",
        "nc4",
        "nii",
        "nii.gz",
        "npy",
        "npz",
        "nrrd",
        "onnx",
        "oxps",
        "pages",
        "parquet",
        "prt",
        "pxd",
        "pxm",
        "rpm",
        "safetensors",
        "sb3",
        "sqfs",
        "squashfs",
        "wdp",
        "wmf",
        "wpd",
        "xps",
        "zarr",
    ];
    FORMATS.contains(&ext)
}

/// Cache only self-contained sources. Directory packages, external resources,
/// and full viewers retain their own resource lifetimes.
pub(super) fn cached_strip(path: &Path, token: &AtomicBool) -> Option<PreviewData> {
    let optical = super::optical_view::media(path);
    let key = match optical {
        Some(kind) => std::borrow::Cow::Borrowed(kind.details().1),
        None => little_clip_core::file_format::inspection_extension(path)
            .filter(|ext| cacheable(ext))?,
    };
    let (mut file, source) = crate::file_source::ReadCheck::default()
        .open(path, None, token)
        .ok()?;
    let result = cached_report(&source, &key, token, || {
        let data = match optical {
            Some(kind) => document_data(super::optical_view::read_strip(&mut file, kind, token)?),
            None => preview_data(clip_file_formats::inspection::read_strip(
                &mut file, &key, token,
            )?),
        };
        source.check_file(&file)?;
        Ok(data)
    });
    Some(result.unwrap_or_else(|error| PreviewData::new(String::new(), error, Icon::Text)))
}

fn cached_report(
    source: &crate::file_source::FileSource,
    kind: &str,
    token: &AtomicBool,
    read: impl FnOnce() -> Result<PreviewData, String>,
) -> Result<PreviewData, String> {
    static CACHE: little_clip_core::preview_cache::Cache<String, Strip> =
        little_clip_core::preview_cache::Cache::new(48 << 20);
    let strip = CACHE.load(source, kind.to_owned(), token, || {
        let mut data = read()?;
        discard_sheet_images(&mut data);
        // A cached report never pages or requests another slice. Keeping its
        // reader alive would pin the original file after leaving the folder.
        let PreviewPayload::Reference(content) = &mut data.payload else {
            return Err("Inspection did not return a summary".into());
        };
        if let Content::Inspection(report) =
            Arc::get_mut(content).ok_or("Expected an unpublished inspection")?
        {
            report.navigation = None;
            if let clip_file_formats::inspection::Visual::Arrays(arrays) = &mut report.visual {
                arrays.reader = None;
            }
        }
        let content = Arc::clone(content);
        let bytes = data.buffer_bytes();
        Ok((
            Strip {
                content,
                detail: data.detail,
                image: data.image,
            },
            bytes,
        ))
    })?;
    let mut data = PreviewData::new(String::new(), strip.detail.clone(), Icon::Text);
    data.image = strip.image.clone();
    data.payload = PreviewPayload::Reference(strip.content.clone());
    Ok(data)
}

#[cfg(test)]
mod cache_tests {
    use super::*;

    fn inspect_pair(
        name: &str,
        mut check: impl FnMut(&clip_file_formats::inspection::Report, bool),
    ) {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../clip-file-formats/tests/fixtures")
            .join(name);
        let ext = little_clip_core::file_format::inspection_extension(&path).unwrap();
        let token = AtomicBool::new(false);
        let strip = cached_strip(&path, &token).unwrap();
        let full = read_inspection(&path, &ext, &token, Some(CompanionScope::Local)).unwrap();
        for (data, interactive) in [(&strip, false), (&full, true)] {
            let Content::Inspection(report) = data.reference().unwrap().as_ref() else {
                panic!("missing report for {name}");
            };
            check(report, interactive);
        }
    }

    #[test]
    fn cached_arrays_release_the_reader_but_keep_the_first_plane() {
        use clip_file_formats::inspection::Visual;
        for name in ["tide.zarr", "surface.npy", "surface.npz"] {
            inspect_pair(name, |report, interactive| {
                let Visual::Arrays(arrays) = &report.visual else {
                    panic!("missing arrays")
                };
                assert!(arrays.first.is_some());
                assert_eq!(arrays.reader.is_some(), interactive);
                if let Some(reader) = &arrays.reader {
                    let second = reader.request(0, &[1], &false.into()).unwrap();
                    assert_ne!(arrays.first.as_ref().unwrap().values, second.values);
                }
            });
        }
    }

    #[test]
    fn cached_volume_posters_hold_no_voxels_or_label_layers() {
        for name in ["phantom.nii.gz", "phantom.nrrd"] {
            inspect_pair(name, |report, interactive| {
                let clip_file_formats::inspection::Visual::Volume(study) = &report.visual else {
                    panic!("missing study")
                };
                assert_eq!(study.is_some(), interactive);
            });
        }
        assert!(!cacheable("dcm"));
    }

    #[test]
    #[ignore = "requires bubblewrap and the optional table readers"]
    fn cached_table_releases_page_navigation_only_in_the_strip() {
        inspect_pair("wide.parquet", |report, interactive| {
            assert!(!report.rows.is_empty());
            assert_eq!(report.navigation.is_some(), interactive);
        });
    }

    #[test]
    fn signature_routed_strips_recheck_the_file_and_keep_viewers_separate() {
        let original = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../clip-file-formats/tests/fixtures/harbor.pxd");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("art.pxd");
        std::fs::copy(original, &path).unwrap();
        let token = AtomicBool::new(false);
        let read = |full| identified(&path, &token, full).unwrap().unwrap();
        let strip = read(false);
        let content = strip.reference().unwrap();
        assert!(Arc::ptr_eq(content, read(false).reference().unwrap()));
        let full = read(true);
        let layered = full.reference().unwrap();
        assert!(!Arc::ptr_eq(content, layered));
        assert!(matches!(layered.as_ref(),Content::Inspection(report) if report.layers.is_some()));
        assert!(matches!(content.as_ref(),Content::Inspection(report) if report.layers.is_none()));
        std::fs::write(&path, b"cdef extern int x").unwrap();
        assert!(identified(&path, &token, false).is_none());
    }

    #[test]
    fn only_self_contained_reports_can_reuse_their_source_revision() {
        let root =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../clip-file-formats/tests/fixtures");
        for name in ["harbor.sb3", "harbor.iso"] {
            let load = || cached_strip(&root.join(name), &false.into()).unwrap();
            assert!(Arc::ptr_eq(
                load().reference().unwrap(),
                load().reference().unwrap()
            ));
        }
        for ext in ["gguf", "safetensors", "onnx"] {
            assert!(cacheable(ext));
        }
        for name in [
            "zarr-directory",
            "pxd-directory",
            "pxm-directory",
            "vmt",
            "vpk",
        ] {
            assert!(!cacheable(name));
        }
    }
}

fn animation_caption(ui: &Ui, details: Rect, summary: impl ToString, c: WorkbenchColors) {
    if details.is_positive() {
        ui.painter_at(details).text(
            details.left_center(),
            Align2::LEFT_CENTER,
            summary,
            FontId::proportional(13.),
            c.text_primary,
        );
    }
}

pub(super) fn paint(ui: &Ui, mut rect: Rect, ready: &Ready, c: WorkbenchColors) {
    let Some(content) = ready.data.reference() else {
        return;
    };
    let p = ui.painter_at(rect);
    if let Content::Sprite(anim) = content.as_ref() {
        let (thumb, details) = super::ui::split_image_strip(rect);
        artwork(ui, thumb, ready, content, None);
        let cols = anim.columns;
        let rows = anim.durations.len().div_ceil(cols);
        let seconds = anim.durations.iter().map(|&ms| u64::from(ms)).sum::<u64>() as f32 / 1000.;
        animation_caption(
            ui,
            details,
            format!(
                "{} × {} preview · {} frames · {seconds:.2} s",
                anim.width as usize / cols,
                anim.height as usize / rows,
                anim.durations.len()
            ),
            c,
        );
        return;
    }
    if let Content::Chart = content.as_ref() {
        if let Some(tex) = &ready.texture {
            grading::strip(ui, rect, tex, c);
        }
        return;
    }
    if matches!(content.as_ref(), Content::Swatches(_)) {
        artwork(ui, rect, ready, content, None);
        return;
    }
    if let Some(tex) = &ready.texture
        && !matches!(content.as_ref(),Content::Inspection(report) if matches!(&report.visual,clip_file_formats::inspection::Visual::Frames(frames) if frames.fps>0.))
    {
        let size = tex.resolution_vec2();
        let scaled = size * (rect.height() / size.y).min(rect.width() * 0.35 / size.x);
        p.image(
            tex.id(),
            Rect::from_min_size(rect.min, scaled),
            Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
            egui::Color32::WHITE,
        );
        rect.min.x += scaled.x + 10.;
    }
    match content.as_ref() {
        Content::Inspection(report) => inspection::strip(ui, rect, report, c),
        Content::Score(notes) => staff(ui, rect, notes, c.text_primary),
        other => text_strip(&p, rect, other, c),
    }
}

fn text_strip(p: &egui::Painter, mut rect: Rect, content: &Content, c: WorkbenchColors) {
    let mut row = |key: &str, value: &str| {
        let mut line = rect.left_top();
        let heading = key == "#";
        if !key.is_empty() && !heading {
            p.text(line, Align2::LEFT_TOP, key, FontId::monospace(11.), c.link);
            line.x += 66.;
        }
        let font = FontId::proportional(if heading { 17. } else { 13. });
        let text = p.layout_no_wrap(value.into(), font, c.text_primary);
        rect.min.y += text.size().y + 3.;
        p.galley(line, text, c.text_primary);
        rect.top() < rect.bottom()
    };
    match content {
        Content::Lines(rows) | Content::Html(rows, _) => {
            for (key, value) in rows {
                if !row(key, value) {
                    break;
                }
            }
        }
        Content::Link(link) => {
            row("Web", link);
        }
        Content::Playlist(tracks) => {
            for (i, t) in tracks.iter().enumerate() {
                if !row(&t.number.map_or(i + 1, usize::from).to_string(), &t.label) {
                    break;
                }
            }
        }
        _ => {}
    }
}

#[derive(Default)]
pub(super) struct Player {
    playback: Option<(usize, Playback)>,
    selection: Option<usize>,
}
impl Player {
    pub fn select(&mut self, index: usize) {
        if self.selection != Some(index) {
            self.stop();
        }
        self.selection = Some(index);
    }
    pub fn retain_selection(&mut self, index: Option<usize>, ctx: &egui::Context) {
        if self.selection != index || self.playback.as_mut().is_some_and(|(_, p)| !p.poll(ctx)) {
            self.stop();
        }
    }
    pub fn stop(&mut self) {
        self.playback = None;
    }
    pub fn show(
        &mut self,
        ui: &mut Ui,
        tracks: &[Track],
        folder: &Path,
        root: Option<Arc<DocumentResources>>,
    ) {
        if let Some((_, player)) = &mut self.playback {
            if player.poll(ui.ctx()) {
                ui.horizontal(|ui| player.controls(ui));
            } else {
                self.stop()
            }
        }
        if root.is_none() {
            ui.weak("Local audio playback unavailable here.");
        }
        egui::ScrollArea::vertical()
            .max_height(ui.available_height().min(420.))
            .show(ui, |ui| {
                for (index, track) in tracks.iter().enumerate() {
                    let path = folder.join(&track.source);
                    let name = path.to_str().unwrap_or("");
                    let active = self
                        .playback
                        .as_ref()
                        .is_some_and(|(playing, _)| *playing == index);
                    let local = !name.is_empty()
                        && root.is_some()
                        && !track.source.contains('\\')
                        && track
                            .source
                            .split('/')
                            .next()
                            .is_none_or(|part| !part.contains(':'))
                        && little_clip_core::audio::is_audio_path(&path)
                        && path.components().all(|part| match part {
                            std::path::Component::Normal(s) => {
                                !s.as_encoded_bytes().starts_with(b".")
                            }
                            std::path::Component::CurDir => true,
                            _ => false,
                        });
                    let text = format!(
                        "{}  {}  {}",
                        if active {
                            "Stop"
                        } else if local {
                            "Play"
                        } else {
                            "—"
                        },
                        track.number.map_or(index + 1, usize::from),
                        track.label
                    );
                    if ui
                        .add_enabled(local, egui::Button::selectable(active, text))
                        .on_hover_text(&track.source)
                        .clicked()
                    {
                        self.playback = root.as_ref().filter(|_| !active).map(|dir| {
                            (index, Playback::start_span(name, dir.clone(), track.span))
                        });
                    }
                }
            });
    }
}
pub(super) struct Viewer {
    ready: Ready,
    root: Option<Arc<DocumentResources>>,
    inspector: Inspector,
    materials: Option<Box<inspection::materials::View>>,
    player: Player,
    offline: Offline,
    link: super::canvas::Shortcut,
    sprite: AnimationControls,
    grading: grading::Comparison,
    engraving: Option<engraving::Engraving>,
}
impl Viewer {
    pub fn load(path: &Path, token: &AtomicBool, scope: CompanionScope) -> Result<Self, String> {
        let (data, engraving) = read(path, token, Some(scope))?;
        let root = if matches!(scope, CompanionScope::Local)
            && matches!(
                data.reference().map(AsRef::as_ref),
                Some(Content::Playlist(_))
            ) {
            path.parent()
                .and_then(|dir| DocumentResources::in_directory(dir).ok())
                .map(Arc::new)
        } else {
            None
        };
        Ok(Self::from_data(data, engraving, root))
    }

    pub(in crate::file_manager) fn from_inspection(data: PreviewData) -> Self {
        Self::from_data(data, None, None)
    }

    fn from_data(
        data: PreviewData,
        engraving: Option<engraving::Engraving>,
        root: Option<Arc<DocumentResources>>,
    ) -> Self {
        Self {
            engraving,
            inspector: Default::default(),
            materials: data.materials().map(inspection::materials::View::new),
            ready: Ready::new(data),
            root,
            player: Player::default(),
            offline: Offline::default(),
            link: Default::default(),
            sprite: Default::default(),
            grading: Default::default(),
        }
    }
    pub fn ui(&mut self, ui: &mut Ui, close: &mut bool, palette: &AppPalette) {
        StudioShell::new(&self.ready.data.detail, Icon::Text, palette, close)
            .render_header(ui, |_| {});
        if let Some(view) = &mut self.materials {
            view.show(
                ui,
                &mut self.inspector,
                &self.ready.data.text,
                WorkbenchColors::from_palette(palette),
            );
            return;
        }
        if self.engraving.as_mut().is_some_and(|score| score.show(ui)) {
            return;
        }
        if let Some(image) = self.ready.data.image.take() {
            self.ready.texture = Some(upload_texture(
                ui.ctx(),
                "document",
                &image,
                egui::TextureOptions::LINEAR,
            ));
        }
        let Some(content) = self.ready.data.reference() else {
            return;
        };
        match content.as_ref() {
            Content::Inspection(report) => self.inspector.show(ui, &self.ready, report, palette),
            Content::Sprite(_) => self.sprite.show(ui, &self.ready, content),
            Content::Chart => {
                if let Some(tex) = &self.ready.texture {
                    self.grading.show(ui, tex);
                }
            }
            Content::Swatches(_) => {
                let rect = ui.available_rect_before_wrap().shrink(8.0);
                artwork(ui, rect, &self.ready, content, None);
            }
            Content::Playlist(t) => self.player.show(ui, t, Path::new(""), self.root.clone()),
            Content::Link(s) => {
                self.link.show(ui, s);
            }
            Content::Lines(_) | Content::Score(_) | Content::Html(_, _) => {
                reader(ui, &self.ready, content, &mut self.offline)
            }
        }
    }
}

pub(super) fn reader(ui: &mut Ui, ready: &Ready, content: &Content, offline: &mut Offline) {
    if let Content::Html(_, source) = content {
        match source {
            Some(text) if offline.show(ui, text) => return,
            None => {
                ui.weak("Reader view only for HTML over 256 KiB.");
            }
            _ => {}
        }
    }
    match content {
        Content::Score(notes) => {
            egui::ScrollArea::vertical().show(ui, |ui| {
                let width = ui.available_width();
                for line in notes.chunks((width / 28.).floor().max(1.) as usize) {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(width, 136.), egui::Sense::hover());
                    staff(ui, rect, line, ui.visuals().text_color());
                }
            });
        }
        Content::Lines(lines) | Content::Html(lines, _) => {
            egui::ScrollArea::vertical().show(ui, |ui| {
                if let Some(tex) = &ready.texture {
                    ui.image(tex);
                }
                ui.set_max_width(780.);
                for (k, v) in lines {
                    match k.as_str() {
                        "#" => {
                            ui.heading(v);
                        }
                        "" => {
                            ui.label(v);
                        }
                        _ => {
                            ui.horizontal_wrapped(|ui| {
                                ui.strong(k);
                                ui.label(v);
                            });
                        }
                    }
                    ui.add_space(6.);
                }
            });
        }
        _ => {}
    }
}

#[derive(Default)]
pub(super) struct AnimationControls {
    selected: Option<usize>,
    since: u64,
}
impl AnimationControls {
    pub fn show(&mut self, ui: &mut Ui, ready: &Ready, content: &Content) {
        let Content::Sprite(anim) = content else {
            return;
        };
        let before = self.selected;
        if !anim.tags.is_empty() {
            egui::ComboBox::from_label("Animation")
                .selected_text(self.selected.map_or("All frames", |i| &anim.tags[i].name))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.selected, None, "All frames");
                    for (i, tag) in anim.tags.iter().enumerate() {
                        ui.add_enabled_ui(
                            tag.first <= tag.last && tag.last < anim.durations.len(),
                            |ui| {
                                ui.selectable_value(&mut self.selected, Some(i), &tag.name);
                            },
                        )
                        .response
                        .on_disabled_hover_text("Outside the 64-frame preview");
                    }
                });
        }
        if self.selected != before {
            self.since = ui.input(|i| (i.time * 1000.) as u64);
        }
        artwork(
            ui,
            ui.available_rect_before_wrap().shrink(8.),
            ready,
            content,
            Some(self),
        );
    }
}

fn artwork(
    ui: &Ui,
    rect: Rect,
    ready: &Ready,
    content: &Content,
    playback: Option<&AnimationControls>,
) {
    if !rect.is_positive() {
        return;
    }
    let p = ui.painter_at(rect);
    if let Content::Swatches(colors) = content {
        let cols = ((rect.aspect_ratio() * colors.len() as f32).sqrt().ceil() as usize)
            .clamp(1, colors.len());
        let rows = colors.len().div_ceil(cols);
        let size = rect.size() / egui::vec2(cols as f32, rows as f32);
        for (i, s) in colors.iter().enumerate() {
            let at = rect.min + egui::vec2((i % cols) as f32, (i / cols) as f32) * size;
            let cell = Rect::from_min_size(at, size);
            let [r, g, b] = s.rgb;
            p.rect_filled(cell, 0., egui::Color32::from_rgb(r, g, b));
            if size.x > 58. && size.y > 19. {
                let ink = if 299 * r as u32 + 587 * g as u32 + 114 * b as u32 > 144000 {
                    egui::Color32::BLACK
                } else {
                    egui::Color32::WHITE
                };
                p.with_clip_rect(cell.intersect(p.clip_rect())).text(
                    cell.center(),
                    Align2::CENTER_CENTER,
                    &s.name,
                    FontId::proportional(12.),
                    ink,
                );
            }
        }
        return;
    }
    let Some(tex) = &ready.texture else { return };
    let mut uv = Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.));
    if let Content::Sprite(anim) = content {
        let (i, wait) = anim.frame(
            ui.input(|i| (i.time * 1000.) as u64)
                .saturating_sub(playback.map_or(0, |p| p.since)),
            playback.and_then(|p| p.selected),
        );
        let cols = anim.columns;
        let rows = anim.durations.len().div_ceil(cols);
        let size = egui::vec2(1. / cols as f32, 1. / rows as f32);
        uv = Rect::from_min_size(
            egui::Pos2::ZERO + egui::vec2((i % cols) as f32, (i / cols) as f32) * size,
            size,
        );
        if anim.durations.len() > 1 {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(wait));
        }
    }
    let size = tex.resolution_vec2() * uv.size();
    let fit = size * (rect.size() / size).min_elem();
    p.image(
        tex.id(),
        Rect::from_center_size(rect.center(), fit),
        uv,
        egui::Color32::WHITE,
    );
}

fn connection(p: &egui::Painter, start: egui::Pos2, end: egui::Pos2, color: egui::Color32) {
    let dx = egui::vec2((end.x - start.x).abs() * 0.45, 0.);
    p.add(egui::epaint::CubicBezierShape::from_points_stroke(
        [start, start + dx, end - dx, end],
        false,
        egui::Color32::TRANSPARENT,
        egui::Stroke::new(1.4, color),
    ));
}

pub(super) fn graph(
    ui: &Ui,
    rect: Rect,
    graph: &clip_file_formats::workflow::Graph,
    c: WorkbenchColors,
) {
    use egui::{pos2, vec2};
    if !rect.is_positive() {
        return;
    }
    let p = ui.painter_at(rect);
    let rect = if graph.limited && rect.height() > 24. {
        p.text(
            rect.left_top(),
            Align2::LEFT_TOP,
            "Partial graph",
            FontId::proportional(12.),
            c.warning,
        );
        Rect::from_min_max(rect.min + vec2(0., 16.), rect.max)
    } else {
        rect
    };
    let node_size = vec2(174., 58.);
    let bounds = graph.nodes.iter().fold(Rect::NOTHING, |bounds, (_, pos)| {
        bounds.union(Rect::from_min_size(pos2(pos[0], pos[1]), node_size))
    });
    let scale = (rect.size() / bounds.size()).min_elem();
    let cell = |i: usize| {
        let [x, y] = graph.nodes[i].1;
        Rect::from_min_size(
            rect.center() + (pos2(x, y) - bounds.center()) * scale,
            node_size * scale,
        )
    };
    for &(a, b) in &graph.edges {
        let start = cell(a).right_center();
        let end = cell(b).left_center();
        connection(&p, start, end, c.link);
    }
    for (i, (label, _)) in graph.nodes.iter().enumerate() {
        let r = cell(i);
        p.rect_filled(r, 3., c.recessed);
        p.rect_stroke(
            r,
            3.,
            egui::Stroke::new(1., c.accent),
            egui::StrokeKind::Inside,
        );
        if r.height() >= 11. {
            p.with_clip_rect(r.intersect(rect)).text(
                r.center(),
                Align2::CENTER_CENTER,
                label,
                FontId::proportional((r.width() / 13.).clamp(8., 18.)),
                c.text_primary,
            );
        }
    }
}

fn staff(
    ui: &Ui,
    rect: Rect,
    notes: &[clip_file_formats::reference::score::Mark],
    ink: egui::Color32,
) {
    use clip_file_formats::reference::score::Mark;
    use egui::{Stroke, pos2, vec2};
    if !rect.is_positive() {
        return;
    }
    let p = ui.painter_at(rect);
    let unit = (rect.height() / 10.).clamp(3., 12.);
    let stroke = Stroke::new((unit / 8.).max(1.), ink);
    let mid = rect.center().y;
    for line in -2..=2 {
        p.hline(rect.x_range(), mid + line as f32 * unit, stroke);
    }
    let mut x = rect.left() + 1.4 * unit;
    for note in notes {
        if matches!(note, Mark::Note { chord: true, .. }) {
            x -= unit * 2.1
        }
        if x + unit > rect.right() {
            break;
        }
        match note {
            Mark::Bar => {
                p.vline(x, mid - 2. * unit..=mid + 2. * unit, stroke);
            }
            Mark::Rest => {
                p.text(
                    pos2(x, mid),
                    Align2::CENTER_CENTER,
                    "𝄽",
                    FontId::proportional(unit * 2.),
                    ink,
                );
            }
            &Mark::Note {
                step, alter, denom, ..
            } => {
                let y = mid + (6. - step as f32) * unit * 0.5;
                let at = pos2(x, y);
                for line in 3..=((step - 6).abs() / 2).min(5) {
                    p.hline(
                        x - unit..=x + unit,
                        mid + (y - mid).signum() * line as f32 * unit,
                        stroke,
                    );
                }
                if alter != 0 {
                    p.text(
                        at - vec2(unit, 0.),
                        Align2::CENTER_CENTER,
                        if alter > 0 { "♯" } else { "♭" },
                        FontId::proportional(unit * 1.45),
                        ink,
                    );
                }
                let radius = vec2(0.62, 0.42) * unit;
                p.add(if denom <= 2 {
                    egui::Shape::ellipse_stroke(at, radius, stroke)
                } else {
                    egui::Shape::ellipse_filled(at, radius, ink)
                });
                if denom > 1 {
                    let dir = if y > mid { 1. } else { -1. };
                    let start = at + vec2(dir * unit * 0.55, 0.);
                    let tip = start - vec2(0., dir * unit * 2.8);
                    p.line_segment([start, tip], stroke);
                    for flag in 0..denom.ilog2().saturating_sub(2).min(3) {
                        let origin = tip + vec2(0., flag as f32 * dir * unit * 0.55);
                        p.line_segment(
                            [origin, origin + vec2(unit * 0.72, dir * unit * 0.7)],
                            stroke,
                        );
                    }
                }
            }
        }
        x += unit * 2.1;
    }
}
