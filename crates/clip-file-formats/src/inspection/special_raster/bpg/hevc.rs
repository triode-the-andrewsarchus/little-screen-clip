//! BPG stores only a compact SPS and omits the VPS. Restore those two
//! NAL units according to section 3.2 of the BPG specification. The tiny
//! headers use bit fields and unsigned Exp-Golomb codes, MSB first.
use super::{AtomicBool, Ordering, Picture};

struct Header<'a> {
    raw: &'a [u8],
    bit: usize,
}

impl Header<'_> {
    fn take(&mut self, n: usize) -> Result<u32, String> {
        let mut value = 0;
        for _ in 0..n {
            let byte = self
                .raw
                .get(self.bit / 8)
                .ok_or("Truncated BPG coding parameters")?;
            value = value * 2 + u32::from((byte >> (7 - self.bit % 8)) & 1);
            self.bit += 1;
        }
        Ok(value)
    }

    fn ue(&mut self) -> Result<u32, String> {
        for width in 0..=5 {
            if self.take(1)? != 0 {
                return Ok((1 << width) - 1 + self.take(width)?);
            }
        }
        Err("Invalid BPG coding parameters".into())
    }

    fn coding(&mut self, out: &mut Bits, minimum: u32) -> Result<(), String> {
        let delta = self.ue()?;
        let transform = self.ue()?;
        let transform_delta = self.ue()?;
        if minimum + delta > 3 || transform + transform_delta > 3 {
            return Err("Invalid BPG coding block size".into());
        }
        let hierarchy = self.ue()?;
        for n in [
            minimum,
            delta,
            transform,
            transform_delta,
            hierarchy,
            hierarchy,
        ] {
            out.ue(n);
        }
        out.push(1, 2); // no scaling lists, AMP enabled
        out.push(self.take(1)?, 1); // adaptive offset
        self.pcm(out)?;
        out.push(0b101, 3); // empty short and long term sets, temporal MVP
        out.push(self.take(1)?, 1);
        Ok(())
    }

    fn pcm(&mut self, out: &mut Bits) -> Result<(), String> {
        let pcm = self.take(1)?;
        out.push(pcm, 1);
        if pcm != 0 {
            out.push(self.take(8)?, 8);
            out.ue(self.ue()?);
            out.ue(self.ue()?);
            out.push(self.take(1)?, 1);
        }
        Ok(())
    }

    fn extension(&mut self, out: &mut Bits) -> Result<(), String> {
        let present = self.take(1)?;
        out.push(present, 1);
        if present != 0 {
            let flags = self.take(8)?;
            if flags & 127 != 0 {
                return Err("Unsupported BPG SPS extension".into());
            }
            out.push(flags, 8);
            if flags != 0 {
                out.push(self.take(9)?, 9);
            }
        }
        Ok(())
    }
}

#[derive(Default)]
struct Bits(Vec<bool>);

impl Bits {
    fn push(&mut self, value: u32, width: u32) {
        self.0
            .extend((0..width).rev().map(|shift| (value >> shift) & 1 != 0));
    }

    fn ue(&mut self, n: u32) {
        let bits = (n + 1).ilog2();
        self.push(0, bits);
        self.push(n + 1, bits + 1);
    }

    fn profile(&mut self) {
        // Range extensions profile, progressive, level 6.2.
        for field in [0x04080000, 0x00900000, 0x000000ba] {
            self.push(field, 32);
        }
    }

    fn ordering(&mut self) {
        self.push(1, 1);
        self.ue(2);
        self.ue(0);
        self.ue(0);
    }

    fn nal(mut self, kind: u8, stream: &mut Vec<u8>) {
        stream.extend([0, 0, 1, kind << 1, 1]);
        self.0.push(true); // rbsp_stop_one_bit
        self.0.resize(self.0.len().next_multiple_of(8), false);
        for octet in self.0.as_chunks::<8>().0 {
            let value = octet.iter().fold(0u8, |acc, &b| (acc << 1) | u8::from(b));
            if value < 4 && stream.ends_with(&[0, 0]) {
                stream.push(3); // emulate neither start codes nor escape bytes
            }
            stream.push(value);
        }
    }
}

pub(super) fn parameters(raw: &[u8], image: &Picture, auxiliary: bool) -> Result<Vec<u8>, String> {
    let mut stream = Vec::new();
    let mut vps = Bits::default();
    vps.push(0x0c01ffff, 32);
    vps.profile();
    vps.ordering();
    vps.push(4, 9);
    vps.nal(32, &mut stream);

    let format = if auxiliary { 0 } else { image.format };
    let chroma = [0, 1, 2, 3, 1, 2][format as usize];
    let mut header = Header { raw, bit: 0 };
    let minimum = header.ue()?;
    if minimum > 3 {
        return Err("Invalid BPG minimum block size".into());
    }
    let block = 8 << minimum;
    let mut sps = Bits::default();
    sps.push(1, 8); // VPS 0, one temporal layer
    sps.profile();
    sps.ue(0);
    sps.ue(chroma);
    if chroma == 3 {
        sps.push(0, 1); // interleaved planes
    }
    for n in [image.width, image.height] {
        sps.ue(n.next_multiple_of(block));
    }
    sps.push(0, 1);
    sps.ue(image.depth_minus_8.into());
    sps.ue(image.depth_minus_8.into());
    sps.ue(4);
    sps.ordering();
    header.coding(&mut sps, minimum)?;
    // VUI color description, video range and chroma siting.
    sps.push(0b1001101, 7);
    sps.push(u32::from(auxiliary || !image.limited), 1);
    sps.push(0x10202, 17);
    sps.push(
        if auxiliary {
            5
        } else {
            [5, 0, 8, 1, 9][image.space as usize]
        },
        8,
    );
    sps.push(u32::from(format == 1), 1);
    if format == 1 {
        sps.ue(1);
        sps.ue(1);
    }
    sps.push(0, 6);
    header.extension(&mut sps)?;
    sps.nal(33, &mut stream);
    Ok(stream)
}

pub(super) fn first_frame(
    mut data: &[u8],
    layers: &mut [Vec<u8>],
    token: &AtomicBool,
) -> Result<(), String> {
    let mut started = [false; 2];
    for _ in 0..8192 {
        if token.load(Ordering::Relaxed) {
            return Err("BPG preview cancelled".into());
        }
        let end = data
            .windows(3)
            .position(|s| s == [0, 0, 1])
            .unwrap_or(data.len());
        let (unit, rest) = data.split_at(end);
        let [first, second, slice, ..] = *unit else {
            return Err("Truncated BPG NAL".into());
        };
        let kind = (first >> 1) & 63;
        let layer = (((first & 1) << 5) | (second >> 3)) as usize;
        let stream = layers.get_mut(layer).ok_or("Invalid BPG layer")?;
        if matches!(kind, 32 | 33) {
            return Err("Unexpected BPG parameter set".into());
        }
        if kind < 32 && slice & 128 != 0 && std::mem::replace(&mut started[layer], true) {
            return Ok(()); // first slice on a subsequent frame
        }
        if kind < 32 || kind == 34 {
            // Restore the missing start code, map the plane to layer zero.
            stream.extend([0, 0, 1, first, second & 7]);
            stream.extend_from_slice(&unit[2..]);
        }
        if rest.is_empty() {
            return Ok(());
        }
        data = &rest[3..];
    }
    Err("Too many BPG slices".into())
}
