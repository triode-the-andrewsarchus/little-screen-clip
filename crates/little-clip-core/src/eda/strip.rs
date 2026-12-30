//! Retain only the summary and pixels of self-contained layouts and fabrication files.
//! Files that can depend on sibling resources keep the scoped preview path.

use super::{EdaFormat, MAX_BYTES, check_cancelled, fabrication, foreign};
use std::{
    ffi::OsString,
    os::unix::fs::FileExt,
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};

/// A self-contained board thumbnail without import geometry or file handles.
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
    use crate::{
        file_source::{ReadCheck, read_held_snapshot},
        preview_cache::Cache,
    };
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
        let (bytes, _) = read_held_snapshot(&mut file, MAX_BYTES).map_err(|e| e.to_string())?;
        source.check_file(&file)?;
        check_cancelled(cancel, "EDA read cancelled")?;
        BoardStrip::render(path, &bytes, size, cancel)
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
    fn render(
        path: &Path,
        bytes: &[u8],
        size: [u32; 2],
        cancel: &AtomicBool,
    ) -> Result<(Self, usize), String> {
        let doc = match foreign::overview(path, bytes, false, cancel)? {
            Some(board) => board,
            None => super::parse_bytes(path, bytes, cancel)?,
        };
        let summary = doc.strip_summary();
        let image = doc.render_thumbnail(size, cancel).ok();
        let cost = size_of::<BoardStrip>()
            + summary.headline.capacity()
            + summary.specs.capacity()
            + summary.detail.capacity()
            + image
                .as_ref()
                .map_or(0, |img| img.premultiplied_rgba.capacity());
        Ok((BoardStrip { summary, image }, cost))
    }
}
