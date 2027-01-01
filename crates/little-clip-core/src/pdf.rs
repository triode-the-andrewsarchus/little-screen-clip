//! PDF metadata, bookmarks, text extraction, page previews, and lossless editing.
//!
//! Wraps Poppler utilities (`pdfinfo`, `pdftoppm`) for inspection and previews,
//! and uses `lopdf` for lossless page manipulation.

use crate::staging::ArtifactStore;
use crate::{file_source::ReadCheck, page_region::PageRegion, process::CommandRequest};
use lopdf::{Document, Object};
use std::{
    fs::File,
    ops::RangeInclusive,
    os::unix::fs::MetadataExt,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

mod models;
mod outline;
pub use models::{PdfNavigationIndex, read_pdf_navigation};

const MAX_LOPDF_BYTES: usize = 128 * 1024 * 1024;

/// Metadata summary extracted from a PDF document.
#[derive(Debug, Clone, PartialEq)]
pub struct PdfInfo {
    /// Total number of pages.
    pub page_count: usize,
    /// Document title if present in metadata.
    pub title: Option<String>,
    /// Document author if present in metadata.
    pub author: Option<String>,
    /// Page size description string (e.g. `"595 x 842 pts (A4)"`).
    pub page_size: Option<String>,
}

/// Returns `true` if the path has a `.pdf` extension (case-insensitive).
pub fn is_pdf_path(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|ext| ext.eq_ignore_ascii_case("pdf"))
        .unwrap_or(false)
}

/// Runs `pdfinfo` on a file and parses its page count and metadata tags.
pub fn get_pdf_info(path: &Path) -> Result<PdfInfo, String> {
    get_pdf_info_cancellable(path, &std::sync::atomic::AtomicBool::new(false))
}

