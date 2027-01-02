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
    pub size: [u32; 2],
    pub bands: Option<usize>,
    pub photo: Option<(u64, u16)>,
    keys: Option<(u64, usize, bool)>,
}

impl Directory {
    pub fn epsg(&self, file: &File) -> Option<u16> {
        let (position, count, little) = self.keys?;
        position.checked_add(count as u64 * 2)?;
        let mut bytes = vec![0; count * 2];
        file.read_exact_at(&mut bytes, position).ok()?;
        let keys = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| integer(b, little) as u16)
            .collect::<Vec<_>>();
        super::tiff::epsg(&keys)
    }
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
        let tag = number(&v[..2]);
        match tag {
            256 | 257 | 277 if number(&v[4..at]) == 1 => {
                let n = match number(&v[2..4]) {
                    3 => number(&v[at..at + 2]),
                    4 => number(&v[at..at + 4]),
                    16 if stride == 20 => number(&v[at..at + 8]),
                    _ => continue,
                };
                let Ok(n) = u32::try_from(n) else { continue };
                if tag == 277 {
                    result.bands = Some(n as usize);
                } else {
                    result.size[(tag - 256) as usize] = n;
                }
            }
            34735 if number(&v[2..4]) == 3 => {
                result.geo = true;
                let count = number(&v[4..at]);
                if (8..=32768).contains(&count) {
                    result.keys = Some((number(&v[at..]), count as usize, little));
                }
            }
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

// ERDAS Imagine's standard EHFA entries contain a sibling, child and
// data offset. Only follow the root's own Eimg_Layer entries. Never open
// a referenced spill file or traverse overviews. See GDAL frmts/hfa/
// hfaentry.cpp (entry layout) and hfaopen.cpp (layer dictionary).
pub(super) fn imagine(file: &File) -> Option<([u32; 2], usize)> {
    let at = |position: u64| {
        let mut b = [0; 4];
        file.read_exact_at(&mut b, position).ok()?;
        Some(u64::from(u32::from_le_bytes(b)))
    };
    let header = at(16)?;
    let root = at(header + 8)?;
    let mut next = at(root + 12)?;
    let mut size = None;
    let mut bands = 0;
    let mut visited = std::collections::HashSet::new();
    while next != 0 {
        if visited.len() >= 256 || !visited.insert(next) {
            return None;
        }
        let mut entry = [0; 120];
        file.read_exact_at(&mut entry, next).ok()?;
        next = integer(&entry[..4], true);
        if !entry[88..].starts_with(b"Eimg_Layer\0") {
            continue;
        }
        if integer(&entry[20..24], true) < 8 {
            return None;
        }
        let dims = grid_size(file, integer(&entry[16..20], true))?;
        if size.is_some_and(|prev| prev != dims) {
            return None;
        }
        size = Some(dims);
        bands += 1;
    }
    Some((size?, bands))
}

pub(super) fn grid_size(file: &File, offset: u64) -> Option<[u32; 2]> {
    if offset == 0 {
        return None;
    }
    let mut b = [0; 8];
    file.read_exact_at(&mut b, offset).ok()?;
    let w = integer(&b[..4], true) as u32;
    let h = integer(&b[4..], true) as u32;
    (w > 0 && h > 0 && w <= i32::MAX as u32 && h <= i32::MAX as u32).then_some([w, h])
}
