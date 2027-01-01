//! Offline previews of guarded publications and archive members.
use super::{Preview, Summary};
use clip_file_formats::{
    archive_preview::{comic_page_name, header, member_path, run_reader},
    ebook::Book,
};
use little_clip_core::{
    ImageThumbnail,
    file_inventory::format_size,
    file_source::{ReadCheck, read_held_snapshot},
    item::{image_reader, raster_preview_limits},
    natural_sort::natural_cmp,
    zip_content,
};
use std::{
    collections::BTreeSet,
    fs::File,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

const ARCHIVE_LIMIT: u64 = 512 << 20;
const BOOK_LIMIT: usize = 64 << 20;
const COVER_LIMIT: usize = 32 << 20;

#[derive(Clone, Copy)]
enum Format {
    Book,
    Zip { comic: bool },
    Packed { kind: &'static str, comic: bool },
    Stream(&'static str),
}

impl Format {
    fn for_path(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        if extension != "cab" && little_clip_core::file_format::inspection_extension(path).is_some()
        {
            return None;
        }
        let nested_tar = path
            .file_stem()
            .and_then(|stem| Path::new(stem).extension())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("tar"));
        let (kind, comic) = match extension.as_str() {
            "epub" | "fb2" => return Some(Self::Book),
            "zip" | "cbz" => {
                return Some(Self::Zip {
                    comic: extension == "cbz",
                });
            }
            "7z" => ("7z", false),
            "rar" => ("rar", false),
            "cab" => ("cab", false),
            "cpio" => ("cpio", false),
            "lha" | "lzh" => ("lha", false),
            "tar" => ("tar", false),
            "tgz" => ("tgz", false),
            "tbz" | "tbz2" => ("tbz2", false),
            "txz" => ("txz", false),
            "tzst" => ("tzst", false),
            "gz" if nested_tar => ("tgz", false),
            "bz2" if nested_tar => ("tbz2", false),
            "xz" if nested_tar => ("txz", false),
            "zst" if nested_tar => ("tzst", false),
            "gz" => return Some(Self::Stream("gz")),
            "bz2" => return Some(Self::Stream("bz2")),
            "xz" => return Some(Self::Stream("xz")),
            "zst" => return Some(Self::Stream("zst")),
            "cb7" => ("7z", true),
            "cbr" => ("rar", true),
            "cbt" => ("tar", true),
            _ => return None,
        };
        Some(Self::Packed { kind, comic })
    }
}

pub(super) fn candidate(path: &Path) -> bool {
    Format::for_path(path).is_some()
}

pub(super) fn load(path: &Path, cancel: &AtomicBool) -> Option<Preview> {
    let format = Format::for_path(path)?;
    let (mut file, source) = ReadCheck::default().open(path, None, cancel).ok()?;
    let title = path.file_name()?.to_string_lossy();
    let preview = match format {
        Format::Book => book(&mut file, path, &title),
        Format::Zip { comic } => zip(&file, &title, comic, cancel),
        Format::Packed { kind, comic } => packed(&file, kind, &title, comic, cancel),
        Format::Stream(kind) => stream(&file, kind, &title, path, cancel),
    }?;
    source.check_file(&file).ok()?;
    source.check().ok()?;
    (!cancel.load(Ordering::Relaxed)).then_some(preview)
}

fn raster(bytes: &[u8]) -> Option<Preview> {
    let mut reader = image_reader(bytes, None).ok()?;
    reader.limits(raster_preview_limits());
    let image = reader.decode().ok()?.thumbnail(320, 220).into_rgba8();
    Some(Preview::thumbnail(ImageThumbnail::from_rgba(image)))
}

fn book(file: &mut File, path: &Path, fallback: &str) -> Option<Preview> {
    let (bytes, _) = read_held_snapshot(file, BOOK_LIMIT).ok()?;
    let fiction = path.extension()?.eq_ignore_ascii_case("fb2");
    let book = if fiction {
        Book::fiction_book(&bytes)
    } else {
        Book::parse(bytes)
    }
    .ok()?;
    if let Some(cover) = &book.cover
        && let Ok(bytes) = book.image(cover)
        && let Some(preview) = raster(&bytes)
    {
        return Some(preview);
    }
    let title = if book.title.trim().is_empty() {
        fallback
    } else {
        &book.title
    };
    let kind = if fiction { "FictionBook" } else { "EPUB" };
    let mut summary = Summary::new(title, format!("{kind} · {} chapters", book.chapters.len()));
    if !book.authors.is_empty() {
        summary.row("Author", book.authors.join(", "));
    }
    for chapter in book.chapters.iter().take(5) {
        summary.row("Chapter", &chapter.title);
    }
    Some(Preview::Summary(summary))
}

struct Member {
    ordinal: usize,
    name: String,
    directory: bool,
    size: u64,
}

impl Member {
    fn new(ordinal: usize, name: &str, directory: bool, size: u64) -> Result<Option<Self>, String> {
        Ok(member_path(name)?.map(|name| Self {
            ordinal,
            name,
            directory,
            size,
        }))
    }
}

fn archive_preview(
    title: &str,
    mut members: Vec<Member>,
    comic: bool,
    read: impl FnOnce(&Member) -> Option<Vec<u8>>,
) -> Option<Preview> {
    let mut names = BTreeSet::new();
    if !members.iter().all(|member| names.insert(&member.name)) {
        return None;
    }
    if comic {
        members.retain(|entry| !entry.directory && comic_page_name(&entry.name));
        members.sort_by(|left, right| natural_cmp(&left.name, &right.name));
        if let Some(first) = members.first()
            && first.size <= COVER_LIMIT as u64
            && let Some(preview) = read(first).as_deref().and_then(raster)
        {
            return Some(preview);
        }
        if members.is_empty() {
            return None;
        }
    }
    let kind = if comic {
        "Comic pages"
    } else {
        "Archive members"
    };
    let mut summary = Summary::new(title, format!("{kind} · {}", members.len()));
    for member in members.iter().take(6) {
        let label = if member.directory {
            "Folder".into()
        } else {
            format_size(member.size)
        };
        summary.row(label, &member.name);
    }
    Some(Preview::Summary(summary))
}

fn zip(file: &File, title: &str, comic: bool, cancel: &AtomicBool) -> Option<Preview> {
    let limit = if comic { 2 << 30 } else { ARCHIVE_LIMIT };
    let mut archive = zip_content::archive_file(file.try_clone().ok()?, limit).ok()?;
    let mut members = Vec::new();
    for ordinal in 0..archive.len() {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let entry = archive.by_index_raw(ordinal).ok()?;
        let mode = entry.unix_mode().unwrap_or(0) & 0o170000;
        if entry.is_symlink() || !matches!(mode, 0 | 0o100000 | 0o040000) {
            continue;
        }
        let name = entry.name().ok()?;
        if let Some(member) = Member::new(
            ordinal,
            &name,
            entry.is_dir() || mode == 0o040000,
            entry.size(),
        )
        .ok()?
        {
            members.push(member);
        }
    }
    archive_preview(title, members, comic, |member| {
        let name = archive
            .by_index_raw(member.ordinal)
            .ok()?
            .name()
            .ok()?
            .into_owned();
        zip_content::entry(&mut archive, &name, COVER_LIMIT).ok()
    })
}

fn packed(
    file: &File,
    kind: &str,
    title: &str,
    comic: bool,
    cancel: &AtomicBool,
) -> Option<Preview> {
    let output = run_reader(file, kind, "none", 0, cancel).ok()?;
    let mut bytes = output.as_slice();
    let mut members = Vec::new();
    while !bytes.is_empty() {
        let (name, directory, size) = header(&mut bytes).ok()?;
        members.push(Member::new(members.len(), &name, directory, size).ok()??);
    }
    archive_preview(title, members, comic, |member| {
        let output =
            run_reader(file, kind, &member.ordinal.to_string(), COVER_LIMIT, cancel).ok()?;
        Some(selected_member(&output, member)?.to_vec())
    })
}

fn selected_member<'a>(mut reply: &'a [u8], member: &Member) -> Option<&'a [u8]> {
    for _ in 0..member.ordinal {
        header(&mut reply).ok()?;
    }
    let (name, directory, size) = header(&mut reply).ok()?;
    if directory || member_path(&name).ok()?? != member.name || size != member.size {
        return None;
    }
    reply.get(..usize::try_from(size).ok()?)
}

fn stream(
    file: &File,
    kind: &str,
    title: &str,
    path: &Path,
    cancel: &AtomicBool,
) -> Option<Preview> {
    let output = run_reader(file, kind, "none", 0, cancel).ok()?;
    let mut bytes = output.as_slice();
    let (_, _, size) = header(&mut bytes).ok()?;
    let mut summary = Summary::new(title, "Compressed stream");
    summary.row("Contents", path.file_stem()?.to_string_lossy());
    summary.row("Decoded", format_size(size));
    Some(Preview::Summary(summary))
}

#[cfg(test)]
mod tests;