/// Reads page count and document tags without rendering pages.
///
/// Uses the guarded `pdfinfo` command with a 30-second deadline and bounded output.
/// Cancellation terminates and reaps the owned child.
///
/// # Errors
/// Returns guarded-source, cancellation, command, or truncated-output failures.
pub fn get_pdf_info_cancellable(
    path: &Path,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<PdfInfo, String> {
    let file = crate::file_source::open_regular_file(path, true).map_err(|e| e.to_string())?;
    pdf_info_from_file(file, cancel)
}

/// Read PDF tags on the same admitted descriptor as the caller's other probes.
pub fn pdf_info_from_file(file: File, cancel: &AtomicBool) -> Result<PdfInfo, String> {
    let output = CommandRequest::new("pdfinfo")
        .preview_worker()
        .die_with_parent()
        .arg_owned_content_file(file)
        .map_err(|error| error.to_string())?
        .max_output_bytes(64 * 1024)
        .run_cancellable(cancel)
        .map_err(|e| format!("Failed to run pdfinfo: {}", e))?;

    if !output.status.success() || output.stdout_truncated {
        return Err("pdfinfo failed or exceeded its output limit".to_string());
    }

    let stdout = output.stdout_lossy();
    let mut page_count = 1;
    let mut title = None;
    let mut author = None;
    let mut page_size = None;

    for line in stdout.lines() {
        if let Some(rest) = line.strip_prefix("Pages:") {
            page_count = rest.trim().parse().unwrap_or(1);
        } else if let Some(rest) = line.strip_prefix("Title:") {
            let t = rest.trim();
            if !t.is_empty() {
                title = Some(t.to_string());
            }
        } else if let Some(rest) = line.strip_prefix("Author:") {
            let a = rest.trim();
            if !a.is_empty() {
                author = Some(a.to_string());
            }
        } else if let Some(rest) = line.strip_prefix("Page size:") {
            page_size = Some(rest.trim().to_string());
        }
    }

    Ok(PdfInfo {
        page_count,
        title,
        author,
        page_size,
    })
}

/// Renders a single page of a PDF file to PNG bytes
pub fn render_pdf_page_preview(
    path: &Path,
    page: usize,
    max_dim: u32,
) -> Result<(Vec<u8>, u32, u32), String> {
    render_pdf_page_preview_cancellable(path, page, max_dim, &AtomicBool::new(false))
}

/// Renders a width-bounded page preview with cancellable Poppler execution.
///
/// # Errors
/// Returns path, cancellation or PNG rendering errors.
pub fn render_pdf_page_preview_cancellable(
    path: &Path,
    page: usize,
    width: u32,
    cancel: &AtomicBool,
) -> Result<(Vec<u8>, u32, u32), String> {
    render_pdf_png(path, page, width, false, cancel)
}

/// Render a small consecutive range in one Poppler process. The caller splits
/// around gaps so a strip never rasterizes the omitted middle of a document.
///
/// # Errors
/// Rejects invalid ranges, unavailable inputs, and incomplete or oversized output.
pub fn thumbnail_group(
    path: &Path,
    first: usize,
    count: usize,
    edge: u32,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Vec<crate::ImageThumbnail>, String> {
    if !(1..=8).contains(&count)
        || !(1..=256).contains(&edge)
        || !(1..=i32::MAX as usize - count + 1).contains(&first)
    {
        return Err("Invalid PDF thumbnail range".into());
    }
    // Without a prefix, pdftoppm emits concatenated P6 images on stdout.
    // Use the fixed Poppler encoding to avoid a PNG round trip for every page.
    let output = CommandRequest::new("pdftoppm")
        .preview_worker()
        .die_with_parent()
        .arg("-f")
        .arg(first.to_string())
        .arg("-l")
        .arg((first + count - 1).to_string())
        .arg("-scale-to")
        .arg(edge.to_string())
        .arg_content_file(path)
        .map_err(|e| e.to_string())?
        .max_output_bytes(count * (edge as usize * edge as usize * 3 + 64))
        .run_cancellable(cancel)
        .map_err(|e| e.to_string())?;
    if !output.status.success() || output.stdout_truncated {
        return Err("PDF thumbnail group failed or exceeded its budget".into());
    }
    let mut bytes = output.stdout.as_slice();
    let pages = (0..count)
        .map(|_| read_thumbnail(&mut bytes, edge))
        .collect::<Option<Vec<_>>>()
        .filter(|_| bytes.is_empty());
    pages.ok_or_else(|| "Unexpected PDF thumbnail output".into())
}

fn read_thumbnail(bytes: &mut &[u8], edge: u32) -> Option<crate::ImageThumbnail> {
    let body = bytes.strip_prefix(b"P6\n")?;
    let end = body.iter().take(16).position(|&b| b == b'\n')?;
    let (w, h) = std::str::from_utf8(&body[..end]).ok()?.split_once(' ')?;
    let width = w.parse::<u32>().ok()?;
    let height = h.parse::<u32>().ok()?;
    if width.min(height) == 0 || width.max(height) > edge {
        return None;
    }
    let data = body[end..].strip_prefix(b"\n255\n")?;
    let (pixels, remaining) = data.split_at_checked((width * height * 3) as usize)?;
    *bytes = remaining;
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for rgb in pixels.as_chunks::<3>().0 {
        rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
    }
    Some(crate::ImageThumbnail {
        width,
        height,
        premultiplied_rgba: rgba,
    })
}

/// Renders a page with both dimensions bounded for compact thumbnails.
pub fn render_pdf_page_thumbnail(
    path: &Path,
    page: usize,
    max_dim: u32,
) -> Result<(Vec<u8>, u32, u32), String> {
    render_pdf_page_thumbnail_cancellable(path, page, max_dim, &AtomicBool::new(false))
}

/// Renders one square-bounded page, terminating the Poppler child on cancellation.
///
/// # Errors
/// Returns guarded input, page, process, cancellation or PNG validation errors.
pub fn render_pdf_page_thumbnail_cancellable(
    path: &Path,
    page: usize,
    max_dim: u32,
    cancel: &AtomicBool,
) -> Result<(Vec<u8>, u32, u32), String> {
    render_pdf_png(path, page, max_dim.clamp(1, 1024), true, cancel)
}

pub(crate) fn render_pdf_page_png(
    path: &Path,
    page: usize,
    max_dim: u32,
    square_bounds: bool,
) -> Result<(Vec<u8>, u32, u32), String> {
    render_pdf_png(path, page, max_dim, square_bounds, &AtomicBool::new(false))
}

fn render_pdf_png(
    path: &Path,
    page: usize,
    max_dim: u32,
    square_bounds: bool,
    cancel: &AtomicBool,
) -> Result<(Vec<u8>, u32, u32), String> {
    let command = pdf_png_command(page);
    let command = if square_bounds {
        command.arg("-scale-to").arg(max_dim.to_string())
    } else {
        command
            .arg("-scale-to-x")
            .arg(max_dim.to_string())
            .arg("-scale-to-y")
            .arg("-1")
    };
    let command = command
        .arg_content_file(path)
        .map_err(|error| error.to_string())?;
    run_pdf_png(command, if square_bounds { 8 } else { 64 }, cancel)
}

/// Renders a physical-pixel window of one 1-based PDF page with Poppler.
///
/// Coordinates use the displayed page after rotation, measured from the top
/// left of the same media box used for the regular thumbnail.
///
/// # Errors
/// Returns source, cancellation, page bounds or raster budget errors.
pub fn render_pdf_page_region(
    path: &Path,
    page: usize,
    region: PageRegion,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, String> {
    region.validate()?;
    if page == 0 {
        return Err("PDF page numbers start at 1".into());
    }
    if cancel.load(Ordering::Acquire) {
        return Err("PDF detail cancelled".into());
    }
    let (input, source) = ReadCheck::default().open(path, None, cancel)?;
    // Poppler's default scale arguments swap the requested axes on a
    // rotated page. This option keeps them in displayed page coordinates.
    let mut command = pdf_png_command(page).arg("-scale-dimension-before-rotation");
    for (flag, value) in [
        ("-scale-to-x", region.page[0]),
        ("-scale-to-y", region.page[1]),
        ("-x", region.origin[0]),
        ("-y", region.origin[1]),
        ("-W", region.size[0]),
        ("-H", region.size[1]),
    ] {
        command = command.arg(flag).arg(value.to_string());
    }
    let command = command
        .timeout(Duration::from_secs(15))
        .resource_limit(rustix::process::Resource::As, 768 * 1024 * 1024)
        .arg_owned_content_file(input.try_clone().map_err(|error| error.to_string())?)
        .map_err(|error| error.to_string())?;
    let (png, w, h) = run_pdf_png(command, 32, cancel)?;
    source.check_file(&input)?;
    if [w, h] != region.size {
        return Err("Poppler returned an unexpected PDF detail size".into());
    }
    Ok(png)
}

fn pdf_png_command(page: usize) -> CommandRequest {
    let page = page.to_string();
    CommandRequest::new("pdftoppm")
        .preview_worker()
        .die_with_parent()
        .arg("-png")
        .arg("-singlefile")
        .arg("-f")
        .arg(&page)
        .arg("-l")
        .arg(page)
}

fn run_pdf_png(
    command: CommandRequest,
    max_output_mib: usize,
    cancel: &AtomicBool,
) -> Result<(Vec<u8>, u32, u32), String> {
    // Without an output prefix, Poppler writes PNG to a bounded stdout pipe.
    let output = command
        .max_output_bytes(max_output_mib * 1024 * 1024)
        .run_cancellable(cancel)
        .map_err(|e| format!("pdftoppm execution failed: {}", e))?;

    if !output.status.success() || output.stdout_truncated {
        return Err("pdftoppm failed or exceeded the PNG output budget".to_string());
    }
    let png_bytes = output.stdout;

    let (w, h) =
        image::ImageReader::with_format(std::io::Cursor::new(&png_bytes), image::ImageFormat::Png)
            .into_dimensions()
            .map_err(|error| format!("Could not read rendered PDF dimensions: {error}"))?;

    Ok((png_bytes, w, h))
}

/// Renders thumbnails for all pages of a PDF
pub fn render_all_pdf_page_thumbnails(
    path: &Path,
    thumb_w: u32,
) -> Result<Vec<(usize, Vec<u8>)>, String> {
    let info = get_pdf_info(path)?;
    let mut pages = Vec::new();
    for page_num in 1..=info.page_count {
        let (bytes, _, _) = render_pdf_page_preview(path, page_num, thumb_w)
            .map_err(|error| format!("Failed to render PDF page {page_num}: {error}"))?;
        pages.push((page_num, bytes));
    }
    Ok(pages)
}

/// Positioned text and image elements for one visible PDF page.
#[derive(Debug, Clone, Default, serde::Deserialize)]
pub struct PdfPageLayout {
    pub text: String,
    pub glyphs: Vec<PdfGlyph>,
    pub images: Vec<PdfImageElement>,
    /// The document carries a valid source hash from a completed OCR operation.
    #[serde(default)]
    pub ocr_complete: bool,
}

/// A glyph's UTF-8 source range and normalized, rotated page bounds.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct PdfGlyph {
    pub start: usize,
    pub end: usize,
    pub rect: [f32; 4],
}

/// An image occurrence's extraction index and normalized, rotated page bounds.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct PdfImageElement {
    pub index: usize,
    pub rect: [f32; 4],
}

/// One bookmark in document order, with a one-based destination page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PdfOutlineEntry {
    /// Decoded bookmark title.
    pub title: String,
    /// One-based destination page number.
    pub page: usize,
    /// Nesting depth, starting at zero for top-level bookmarks.
    pub depth: usize,
}

