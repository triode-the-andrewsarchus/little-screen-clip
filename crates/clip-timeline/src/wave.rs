//! Streaming stereo mixdown. Dither is applied once, at integer quantization.
//! Float exports retain overs. No clock or output device is involved.
use crate::mix::{Frame, Renderer};
use std::{
    io::{self, Seek, SeekFrom, Write},
    sync::atomic::AtomicBool,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    Pcm16,
    Pcm24,
    Float32,
}
impl Depth {
    pub fn bits(self) -> u16 {
        match self {
            Self::Pcm16 => 16,
            Self::Pcm24 => 24,
            Self::Float32 => 32,
        }
    }
}
#[derive(Default, Clone, Copy, Debug)]
pub struct Levels {
    pub peak: f32,
    pub over: u64,
}

pub fn export(
    renderer: &mut Renderer,
    frames: u64,
    depth: Depth,
    output: &mut impl Write,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64),
) -> Result<Levels, String> {
    let start = renderer.frame();
    let mut transport = renderer.transport(range_end(renderer, frames)?)?;
    header(output, renderer.rate(), transport.remaining(), depth, false).map_err(io_error)?;
    let mut encoder = Encoder::new(depth);
    let mut pcm = vec![[0.; 2]; 8192];
    while transport.remaining() > 0 {
        let n = transport.read(renderer, &mut pcm, cancel)?;
        encoder.write(output, &pcm[..n])?;
        progress((transport.frame() - start).max(0) as u64);
    }
    Ok(encoder.levels)
}

/// Seekable WAV exports can preserve the packet boundaries and variable
/// drain length of an Audacity time track. Patch the WAV header in place.
pub fn export_file(
    renderer: &mut Renderer,
    frames: u64,
    depth: Depth,
    output: &mut (impl Write + Seek),
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64),
) -> Result<Levels, String> {
    let Some(warp) = renderer.time_warp() else {
        return export(renderer, frames, depth, output, cancel, progress);
    };
    let start = renderer.frame();
    let end = range_end(renderer, frames)?;
    let rate = renderer.rate();
    let (min, max) = warp.rate_bounds();
    let mut stream = crate::timewarp::AudacityResampler::new(
        warp.clone().into(),
        rate,
        rate,
        start..end,
        warp.display().range_upper.max(max),
    )?;
    // A RIFF header cannot grow to RF64 in place. Reserve using an upper
    // bound on output length and a guard for the filter drain.
    let max_bytes = (frames as f64 / min + 4096.) * f64::from(depth.bits() / 4);
    let force64 = max_bytes > f64::from(u32::MAX);
    let first = output.stream_position().map_err(io_error)?;
    header(output, rate, 0, depth, force64).map_err(io_error)?;
    let mut encoder = Encoder::new(depth);
    let mut pcm = vec![[0.; 2]; 8192];
    let mut done = 0;
    loop {
        let n = stream.read(&mut pcm, |at, s| renderer.read_at(at, s, cancel))?;
        if n == 0 {
            break;
        }
        encoder.write(output, &pcm[..n])?;
        done += n as u64;
        progress((renderer.frame() - start).max(0) as u64);
    }
    let last = output.stream_position().map_err(io_error)?;
    output.seek(SeekFrom::Start(first)).map_err(io_error)?;
    header(output, rate, done, depth, force64).map_err(io_error)?;
    output.seek(SeekFrom::Start(last)).map_err(io_error)?;
    Ok(encoder.levels)
}

fn io_error(e: io::Error) -> String {
    e.to_string()
}

fn range_end(renderer: &Renderer, frames: u64) -> Result<i64, String> {
    renderer
        .frame()
        .checked_add_unsigned(frames)
        .ok_or_else(|| "Mixdown duration exceeds the project clock".into())
}

struct Encoder {
    depth: Depth,
    levels: Levels,
    bytes: Vec<u8>,
    dither: Dither,
}

impl Encoder {
    fn new(depth: Depth) -> Self {
        Self {
            depth,
            levels: Levels::default(),
            dither: Dither(0x41c64e6d),
            bytes: Vec::with_capacity(8192 * 8),
        }
    }
    fn write(&mut self, out: &mut impl Write, pcm: &[Frame]) -> Result<(), String> {
        self.bytes.clear();
        for &frame in pcm {
            encode(
                &mut self.bytes,
                frame,
                self.depth,
                &mut self.dither,
                &mut self.levels,
            );
        }
        out.write_all(&self.bytes).map_err(io_error)
    }
}

struct Dither(u32);
impl Dither {
    fn uniform(&mut self) -> f64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x as f64 / 4294967296.
    }
    fn quantize(&mut self, x: f32, bits: u16) -> i32 {
        let scale = f64::from(1u32 << (bits - 1));
        let noise = self.uniform() - self.uniform();
        (f64::from(x) * scale + noise)
            .round()
            .clamp(-scale, scale - 1.) as i32
    }
}

