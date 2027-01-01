//! Read-only card projections. Keep only the part displayed on the board, never
//! the full studio document, sample buffers, GPU renderer or source workspace.
mod draw;
mod materials;
mod records;
use super::*;
use crate::file_manager::{self as files, text_strip};
use little_clip_core::{
    ImageThumbnail, brushes, embroidery,
    file_format::{self, Format},
    file_source::FileSource,
    presentation::model3d,
    spreadsheet, text_format,
};
pub(super) use materials::{contact_sheet, specimens};
use std::{
    fs::File,
    io::{Read, Write},
    os::fd::AsRawFd,
};

pub(super) enum Card {
    Workflow(
        Arc<clip_file_formats::workflow::Graph>,
        Option<TextureHandle>,
    ),
    Character(
        Box<clip_file_formats::character_card::Summary>,
        TextureHandle,
    ),
    Record(Box<records::Record>),
    Board(Arc<Summary>),
    Base(Arc<files::bases::Summary>),
    Sheet(Box<spreadsheet::SpreadsheetSheet>),
    Map(Box<files::geography::Preview>),
    Samples(Vec<little_clip_core::multisample::Region>),
    Code(Vec<text_strip::ExcerptLine>),
    Wave(Vec<f32>, Vec<[u8; 3]>),
    License(clip_file_formats::license::Match),
    Label(String),
}

pub(super) enum Output {
    Card(Card),
    Pixels(ColorImage),
}

pub(super) fn recording(root: &DocumentResources, edge: u32, cancel: &AtomicBool) -> Option<Card> {
    let data = files::reference::recording_directory(root, true, cancel)?.ok()?;
    let Output::Card(card) = records::record(None, Some(Format::Reference), data, edge)? else {
        return None;
    };
    Some(card)
}

pub(super) fn accepts(path: &Path) -> bool {
    // Only cheap filename hints here. Content probes and companion discovery
    // run later on the document worker, after admission.
    const HINTS: &[fn(&Path) -> bool] = &[
        file_format::ambiguous_engineering_path,
        file_format::is_splat_file,
        file_format::is_midi,
        |p| {
            p.extension().is_some_and(|s| {
                s.eq_ignore_ascii_case("prt")
                    || s.eq_ignore_ascii_case("exs")
                    || s.eq_ignore_ascii_case("xml")
            })
        },
        little_clip_core::minecraft::is_map_file,
        little_clip_core::geography::trajectory::Trajectory::is_candidate,
        files::container_preview::inventory::archive,
        files::binary_strip::known,
        photo,
        model3d::materials::is_material_file,
        |path| model3d::is_3d_model_file(path),
        brushes::is_brush_file,
        little_clip_core::audio::is_audio_path,
        little_clip_core::audio::is_ambiguous_audio_path,
        little_clip_core::pdf::is_pdf_path,
        little_clip_core::document::is_office_document,
        little_clip_core::notebook::is_candidate_path,
        text_format::known_text,
    ];
    little_clip_core::eda::import_candidate(path)
        || files::reference::probe::candidate(path)
        || Format::for_path(path).is_some()
        || little_clip_core::diagram::Format::from_path(path).is_some()
        || HINTS.iter().any(|hint| hint(path))
}

fn photo(path: &Path) -> bool {
    little_clip_core::item::is_image_path(path)
        || little_clip_core::raw_image::is_raw_image_path(path)
}

#[cfg(test)]
pub(super) fn load(
    file: &mut File,
    name: &str,
    edge: u32,
    token: &AtomicBool,
    companion: Option<(std::path::PathBuf, File)>,
) -> Option<Output> {
    load_scoped(file, name, edge, token, companion, None)
}

