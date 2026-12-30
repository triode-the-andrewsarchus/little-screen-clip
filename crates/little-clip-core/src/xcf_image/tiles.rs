//! The first level is a row-major grid of independent tiles. The tables
//! for lower resolutions are placeholders, not saved thumbnails.
use super::Cursor;
use std::sync::atomic::{AtomicBool, Ordering};

const EDGE: usize = 64;

pub(super) struct Tiles<'a> {
    pub bytes: &'a [u8],
    pub wide: bool,
    pub compression: u8,
    pub cancel: &'a AtomicBool,
}

impl Tiles<'_> {
    fn level(&self, position: usize, size: [usize; 2], channels: usize) -> Option<Cursor<'_>> {
        let mut hierarchy = Cursor {
            bytes: self.bytes,
            position,
        };
        let dims = |cursor: &mut Cursor<'_>| {
            Some([cursor.word().ok()? as usize, cursor.word().ok()? as usize])
        };
        if dims(&mut hierarchy)? != size || hierarchy.word().ok()? as usize != channels {
            return None;
        }
        let position = hierarchy.offset(self.wide).ok()?;
        let mut level = Cursor {
            bytes: self.bytes,
            position,
        };
        (dims(&mut level)? == size).then_some(level)
    }

    // The per-image and per-layer pixel limits have already been checked.
    pub fn read(&self, position: usize, size: [usize; 2], channels: usize) -> Option<Vec<u8>> {
        let [width, height] = size;
        let mut level = self.level(position, size, channels)?;
        let count = width.div_ceil(EDGE) * height.div_ceil(EDGE);
        let mut at = level.offset(self.wide).ok()?;
        let table_end = level.position + count * if self.wide { 8 } else { 4 };
        if at < table_end || at >= self.bytes.len() {
            return None;
        }
        let stride = width * channels;
        let mut pixels = vec![0; stride * height];
        let mut tile = vec![0; EDGE * EDGE * channels];
        for y in (0..height).step_by(EDGE) {
            let h = (height - y).min(EDGE);
            for x in (0..width).step_by(EDGE) {
                if at == 0 || self.cancel.load(Ordering::Relaxed) {
                    return None;
                }
                let row = (width - x).min(EDGE) * channels;
                let next = level.offset(self.wide).ok()?;
                let end = if next == 0 { self.bytes.len() } else { next };
                let src = self.bytes.get(at..end)?;
                let plane = &mut tile[..row * h];
                decode(src, plane, channels, self.compression)?;
                for (line, chunk) in plane.chunks_exact(row).enumerate() {
                    let start = (y + line) * stride + x * channels;
                    pixels[start..start + row].copy_from_slice(chunk);
                }
                at = next;
            }
        }
        (at == 0).then_some(pixels)
    }
}

fn decode(src: &[u8], tile: &mut [u8], channels: usize, compression: u8) -> Option<()> {
    match compression {
        0 => tile.copy_from_slice(src.get(..tile.len())?),
        1 => rle(src, tile, channels)?,
        2 => {
            use flate2::{Decompress, FlushDecompress, Status};
            // Keep compressed input bounded even for streams of empty blocks.
            let src = &src[..src.len().min(2 * tile.len() + 64)];
            let mut decoder = Decompress::new(true);
            let status = decoder
                .decompress(src, tile, FlushDecompress::Finish)
                .ok()?;
            if status != Status::StreamEnd || decoder.total_out() != tile.len() as u64 {
                return None;
            }
        }
        _ => return None,
    }
    Some(())
}

// Each channel has its own stream. A run must finish before the next one
// starts, including when the last tile is narrower than 64 pixels.
fn rle(mut src: &[u8], out: &mut [u8], channels: usize) -> Option<()> {
    for channel in 0..channels {
        let mut pos = channel;
        while pos < out.len() {
            let tag = *src.split_off_first()?;
            let count = match tag {
                127 | 128 => u16::from_be_bytes(src.split_off(..2)?.try_into().ok()?) as usize,
                n @ 0..=126 => n as usize + 1,
                n => 256 - n as usize,
            };
            if count == 0 || count > (out.len() - pos).div_ceil(channels) {
                return None;
            }
            if tag < 128 {
                let value = *src.split_off_first()?;
                for _ in 0..count {
                    out[pos] = value;
                    pos += channels;
                }
            } else {
                for value in src.split_off(..count)? {
                    out[pos] = *value;
                    pos += channels;
                }
            }
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn rle_interleaves_planes_and_rejects_runs_crossing_a_channel() {
        // Long repeat, short literal, long literal and short repeat.
        let encoded = [127, 0, 2, 19, 254, 3, 5, 128, 0, 2, 9, 10, 1, 255];
        let mut pixels = [0; 8];
        for end in 0..encoded.len() {
            assert!(rle(&encoded[..end], &mut pixels, 4).is_none());
        }
        rle(&encoded, &mut pixels, 4).unwrap();
        assert_eq!(pixels, [19, 3, 9, 255, 19, 5, 10, 255]);
        for n in [0, 3, u16::MAX] {
            let mut invalid = encoded;
            invalid[1..3].copy_from_slice(&n.to_be_bytes());
            assert!(rle(&invalid, &mut pixels, 4).is_none());
        }
    }

    #[test]
    fn zlib_tiles_require_a_complete_stream_of_exactly_the_expected_size() {
        let mut writer = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        let raw = [177; EDGE * EDGE * 4];
        writer.write_all(&raw).unwrap();
        let stream = writer.finish().unwrap();
        let mut tile = [0; EDGE * EDGE * 4];
        decode(&stream, &mut tile, 4, 2).unwrap();
        assert_eq!(raw, tile);
        assert!(decode(&stream[..stream.len() - 1], &mut tile, 4, 2).is_none());
        assert!(decode(&stream, &mut tile[..1024], 4, 2).is_none());
        assert!(decode(&stream, &mut tile, 4, 3).is_none());
    }

    #[test]
    fn short_offsets_require_ordered_tiles_after_the_complete_table() {
        let mut bytes: Vec<_> = [65_u32, 1, 1, 20, 0, 65, 1, 40, 104, 0]
            .into_iter()
            .flat_map(u32::to_be_bytes)
            .collect();
        bytes.extend(0..65);
        let cancel = AtomicBool::new(false);
        let read = |bytes: &[u8]| {
            Tiles {
                bytes,
                wide: false,
                compression: 0,
                cancel: &cancel,
            }
            .read(0, [65, 1], 1)
        };
        assert_eq!(read(&bytes).unwrap(), &bytes[40..]);
        for n in 0..bytes.len() {
            assert!(read(&bytes[..n]).is_none());
        }
        for (start, value) in [(28, 39_u32), (32, 0), (32, 38), (32, u32::MAX), (36, 105)] {
            let mut invalid = bytes.clone();
            invalid[start..start + 4].copy_from_slice(&value.to_be_bytes());
            assert!(read(&invalid).is_none());
        }
        cancel.store(true, Ordering::Relaxed);
        assert!(read(&bytes).is_none());
    }
}