fn encode(dst: &mut Vec<u8>, frame: Frame, depth: Depth, dither: &mut Dither, levels: &mut Levels) {
    for x in frame {
        levels.peak = levels.peak.max(x.abs());
        levels.over += u64::from(x.abs() > 1.);
        if depth == Depth::Float32 {
            dst.extend(x.to_le_bytes());
        } else {
            let b = dither.quantize(x, depth.bits()).to_le_bytes();
            dst.extend(&b[..usize::from(depth.bits() / 8)]);
        }
    }
}

fn header(
    w: &mut impl Write,
    rate: u32,
    frames: u64,
    depth: Depth,
    force64: bool,
) -> io::Result<()> {
    let align = depth.bits() / 4;
    let data = frames
        .checked_mul(u64::from(align))
        .filter(|&n| n < u64::MAX - 128)
        .ok_or_else(|| io::Error::other("Wave file is too large"))?;
    let float = depth == Depth::Float32;
    let riff = data + 36 + if float { 14 } else { 0 };
    let large = force64 || riff > u64::from(u32::MAX);
    let size = |v: u64| if large { u32::MAX } else { v as u32 };
    let mut h = Vec::<u8>::with_capacity(96);
    h.extend_from_slice(if large { b"RF64" } else { b"RIFF" });
    h.extend_from_slice(&size(riff).to_le_bytes());
    h.extend_from_slice(b"WAVE");
    if large {
        h.extend_from_slice(b"ds64");
        h.extend_from_slice(&28u32.to_le_bytes());
        h.extend_from_slice(&(riff + 36).to_le_bytes());
        h.extend_from_slice(&data.to_le_bytes());
        h.extend_from_slice(&frames.to_le_bytes());
        h.extend_from_slice(&0u32.to_le_bytes());
    }
    h.extend_from_slice(b"fmt ");
    h.extend_from_slice(&(if float { 18u32 } else { 16 }).to_le_bytes());
    h.extend_from_slice(&(if float { 3u16 } else { 1 }).to_le_bytes());
    h.extend_from_slice(&2u16.to_le_bytes());
    h.extend_from_slice(&rate.to_le_bytes());
    h.extend_from_slice(&(rate * u32::from(align)).to_le_bytes());
    h.extend_from_slice(&align.to_le_bytes());
    h.extend_from_slice(&depth.bits().to_le_bytes());
    if float {
        h.extend_from_slice(&0u16.to_le_bytes());
        h.extend_from_slice(b"fact");
        h.extend_from_slice(&4u32.to_le_bytes());
        h.extend_from_slice(&(frames.min(u32::MAX as u64) as u32).to_le_bytes());
    }
    h.extend_from_slice(b"data");
    h.extend_from_slice(&size(data).to_le_bytes());
    w.write_all(&h)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn float_retains_headroom_and_header_counts_exact_frames() {
        let mut s = crate::Session::new("", 48000);
        let audio = crate::Audio::planar(48000, vec![vec![1.2], vec![-1.2]]).unwrap();
        s.append(audio, "", 0., None);
        for (depth, length) in [(Depth::Float32, 66), (Depth::Pcm24, 50), (Depth::Pcm16, 48)] {
            let mut r = Renderer::new(s.clone(), 48000, 0.).unwrap();
            let mut data = Vec::new();
            let stats = export(&mut r, 1, depth, &mut data, &false.into(), |_| {}).unwrap();
            assert_eq!(stats.over, 2);
            assert_eq!(data.len(), length);
            assert_eq!(data[4] as usize, length - 8);
            match depth {
                Depth::Float32 => {
                    assert_eq!(f32::from_le_bytes(data[58..62].try_into().unwrap()), 1.2)
                }
                Depth::Pcm24 => assert_eq!(&data[44..], &[255, 255, 127, 0, 0, 128]),
                Depth::Pcm16 => assert_eq!(&data[44..], &[255, 127, 0, 128]),
            }
        }
    }
    #[test]
    fn tpdf_is_centered_and_not_silent() {
        let mut d = Dither(1);
        let mut sum = 0;
        let mut nonzero = 0;
        for _ in 0..100000 {
            let x = d.quantize(0., 24);
            sum += x;
            nonzero += x.abs();
        }
        assert!(sum.abs() < 1000);
        assert!((24_000..26_000).contains(&nonzero));
    }
    #[test]
    fn large_file_writes_64_bit_sizes() {
        let mut h = Vec::new();
        header(&mut h, 44100, 1 << 32, Depth::Pcm16, false).unwrap();
        assert_eq!(&h[..4], b"RF64");
        assert_eq!(u64::from_le_bytes(h[28..36].try_into().unwrap()), 1 << 34);
    }
}
