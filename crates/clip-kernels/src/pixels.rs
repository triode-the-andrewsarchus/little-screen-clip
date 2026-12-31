//! In-place conversion of RGBA pixels for preview upload and hash input.

// Most thumbnail pixels are fully opaque. Test a few cache lines at a time
// so a translucent edge doesn't send the whole image down the arithmetic
// path. ANDing whole words lets the compiler check consecutive alphas with
// vector loads, without any alignment requirements on the source bytes.
fn alpha_blocks(pixels: &mut [u8]) -> impl Iterator<Item = &mut [[u8; 4]]> {
    pixels
        .as_chunks_mut::<4>()
        .0
        .chunks_mut(64)
        .filter(|block| {
            if block[0][3] != 255 {
                return true;
            }
            let common = block
                .iter()
                .fold(u32::MAX, |mask, p| mask & u32::from_le_bytes(*p));
            common.to_le_bytes()[3] != 255
        })
}

pub fn premultiply(pixels: &mut [u8]) {
    for block in alpha_blocks(pixels) {
        for pixel in block {
            for channel in 0..3 {
                pixel[channel] = (u16::from(pixel[channel]) * u16::from(pixel[3]) / 255) as u8;
            }
        }
    }
}

pub fn unpremultiply(pixels: &mut [u8]) {
    for block in alpha_blocks(pixels) {
        for pixel in block {
            let alpha = u32::from(pixel[3]);
            for channel in &mut pixel[..3] {
                if let Some(value) = (u32::from(*channel) * 255 + alpha / 2).checked_div(alpha) {
                    *channel = value.min(255) as u8;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_lane_and_tail_keeps_exact_alpha_rounding() {
        for a in 0..=255u32 {
            // Offset by a byte and leave a partial pixel at the end.
            let mut bytes = [0xff; 1 + 4 * 131 + 3];
            let mut expected = bytes;
            for i in [a as usize % 64, 64 + (a as usize * 17) % 64, 130] {
                let start = 1 + i * 4;
                let src = [a as u8, 77, 254, a as u8];
                bytes[start..start + 4].copy_from_slice(&src);
                expected[start..start + 4].copy_from_slice(&src);
                for (j, c) in src[..3].iter().enumerate() {
                    expected[start + j] = (u32::from(*c) * a / 255) as u8;
                }
            }
            premultiply(&mut bytes[1..]);
            assert_eq!(bytes, expected);
            for p in expected[1..].as_chunks_mut::<4>().0 {
                // A premultiplied zero-alpha pixel already has zero channels.
                let alpha = u32::from(p[3]).max(1);
                for c in &mut p[..3] {
                    *c = ((u32::from(*c) * 255 + alpha / 2) / alpha).min(255) as u8;
                }
            }
            unpremultiply(&mut bytes[1..]);
            assert_eq!(bytes, expected);
        }
    }

    #[test]
    fn transparent_opaque_and_partial_alpha_keep_existing_rounding() {
        let mut data = [123, 45, 6, 0, 255, 127, 0, 128, 30, 60, 90, 255];
        premultiply(&mut data);
        assert_eq!(data, [0, 0, 0, 0, 128, 63, 0, 128, 30, 60, 90, 255]);
        unpremultiply(&mut data);
        assert_eq!(data, [0, 0, 0, 0, 255, 126, 0, 128, 30, 60, 90, 255]);
    }
}