/// Reads embedded bookmarks, preserving nesting and repeated titles.
///
/// Returns an empty list for a document without bookmarks.
///
/// # Errors
///
/// Returns an error if the PDF cannot be read or its outline cannot be parsed.
pub fn read_pdf_outline(path: &Path) -> Result<Vec<PdfOutlineEntry>, String> {
    outline::read(&load_pdf_document(path)?)
}

fn load_pdf_document(path: &Path) -> Result<Document, String> {
    let mut file =
        crate::kernel_interface::open_content(path, true).map_err(|error| error.to_string())?;
    let (bytes, source) = crate::file_source::read_held_snapshot(&mut file, MAX_LOPDF_BYTES)
        .map_err(|error| error.to_string())?;
    let document = Document::load_mem(&bytes).map_err(|error| error.to_string())?;
    source.check_file(&file)?;
    Ok(document)
}

/// Extracts one page's text through Poppler, keeping page boundaries explicit.
///
/// `page` is one-based. Pages without a text layer return empty text.
///
/// # Errors
///
/// Returns an error if `pdftotext` fails, times out, or exceeds the output limit.
pub fn extract_pdf_page_text(path: &Path, page: usize) -> Result<String, String> {
    let output = CommandRequest::new("pdftotext")
        .die_with_parent()
        .args(["-layout", "-enc", "UTF-8", "-f"])
        .arg(page.to_string())
        .arg("-l")
        .arg(page.to_string())
        .arg_content_file(path)
        .map_err(|error| error.to_string())?
        .arg("-")
        .max_output_bytes(4 * 1024 * 1024)
        .run()
        .map_err(|error| error.to_string())?;
    if !output.status.success() || output.stdout_truncated {
        return Err(format!(
            "Could not extract page {page}: {}",
            output.stderr_lossy()
        ));
    }
    Ok(output.stdout_lossy().trim_matches('\u{c}').to_owned())
}

