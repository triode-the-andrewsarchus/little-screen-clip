//! Retain only the summary and pixels of self-contained layouts and fabrication files.
//! Files that can depend on sibling resources keep the scoped preview path.

use super::{EdaFormat, MAX_BYTES, check_cancelled, fabrication, foreign};
use crate::{
    file_source::{FileSource, ReadCheck, read_held_snapshot},
    preview_cache::Cache,
};
use std::{
    ffi::OsString,
    os::unix::fs::FileExt,
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};

/// A self-contained board thumbnail without import geometry or file handles.
#[derive(Clone)]
pub struct BoardStrip {
    /// Compact description of the imported layers, parts and routing.
    pub summary: super::StripSummary,
    /// The saved overview, if the design has drawable geometry.
    pub image: Option<crate::ImageThumbnail>,
}

/// Reuses only recognized, single-source board imports. Unrelated files with
/// an overlapping suffix still take the ordinary, companion-aware path.
///
/// # Errors
/// Propagates source changes, cancellation and import failures.
pub fn read_board_strip(
    path: &Path,
    size: [u32; 2],
    cancel: &AtomicBool,
) -> Result<Option<Arc<BoardStrip>>, String> {
    static CACHE: Cache<(OsString, [u32; 2]), BoardStrip> = Cache::new(8 << 20);
    let standalone = matches!(
        EdaFormat::extension_hint(path),
        Some(
            EdaFormat::Gerber
                | EdaFormat::Excellon
                | EdaFormat::KicadPcb
                | EdaFormat::KicadFootprint
        )
    );
    let gbr = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("gbr"));
    if !standalone && !gbr && !super::import_candidate(path) {
        return Ok(None);
    }
    check_cancelled(cancel, "EDA read cancelled")?;
    let (mut file, source) = ReadCheck::default().open(path, None, cancel)?;
    if !standalone && !board_header(&file, path, gbr).map_err(|e| e.to_string())? {
        return Ok(None);
    }
    let key = (path.file_name().unwrap_or_default().to_owned(), size);
    let strip = CACHE.load(&source, key, cancel, || {
        let value = BoardStrip::from_file(path, &mut file, &source, size, cancel)?;
        let cost = value.retained_bytes();
        Ok((value, cost))
    })?;
    source.check_file(&file)?;
    Ok(Some(strip))
}

fn board_header(file: &std::fs::File, path: &Path, gbr: bool) -> std::io::Result<bool> {
    let mut prefix = [0; 8192];
    let n = file.read_at(&mut prefix, 0)?;
    let head = &prefix[..n];
    Ok(if gbr {
        super::is_gerber_gbr_bytes(head)
    } else {
        foreign::detect(path, head).is_some() || fabrication::detect(path, head).is_some()
    })
}

impl BoardStrip {
    fn from_file(
        path: &Path,
        file: &mut std::fs::File,
        source: &FileSource,
        size: [u32; 2],
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let (bytes, _) = read_held_snapshot(file, MAX_BYTES).map_err(|e| e.to_string())?;
        source.check_file(file)?;
        check_cancelled(cancel, "EDA read cancelled")?;
        // Only these importers receive a private, fixed name and a complete
        // snapshot. Gerber, for example, infers layer roles from file names.
        static IMPORTS: Cache<(&str, &str, [u32; 2]), BoardStrip> = Cache::new(4 << 20);
        let draw = || Self::render(path, &bytes, size, cancel);
        if let Some(ext) = foreign::extension(path)
            && let Some(family) = foreign::detect(path, &bytes)
        {
            let imported = IMPORTS.render(&bytes, (family, ext, size), cancel, || {
                let strip = draw()?;
                let cost = strip.retained_bytes();
                Ok((strip, cost))
            })?;
            // Each source revision still owns its own published strip.
            Ok(Arc::unwrap_or_clone(imported))
        } else {
            draw()
        }
    }

    fn render(
        path: &Path,
        bytes: &[u8],
        size: [u32; 2],
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let doc = match foreign::overview(path, bytes, false, cancel)? {
            Some(board) => board,
            None => super::parse_bytes(path, bytes, cancel)?,
        };
        let summary = doc.strip_summary();
        let image = doc.render_thumbnail(size, cancel).ok();
        Ok(BoardStrip { summary, image })
    }

    fn retained_bytes(&self) -> usize {
        let Self { summary, image } = self;
        size_of::<BoardStrip>()
            + summary.headline.capacity()
            + summary.specs.capacity()
            + summary.detail.capacity()
            + image
                .as_ref()
                .map_or(0, |img| img.premultiplied_rgba.capacity())
    }
}
