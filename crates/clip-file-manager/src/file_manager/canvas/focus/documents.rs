//! Only selected, locally resolved attachments may open interactive readers.
use super::*;
use clip_file_formats::bases::{Base, Snapshot};
use little_clip_core::{brushes, document, notebook};

pub(super) fn base(
    file: &File,
    name: &Path,
    root: &DocumentResources,
    token: &AtomicBool,
) -> Result<View, String> {
    let folder = name
        .parent()
        .and_then(Path::to_str)
        .filter(|p| !p.is_empty())
        .unwrap_or(".");
    let directory = root
        .directory_reference(folder)
        .map_err(|e| e.to_string())?;
    let local = directory
        .anchor()
        .join(name.file_name().ok_or("Missing base filename")?);
    let snapshot = Snapshot::from_source(
        Base::read(&held(file))?,
        &local,
        token,
        CompanionScope::Local,
    )?;
    Ok(View::Base(Box::new(files::bases::Viewer::from_snapshot(
        snapshot,
    )?)))
}

pub(super) fn candidate(path: &Path, format: Option<Format>) -> bool {
    matches!(
        format,
        Some(
            Format::Font
                | Format::Mail
                | Format::Spreadsheet
                | Format::Subtitle
                | Format::Toolpath
                | Format::Book
                | Format::VcvPatch
                | Format::Embroidery
                | Format::Eda
        )
    ) || files::container_preview::inventory::archive(path)
        || files::reference::is_score(path)
        || brushes::is_brush_file(path)
        || document::is_office_document(path)
        || notebook::is_candidate_path(path)
        || little_clip_core::raw_image::is_raw_image_path(path)
        || path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("asc"))
}

pub(super) fn open_named(
    path: &Path,
    dir: TempDir,
    sub: &str,
    token: &AtomicBool,
) -> Result<View, String> {
    let format = Format::for_path(path);
    if files::eda::identified(path, token) {
        let mut eda = files::eda::Viewer::load_scoped(path, CompanionScope::SourceOnly, token)?;
        eda.enable_simulation(false);
        return Ok(View::Eda(Box::new(eda), dir));
    }
    if little_clip_core::raw_image::is_raw_image_path(path) {
        return camera(path, token);
    }
    match format {
        Some(Format::Mail) => Ok(View::Mail(Box::new(files::mail::Viewer::load(
            path, token,
        )?))),
        Some(Format::Font) => Ok(View::Font(Box::new(
            files::font_strip::viewer::Viewer::load(path, token)?,
        ))),
        Some(Format::Toolpath) => Ok(View::Toolpath(Box::new(files::gcode::Viewer::load(
            path, token,
        )?))),
        Some(Format::Subtitle) => {
            use clip_studios::text_preview::{TextPreviewData, TextPreviewState};
            let bytes = crate::file_source::read_file_snapshot(
                path,
                little_clip_core::subtitles::MAX_BYTES,
            )?;
            let source =
                String::from_utf8(bytes).map_err(|_| "Subtitle preview requires UTF-8 text")?;
            let data = TextPreviewData::from_source(
                Arc::new(source),
                path.extension().and_then(|ext| ext.to_str()),
            );
            Ok(View::Subtitles(Box::new(TextPreviewState::from_data(
                data,
                Some("Subtitles".into()),
                &Default::default(),
            ))))
        }
        Some(Format::Book) => Ok(View::Book(
            Box::new(files::ebook::Viewer::load(path, token)?),
            dir,
        )),
        _ if files::container_preview::inventory::archive(path) => Ok(View::Archive(
            Box::new(files::container_preview::archive::Viewer::load(
                path, token,
            )?),
            dir,
        )),
        Some(Format::Embroidery) => Ok(View::Embroidery(Box::new(
            files::embroidery::Viewer::load(path, token)?,
        ))),
        Some(Format::VcvPatch) => Ok(View::Rack(Box::new(
            files::vcv_strip::Viewer::load(path, token)?.without_panel_actions(),
        ))),
        _ => other_document(path, dir, sub, token),
    }
}
fn other_document(
    path: &Path,
    dir: TempDir,
    sub: &str,
    token: &AtomicBool,
) -> Result<View, String> {
    match path {
        path if files::reference::is_score(path) => Ok(View::Score(Box::new(
            files::reference::Viewer::load(path, token, CompanionScope::SourceOnly)?,
        ))),
        path if brushes::is_brush_file(path) => Ok(View::Brushes(Box::new(
            files::brush_strip::Viewer::load(path, token)?,
        ))),
        path if notebook::is_candidate_path(path) => {
            Ok(View::Paper(paper::Paper::notebook(path, dir, sub, token)?))
        }
        path if document::is_office_document(path) => office(path, sub, token),
        _ => Ok(View::Preview),
    }
}

fn office(path: &Path, sub: &str, token: &AtomicBool) -> Result<View, String> {
    match document::prepare_office_preview(path)? {
        document::PreparedOfficePreview::Pdf {
            pdf_path,
            workspace: _workspace,
        } => {
            let pdf = little_clip_core::kernel_interface::open_content(&pdf_path, true)
                .map_err(|e| e.to_string())?;
            Ok(View::Paper(paper::Paper::new(&pdf, sub, token)?))
        }
        document::PreparedOfficePreview::Markdown(text) => {
            use clip_studios::text_preview::{InlineTextPreview, TextPreviewData};
            let data = TextPreviewData::from_source(Arc::new(text), Some("markdown"));
            Ok(View::Office(Box::new(InlineTextPreview::new(
                data,
                vec2(800., 500.),
            ))))
        }
    }
}

/// Only an explicit focus may develop sensor data. Keep an existing embedded
/// preview usable if the camera or its compression is unsupported.
fn camera(path: &Path, cancel: &AtomicBool) -> Result<View, String> {
    use little_clip_core::{ImageThumbnail, file_source, raw_image};
    if path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("cap"))
        && !raw_image::phase_one_capture(path, cancel)
    {
        return Ok(View::Preview);
    }
    let (bytes, source) =
        file_source::read_file_snapshot_with_source(path, raw_image::DEVELOP_MAX_BYTES)
            .map_err(|e| e.to_string())?;
    let Ok(frame) = raw_image::develop_file(path, &source, &bytes, cancel) else {
        return Ok(View::Preview);
    };
    let pixels = if frame.pixels.width().max(frame.pixels.height()) > 2048 {
        image::DynamicImage::ImageRgba8(frame.pixels)
            .thumbnail(2048, 2048)
            .into_rgba8()
    } else {
        frame.pixels
    };
    Ok(View::Raster(Some(ImageThumbnail::from_rgba(pixels)), None))
}
