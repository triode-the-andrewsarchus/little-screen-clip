use super::*;
use little_clip_core::{image_document, kra_image, psd_image, xcf_image};
use std::collections::{BTreeSet, HashSet};

// Keep the cheap offset-based inventory for large documents. Small, complete
// files can also expose per-layer records without decoding the saved composite.
pub(super) fn metadata(
    file: &File,
    ext: &str,
    out: &mut Summary,
) -> Result<image_document::Inventory, String> {
    if matches!(ext, "kra" | "ora") {
        let doc = kra_image::inspect_file(file)?;
        details(&doc, out);
        return Ok(doc.into());
    }
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    let bytes = prefix(file, 2 << 20)?;
    let full = size == bytes.len() as u64;
    if ext == "xcf" {
        if full && let Ok(doc) = xcf_image::inspect(&bytes) {
            details(&doc, out)
        }
        return xcf_image::inventory(&bytes, size);
    }
    photoshop(file, &bytes, full, out)
}

fn photoshop(
    file: &File,
    bytes: &[u8],
    full: bool,
    out: &mut Summary,
) -> Result<image_document::Inventory, String> {
    let info = psd_image::inventory(file)?;
    if let Some((w, h)) = info.dimensions
        && let Some(props) = psd_image::print_resources(bytes)
    {
        if let Some((x, y)) = props.dpi {
            photo::print_size(out, w, h, x, y);
        }
        out.flag(Field::ClippingPath, props.clipping_path);
        out.flag(Field::HasProfile, props.profile.is_some());
        if let Some(icc) = props.profile {
            raster::profile(icc, out)
        }
    }
    if let Some(h) = bytes.get(12..14) {
        out.number(Field::Channels, u16::from_be_bytes([h[0], h[1]]))
    }
    if full && let Ok(doc) = psd_image::inspect(bytes) {
        details(&doc, out)
    }
    Ok(info)
}

fn details(doc: &image_document::Summary, out: &mut Summary) {
    if let Some((x, y)) = doc.dpi {
        photo::print_size(out, doc.dimensions.0, doc.dimensions.1, x, y)
    }
    if let Some(name) = &doc.profile {
        out.text(Field::Icc, name)
    }
    let modes = doc
        .layers
        .iter()
        .map(|l| l.blend_name())
        .filter(|x| !x.is_empty())
        .collect::<BTreeSet<_>>();
    out.text(
        Field::BlendModes,
        modes.into_iter().take(20).collect::<Vec<_>>().join(", "),
    );
    out.number(Field::Paths, doc.paths);
    out.number(
        Field::MaskLayers,
        doc.layers.iter().filter(|l| l.vector_mask).count(),
    )
}

// Walk only linked top-level directories. Never follow sub-IFDs into thumbnails,
// EXIF, or strip/tile data. Do not publish a partial count on truncation or cycles.
pub(super) fn pages(file: &File, cancel: &AtomicBool) -> Option<usize> {
    let mut header = [0; 8];
    file.read_exact_at(&mut header, 0).ok()?;
    let little = match &header[..2] {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let word = |pos, n: usize| {
        let mut raw = [0; 8];
        if little {
            file.read_exact_at(&mut raw[..n], pos).ok()?;
            Some(u64::from_le_bytes(raw))
        } else {
            file.read_exact_at(&mut raw[8 - n..], pos).ok()?;
            Some(u64::from_be_bytes(raw))
        }
    };
    let (offset, length, record) = match word(2, 2)? {
        42 => (4, 2, 12),
        43 if word(4, 2) == Some(8) && word(6, 2) == Some(0) => (8, 8, 20),
        _ => return None,
    };
    directory_count(word, offset, length, record, cancel)
}

fn directory_count(
    word: impl Fn(u64, usize) -> Option<u64>,
    offset: usize,
    length: usize,
    record: u64,
    cancel: &AtomicBool,
) -> Option<usize> {
    let mut seen = HashSet::new();
    let mut pos = word(offset as u64, offset)?;
    while pos != 0 {
        if cancel.load(Ordering::Relaxed) || seen.len() == 2048 || !seen.insert(pos) {
            return None;
        }
        let n = word(pos, length)?;
        let next = pos
            .checked_add(length as u64)?
            .checked_add(n.checked_mul(record)?)?;
        pos = word(next, offset)?
    }
    (!seen.is_empty()).then_some(seen.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tiff_skips_pixels_and_rejects_cycles() {
        let file = tempfile::tempfile().unwrap();
        let token = AtomicBool::new(false);
        file.write_all_at(b"II*\0\x08\0\0\0\x01\0", 0).unwrap();
        file.write_all_at(&30000u32.to_le_bytes(), 22).unwrap();
        assert_eq!(pages(&file, &token), None);
        file.write_all_at(&[0; 6], 30000).unwrap();
        assert_eq!(pages(&file, &token), Some(2));
        file.write_all_at(&8u32.to_le_bytes(), 30002).unwrap();
        assert_eq!(pages(&file, &token), None);
    }
}