pub(super) fn load_scoped(
    file: &mut File,
    name: &str,
    edge: u32,
    token: &AtomicBool,
    companion: Option<(std::path::PathBuf, File)>,
    root: Option<&DocumentResources>,
) -> Option<Output> {
    let source = FileSource::capture_file(file).ok()?;
    let path = Path::new(name);
    let held = std::path::PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()));
    let result = if let Some(ext) = file_format::inspection_extension(path)
        .or_else(|| files::reference::probe::recognize(file, path, token).map(Into::into))
    {
        let dir = resource_folder(root, path, &ext);
        records::inspect(file, &ext, edge, token, dir.as_ref())?
    } else if little_clip_core::minecraft::is_map_file(path) {
        terrain(file, path, &source, edge, token)?
    } else if let Some(kind) = files::optical_view::media(path) {
        let (description, image) = files::optical_view::cover(file, kind, edge, token).ok()?;
        optical(description, image, edge)?
    } else {
        load_named(file, path, &held, edge, token, companion)?
    };
    source.check_file(file).ok()?;
    Some(result)
}

/// Read a single explicitly named project file. A marker on its own never
/// grants access to the parent store, chunks or neighbouring configuration.
pub(super) fn metadata(mut file: File, name: &str, edge: u32, cancel: &AtomicBool) -> Option<Card> {
    let leaf = Path::new(name).file_name()?.to_str()?;
    if matches!(leaf, ".zarray" | ".zgroup") {
        let Output::Card(card) = records::inspect(&mut file, leaf, edge, cancel, None)? else {
            return None;
        };
        return Some(card);
    }
    let dir = tempfile::tempdir().ok()?;
    let path = dir.path().join(leaf);
    copy_source(&mut file, &path, cancel)?;
    Some(Card::Code(
        text_strip::load(&path, cancel).ok()?.excerpt(32),
    ))
}

fn resource_folder(
    root: Option<&DocumentResources>,
    path: &Path,
    ext: &str,
) -> Option<DocumentResources> {
    if !matches!(
        ext,
        "vmt" | "zarr-directory" | "pxd-directory" | "pxm-directory"
    ) {
        return None;
    }
    let parent = path.parent()?;
    let parent = if ext == "pxm-directory" {
        parent.parent()?
    } else {
        parent
    }
    .to_str()?;
    root?
        .directory_reference(if parent.is_empty() { "." } else { parent })
        .ok()
        .map(DocumentResources::from)
}
fn terrain(
    file: &mut File,
    path: &Path,
    source: &FileSource,
    edge: u32,
    token: &AtomicBool,
) -> Option<Output> {
    let terrain = little_clip_core::minecraft::World::open_pinned(
        source.path(),
        file.try_clone().ok()?,
        token,
    )
    .and_then(|world| world.thumbnail(token));
    match terrain {
        Ok(image) => pixels(image, edge),
        Err(_) if matches!(path.file_name()?.to_str()?, "level.dat" | "level.dat_old") => {
            records::inspect(file, "nbt", edge, token, None)
        }
        Err(_) => None,
    }
}

fn optical(description: String, image: Option<ColorImage>, edge: u32) -> Option<Output> {
    let Some(image) = image else {
        return Some(Output::Card(Card::Label(description)));
    };
    if image.width().max(image.height()) <= edge as usize {
        return Some(Output::Pixels(image));
    }
    pixels(
        ImageThumbnail {
            width: image.width() as u32,
            height: image.height() as u32,
            premultiplied_rgba: image.pixels().iter().flat_map(|p| p.to_array()).collect(),
        },
        edge,
    )
}

