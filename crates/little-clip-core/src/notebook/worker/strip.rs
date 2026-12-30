//! Bounded batches of neighboring notebook thumbnails. The host picks a
//! contiguous run of visible pages and can retry them separately on error.
use super::{MAX_OUTPUT, SourceKind, index, invoke, page_dimensions, prepare_page};
use crate::{ImageThumbnail, file_source::ReadCheck, preview_cache::Cache};
use std::{
    fs::File,
    io::Seek,
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};

fn validate(first: usize, count: usize, edge: u32) -> Result<(), String> {
    if !(1..=4096).contains(&first)
        || !(1..=8).contains(&count)
        || first + count > 4097
        || !(1..=1024).contains(&edge)
        || (count > 1 && edge > 256)
    {
        return Err("Notebook strip is outside the supported range".into());
    }
    Ok(())
}

/// Returns up to eight consecutive thumbnails, starting at a 1-based page.
/// External Xournal backgrounds require a fresh guarded read on every visit.
///
/// # Errors
/// Rejects invalid ranges, unsupported input, changed sources, cancelled
/// requests or an incomplete/malformed worker response.
pub fn thumbnails(
    path: &Path,
    first: usize,
    count: usize,
    edge: u32,
    cancel: &AtomicBool,
) -> Result<Vec<ImageThumbnail>, String> {
    static PAGES: Cache<(usize, usize, u32), Vec<ImageThumbnail>> = Cache::new(16 << 20);
    validate(first, count, edge)?;
    let (file, source) = ReadCheck::default().open(path, None, cancel)?;
    let catalog = index(&source, &file, cancel)?;
    let book = catalog
        .as_ref()
        .as_ref()
        .ok_or("Unrecognized notebook header")?;
    if first + count - 1 > book.info.pages.len() {
        return Err("Page is outside the notebook".into());
    }
    let render = || request_pages(&file, first, count, edge, cancel);
    let result = if book.self_contained {
        let group = PAGES.load(&source, (first, count, edge), cancel, || {
            let images = render()?;
            let bytes = images
                .iter()
                .map(|image| image.premultiplied_rgba.capacity())
                .sum();
            Ok((images, bytes))
        })?;
        Arc::unwrap_or_clone(group)
    } else {
        render()?
    };
    source.check_file(&file)?;
    Ok(result)
}

fn request_pages(
    file: &File,
    first: usize,
    count: usize,
    edge: u32,
    cancel: &AtomicBool,
) -> Result<Vec<ImageThumbnail>, String> {
    // The ordinary single-page command remains usable with older helpers.
    if count == 1 {
        let bytes = invoke(file, "page", first, edge, cancel)?;
        return decode(&bytes, edge).map(|image| vec![image]);
    }
    let packet = invoke(file, &format!("strip-{count}"), first, edge, cancel)?;
    unpack(&packet, count, edge, cancel)
}

fn decode(png: &[u8], edge: u32) -> Result<ImageThumbnail, String> {
    page_dimensions(png, edge)?;
    ImageThumbnail::generate_with_mime(png, Some("image/png"), edge, edge)
        .ok_or_else(|| "Could not decode notebook thumbnail".into())
}

fn unpack(
    mut packet: &[u8],
    count: usize,
    edge: u32,
    cancel: &AtomicBool,
) -> Result<Vec<ImageThumbnail>, String> {
    let mut images = Vec::with_capacity(count);
    for _ in 0..count {
        super::super::check_cancel(cancel)?;
        let (header, rest) = packet
            .split_first_chunk::<4>()
            .ok_or("Missing notebook thumbnail")?;
        let len = u32::from_le_bytes(*header) as usize;
        let (png, rest) = rest
            .split_at_checked(len)
            .ok_or("Truncated notebook thumbnail")?;
        images.push(decode(png, edge)?);
        packet = rest;
    }
    if !packet.is_empty() {
        return Err("Extra notebook thumbnail bytes".into());
    }
    Ok(images)
}

pub(super) fn render(
    input: &mut File,
    kind: SourceKind,
    first: usize,
    count: usize,
    edge: u32,
) -> Result<Vec<u8>, String> {
    validate(first, count, edge)?;
    let mut output = Vec::new();
    for page in first..first + count {
        input.rewind().map_err(|error| error.to_string())?;
        let (png, _, _) = prepare_page(input, kind, page, edge)?;
        if output.len() + 4 + png.len() > MAX_OUTPUT {
            return Err("Notebook thumbnails exceed the worker output limit".into());
        }
        output.extend_from_slice(&(png.len() as u32).to_le_bytes());
        output.extend_from_slice(&png);
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_bound_both_endpoints_and_reserve_large_edges_for_single_page_hovers() {
        assert!(validate(4089, 8, 256).is_ok());
        assert!(validate(4096, 1, 1024).is_ok());
        for (first, count, edge) in [
            (0, 1, 128),
            (1, 0, 128),
            (1, 9, 128),
            (4090, 8, 128),
            (1, 8, 257),
            (1, 1, 1025),
            (1, 1, 0),
            (usize::MAX, 1, 128),
        ] {
            assert!(validate(first, count, edge).is_err());
        }
    }

    #[test]
    fn page_packets_require_exact_count_dimensions_and_complete_images() {
        let token = AtomicBool::new(false);
        let scratch = tempfile::NamedTempFile::new().unwrap();
        let mut file = scratch.reopen().unwrap();
        use std::io::Write;
        file.write_all(
            br#"<xournal><page width="80" height="40"/><page width="20" height="60"/></xournal>"#,
        )
        .unwrap();
        let mut packet = render(&mut file, SourceKind::Xournal, 1, 2, 64).unwrap();
        let pages = unpack(&packet, 2, 64, &token).unwrap();
        assert_eq!((pages[0].width, pages[0].height), (64, 32));
        assert_eq!((pages[1].width, pages[1].height), (21, 64));
        assert!(unpack(&packet, 1, 64, &token).is_err());
        assert!(unpack(&packet, 2, 32, &token).is_err());
        assert!(unpack(&packet, 2, 64, &AtomicBool::new(true)).is_err());
        packet.pop();
        assert!(unpack(&packet, 2, 64, &token).is_err());
        assert!(unpack(&[255; 4], 1, 128, &token).is_err());
    }
}
