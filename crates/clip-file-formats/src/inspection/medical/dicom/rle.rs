use super::image::Format;

/// DICOM PS3.5 Annex G stores one PackBits stream per byte plane, from
/// most significant to least significant, component by component.
pub(super) fn decode(data: &[u8], format: Format) -> Result<Vec<u8>, String> {
    let header = data.first_chunk::<64>().ok_or("Short DICOM RLE header")?;
    let (words, _) = header.as_chunks::<4>();
    let width = format.kind.size();
    let stride = width * format.components();
    if stride > 15 || u32::from_le_bytes(words[0]) as usize != stride {
        return Err("Wrong DICOM RLE segment count".into());
    }
    let mut boundaries = words[1..=stride]
        .iter()
        .map(|&w| u32::from_le_bytes(w) as usize)
        .collect::<Vec<_>>();
    boundaries.push(data.len());
    let mut pixels = vec![0; format.len() * stride];
    for (i, bounds) in boundaries.windows(2).enumerate() {
        let start = bounds[0];
        let plane = data
            .get(start..bounds[1])
            .filter(|_| start >= 64)
            .ok_or("Invalid RLE offset")?;
        let byte = (i / width) * width + (width - 1 - i % width);
        unpack(plane, pixels[byte..].iter_mut().step_by(stride))
            .ok_or("Malformed DICOM RLE stream")?;
    }
    Ok(pixels)
}

fn unpack<'a>(bytes: &[u8], mut dst: impl ExactSizeIterator<Item = &'a mut u8>) -> Option<()> {
    let mut src = bytes.iter().copied();
    while dst.len() > 0 {
        match src.next()? as i8 {
            -128 => continue,
            n @ 0..=127 => {
                for _ in 0..=n {
                    *dst.next()? = src.next()?;
                }
            }
            n => {
                let v = src.next()?;
                for _ in 0..(1 - i16::from(n)) {
                    *dst.next()? = v;
                }
            }
        }
    }
    Some(())
}
