//! Both direct PDFs and converted Office rows are keyed by the original source.
//! An Office cache lease only needs to live through the Poppler invocation.
use crate::file_source::ReadCheck;
use little_clip_core::{ImageThumbnail, document, pdf, preview_cache::Cache};
use std::{
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};

type SourceKey<K> = (&'static str, K);

fn read<K: Eq, T>(
    path: &Path,
    cancel: &AtomicBool,
    cache: &Cache<SourceKey<K>, T>,
    variant: K,
    generate: impl FnOnce(&Path) -> Result<(T, usize), String>,
) -> Result<Arc<T>, String> {
    let (input, source) = ReadCheck::default().open(path, None, cancel)?;
    let format = if pdf::is_pdf_path(path) {
        "application/pdf"
    } else if document::is_office_document(path) {
        document::guess_office_mime(path)
    } else {
        return Err("Expected a paginated document".into());
    };
    let value = cache.load(&source, (format, variant), cancel, || {
        if pdf::is_pdf_path(path) {
            generate(path)
        } else {
            let document = document::ensure_rendered_pdf_cancellable(path, cancel)?;
            generate(document.as_path())
        }
    })?;
    source.check_file(&input)?;
    Ok(value)
}

pub(in crate::file_manager) fn info(
    path: &Path,
    cancel: &AtomicBool,
) -> Result<Arc<pdf::PdfInfo>, String> {
    static HEADERS: Cache<SourceKey<()>, pdf::PdfInfo> = Cache::new(1 << 20);
    read(path, cancel, &HEADERS, (), |pdf| {
        let info = pdf::get_pdf_info_cancellable(pdf, cancel)?;
        let bytes = [&info.title, &info.author, &info.page_size]
            .into_iter()
            .flatten()
            .map(String::capacity)
            .sum();
        Ok((info, bytes))
    })
}

pub(super) fn pages(
    path: &Path,
    first: usize,
    count: usize,
    edge: u32,
    cancel: &AtomicBool,
) -> Result<Vec<ImageThumbnail>, String> {
    if little_clip_core::notebook::is_candidate_path(path) {
        return little_clip_core::notebook::thumbnails(path, first, count, edge, cancel);
    }
    static PAGES: Cache<SourceKey<(usize, usize, u32)>, Vec<ImageThumbnail>> = Cache::new(24 << 20);
    let images = read(path, cancel, &PAGES, (first, count, edge), |pdf| {
        let images = if count > 1 {
            pdf::thumbnail_group(pdf, first, count, edge, cancel)?
        } else {
            let (bytes, _, _) =
                pdf::render_pdf_page_thumbnail_cancellable(pdf, first, edge, cancel)?;
            vec![
                ImageThumbnail::generate_with_mime(&bytes, Some("image/png"), edge, edge)
                    .ok_or("Could not decode document page thumbnail")?,
            ]
        };
        let bytes = images
            .iter()
            .map(|image| image.premultiplied_rgba.capacity())
            .sum();
        Ok((images, bytes))
    })?;
    // The UI owns its upload buffer. Keep copying on the bounded worker.
    Ok(Arc::unwrap_or_clone(images))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn cached_pdf_readers_separate_dimensions_and_recheck_sources() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("two.pdf");
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../little-clip-core/tests/fixtures/notebooks/xournal/cjk/测试.pdf");
        fs::copy(fixture, &path).unwrap();
        let cancel = AtomicBool::new(false);
        let header = info(&path, &cancel).unwrap();
        assert_eq!(header.page_count, 2);
        assert!(Arc::ptr_eq(&header, &info(&path, &cancel).unwrap()));
        let pair = pages(&path, 1, 2, 120, &cancel).unwrap();
        let first = pages(&path, 1, 1, 64, &cancel).unwrap();
        assert_eq!(pair.len(), 2);
        assert_eq!(pair[0].width.max(pair[0].height), 120);
        assert_eq!(first[0].width.max(first[0].height), 64);
        let revisit = pages(&path, 1, 2, 120, &cancel).unwrap();
        assert_eq!(revisit[1].premultiplied_rgba, pair[1].premultiplied_rgba);
        assert!(pages(&path, 1, 2, 120, &AtomicBool::new(true)).is_err());
        fs::write(&path, b"Not the same PDF").unwrap();
        assert!(info(&path, &cancel).is_err());
        assert!(pages(&path, 1, 2, 120, &cancel).is_err());
    }
}
