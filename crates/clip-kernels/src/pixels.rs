//! In-place conversion of RGBA pixels for preview upload and hash input.

pub fn premultiply(pixels: &mut [u8]) {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        for channel in 0..3 {
            pixel[channel] = (u16::from(pixel[channel]) * u16::from(pixel[3]) / 255) as u8;
        }
    }
}

pub fn unpremultiply(pixels: &mut [u8]) {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        for channel in &mut pixel[..3] {
            if let Some(value) = (u32::from(*channel) * 255 + alpha / 2).checked_div(alpha) {
                *channel = value.min(255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transparent_opaque_and_partial_alpha_keep_existing_rounding() {
        let mut data = [123, 45, 6, 0, 255, 127, 0, 128, 30, 60, 90, 255];
        premultiply(&mut data);
        assert_eq!(data, [0, 0, 0, 0, 128, 63, 0, 128, 30, 60, 90, 255]);
        unpremultiply(&mut data);
        assert_eq!(data, [0, 0, 0, 0, 255, 126, 0, 128, 30, 60, 90, 255]);
    }
}
