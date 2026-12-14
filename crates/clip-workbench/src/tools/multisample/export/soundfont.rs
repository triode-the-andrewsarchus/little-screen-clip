//! SoundFont 2.01. Only the small INFO and pdta tables are buffered. The
//! interleaved input is streamed one channel at a time into the smpl pool.
use super::{Zone, checkpoint, pcm, riff_chunk};
use std::{
    io::{self, Write},
    sync::atomic::AtomicBool,
};

const GAP: u32 = 46;
const GENERATORS: u16 = 6;

fn label(s: &str) -> [u8; 20] {
    let mut bytes = [0; 20];
    for (dst, c) in bytes[..19].iter_mut().zip(s.chars()) {
        *dst = if c.is_ascii_graphic() || c == ' ' {
            c as u8
        } else {
            b'_'
        };
    }
    bytes
}

fn info(name: &str) -> io::Result<Vec<u8>> {
    let mut data = b"INFO".to_vec();
    riff_chunk(&mut data, b"ifil", &[2, 0, 1, 0])?;
    riff_chunk(&mut data, b"isng", b"EMU8000\0")?;
    riff_chunk(&mut data, b"INAM", &label(name))?;
    Ok(data)
}

fn preset(out: &mut Vec<u8>, name: &str, channels: u16) -> io::Result<()> {
    // One bank 0 / program 0 preset, one instrument and one preset zone.
    let mut phdr = Vec::new();
    for (i, s) in [name, "EOP"].into_iter().enumerate() {
        phdr.extend(label(s));
        phdr.extend([0; 4]);
        phdr.extend((i as u16).to_le_bytes());
        phdr.extend([0; 12]);
    }
    riff_chunk(out, b"phdr", &phdr)?;
    riff_chunk(out, b"pbag", &[0, 0, 0, 0, 1, 0, 0, 0])?;
    riff_chunk(out, b"pmod", &[0; 10])?;
    riff_chunk(out, b"pgen", &[41, 0, 0, 0, 0, 0, 0, 0])?;
    let mut inst = label(name).to_vec();
    inst.extend([0, 0]);
    inst.extend(label("EOI"));
    inst.extend(channels.to_le_bytes());
    riff_chunk(out, b"inst", &inst)
}

#[derive(Default)]
struct Instrument {
    ibag: Vec<u8>,
    igen: Vec<u8>,
    shdr: Vec<u8>,
    position: u32,
    channels: u16,
}
impl Instrument {
    fn bag(&mut self) {
        self.ibag.extend((self.channels * GENERATORS).to_le_bytes());
        self.ibag.extend([0, 0]);
    }
    fn add(&mut self, z: &Zone<'_>, channel: usize) {
        self.bag();
        let release = (z.release().log2() * 1200.).round() as i16;
        // SF2 specifies key and velocity first, and sampleID last.
        let generators: [(u16, u16); GENERATORS as usize] = [
            (43, u16::from_le_bytes(z.keys)),
            (44, u16::from_le_bytes(z.velocities)),
            (17, if channel == 0 { (-500i16) as u16 } else { 500 }),
            (38, release as u16),
            (54, if z.sustain().is_some() { 3 } else { 0 }),
            (53, self.channels),
        ];
        for (op, amount) in generators {
            self.igen.extend(op.to_le_bytes());
            self.igen.extend(amount.to_le_bytes());
        }
        let start = self.position;
        let end = start + z.frames().len() as u32;
        let (s, e) = z.sustain().unwrap_or_default();
        let sample_name = format!(
            "n{:03}v{:03}{}",
            z.take.key,
            z.take.velocity,
            if channel == 0 { 'L' } else { 'R' }
        );
        self.shdr.extend(label(&sample_name));
        for n in [start, end, start + s, start + e, z.take.rate] {
            self.shdr.extend(n.to_le_bytes());
        }
        self.shdr.extend([z.take.key, 0]);
        self.shdr.extend((self.channels ^ 1).to_le_bytes());
        self.shdr.extend([if channel == 0 { 4 } else { 2 }, 0]);
        self.position = end + GAP;
        self.channels += 1;
    }
    fn finish(mut self, name: &str) -> io::Result<Vec<u8>> {
        self.bag();
        self.igen.extend([0; 4]);
        self.shdr.extend(label("EOS"));
        self.shdr.extend([0; 26]);
        let mut tables = b"pdta".to_vec();
        preset(&mut tables, name, self.channels)?;
        riff_chunk(&mut tables, b"ibag", &self.ibag)?;
        riff_chunk(&mut tables, b"imod", &[0; 10])?;
        riff_chunk(&mut tables, b"igen", &self.igen)?;
        riff_chunk(&mut tables, b"shdr", &self.shdr)?;
        Ok(tables)
    }
}

fn channel_pcm(
    out: &mut impl Write,
    frames: &[[f32; 2]],
    channel: usize,
    cancel: &AtomicBool,
) -> io::Result<()> {
    let mut bytes = Vec::with_capacity(8192);
    for block in frames.chunks(4096) {
        checkpoint(cancel)?;
        bytes.clear();
        for frame in block {
            bytes.extend((pcm(frame[channel], 32768.)? as i16).to_le_bytes());
        }
        out.write_all(&bytes)?;
    }
    out.write_all(&[0; GAP as usize * 2])
}

pub(super) fn write(
    out: &mut impl Write,
    name: &str,
    zones: &[Zone<'_>],
    cancel: &AtomicBool,
) -> io::Result<()> {
    if zones.len() > (u16::MAX as usize) / (2 * GENERATORS as usize) {
        return Err(io::Error::other(
            "Too many regions for one SoundFont. Choose SFZ instead.",
        ));
    }
    let bytes: u64 = zones
        .iter()
        .map(|z| 4 * (z.frames().len() as u64 + u64::from(GAP)))
        .sum();
    if bytes > u64::from(u32::MAX) {
        return Err(oversized());
    }
    let mut instrument = Instrument::default();
    for z in zones {
        instrument.add(z, 0);
        instrument.add(z, 1);
    }
    let info = info(name)?;
    let pdta = instrument.finish(name)?;
    // 'sfbk', LIST/INFO, LIST/sdta/smpl, LIST/pdta
    let size = u32::try_from(4 + 8 + info.len() as u64 + 20 + bytes + 8 + pdta.len() as u64)
        .map_err(|_| oversized())?;
    out.write_all(b"RIFF")?;
    out.write_all(&size.to_le_bytes())?;
    out.write_all(b"sfbk")?;
    riff_chunk(out, b"LIST", &info)?;
    out.write_all(b"LIST")?;
    out.write_all(&(12 + bytes as u32).to_le_bytes())?;
    out.write_all(b"sdtasmpl")?;
    out.write_all(&(bytes as u32).to_le_bytes())?;
    for z in zones {
        channel_pcm(out, z.frames(), 0, cancel)?;
        channel_pcm(out, z.frames(), 1, cancel)?;
    }
    riff_chunk(out, b"LIST", &pdta)
}
fn oversized() -> io::Error {
    io::Error::other("SoundFont exceeds the RIFF size limit. Choose SFZ instead.")
}
