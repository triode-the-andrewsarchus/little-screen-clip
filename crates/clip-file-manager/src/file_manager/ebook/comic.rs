//! Lazy comic pages retain the ordinary source and decode selected members on demand.
use crate::file_manager::container_preview::inventory::comic::Sequential;
use crate::file_source::FileSource;
use clip_file_formats::{archive_preview::comic_page_name, ebook::Chapter};
use little_clip_core::{natural_sort::natural_cmp, zip_content};
use std::{
    fs::File,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

enum Archive {
    Zip(zip::ZipArchive<File>),
    Other(Sequential),
}
impl Archive {
    fn member(&mut self, name: &str, limit: usize, cancel: &AtomicBool) -> Result<Vec<u8>, String> {
        match self {
            Self::Zip(zip) => zip_content::entry(zip, name, limit),
            Self::Other(reader) => reader.member(name, limit, cancel),
        }
    }
    fn open(file: File, path: &Path, token: &AtomicBool) -> Result<(Self, Vec<String>), String> {
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("cbz"))
        {
            let archive = zip_content::archive_file(file, 2 * 1024 * 1024 * 1024)?;
            let pages = archive
                .file_names()
                .filter_map(Result::ok)
                .map(std::borrow::Cow::into_owned)
                .collect();
            Ok((Self::Zip(archive), pages))
        } else {
            let archive = Sequential::load(file, path, token)?;
            let pages = archive.names().collect();
            Ok((Self::Other(archive), pages))
        }
    }
}

/// Use the same listing for the page total and the optional ComicInfo record.
/// Do not guess when multiple issues share one bundle.
pub(in crate::file_manager) fn inventory(
    file: &File,
    path: &Path,
    cancel: &AtomicBool,
) -> Result<(usize, Option<Vec<u8>>), String> {
    let (mut archive, entries) =
        Archive::open(file.try_clone().map_err(|e| e.to_string())?, path, cancel)?;
    let pages = entries.iter().filter(|name| comic_page_name(name)).count();
    let mut records = entries.iter().filter(|name| {
        name.rsplit('/')
            .next()
            .is_some_and(|leaf| leaf.eq_ignore_ascii_case("ComicInfo.xml"))
    });
    let info = match (records.next(), records.next()) {
        (Some(name), None) => archive.member(name, 1 << 20, cancel).ok(),
        _ => None,
    };
    Ok((pages, info))
}

pub(super) struct Document {
    archive: Mutex<Archive>,
    source_file: File,
    source: Mutex<FileSource>,
    pub chapters: Vec<Chapter>,
}
impl Document {
    pub fn load(path: &Path, token: &AtomicBool) -> Result<Self, String> {
        let file = little_clip_core::kernel_interface::open_content(path, true)
            .map_err(|e| e.to_string())?;
        let source = FileSource::capture_file(&file)?;
        // This duplicate is used only for identity/metadata, never for seeking or reading.
        let source_file = file.try_clone().map_err(|e| e.to_string())?;
        let (archive, mut pages) = Archive::open(file, path, token)?;
        pages.retain(|name| comic_page_name(name));
        pages.sort_by(|a, b| natural_cmp(a, b));
        if token.load(Ordering::Relaxed) {
            return Err("Comic loading cancelled".into());
        }
        if pages.is_empty() {
            return Err("Comic archive has no supported raster pages".into());
        }
        if FileSource::capture_file(&source_file)? != source {
            return Err("Comic changed while opening".into());
        }
        Ok(Self {
            archive: Mutex::new(archive),
            source_file,
            source: Mutex::new(source),
            chapters: pages
                .into_iter()
                .map(|resource| Chapter {
                    title: resource.clone(),
                    resource,
                })
                .collect(),
        })
    }
    fn check(&self) -> Result<FileSource, String> {
        let expected = self
            .source
            .lock()
            .map_err(|_| "Comic source lock failed")?
            .clone();
        if FileSource::capture_file(&self.source_file)? != expected {
            return Err("Comic changed outside Files; reopen it before reading more pages".into());
        }
        Ok(expected)
    }
    /// Keep only the successfully decoded cells, so a failed or cancelled
    /// page can be retried without invalidating its neighbors.
    pub(super) fn thumbnail(
        &self,
        resource: &str,
        token: &AtomicBool,
    ) -> Result<Arc<image::RgbaImage>, String> {
        static PAGES: little_clip_core::preview_cache::Cache<String, image::RgbaImage> =
            little_clip_core::preview_cache::Cache::new(8 << 20);
        let source = self.check()?;
        let result = PAGES.load(&source, resource.to_owned(), token, || {
            let bytes = self.image(resource, token)?;
            let image = super::decode_image(&bytes)?
                .thumbnail(120, 160)
                .into_rgba8();
            let cost = image.as_raw().capacity() + resource.len();
            Ok((image, cost))
        })?;
        self.check()?;
        Ok(result)
    }
    pub fn image(&self, resource: &str, token: &AtomicBool) -> Result<Vec<u8>, String> {
        let mut archive = self
            .archive
            .lock()
            .map_err(|_| "Comic archive lock failed")?;
        self.check()?;
        let bytes = archive.member(resource, 32 << 20, token)?;
        self.check()?;
        Ok(bytes)
    }
    pub fn relocate(&self, source: FileSource) {
        if let Ok(mut expected) = self.source.lock() {
            *expected = source;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    const COMIC: &[u8] = include_bytes!("../../../tests/fixtures/comic.cbz");
    fn fixture() -> (tempfile::TempDir, std::path::PathBuf, Document) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("comic.cbz");
        std::fs::write(&path, COMIC).unwrap();
        let comic = Document::load(&path, &AtomicBool::new(false)).unwrap();
        (dir, path, comic)
    }
    #[test]
    fn pages_follow_natural_order_and_accepted_renames_keep_the_pin() {
        let (dir, path, comic) = fixture();
        assert_eq!(
            comic
                .chapters
                .iter()
                .map(|p| p.resource.as_str())
                .collect::<Vec<_>>(),
            ["page1.png", "page2.png", "page10.png"]
        );
        let page = comic.image("page2.png", &AtomicBool::new(false)).unwrap();
        let pixels = image::load_from_memory(&page).unwrap().to_rgb8();
        assert_eq!(pixels.get_pixel(100, 100).0, [30, 170, 70]);
        let renamed = dir.path().join("renamed.cbz");
        std::fs::rename(&path, &renamed).unwrap();
        comic.relocate(FileSource::capture(&renamed).unwrap());
        assert_eq!(
            comic.image("page2.png", &AtomicBool::new(false)).unwrap(),
            page
        );
        assert_eq!(std::fs::read(&renamed).unwrap(), COMIC);
        std::fs::write(&renamed, b"external modification").unwrap();
        assert!(
            comic
                .image("page2.png", &AtomicBool::new(false))
                .unwrap_err()
                .contains("changed outside")
        );
    }
    #[test]
    fn path_replacement_cannot_retarget_the_archive_handle() {
        let (_dir, path, comic) = fixture();
        let thumb = || comic.thumbnail("page1.png", &AtomicBool::new(false));
        let image = thumb().unwrap();
        assert!(Arc::ptr_eq(&image, &thumb().unwrap()));
        assert!(
            comic
                .thumbnail("page1.png", &AtomicBool::new(true))
                .is_err()
        );
        std::fs::remove_file(&path).unwrap();
        std::fs::write(&path, COMIC).unwrap();
        assert!(thumb().is_err());
        assert!(comic.image("page1.png", &AtomicBool::new(false)).is_err());
        assert!(Document::load(&path, &AtomicBool::new(true)).is_err());
    }
}