fn load_named(
    file: &mut File,
    path: &Path,
    held: &Path,
    edge: u32,
    token: &AtomicBool,
    companion: Option<(std::path::PathBuf, File)>,
) -> Option<Output> {
    match path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "blend" => little_clip_core::blend_image::thumbnail(held, token)
            .ok()
            .and_then(|image| pixels(image, edge))
            .or_else(|| isolated(file, path, edge, token, None)),
        "pdf" => pixels(
            files::pdf_strip::load_page(held, 1, edge, token).image?,
            edge,
        ),
        "svg" | "svgz" => {
            let bytes = crate::file_source::read_file_snapshot(held, 8 * 1024 * 1024).ok()?;
            pixels(ImageThumbnail::generate_from_svg(&bytes, edge, edge)?, edge)
        }
        "canvas" => {
            // Summary scenes do not resolve attachments. Even A -> B -> A costs one parse.
            let data = super::load(held, token);
            Some(Output::Card(Card::Board(data.canvas()?.clone())))
        }
        _ if little_clip_core::audio::is_audio_input(path, file) => {
            let data = files::music::preview::load(held, false, token);
            (!data.waveform.is_empty()).then_some(Output::Card(Card::Wave(
                data.waveform,
                data.waveform_colors,
            )))
        }
        _ => isolated(file, path, edge, token, companion),
    }
}

// These existing readers dispatch by filename. Give them the confined bytes in
// a private directory, so neither a path swap nor implicit sidecar resolution
// can turn a board tile into access to a different file.
fn isolated(
    file: &mut File,
    path: &Path,
    edge: u32,
    token: &AtomicBool,
    companion: Option<(std::path::PathBuf, File)>,
) -> Option<Output> {
    let dir = tempfile::tempdir().ok()?;
    let path = dir.path().join(path.file_name()?);
    if let Some((name, mut other)) = companion {
        copy_source(&mut other, &dir.path().join(name.file_name()?), token)?;
    }
    copy_source(file, &path, token)?;
    project(&path, edge, token)
}

pub(super) fn copy_source(file: &mut File, path: &Path, token: &AtomicBool) -> Option<()> {
    let source = FileSource::capture_file(file).ok()?;
    let mut copy = File::create_new(path).ok()?;
    let length = file.metadata().ok()?.len();
    if length > 256 * 1024 * 1024 {
        return None;
    }
    let mut reader = file.take(length);
    let mut buf = vec![0; 128 * 1024];
    while reader.limit() != 0 {
        if token.load(Ordering::Relaxed) {
            return None;
        }
        let read = reader.read(&mut buf).ok()?;
        if read == 0 {
            return None;
        }
        copy.write_all(&buf[..read]).ok()?;
    }
    source.check_file(file).ok()
}

fn pixels(image: ImageThumbnail, edge: u32) -> Option<Output> {
    bounded(image, edge).map(Output::Pixels)
}

fn bounded(image: ImageThumbnail, edge: u32) -> Option<ColorImage> {
    // Some strip readers supply a fixed-size image. Scale premultiplied pixels
    // directly so alpha edges stay clean and the overview stays within budget.
    if image.width.max(image.height) > edge {
        let rgba = image::RgbaImage::from_raw(image.width, image.height, image.premultiplied_rgba)?;
        let scaled = image::DynamicImage::ImageRgba8(rgba)
            .thumbnail(edge, edge)
            .into_rgba8();
        return Some(ColorImage::from_rgba_premultiplied(
            [scaled.width() as usize, scaled.height() as usize],
            &scaled,
        ));
    }
    super::assets::color_image(image, edge)
}

fn samples(data: PreviewData) -> Option<Output> {
    let instrument = data
        .multisample()?
        .instruments
        .iter()
        .find(|i| !i.regions.is_empty())?;
    Some(Output::Card(Card::Samples(instrument.regions.clone())))
}

