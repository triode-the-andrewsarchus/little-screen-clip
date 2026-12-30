use super::{ColorType, Header, Layout};

fn u32be(data: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_be_bytes(*data.get(at..)?.first_chunk()?) as usize)
}

pub(super) fn header(data: &[u8]) -> Option<Header> {
    let [
        1,
        0xda,
        storage @ 0..=1,
        bpc,
        0,
        dimension @ 1..=3,
        x1,
        x2,
        y1,
        y2,
        0,
        planes,
        ..,
    ] = *data
    else {
        return None;
    };
    // Indexed SGI color maps need a separate palette.
    if data.len() >= 108 && u32be(data, 104)? != 0 {
        return None;
    }
    let width = u16::from_be_bytes([x1, x2]).into();
    let height = if dimension == 1 {
        1
    } else {
        u16::from_be_bytes([y1, y2]).into()
    };
    let color = match (bpc, planes) {
        (1, 1) => ColorType::L8,
        (1, 2) => ColorType::La8,
        (1, 3) => ColorType::Rgb8,
        (1, 4) => ColorType::Rgba8,
        (2, 1) => ColorType::L16,
        (2, 2) => ColorType::La16,
        (2, 3) => ColorType::Rgb16,
        (2, 4) => ColorType::Rgba16,
        _ => return None,
    };
    Some(Header {
        width,
        height,
        color,
        layout: Layout::Sgi { rle: storage == 1 },
    })
}

// RLE dimensions and table lengths are measured in bytes, including
// 16-bit packet headers. Rows and planes may reuse the same compressed data.
fn packed(data: &[u8], row: usize, rows: usize) -> Option<&[u8]> {
    let start = u32be(data, 512 + row * 4)?;
    let size = u32be(data, 512 + (row + rows) * 4)?;
    if start < 512 + rows * 8 {
        return None;
    }
    data.get(start..)?.get(..size)
}

fn expand(mut input: &[u8], mut row: &mut [u8], bpc: usize) -> Option<()> {
    loop {
        let (packet, rest) = input.split_at_checked(bpc)?;
        let flags = packet[bpc - 1];
        let len = usize::from(flags & 127) * bpc;
        if len == 0 {
            return row.is_empty().then_some(());
        }
        let (run, next) = row.split_at_mut_checked(len)?;
        if flags & 128 != 0 {
            let (raw, tail) = rest.split_at_checked(len)?;
            run.copy_from_slice(raw);
            input = tail;
        } else {
            let (pixel, tail) = rest.split_at_checked(bpc)?;
            for v in run.chunks_exact_mut(bpc) {
                v.copy_from_slice(pixel);
            }
            input = tail;
        }
        row = next;
    }
}

pub(super) fn decode(data: &[u8], header: &Header, rle: bool, buf: &mut [u8]) -> Option<()> {
    let planes = usize::from(header.color.channel_count());
    let bpc = usize::from(data[3]);
    let len = header.width as usize * bpc;
    let height = header.height as usize;
    let mut scratch = vec![0; if rle { len } else { 0 }];
    // SGI planes start at the lower-left corner and store one entire channel
    // at a time. Interleave into top-down native-endian output in place.
    for channel in 0..planes {
        for (y, row) in buf.rchunks_exact_mut(len * planes).enumerate() {
            let index = channel * height + y;
            let samples = if rle {
                expand(packed(data, index, height * planes)?, &mut scratch, bpc)?;
                &scratch
            } else {
                data.get(512 + index * len..)?.get(..len)?
            };
            let dest = row.chunks_exact_mut(bpc).skip(channel).step_by(planes);
            for (out, sample) in dest.zip(samples.chunks_exact(bpc)) {
                out.copy_from_slice(sample);
                if cfg!(target_endian = "little") && bpc == 2 {
                    out.swap(0, 1);
                }
            }
        }
    }
    Some(())
}
