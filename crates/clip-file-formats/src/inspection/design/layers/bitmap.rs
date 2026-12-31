//! Classic PXM stores premultiplied BGRA in independently compressed row blocks.
use super::{AtomicBool, DocumentResources, Entry, ImageThumbnail, Ordering};
use little_clip_core::file_source::FileSource;
use std::io::Read;

#[derive(Default)]
pub(super) struct Budget {
    bytes: usize,
    pixels: usize,
    attempts: usize,
}

impl Budget {
    pub(super) fn claim(&mut self, pixels: usize) -> Option<()> {
        self.pixels = self.pixels.checked_add(pixels)?;
        (self.pixels <= 16 << 20).then_some(())
    }

    pub(super) fn read(
        &mut self,
        entry: &Entry,
        root: Option<&DocumentResources>,
        data: &[u8],
        cancel: &AtomicBool,
    ) -> Option<ImageThumbnail> {
        self.attempts += 1;
        if self.attempts > 256 {
            return None;
        }
        let bytes;
        let source = if let Some(dir) = root {
            bytes = self.member(dir, &entry.id)?;
            bytes.as_slice()
        } else {
            data
        };
        decode(source, self, cancel)
    }

    fn member(&mut self, dir: &DocumentResources, id: &str) -> Option<Vec<u8>> {
        let name = member_name(id)?;
        let file = dir.open_reference(&name).ok()?;
        let identity = FileSource::capture_file(&file).ok()?;
        let size = usize::try_from(identity.observed_size()).ok()?;
        if size > 16 << 20 || size > (32 << 20) - self.bytes {
            return None;
        }
        self.bytes += size;
        let mut data = Vec::with_capacity(size);
        (&file).take(size as u64).read_to_end(&mut data).ok()?;
        identity.check_file(&file).ok()?;
        identity.check_file(&dir.open_reference(&name).ok()?).ok()?;
        (size == data.len()).then_some(data)
    }
}

fn member_name(id: &str) -> Option<String> {
    let safe =
        (1..=128).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    safe.then(|| format!("layers/{id}.data"))
}

fn word(raw: &[u8], pos: usize) -> Option<usize> {
    Some(u32::from_le_bytes(*raw.get(pos..)?.first_chunk()?) as usize)
}

fn decode(data: &[u8], budget: &mut Budget, cancel: &AtomicBool) -> Option<ImageThumbnail> {
    if !data.starts_with(b"PT_IMAGEDATA\x01\0\0\0") || word(data, 36)? != 0x41208 {
        return None;
    }
    let (w, h, stride) = layout(data)?;
    let size = stride * h;
    budget.claim(size.div_ceil(4))?;
    let mut pixels = inflate(data.get(44..)?, size, cancel)?;
    for y in 0..h {
        pixels.copy_within(y * stride..y * stride + 4 * w, y * 4 * w);
    }
    pixels.truncate(w * h * 4);
    for rgba in pixels.as_chunks_mut::<4>().0 {
        rgba.swap(0, 2);
        let a = rgba[3];
        for c in &mut rgba[..3] {
            *c = (*c).min(a)
        }
    }
    Some(ImageThumbnail {
        width: w as u32,
        height: h as u32,
        premultiplied_rgba: pixels,
    })
}

fn layout(data: &[u8]) -> Option<(usize, usize, usize)> {
    let (w, h, stride) = (word(data, 24)?, word(data, 28)?, word(data, 32)?);
    if !(1..=16384).contains(&w)
        || !(1..=16384).contains(&h)
        || !(4 * w..=4 * w + 4096).contains(&stride)
    {
        return None;
    }
    Some((w, h, stride))
}

// The outer length includes the uncompressed size field but excludes itself.
fn block<'a>(data: &mut &'a [u8]) -> Option<(usize, &'a [u8])> {
    let len = word(data, 0)?;
    let (chunk, rest) = data.get(4..)?.split_at_checked(len)?;
    let expected = word(chunk, 0)?;
    *data = rest;
    (expected > 0).then_some((expected, &chunk[4..]))
}

fn inflate(mut data: &[u8], size: usize, cancel: &AtomicBool) -> Option<Vec<u8>> {
    let mut result = vec![0; size];
    let mut remaining = &mut result[..];
    for _ in 0..1024 {
        if data.is_empty() {
            break;
        }
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let (expected, bytes) = block(&mut data)?;
        let (dst, tail) = remaining.split_at_mut_checked(expected)?;
        if little_clip_core::zlib_content::decode_block(bytes, dst)? != expected {
            return None;
        }
        remaining = tail;
    }
    (remaining.is_empty() && data.is_empty()).then_some(result)
}

pub(super) fn apply_mask(
    base: &ImageThumbnail,
    mask: &ImageThumbnail,
    opacity: f32,
    budget: &mut Budget,
) -> Option<ImageThumbnail> {
    if (base.width, base.height) != (mask.width, mask.height) {
        return None;
    }
    budget.claim(base.premultiplied_rgba.len() / 4)?;
    let mut copy = base.clone();
    for (pixel, alpha) in copy
        .premultiplied_rgba
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(mask.premultiplied_rgba.iter().skip(3).step_by(4))
    {
        let factor = 255 - (*alpha as f32 * opacity).round() as u16;
        for c in pixel {
            *c = ((u16::from(*c) * factor + 127) / 255) as u8;
        }
    }
    Some(copy)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn classic_chunks_keep_premultiplication_and_only_accept_exact_sizes() {
        let mut data = b"PT_IMAGEDATA\x01\0\0\0".to_vec();
        data.resize(24, 0);
        for value in [1u32, 2, 4, 0x41208, 0x01000000] {
            data.extend(value.to_le_bytes())
        }
        for pixel in [[16u8, 30, 45, 60], [1, 2, 3, 4]] {
            let mut writer = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::fast());
            writer.write_all(&pixel).unwrap();
            let chunk = writer.finish().unwrap();
            data.extend((chunk.len() as u32 + 4).to_le_bytes());
            data.extend(4u32.to_le_bytes());
            data.extend(chunk);
        }
        let read = |data: &[u8]| decode(data, &mut Budget::default(), &AtomicBool::new(false));
        let image = read(&data).unwrap();
        assert_eq!(image.premultiplied_rgba, [45, 30, 16, 60, 3, 2, 1, 4]);
        let mut mask = image.clone();
        mask.premultiplied_rgba[3] = 255;
        let masked = apply_mask(&image, &mask, 1., &mut Budget::default()).unwrap();
        assert_eq!(&masked.premultiplied_rgba[..4], &[0; 4]);
        // The advertised compressed length can match a truncated Adler checksum.
        let mut truncated = data.clone();
        let last = 48 + word(&data, 44).unwrap();
        truncated[last] -= 1;
        truncated.pop();
        assert!(read(&truncated).is_none());
        data[48] = 3;
        assert!(read(&data).is_none());
        data[48] = 4;
        data[24..28].fill(255);
        assert!(read(&data).is_none());
    }

    #[test]
    fn database_identifier_is_not_a_relative_path() {
        for id in [
            "",
            "../outer",
            "a/b",
            "..",
            "foo.data",
            "/tmp/input",
            "a\\b",
        ] {
            assert!(member_name(id).is_none());
        }
        assert_eq!(member_name("AB0-C").as_deref(), Some("layers/AB0-C.data"));
    }
}