fn project(path: &Path, edge: u32, token: &AtomicBool) -> Option<Output> {
    if let Some(document) = files::multisample::read_if_identified(path, token) {
        return samples(files::multisample::preview(document));
    }
    if let Some(trajectory) =
        little_clip_core::geography::trajectory::Trajectory::read_if_identified(path, token)
            .ok()
            .flatten()
    {
        return pixels(
            little_clip_render::render_trajectory_thumbnail(&trajectory)?,
            edge,
        );
    }
    // Identify ambiguous CSV, CAN, tag, radio and binary captures before
    // generic sheets, source listings and LTspice files claim their suffixes.
    if let Some(format) = file_format::recognize_engineering(path, token)
        .or_else(|| Format::for_path(path).filter(|f| f.is_engineering()))
    {
        return records::load(path, format, edge, token);
    }
    if files::eda::identified(path, token) {
        return electronics(path, edge, token);
    }
    if files::container_preview::inventory::archive(path) {
        return Some(Output::Card(Card::Label(
            files::container_preview::inventory::excerpt(path, token)?,
        )));
    }
    if files::binary_strip::known(path)
        || path.extension().is_none() && !text_format::known_text(path)
    {
        return records::binary(path, edge, token);
    }
    if little_clip_core::notebook::is_candidate_path(path)
        || little_clip_core::document::is_office_document(path)
    {
        return first_page(path, edge, token);
    }
    artwork(path, edge, token)
}

fn first_page(path: &Path, edge: u32, token: &AtomicBool) -> Option<Output> {
    if let Some(image) = files::pdf_strip::load_page(path, 1, edge, token).image {
        return pixels(image, edge);
    }
    if !little_clip_core::document::is_office_document(path) || token.load(Ordering::Relaxed) {
        return None;
    }
    let text = little_clip_core::document::render_to_markdown(path).ok()?;
    Some(Output::Card(Card::Label(text.chars().take(1200).collect())))
}

fn artwork(path: &Path, edge: u32, token: &AtomicBool) -> Option<Output> {
    if file_format::is_splat_file(path)
        || model3d::is_3d_model_file(path)
        || model3d::recognize_nx(path)
    {
        return pixels(files::scene_strip::thumbnail(path, edge, token).ok()?, edge);
    }
    if brushes::is_brush_file(path) && !files::eda::is_gerber_gbr_file(path) {
        let library = brushes::load_brush_library(path, 1, token).ok()?;
        let image = brushes::render::render_brush_preview(
            library.brushes.first()?,
            edge,
            edge / 2,
            [150, 175, 215],
            true,
        );
        return pixels(image, edge);
    }
    if file_format::is_midi(path) {
        return midi(path, edge, token);
    }
    if photo(path) {
        return photograph(path, edge, token);
    }
    document(path, edge, token)
}

fn photograph(path: &Path, edge: u32, token: &AtomicBool) -> Option<Output> {
    use little_clip_core::{
        gallery_image::{metadata, thumbnail},
        raw_image,
    };
    if path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("cap"))
        && !raw_image::phase_one_capture(path, token)
    {
        return None;
    }
    let dimensions = metadata::probe_current(path).ok();
    let orientation = dimensions.as_ref().map_or(1, |m| m.orientation);
    if let Some(thumbnail) = thumbnail::load(path, edge, orientation, token) {
        return pixels(thumbnail, edge);
    }
    if !raw_image::is_raw_image_path(path) || token.load(Ordering::Relaxed) {
        return None;
    }
    let source = FileSource::capture(path).ok()?;
    let mut meta = little_clip_ops::metadata::ImageMetadataSummary::default();
    little_clip_ops::metadata::enrich_embedded_raw_metadata(path, &source, Some(token), &mut meta)
        .ok()?;
    let size = dimensions
        .map(|m| format!("{} × {}", m.width, m.height))
        .unwrap_or_default();
    let name = meta
        .model
        .or(meta.make)
        .unwrap_or_else(|| "Camera RAW".to_string());
    Some(Output::Card(Card::Label(format!(
        "{name} {size}\nNo embedded preview · double-click to develop"
    ))))
}

fn electronics(path: &Path, edge: u32, token: &AtomicBool) -> Option<Output> {
    let doc = little_clip_core::eda::read_document_scoped(path, CompanionScope::SourceOnly, token)
        .ok()?;
    if let Ok(image) = doc.render_thumbnail([edge; 2], token) {
        return pixels(image, edge.max(128));
    }
    let summary = doc.strip_summary();
    Some(Output::Card(Card::Label(format!(
        "{}\n{}",
        summary.headline, summary.specs
    ))))
}

