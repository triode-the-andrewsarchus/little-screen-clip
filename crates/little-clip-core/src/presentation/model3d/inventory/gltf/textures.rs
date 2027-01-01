//! Sum one RGBA8 level per stored image, without following URIs or reading
//! pixel data. Unknown or partial sets have no estimate.
use super::{AtomicBool, File, Manifest, Ordering, Value, range};
use base64::prelude::*;

const HEADER: usize = 32 << 10;
pub(super) fn chunk(file: &File, offset: u64, size: u64) -> Option<(u64, u64)> {
    let data = range(file, offset, 8).ok()?;
    let length = u64::from(u32::from_le_bytes(data[..4].try_into().ok()?));
    let start = offset.checked_add(8)?;
    (&data[4..] == b"BIN\0" && start.checked_add(length)? <= size).then_some((start, length))
}

fn header(file: &File, doc: &Manifest, image: &Value) -> Option<Vec<u8>> {
    if let Some(uri) = image["uri"].as_str() {
        let (meta, data) = uri.strip_prefix("data:image/")?.split_once(',')?;
        if !meta.ends_with(";base64") {
            return None;
        }
        return BASE64_STANDARD
            .decode(&data.as_bytes()[..data.len().min(HEADER / 3 * 4)])
            .ok();
    }
    let index = usize::try_from(image["bufferView"].as_u64()?).ok()?;
    let view = doc.buffer_views.get(index)?;
    let (start, length) = doc.binary?;
    if view.buffer != 0 || view.byte_offset.checked_add(view.byte_length)? > length {
        return None;
    }
    range(
        file,
        start + view.byte_offset,
        view.byte_length.min(HEADER as u64) as usize,
    )
    .ok()
}

fn dimensions(b: &[u8]) -> Option<(u64, u64)> {
    if b.starts_with(b"\xabKTX 20\xbb\r\n\x1a\n") {
        return ktx2(b);
    }
    if !(b.starts_with(b"\xff\xd8")
        || b.starts_with(b"\x89PNG\r\n\x1a\n")
        || b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP"))
    {
        return None;
    }
    let d = imagesize::blob_size(b).ok()?;
    Some((d.width as u64, d.height as u64))
}

pub(super) fn rgba(file: &File, doc: &Manifest, cancel: &AtomicBool) -> Option<u64> {
    if doc.images.is_empty() || doc.images.len() > 64 {
        return None;
    }
    let mut total = 0u64;
    for image in &doc.images {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let (w, h) = dimensions(&header(file, doc, image)?)?;
        if w == 0 || h == 0 {
            return None;
        }
        total = total.checked_add(w.checked_mul(h)?.checked_mul(4)?)?;
    }
    Some(total)
}

// Only single-layer 2D textures have one unambiguous base image.
fn ktx2(b: &[u8]) -> Option<(u64, u64)> {
    let word = |n: usize| Some(u32::from_le_bytes(b.get(n..n + 4)?.try_into().ok()?));
    if word(28)? != 0 || word(32)? > 1 || word(36)? != 1 {
        return None;
    }
    Some((word(20)?.into(), word(24)?.into()))
}