/// Writes an inclusive, one-based range of PDF pages to a new staged file.
///
/// QPDF copies page objects and their resources into a fresh document. Both
/// arguments are retained ordinary-file handles. The caller owns publication
/// and cleanup of the staged result, including after a failed extraction.
///
/// # Errors
/// Returns an error for an invalid range, a nonempty or aliased output,
/// unavailable QPDF, cancellation, or a failed extraction.
pub fn extract_pdf_pages(
    input: &File,
    pages: RangeInclusive<usize>,
    output: &File,
    cancel: &AtomicBool,
) -> Result<(), String> {
    if *pages.start() == 0 || pages.is_empty() {
        return Err("Select a valid PDF page range".into());
    }
    let source_info = input.metadata().map_err(|error| error.to_string())?;
    let output_info = output.metadata().map_err(|error| error.to_string())?;
    if output_info.len() != 0
        || (source_info.dev(), source_info.ino()) == (output_info.dev(), output_info.ino())
    {
        return Err("PDF extraction requires a new output file".into());
    }
    let extractor = crate::command_available("qpdf").ok_or("Install QPDF to copy PDF pages")?;
    let result = CommandRequest::new(extractor)
        .die_with_parent()
        .args(["--warning-exit-0", "--empty", "--pages"])
        .arg_owned_content_file(input.try_clone().map_err(|error| error.to_string())?)
        .map_err(|error| error.to_string())?
        .arg(format!("{}-{}", pages.start(), pages.end()))
        .arg("--")
        .arg_owned_content_file(output.try_clone().map_err(|error| error.to_string())?)
        .map_err(|error| error.to_string())?
        .timeout(Duration::from_secs(120))
        .max_output_bytes(16 * 1024)
        .run_cancellable(cancel)
        .map_err(|error| format!("Could not copy PDF pages: {error}"))?;
    if !result.status.success() {
        return Err(format!(
            "Could not copy PDF pages: {}",
            result.stderr_lossy().trim()
        ));
    }
    Ok(())
}

/// Deletes specified pages from a PDF and writes the remaining pages to `output`
pub fn delete_pdf_pages(
    input: &Path,
    pages_to_delete: &[usize],
    output: &Path,
) -> Result<(), String> {
    if pages_to_delete.is_empty() {
        return Err("No pages selected for deletion".into());
    }
    let mut unique_pages = pages_to_delete
        .iter()
        .copied()
        .map(pdf_page_number)
        .collect::<Result<Vec<_>, _>>()?;
    unique_pages.sort_unstable();
    unique_pages.dedup();

    if let Ok(info) = get_pdf_info(input) {
        validate_delete(&unique_pages, info.page_count)?;
        if qpdf_edit(input, &unique_pages, None, info.page_count, output).is_ok()
            || rebuild_pages(input, &unique_pages, None, info.page_count, output).is_ok()
        {
            return Ok(());
        }
    }
    let mut document = load_pdf_document(input)
        .map_err(|error| format!("Could not parse PDF for page deletion: {error}"))?;
    validate_delete(&unique_pages, document.get_pages().len())?;
    document.delete_pages(&unique_pages);
    document.prune_objects();
    document
        .save(output)
        .map(|_| ())
        .map_err(|error| format!("Could not write edited PDF: {error}"))
}

/// Rotates a specific page by specified degrees (90, 180, 270)
pub fn rotate_pdf_page(
    input: &Path,
    page_to_rotate: usize,
    degrees: u32,
    output: &Path,
) -> Result<(), String> {
    if !matches!(degrees, 90 | 180 | 270) {
        return Err("Rotation must be 90, 180, or 270 degrees".to_string());
    }
    let number = pdf_page_number(page_to_rotate)?;
    if let Ok(info) = get_pdf_info(input) {
        check_document_page(number, info.page_count)?;
        let rotation = Some((number, degrees));
        if qpdf_edit(input, &[], rotation, info.page_count, output).is_ok()
            || rebuild_pages(input, &[], rotation, info.page_count, output).is_ok()
        {
            return Ok(());
        }
    }
    let mut document = load_pdf_document(input)
        .map_err(|error| format!("Could not parse PDF for rotation: {error}"))?;
    let pages = document.get_pages();
    let page_id = pages
        .get(&number)
        .copied()
        .ok_or_else(|| format!("PDF page {number} does not exist"))?;
    let page = document
        .get_object_mut(page_id)
        .map_err(|error| format!("Could not access PDF page {page_to_rotate}: {error}"))?
        .as_dict_mut()
        .map_err(|error| format!("PDF page {page_to_rotate} is not a page dictionary: {error}"))?;
    let existing = page
        .get(b"Rotate")
        .ok()
        .and_then(|value| value.as_i64().ok())
        .unwrap_or(0);
    page.set(
        "Rotate",
        Object::Integer((existing.rem_euclid(360) + i64::from(degrees)).rem_euclid(360)),
    );
    document
        .save(output)
        .map(|_| ())
        .map_err(|error| format!("Could not write rotated PDF: {error}"))
}

fn pdf_page_number(page: usize) -> Result<u32, String> {
    u32::try_from(page)
        .ok()
        .filter(|number| *number > 0)
        .ok_or_else(|| format!("PDF page {page} does not exist"))
}

fn check_document_page(page: u32, count: usize) -> Result<(), String> {
    if page as usize > count {
        return Err(format!("PDF page {page} does not exist"));
    }
    Ok(())
}

fn validate_delete(pages: &[u32], count: usize) -> Result<(), String> {
    for &page in pages {
        check_document_page(page, count)?;
    }
    if pages.len() >= count {
        return Err("Cannot delete all pages from PDF".into());
    }
    Ok(())
}

