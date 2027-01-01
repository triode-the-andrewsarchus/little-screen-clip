//! Decode a single, bounded page. The native tools receive the retained
//! document in a private namespace, never its original directory.
mod xps;

use super::{AtomicBool, File, Header, ImageThumbnail, Ordering, sandbox};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use std::{
    io::Cursor,
    time::{Duration, Instant},
};

/// Count only pages in reading order. DjVuLibre also recognizes legacy NDIR
/// indexes embedded within what looks like a single-page document.
/// See https://github.com/DjVuLibre/djvulibre/blob/master/libdjvu/DjVuDocument.cpp
pub fn page_count(file: &File, ext: &str, token: &AtomicBool) -> Result<usize, String> {
    match ext {
        "xps" | "oxps" => xps::page_count(file, token),
        "djv" | "djvu" => djvu_pages(file, token),
        _ => Err("Unknown paged document".into()),
    }
}

/// Look for extractable text in the first 32 pages without running OCR.
/// A blank sample in a longer document cannot prove the absence of text.
pub fn text_layer(file: &File, ext: &str, pages: usize, token: &AtomicBool) -> Option<bool> {
    let end = pages.min(32);
    if end == 0 {
        return None;
    }
    let input = sandbox::input(file).ok()?;
    let command = match ext {
        "pdf" => input
            .args(["/usr/bin/pdftotext", "-enc", "UTF-8", "-f", "1", "-l"])
            .arg(end.to_string())
            .args(["/input", "-"]),
        "djv" | "djvu" => input
            .arg("/usr/bin/djvutxt")
            .arg(format!("-page=1-{end}"))
            .arg("/input"),
        _ => return None,
    };
    let bytes = sandbox::output(
        command
            .timeout(Duration::from_secs(4))
            .max_output_bytes(2 << 20),
        token,
    )
    .ok()?;
    let has_text = std::str::from_utf8(&bytes)
        .ok()?
        .chars()
        .any(|c| !c.is_control() && !c.is_whitespace());
    (has_text || pages <= end).then_some(has_text)
}

fn djvu_pages(file: &File, token: &AtomicBool) -> Result<usize, String> {
    let count = sandbox::input(file)?
        .args(["/usr/bin/djvused", "/input", "-e", "n"])
        .max_output_bytes(64);
    let bytes = sandbox::output(count, token)?;
    std::str::from_utf8(&bytes)
        .ok()
        .and_then(|s| s.trim().parse::<usize>().ok())
        .filter(|&n| (1..=100_000_000).contains(&n))
        .ok_or_else(|| "Invalid DjVu page count".into())
}

fn djvu(
    file: &File,
    page: usize,
    edge: u32,
    token: &AtomicBool,
) -> Result<(usize, Vec<u8>), String> {
    let start = Instant::now();
    let pages = djvu_pages(file, token)?;
    if page >= pages {
        return Err("Page outside DjVu document".into());
    }
    let remaining = Duration::from_secs(12)
        .checked_sub(start.elapsed())
        .ok_or("DjVu inspection timed out")?;
    let request = sandbox::input(file)?
        .timeout(remaining)
        .max_output_bytes(8 << 20)
        .args([
            "/usr/bin/ddjvu",
            "-format=ppm",
            &format!("-size={edge}x{edge}"),
            &format!("-page={}", page + 1),
            "/input",
            "-",
        ]);
    Ok((pages, sandbox::output(request, token)?))
}

fn decode(bytes: Vec<u8>, format: ImageFormat, edge: u32) -> Result<ImageThumbnail, String> {
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(128 << 20);
    reader.limits(limits);
    let decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    let (w, h) = decoder.dimensions();
    if !(1..=32_000_000).contains(&w.saturating_mul(h)) {
        return Err("Page exceeds pixel budget".into());
    }
    let mut image = DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    if w.max(h) > edge {
        image = image.thumbnail(edge, edge);
    }
    Ok(ImageThumbnail::from_rgba(image.into_rgba8()))
}

pub(super) fn render(
    file: &File,
    ext: &str,
    page: usize,
    large: bool,
    token: &AtomicBool,
) -> Result<(Header, Vec<u8>), String> {
    let edge = if large { 1600 } else { 320 };
    let (pages, image) = if matches!(ext, "djv" | "djvu") {
        let (pages, bytes) = djvu(file, page, edge, token)?;
        (pages, decode(bytes, ImageFormat::Pnm, edge)?)
    } else {
        let (pages, bytes) = xps::render(file, page, large, token)?;
        (pages, decode(bytes, ImageFormat::Png, edge)?)
    };
    if token.load(Ordering::Relaxed) {
        return Err("Page inspection cancelled".into());
    }
    let header = Header {
        width: image.width as usize,
        height: image.height as usize,
        count: 1,
        first: 0,
        total: 1,
        fps: 0.,
        pages,
        sections: vec![],
        timestamps: vec![],
        omitted_images: false,
        sequence: None,
    };
    Ok((header, image.premultiplied_rgba))
}
