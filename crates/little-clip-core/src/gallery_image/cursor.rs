//! Windows cursor directories and their embedded PNG or bitmap images.

/// One cursor size and the pixel at which a click takes effect.
pub struct Variant {
    /// Width and height in pixels.
    pub size: [u16; 2],
    /// Horizontal and vertical offsets from the top-left corner.
    pub hotspot: [u16; 2],
    start: usize,
    length: usize,
}

/// Reads a CUR directory from a file or a bounded metadata prefix.
///
/// Returns no variants for other formats, malformed directories or more
/// than 256 entries. Image data is checked separately when decoding.
pub fn variants(bytes: &[u8]) -> Option<Vec<Variant>> {
    let header = bytes.strip_prefix(b"\0\0\x02\0")?;
    let count = usize::from(u16::from_le_bytes(header.first_chunk().copied()?));
    if !(1..=256).contains(&count) {
        return None;
    }
    let end = 6 + count * 16;
    let mut variants = Vec::with_capacity(count);
    for entry in bytes.get(6..end)?.as_chunks::<16>().0 {
        let size = [entry[0], entry[1]].map(|v| if v == 0 { 256 } else { u16::from(v) });
        let hotspot = [
            u16::from_le_bytes([entry[4], entry[5]]),
            u16::from_le_bytes([entry[6], entry[7]]),
        ];
        let fields = entry.as_chunks::<4>().0;
        let length = u32::from_le_bytes(fields[2]) as usize;
        let start = u32::from_le_bytes(fields[3]) as usize;
        if entry[3] != 0
            || hotspot[0] >= size[0]
            || hotspot[1] >= size[1]
            || start < end
            || !(8..=4 << 20).contains(&length)
        {
            return None;
        }
        variants.push(Variant {
            size,
            hotspot,
            start,
            length,
        });
    }
    Some(variants)
}

pub(crate) fn largest_icon(bytes: &[u8]) -> Option<Vec<u8>> {
    let variants = variants(bytes)?;
    let (index, best) = variants
        .iter()
        .enumerate()
        .max_by_key(|(_, entry)| u32::from(entry.size[0]) * u32::from(entry.size[1]))?;
    let pixels = bytes.get(best.start..)?.get(..best.length)?;
    // The ICO decoder ranks entries by bit depth. In CUR that field holds
    // the vertical hotspot, so give it just the largest image and no hotspot.
    let mut icon = Vec::with_capacity(22 + pixels.len());
    icon.extend_from_slice(b"\0\0\x01\0\x01\0");
    let entry = 6 + index * 16;
    icon.extend_from_slice(&bytes[entry..entry + 4]);
    icon.extend_from_slice(&[0; 4]);
    icon.extend_from_slice(&(pixels.len() as u32).to_le_bytes());
    icon.extend_from_slice(&22u32.to_le_bytes());
    icon.extend_from_slice(pixels);
    Some(icon)
}