/// qpdf rewrites page trees without decoding/re-encoding page contents, making
/// it the preferred path for encrypted and object-stream-heavy manuals.
fn qpdf_edit(
    input: &Path,
    pages_to_delete: &[u32],
    rotation: Option<(u32, u32)>,
    page_count: usize,
    output: &Path,
) -> Result<(), String> {
    if rotation.is_none() && pages_to_delete.is_empty() {
        return Err("No PDF edit requested".into());
    }
    let mut command = CommandRequest::new("qpdf");
    if let Some((page, degrees)) = rotation {
        command = command
            .arg(format!("--rotate=+{degrees}:{page}"))
            .arg_content_file(input)
            .map_err(|error| error.to_string())?
            .arg_content_output(output)
            .map_err(|error| error.to_string())?;
    } else {
        let kept = (1..=page_count)
            .filter(|page| {
                pages_to_delete
                    .binary_search_by_key(page, |number| *number as usize)
                    .is_err()
            })
            .map(|page| page.to_string())
            .collect::<Vec<_>>();
        if kept.is_empty() {
            return Err("Cannot delete all pages".into());
        }
        command = command
            .arg_content_file(input)
            .map_err(|error| error.to_string())?
            .arg("--pages")
            .arg_content_file(input)
            .map_err(|error| error.to_string())?
            .arg(kept.join(","))
            .arg("--")
            .arg_content_output(output)
            .map_err(|error| error.to_string())?;
    }
    let result = command
        .run()
        .map_err(|e| format!("qpdf unavailable: {e}"))?;
    if result.status.success() {
        Ok(())
    } else {
        Err(format!("qpdf failed: {}", result.stderr_lossy().trim()))
    }
}

/// Use Poppler to isolate pages and Ghostscript only for the page that needs
/// rotation. This preserves page resources in PDFs that `lopdf` cannot safely
/// rewrite (notably object-stream-heavy firmware manuals).
fn rebuild_pages(
    input: &Path,
    pages_to_delete: &[u32],
    rotation: Option<(u32, u32)>,
    page_count: usize,
    output: &Path,
) -> Result<(), String> {
    let workspace = ArtifactStore::new()
        .and_then(|store| store.create_temporary_workspace("pdf", "rebuild"))
        .map_err(|error| format!("could not create PDF rebuild workspace: {error}"))?;
    let temp = workspace.path();
    let pattern = temp.join("page-%d.pdf");
    let separated = workspace
        .guard_command(CommandRequest::new("pdfseparate"))
        .map_err(|error| error.to_string())?
        .arg_content_file(input)
        .map_err(|error| error.to_string())?
        .arg_content_output(&pattern)
        .map_err(|error| error.to_string())?
        .run()
        .map_err(|e| format!("pdfseparate unavailable: {e}"))?;
    if !separated.status.success() {
        return Err("pdfseparate failed".into());
    }
    let mut inputs = Vec::new();
    for page in 1..=page_count {
        if pages_to_delete
            .binary_search_by_key(&page, |number| *number as usize)
            .is_ok()
        {
            continue;
        }
        let source = temp.join(format!("page-{page}.pdf"));
        match rotation {
            Some((target, degrees)) if target as usize == page => {
                let rotated = temp.join(format!("rotated-{page}.pdf"));
                rotate_staged_page(&workspace, &source, &rotated, degrees)?;
                inputs.push(rotated);
            }
            _ => inputs.push(source),
        }
    }
    if inputs.is_empty() {
        return Err("Cannot delete all pages".into());
    }
    let mut unite = workspace
        .guard_command(CommandRequest::new("pdfunite"))
        .map_err(|error| error.to_string())?;
    for input_file in &inputs {
        unite = unite
            .arg_content_file(input_file)
            .map_err(|error| error.to_string())?;
    }
    let status = unite
        .arg_content_output(output)
        .map_err(|error| error.to_string())?
        .run()
        .map_err(|e| format!("pdfunite unavailable: {e}"))?;
    if status.status.success() {
        Ok(())
    } else {
        Err("pdfunite failed".into())
    }
}

