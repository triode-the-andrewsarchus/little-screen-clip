use little_clip_core::{file_format::lowercase_extension, geography::basemap};
use std::{fs::File, os::unix::fs::FileExt, path::Path};

/// A few kilobytes of positioned reads suffice to distinguish GeoTIFF from
/// an ordinary photograph. Neither the primary image nor any tag payload is read.
pub fn identify(file: &File, path: &Path, len: usize) -> Option<&'static str> {
    let ext = lowercase_extension(path)?;
    match ext.as_ref() {
        "tif" | "tiff" | "geotiff" | "geotif" | "cog" => {
            directory(len, |out, offset| file.read_exact_at(out, offset))?
                .geo
                .then_some("geotiff")
        }
        "hgt" if matches!(len, 2_884_802 | 25_934_402) => {
            basemap::parse_hgt_name(path.file_stem()?.to_str()?)?;
            Some("srtm")
        }
        "asc" | "grd" | "img" | "bt" => {
            let mut head = [0; 192];
            let head = &mut head[..len.min(192)];
            file.read_exact_at(head, 0).ok()?;
            format(&ext, head)
        }
        _ => None,
    }
}

fn format(ext: &str, head: &[u8]) -> Option<&'static str> {
    let tag = match ext {
        "img" if head.starts_with(b"EHFA_HEADER_TAG\0") => "gdal-hfa",
        "bt" if head.starts_with(b"binterr1.") => "gdal-bt",
        "grd" if head.starts_with(b"DSAA") => "gdal-gsag",
        "grd" if head.starts_with(b"DSBB") => "gdal-gsbg",
        "grd" if head.starts_with(b"DSRB") => "gdal-gs7bg",
        "asc" | "grd" if grid_header(head) => "arcgrid",
        _ => return None,
    };
    Some(tag)
}

fn grid_header(head: &[u8]) -> bool {
    let mut fields = head
        .split(u8::is_ascii_whitespace)
        .filter(|v| !v.is_empty());
    fields
        .next()
        .is_some_and(|v| v.eq_ignore_ascii_case(b"ncols"))
        && fields
            .nth(1)
            .is_some_and(|v| v.eq_ignore_ascii_case(b"nrows"))
}

#[derive(Default)]
pub(super) struct Directory {
    geo: bool,
    pub photo: Option<(u64, u16)>,
}

pub(super) fn directory(
    len: usize,
    mut read: impl FnMut(&mut [u8], u64) -> std::io::Result<()>,
) -> Option<Directory> {
    let mut header = [0; 16];
    read(&mut header, 0).ok()?;
    let little = match &header[..2] {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let number = |field: &[u8]| integer(field, little);
    let (offset, size, stride) = match number(&header[2..4]) {
        42 => (number(&header[4..8]), 2, 12),
        43 if number(&header[4..6]) == 8 => (number(&header[8..]), 8, 20),
        _ => return None,
    };
    let mut count = [0; 8];
    read(&mut count[..size], offset).ok()?;
    let count = usize::try_from(number(&count[..size])).ok()?.min(2048);
    let start = offset.checked_add(size as u64)?;
    if start.checked_add((count * stride) as u64)? > len as u64 {
        return None;
    }
    let mut entries = vec![0; count * stride];
    read(&mut entries, start).ok()?;
    Some(entries_info(&entries, start, stride, little))
}

fn integer(field: &[u8], little: bool) -> u64 {
    let mut n = 0u64;
    for (i, b) in field.iter().enumerate() {
        let shift = if little { i } else { field.len() - 1 - i };
        n |= u64::from(*b) << (shift * 8);
    }
    n
}

fn entries_info(entries: &[u8], start: u64, stride: usize, little: bool) -> Directory {
    let number = |field: &[u8]| integer(field, little);
    let mut result = Directory::default();
    for (index, v) in entries.chunks_exact(stride).enumerate() {
        let at = stride / 2 + 2;
        match number(&v[..2]) {
            33550 | 33922 | 34264 | 34735 | 42113 => result.geo = true,
            262 if number(&v[2..4]) == 3 && number(&v[4..at]) == 1 => {
                let byte = start + (index * stride + at + usize::from(!little)) as u64;
                result.photo = Some((byte, number(&v[at..at + 2]) as u16));
            }
            _ => {}
        }
    }
    result
}
