//! Bounded batches of neighboring notebook thumbnails. The host picks a
//! contiguous run of visible pages and can retry them separately on error.
use super::{MAX_OUTPUT, SourceKind, index, invoke, page_dimensions, prepare_page};
use crate::{
    ImageThumbnail,
    file_source::ReadCheck,
    kernel_interface::DocumentResources,
    notebook::xournal::{self, Background},
    preview_cache::Cache,
};
use std::{
    fs::File,
    io::Seek,
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};

#[derive(Clone, Copy, serde::Deserialize, serde::Serialize)]
pub(super) enum Kind {
    Inline,
    Xournal,
}

#[derive(Clone)]
struct Pages {
    images: Vec<ImageThumbnail>,
    backgrounds: Vec<Background>,
}

impl Pages {
    fn current(&self, path: &Path) -> bool {
        self.backgrounds.is_empty()
            || DocumentResources::new(path)
                .is_ok_and(|dir| self.backgrounds.iter().all(|b| b.current(&dir)))
    }

    fn cost(&self) -> usize {
        self.images.capacity() * size_of::<ImageThumbnail>()
            + self
                .images
                .iter()
                .map(|image| image.premultiplied_rgba.capacity())
                .sum::<usize>()
            + self.backgrounds.capacity() * size_of::<Background>()
            + self.backgrounds.iter().map(Background::cost).sum::<usize>()
    }
}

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
/// Rechecks external Xournal background identities before reusing their pixels.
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
    static PAGES: Cache<(usize, usize, u32), Pages> = Cache::new(16 << 20);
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
    let result = if let Some(kind) = book.strip {
        let group = PAGES.load_checked(
            &source,
            (first, count, edge),
            cancel,
            |pages| pages.current(source.path()),
            || {
                let pages = match kind {
                    Kind::Xournal => request_paper(&file, first, count, edge, cancel)?,
                    Kind::Inline => Pages {
                        images: request_pages(&file, first, count, edge, cancel)?,
                        backgrounds: Vec::new(),
                    },
                };
                let bytes = pages.cost();
                Ok((pages, bytes))
            },
        )?;
        Arc::unwrap_or_clone(group).images
    } else {
        request_pages(&file, first, count, edge, cancel)?
    };
    source.check_file(&file)?;
    Ok(result)
}

fn request_paper(
    file: &File,
    first: usize,
    count: usize,
    edge: u32,
    cancel: &AtomicBool,
) -> Result<Pages, String> {
    let packet = invoke(file, &format!("paper-{count}"), first, edge, cancel)?;
    let (header, data) = split_record(&packet)?;
    // At most one resource per page. Relative names are stored as Unix bytes.
    if header.len() > count * 20_000 {
        return Err("Notebook attachment list exceeds the byte limit".into());
    }
    let backgrounds: Vec<Background> =
        serde_json::from_slice(header).map_err(|error| error.to_string())?;
    if backgrounds.len() > count {
        return Err("Unexpected notebook attachment count".into());
    }
    Ok(Pages {
        images: unpack(data, count, edge, cancel)?,
        backgrounds,
    })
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
        let (png, rest) = split_record(packet)?;
        images.push(decode(png, edge)?);
        packet = rest;
    }
    if !packet.is_empty() {
        return Err("Extra notebook thumbnail bytes".into());
    }
    Ok(images)
}

fn split_record(packet: &[u8]) -> Result<(&[u8], &[u8]), String> {
    let (header, rest) = packet
        .split_first_chunk::<4>()
        .ok_or("Missing notebook record")?;
    rest.split_at_checked(u32::from_le_bytes(*header) as usize)
        .ok_or_else(|| "Truncated notebook record".into())
}

fn append(output: &mut Vec<u8>, bytes: &[u8]) -> Result<(), String> {
    if output.len() + 4 + bytes.len() > MAX_OUTPUT {
        return Err("Notebook thumbnails exceed the worker output limit".into());
    }
    output.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    output.extend_from_slice(bytes);
    Ok(())
}

pub(super) fn render_paper(
    input: &mut File,
    first: usize,
    count: usize,
    edge: u32,
) -> Result<Vec<u8>, String> {
    validate(first, count, edge)?;
    let (images, backgrounds) = super::prepare_xournal(input, |input, source, cancel| {
        xournal::render_run(input, source, first..=first + count - 1, edge, cancel)
    })?;
    let mut output = Vec::new();
    append(
        &mut output,
        &serde_json::to_vec(&backgrounds).map_err(|error| error.to_string())?,
    )?;
    for png in images {
        append(&mut output, &png)?;
    }
    Ok(output)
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
        append(&mut output, &png)?;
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