/// Rotates one privately staged page for the rebuild fallback.
fn rotate_staged_page(
    workspace: &crate::TemporaryWorkspace,
    source: &Path,
    output: &Path,
    degrees: u32,
) -> Result<(), String> {
    let orientation = match degrees {
        90 => 3,
        180 => 2,
        270 => 1,
        _ => 0,
    };
    let status = workspace
        .guard_command(CommandRequest::new("gs"))
        .map_err(|error| error.to_string())?
        .args([
            "-q",
            "-dNOPAUSE",
            "-dBATCH",
            "-sDEVICE=pdfwrite",
            "-dAutoRotatePages=/None",
        ])
        .arg("-o")
        .arg_content_output(output)
        .map_err(|error| error.to_string())?
        .arg("-c")
        .arg(format!("<</Orientation {orientation}>> setpagedevice"))
        .arg("-f")
        .arg_content_file(source)
        .map_err(|error| error.to_string())?
        .run()
        .map_err(|error| format!("Ghostscript unavailable: {error}"))?;
    if status.status.success() {
        Ok(())
    } else {
        Err("Ghostscript rotation failed".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn pdf_readers_reject_kernel_aliases_before_parsing_or_tool_launch() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("interface.pdf");
        std::os::unix::fs::symlink("/proc/uptime", &path).unwrap();
        assert!(get_pdf_info(&path).unwrap_err().contains("inspection-only"));
        assert!(
            read_pdf_outline(&path)
                .unwrap_err()
                .contains("inspection-only")
        );
        assert!(
            extract_pdf_page_text(&path, 1)
                .unwrap_err()
                .contains("inspection-only")
        );
        assert!(
            render_pdf_page_thumbnail(&path, 1, 64)
                .unwrap_err()
                .contains("inspection-only")
        );
    }

    #[test]
    fn cancellable_pdf_tags_share_page_counts_and_honor_pre_cancelled_reads() {
        let (_directory, path) = navigation_fixture();
        let metadata =
            get_pdf_info_cancellable(&path, &std::sync::atomic::AtomicBool::new(false)).unwrap();
        assert_eq!(metadata.page_count, 3);
        assert_eq!(metadata, get_pdf_info(&path).unwrap());
        assert!(
            get_pdf_info_cancellable(&path, &std::sync::atomic::AtomicBool::new(true)).is_err()
        );
    }

    fn navigation_fixture() -> (tempfile::TempDir, PathBuf) {
        use lopdf::{Stream, dictionary};
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("navigation.pdf");
        let mut document = Document::with_version("1.5");
        let pages_id = document.new_object_id();
        let font = document.add_object(
            dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" },
        );
        let resources = document.add_object(dictionary! { "Font" => dictionary! { "F1" => font } });
        let mut pages = Vec::new();
        for text in [
            "Cobalt needle on page one",
            "Amber lighthouse on page two",
            "Cobalt needle again",
        ] {
            let stream = document.add_object(Stream::new(
                dictionary! {},
                format!("BT /F1 18 Tf 50 700 Td ({text}) Tj ET").into_bytes(),
            ));
            pages.push(document.add_object(dictionary! {
                "Type" => "Page", "Parent" => pages_id, "Resources" => resources,
                "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()], "Contents" => stream
            }));
        }
        document.objects.insert(pages_id, dictionary! { "Type" => "Pages", "Kids" => pages.iter().copied().map(Object::Reference).collect::<Vec<_>>(), "Count" => 3 }.into());
        let outlines = document.new_object_id();
        let first = document.new_object_id();
        let second = document.new_object_id();
        let child = document.new_object_id();
        document.objects.insert(
            outlines,
            dictionary! { "Type" => "Outlines", "First" => first, "Last" => second, "Count" => 3 }
                .into(),
        );
        document.objects.insert(first, dictionary! { "Title" => Object::string_literal("Repeated"), "Parent" => outlines, "Next" => second, "First" => child, "Last" => child, "Count" => 1, "Dest" => vec![pages[0].into(), Object::Name(b"Fit".to_vec())] }.into());
        document.objects.insert(second, dictionary! { "Title" => Object::string_literal("Repeated"), "Parent" => outlines, "Prev" => first, "Dest" => vec![pages[2].into(), Object::Name(b"Fit".to_vec())] }.into());
        document.objects.insert(child, dictionary! { "Title" => lopdf::text_string("日本語"), "Parent" => first, "Dest" => vec![pages[1].into(), Object::Name(b"Fit".to_vec())] }.into());
        let catalog = document.add_object(
            dictionary! { "Type" => "Catalog", "Pages" => pages_id, "Outlines" => outlines },
        );
        document.trailer.set("Root", catalog);
        document.save(&path).unwrap();
        (directory, path)
    }

    #[test]
    fn grouped_thumbnails_preserve_page_order_bounds_and_cancellation() {
        let (_directory, path) = navigation_fixture();
        let cancel = AtomicBool::new(false);
        let pages = thumbnail_group(&path, 1, 2, 96, &cancel).unwrap();
        assert_eq!(pages.len(), 2);
        assert!(pages.iter().all(|p| p.width <= 96 && p.height == 96));
        assert_ne!(pages[0].premultiplied_rgba, pages[1].premultiplied_rgba);
        let last = thumbnail_group(&path, 2, 1, 96, &cancel).unwrap();
        assert_eq!(pages[1].premultiplied_rgba, last[0].premultiplied_rgba);
        assert!(thumbnail_group(&path, 3, 2, 96, &cancel).is_err());
        assert!(thumbnail_group(&path, usize::MAX, 2, 96, &cancel).is_err());
        assert!(thumbnail_group(&path, 1, 9, 96, &cancel).is_err());
        assert!(thumbnail_group(&path, 1, 2, 96, &AtomicBool::new(true)).is_err());
    }

    #[test]
    fn piped_preview_selects_one_page_and_preserves_preview_and_thumbnail_bounds() {
        let (_directory, path) = navigation_fixture();
        let (first, width, height) = render_pdf_page_preview(&path, 1, 96).unwrap();
        assert_eq!(width, 96);
        assert!(height > 96, "width-only previews preserve portrait height");
        let (second, second_width, second_height) = render_pdf_page_preview(&path, 2, 96).unwrap();
        assert_eq!((second_width, second_height), (width, height));
        assert_ne!(first, second, "the requested page must reach the PNG pipe");
        let (_, thumb_width, thumb_height) = render_pdf_page_thumbnail(&path, 2, 96).unwrap();
        assert!(thumb_width <= 96 && thumb_height <= 96);
        assert_eq!(thumb_height, 96);
        assert!(render_pdf_page_thumbnail(&path, 4, 96).is_err());
    }

    #[test]
    fn detail_crops_preserve_rotation_and_page_edges() {
        let (_directory, path) = navigation_fixture();
        let mut document = Document::load(&path).unwrap();
        let page = document.get_pages()[&2];
        document
            .get_object_mut(page)
            .unwrap()
            .as_dict_mut()
            .unwrap()
            .set("Rotate", 90);
        document.save(&path).unwrap();
        let cancel = AtomicBool::new(false);
        for (page, dimensions) in [(1, [595, 842]), (2, [842, 595])] {
            let (full, w, h) = render_pdf_page_thumbnail(&path, page, 842).unwrap();
            assert_eq!([w, h], dimensions);
            let full = image::load_from_memory(&full).unwrap().to_rgb8();
            for (origin, size) in [([0, 0], [520, 510]), ([w - 103, h - 57], [103, 57])] {
                let region = PageRegion {
                    page: dimensions,
                    origin,
                    size,
                };
                let png = render_pdf_page_region(&path, page, region, &cancel).unwrap();
                let actual = image::load_from_memory(&png).unwrap().to_rgb8();
                let expected =
                    image::imageops::crop_imm(&full, origin[0], origin[1], size[0], size[1]);
                assert_eq!(actual, expected.to_image(), "page {page}, {origin:?}");
            }
        }
    }

    #[test]
    fn deep_detail_renders_subpoint_rules_over_native_raster_assets() {
        use lopdf::{Stream, dictionary};
        let (_directory, path) = navigation_fixture();
        let mut document = Document::load(&path).unwrap();
        let target = document.get_pages()[&1];
        let resources = document
            .get_object(target)
            .unwrap()
            .as_dict()
            .unwrap()
            .get(b"Resources")
            .unwrap()
            .as_reference()
            .unwrap();
        let raster = document.add_object(Stream::new(
            dictionary! {
                "Type" => "XObject", "Subtype" => "Image", "Width" => 32, "Height" => 32,
                "ColorSpace" => "DeviceRGB", "BitsPerComponent" => 8,
            },
            [55, 130, 211].repeat(32 * 32),
        ));
        document
            .get_object_mut(resources)
            .unwrap()
            .as_dict_mut()
            .unwrap()
            .set("XObject", dictionary! { "SurveyImage" => raster });
        let stream = document.add_object(Stream::new(dictionary! {},
            b"q 120 0 0 50 45 655 cm /SurveyImage Do Q\n0 G .2 w 45 700 m 165 700 l S\nBT /F1 10 Tf 48 707 Td (Survey station 243) Tj ET".to_vec()
        ));
        document
            .get_object_mut(target)
            .unwrap()
            .as_dict_mut()
            .unwrap()
            .set("Contents", stream);
        document.save(&path).unwrap();

        let region = PageRegion {
            page: [11900, 16840],
            origin: [1000, 2800],
            size: [850, 370],
        };
        let png = render_pdf_page_region(&path, 1, region, &AtomicBool::new(false)).unwrap();
        let actual = image::load_from_memory(&png).unwrap().to_rgb8();
        assert_eq!(actual.dimensions(), (850, 370));
        assert_eq!(actual.get_pixel(300, 130).0, [55, 130, 211]);
        let ink_rows = (30..50)
            .filter(|y| actual.get_pixel(300, *y).0 == [0, 0, 0])
            .count();
        assert!(
            (3..=5).contains(&ink_rows),
            "{ink_rows} opaque rows in 0.2pt line"
        );
        assert!(render_pdf_page_region(&path, 1, region, &AtomicBool::new(true)).is_err());
        let oversized = PageRegion {
            size: [4097, 370],
            ..region
        };
        assert!(render_pdf_page_region(&path, 1, oversized, &AtomicBool::new(false)).is_err());
    }

    #[test]
    fn outline_preserves_duplicate_titles_nested_destinations_and_unicode() {
        let (_directory, path) = navigation_fixture();
        let entries = read_pdf_outline(&path).unwrap();
        assert_eq!(
            entries
                .iter()
                .map(|entry| (entry.title.as_str(), entry.page, entry.depth))
                .collect::<Vec<_>>(),
            vec![("Repeated", 1, 0), ("日本語", 2, 1), ("Repeated", 3, 0)]
        );
    }

    #[test]
    fn outline_resolves_named_destinations_and_rejects_repeated_nodes() {
        use lopdf::dictionary;
        let (_directory, path) = navigation_fixture();
        let mut document = Document::load(&path).unwrap();
        let catalog = document
            .trailer
            .get(b"Root")
            .unwrap()
            .as_reference()
            .unwrap();
        let root = document
            .catalog()
            .unwrap()
            .get(b"Outlines")
            .unwrap()
            .as_reference()
            .unwrap();
        let first = document
            .get_dictionary(root)
            .unwrap()
            .get(b"First")
            .unwrap()
            .as_reference()
            .unwrap();
        let page = document.get_pages()[&3];
        let name = Object::string_literal("destination");
        let target = Object::Array(vec![page.into(), Object::Name(b"Fit".to_vec())]);
        let tree = document.add_object(dictionary! { "Names" => vec![name.clone(), target] });
        document
            .get_dictionary_mut(catalog)
            .unwrap()
            .set("Names", dictionary! { "Dests" => tree });
        document.get_dictionary_mut(first).unwrap().set(
            "A",
            dictionary! {
                "S" => "GoTo",
                "D" => name,
            },
        );
        document.save(&path).unwrap();
        assert_eq!(read_pdf_outline(&path).unwrap()[0].page, 3);

        document
            .get_dictionary_mut(first)
            .unwrap()
            .set("Next", first);
        document.save(&path).unwrap();
        assert!(read_pdf_outline(&path).unwrap_err().contains("repeated"));
    }

    #[test]
    fn outline_rejects_large_pdf_before_loading_payload() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("oversized.pdf");
        File::create(&path)
            .unwrap()
            .set_len(MAX_LOPDF_BYTES as u64 + 1)
            .unwrap();
        assert!(read_pdf_outline(&path).unwrap_err().contains("read limit"));
    }

    #[test]
    fn edits_validate_unique_page_numbers_before_writing() {
        let (directory, input) = navigation_fixture();
        let deleted = directory.path().join("delete-duplicates.pdf");
        delete_pdf_pages(&input, &[2, 2, 2, 2], &deleted).unwrap();
        assert_eq!(get_pdf_info(&deleted).unwrap().page_count, 2);

        let rejected = directory.path().join("rejected.pdf");
        for page in [0, 4, usize::MAX] {
            assert!(delete_pdf_pages(&input, &[2, page], &rejected).is_err());
            assert!(rotate_pdf_page(&input, page, 90, &rejected).is_err());
        }
        assert!(delete_pdf_pages(&input, &[1, 2, 3, 3], &rejected).is_err());
        assert!(!rejected.exists());
    }

    #[test]
    fn poppler_extraction_keeps_text_on_its_own_page() {
        let (_directory, path) = navigation_fixture();
        let first = extract_pdf_page_text(&path, 1).unwrap();
        let second = extract_pdf_page_text(&path, 2).unwrap();
        assert!(first.contains("Cobalt needle"));
        assert!(!first.contains("Amber lighthouse"));
        assert!(second.contains("Amber lighthouse"));
    }

    #[test]
    fn documents_without_bookmarks_have_an_empty_outline() {
        let (_directory, path) = navigation_fixture();
        let mut document = Document::load(&path).unwrap();
        let root = document
            .trailer
            .get(b"Root")
            .unwrap()
            .as_reference()
            .unwrap();
        document
            .get_dictionary_mut(root)
            .unwrap()
            .remove(b"Outlines");
        document.save(&path).unwrap();
        assert!(read_pdf_outline(&path).unwrap().is_empty());
    }

    #[test]
    fn page_extraction_keeps_only_the_requested_pages_and_their_rendering() {
        if crate::command_available("qpdf").is_none() {
            return;
        }
        let (directory, source) = navigation_fixture();
        let output = tempfile::NamedTempFile::new_in(directory.path()).unwrap();
        let original = std::fs::read(&source).unwrap();
        let input = crate::kernel_interface::open_content(&source, true).unwrap();
        let cancel = AtomicBool::new(false);
        extract_pdf_pages(&input, 2..=3, output.as_file(), &cancel).unwrap();

        assert_eq!(get_pdf_info(output.path()).unwrap().page_count, 2);
        let text = extract_pdf_page_text(output.path(), 1).unwrap();
        assert!(text.contains("Amber lighthouse"));
        assert!(!text.contains("Cobalt needle"));
        for page in 1..=2 {
            assert_eq!(
                render_pdf_page_thumbnail(output.path(), page, 96).unwrap(),
                render_pdf_page_thumbnail(&source, page + 1, 96).unwrap(),
            );
        }
        assert_eq!(std::fs::read(&source).unwrap(), original);
        assert!(extract_pdf_pages(&input, 1..=1, output.as_file(), &cancel).is_err());
        let invalid = tempfile::NamedTempFile::new_in(directory.path()).unwrap();
        assert!(extract_pdf_pages(&input, 2..=4, invalid.as_file(), &cancel).is_err());
    }

    #[test]
    fn test_is_pdf_path() {
        assert!(is_pdf_path(Path::new("doc.pdf")));
        assert!(is_pdf_path(Path::new("DOC.PDF")));
        assert!(!is_pdf_path(Path::new("image.png")));
    }

    #[test]
    fn test_delete_and_rotate_pdf() {
        let (directory, input) = navigation_fixture();
        let before = std::fs::read(&input).unwrap();
        let deleted = directory.path().join("deleted.pdf");
        delete_pdf_pages(&input, &[2], &deleted).unwrap();
        assert_eq!(get_pdf_info(&deleted).unwrap().page_count, 2);
        assert!(
            extract_pdf_page_text(&deleted, 1)
                .unwrap()
                .contains("Cobalt needle")
        );
        let rotated = directory.path().join("rotated.pdf");
        rotate_pdf_page(&input, 1, 90, &rotated).unwrap();
        let (_, width, height) = render_pdf_page_thumbnail(&rotated, 1, 96).unwrap();
        assert!(width > height, "rotated page should be landscape");
        if CommandRequest::new("qpdf")
            .arg("--version")
            .run()
            .is_ok_and(|result| result.status.success())
        {
            let output = directory.path().join("qpdf.pdf");
            qpdf_edit(&input, &[2], None, 3, &output).unwrap();
            assert_eq!(get_pdf_info(&output).unwrap().page_count, 2);
            println!("qpdf inherited output: verified");
        }
        if ["pdfseparate", "pdfunite", "gs"].iter().all(|tool| {
            CommandRequest::new(*tool)
                .arg("-v")
                .run()
                .is_ok_and(|result| result.status.success())
        }) {
            let output = directory.path().join("rebuilt.pdf");
            rebuild_pages(&input, &[2], Some((1, 90)), 3, &output).unwrap();
            assert_eq!(get_pdf_info(&output).unwrap().page_count, 2);
            let (_, width, height) = render_pdf_page_thumbnail(&output, 1, 96).unwrap();
            assert!(
                width > height,
                "Ghostscript fallback page should be landscape"
            );
            assert!(
                extract_pdf_page_text(&output, 1)
                    .unwrap()
                    .contains("Cobalt needle")
            );
            println!("Poppler/Ghostscript inherited output: verified");
        }
        assert_eq!(std::fs::read(input).unwrap(), before);
    }
}