fn midi(path: &Path, edge: u32, token: &AtomicBool) -> Option<Output> {
    let document = files::midi_strip::load(path, token).ok()?;
    let palette = AppPalette::default();
    let colors = document
        .groups
        .iter()
        .map(|&(track, channel)| {
            let c = crate::midi_view::get_track_color(
                track,
                channel,
                document.data.track_count,
                &palette,
            );
            [c.r(), c.g(), c.b()]
        })
        .collect::<Vec<_>>();
    pixels(
        files::midi_strip::render(&document, edge, edge / 2, &colors, token)?,
        edge,
    )
}

fn document(path: &Path, edge: u32, token: &AtomicBool) -> Option<Output> {
    let format = Format::for_path(path);
    let card = match format {
        Some(Format::VcvPatch) => {
            return pixels(files::vcv_strip::load(path, token).image?, edge);
        }
        Some(
            Format::Reference
            | Format::Notebook
            | Format::Book
            | Format::Cartridge
            | Format::Calendar
            | Format::Mail
            | Format::Database
            | Format::Subtitle
            | Format::Toolpath,
        ) => {
            return records::load(path, format?, edge, token);
        }
        Some(Format::Font) => {
            let data = files::font_strip::load(path, token);
            return pixels(
                files::font_strip::render(data.font()?, edge, edge / 2, [165, 170, 190], token)?,
                edge,
            );
        }
        Some(Format::Embroidery) => {
            let design = embroidery::Design::read(path, token).ok()?;
            return pixels(design.thumbnail([edge; 2], token).ok()?, edge);
        }
        Some(Format::Spreadsheet) => {
            let sheet = spreadsheet::load_spreadsheet_preview(path, 16, 16, token)
                .ok()?
                .sheets
                .into_iter()
                .next()?;
            Card::Sheet(Box::new(sheet))
        }
        Some(Format::Geography) => {
            Card::Map(Box::new(clip_studios::geography::load(path, token).ok()?.1))
        }
        Some(Format::Multisample) => return samples(files::multisample::load(path, token)),
        Some(Format::ObsidianBase) => {
            let data = files::bases::load(path, token, CompanionScope::SourceOnly);
            Card::Base(data.obsidian_base()?.clone())
        }
        _ => return source_excerpt(path, edge, token),
    };
    Some(Output::Card(card))
}

fn source_excerpt(path: &Path, edge: u32, token: &AtomicBool) -> Option<Output> {
    let text = text_strip::load(path, token).ok()?;
    if let Some(g) = &text.workflow {
        return Some(Output::Card(Card::Workflow(g.clone(), None)));
    }
    if let Some(matched) = text.license.clone() {
        return Some(Output::Card(Card::License(matched)));
    }
    if let Some(diagram) = &text.diagram {
        let mut data = PreviewData::new(String::new(), String::new(), Icon::Text);
        diagram.render(&mut data, token);
        if let Some(image) = data.image {
            return pixels(image, edge);
        }
    }
    Some(Output::Card(Card::Code(text.excerpt(32))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identify_instruments_before_showing_xml_or_elixir_source() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mapping.xml");
        let token = AtomicBool::new(false);
        assert!(accepts(Path::new("Bank.EXS")));
        std::fs::write(
            &path,
            include_bytes!(
                "../../../../little-clip-core/tests/fixtures/multisample/harbor.dspreset"
            ),
        )
        .unwrap();
        assert!(
            matches!(project(&path, 128, &token), Some(Output::Card(Card::Samples(regions))) if regions.len() == 3)
        );
        std::fs::write(&path, "<notes/>").unwrap();
        assert!(matches!(
            project(&path, 128, &token),
            Some(Output::Card(Card::Code(_)))
        ));
    }
}
