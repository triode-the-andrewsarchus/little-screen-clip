//! A full filename has priority. A stem is usable only when unique. Never
//! follow links or consult embedded resource URLs to resolve a companion.
use super::{DocumentResources, File, FileSource, Photo, Record, parse, resource_directory};
use little_clip_core::{
    ImageThumbnail, file_format::lowercase_extension, file_source::open_regular_file,
    gallery_image::thumbnail, kernel_interface::PinnedContentDir, raw_image,
};
use std::{
    ffi::{OsStr, OsString},
    io::Cursor,
    os::unix::fs::FileExt,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

fn photo(name: &Path) -> bool {
    raw_image::is_raw_image_path(name)
        || matches!(
            lowercase_extension(name).as_deref(),
            Some(
                "jpg" | "jpeg" | "heic" | "heif" | "tif" | "tiff" | "avif" | "webp" | "png" | "jxl"
            )
        )
}

fn original(
    dir: &PinnedContentDir,
    base: &OsStr,
    cancel: &AtomicBool,
) -> Result<OsString, &'static str> {
    if photo(Path::new(base)) {
        return Ok(base.to_owned());
    }
    let mut found = None;
    let entries = std::fs::read_dir(dir.anchor()).map_err(|_| "Original folder unavailable")?;
    for (i, entry) in entries.enumerate() {
        if i >= 8192 || cancel.load(Ordering::Relaxed) {
            return Err("Original search incomplete");
        }
        let entry = entry.map_err(|_| "Original search incomplete")?;
        let name = entry.file_name();
        let path = Path::new(&name);
        if path.file_stem() == Some(base)
            && photo(path)
            && entry.file_type().is_ok_and(|t| t.is_file())
            && found.replace(name).is_some()
        {
            return Err("Multiple matching originals");
        }
    }
    found.ok_or("Original not found")
}

struct Folder<'a> {
    dir: PinnedContentDir,
    path: &'a Path,
    checked: Vec<FileSource>,
}

impl Folder<'_> {
    fn open(&mut self, name: &OsStr) -> Option<File> {
        let path = Path::new(name);
        if path.file_name() != Some(name) {
            return None;
        }
        let file = open_regular_file(&self.dir.anchor().join(name), false).ok()?;
        let source = FileSource::capture_file(&file).ok()?;
        if source.path() != self.path.join(name) {
            return None;
        }
        self.checked.push(source);
        Some(file)
    }

    fn compare(&mut self, name: &Path, source: &FileSource, info: &mut Photo, cancel: &AtomicBool) {
        let mut budget = 8 << 20;
        for base in [name.file_name(), name.file_stem()].into_iter().flatten() {
            for ext in ["xmp", "XMP", "aae", "AAE", "cos", "COS"] {
                if cancel.load(Ordering::Relaxed) || info.columns.len() >= 6 {
                    return;
                }
                let mut leaf = base.to_os_string();
                leaf.push(".");
                leaf.push(ext);
                if source.path() == self.path.join(&leaf) {
                    continue;
                }
                let Some(mut file) = self.open(&leaf) else {
                    continue;
                };
                let Ok(data) = super::super::bytes(&mut file, budget) else {
                    continue;
                };
                budget -= data.len() as u64;
                if let Ok(record) = parse(&data, &ext.to_ascii_lowercase()) {
                    info.compare(leaf.to_string_lossy().into_owned(), &record);
                }
            }
        }
    }
}

pub(super) fn associate(
    source: &FileSource,
    ext: &str,
    root: &DocumentResources,
    info: &mut Photo,
    cancel: &AtomicBool,
) -> Result<Option<ImageThumbnail>, String> {
    let path = source.path();
    let Some((directory, base)) = resource_directory(path, ext).zip(path.file_stem()) else {
        return Ok(None);
    };
    let mut folder = Folder {
        dir: root.directory_reference(".").map_err(|e| e.to_string())?,
        path: directory,
        checked: vec![],
    };
    let name = match original(&folder.dir, base, cancel) {
        Ok(name) => name,
        Err(reason) => {
            info.original = reason.into();
            return Ok(None);
        }
    };
    let Some(mut file) = folder.open(&name) else {
        info.original = "Original unavailable".into();
        return Ok(None);
    };
    info.original = name.to_string_lossy().into_owned();
    let (orientation, header) = metadata(&file);
    if !header.rows.is_empty() {
        info.compare("Original EXIF".into(), &header);
    }
    let image = thumbnail::decode_source(&mut file, Path::new(&name), 1024, orientation, cancel);
    folder.compare(Path::new(&name), source, info, cancel);
    for observed in folder.checked {
        observed.check()?;
    }
    Ok(image)
}

fn metadata(file: &File) -> (u8, Record) {
    let mut header = Record::default();
    let Ok(size) = file.metadata().map(|m| m.len().min(2 << 20) as usize) else {
        return (1, header);
    };
    let mut bytes = vec![0; size];
    if file.read_exact_at(&mut bytes, 0).is_err() {
        return (1, header);
    }
    let Ok(meta) = exif::Reader::new().read_from_container(&mut Cursor::new(bytes)) else {
        return (1, header);
    };
    let orientation = meta
        .get_field(exif::Tag::Orientation, exif::In::PRIMARY)
        .and_then(|f| f.value.get_uint(0))
        .unwrap_or(1);
    for field in meta.fields().filter(|f| f.ifd_num == exif::In::PRIMARY) {
        let name = field.tag.to_string();
        if super::comparable(&name).is_some() {
            header.push(&name, &field.display_value().to_string(), "EXIF");
        }
    }
    (orientation as u8, header)
}
