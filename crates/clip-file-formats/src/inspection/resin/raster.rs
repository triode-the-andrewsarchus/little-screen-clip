use super::{Job, Record, read_at};
use std::{
    fs::File,
    sync::atomic::{AtomicBool, Ordering},
};

pub(super) struct Picture {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

fn payload(file: &File, ptr: u64, len: u32, limit: u32) -> Result<Vec<u8>, String> {
    if ptr == 0 || len == 0 || len > limit {
        return Err("Invalid or oversized resin image data".into());
    }
    let mut data = vec![0; len as usize];
    read_at(file, ptr, &mut data)?;
    Ok(data)
}

fn preview(width: u32, height: u32) -> Result<Picture, String> {
    if !(1..=2048).contains(&width) || !(1..=2048).contains(&height) {
        return Err("Unsupported printer thumbnail size".into());
    }
    Ok(Picture {
        width: width as usize,
        height: height as usize,
        rgba: Vec::with_capacity((width * height * 4) as usize),
    })
}

fn channel5(v: u16) -> u8 {
    ((v & 31) * 255 / 31) as u8
}

pub(super) fn workshop_preview(file: &File, ptr: u64) -> Result<Picture, String> {
    let h = Record::<28>::named(file, ptr, b"PREVIEW\0")?;
    let mut image = preview(h.word(16), h.word(24))?;
    let len = (image.width * image.height * 2) as u32;
    if h.word(12) < len + 12 {
        return Err("Incomplete printer thumbnail".into());
    }
    let data = payload(file, ptr + 28, len, 8 << 20)?;
    for &b in data.as_chunks::<2>().0 {
        let color = u16::from_le_bytes(b);
        image.rgba.extend_from_slice(&[
            channel5(color >> 11),
            (((color >> 5) & 63) * 255 / 63) as u8,
            channel5(color),
            255,
        ]);
    }
    Ok(image)
}

pub(super) fn chitu_preview(file: &File, ptr: u64, cancel: &AtomicBool) -> Result<Picture, String> {
    let h = Record::<16>::load(file, ptr)?;
    let mut image = preview(h.word(0), h.word(4))?;
    let data = payload(file, h.address(8), h.word(12), 8 << 20)?;
    let mut words = data
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(u16::from_le_bytes);
    let mut remaining = image.width * image.height;
    while remaining > 0 {
        let c = words.next().ok_or("Short Chitu preview")?;
        let run = if c & 32 == 0 {
            1
        } else {
            1 + (words.next().ok_or("Missing RGB repeat")? & 4095) as usize
        };
        if run > remaining || cancel.load(Ordering::Relaxed) {
            return Err("Invalid or cancelled Chitu preview".into());
        }
        remaining -= run;
        let pixel = [channel5(c >> 11), channel5(c >> 6), channel5(c), 255];
        image.rgba.extend(std::iter::repeat_n(pixel, run).flatten());
    }
    Ok(image)
}

#[derive(Clone, Copy)]
pub(super) enum Encoding {
    Photon,
    Ctb,
    Protected,
    Pws(u32),
    Pwma,
}
impl Encoding {
    pub(super) fn workshop(self) -> bool {
        matches!(self, Self::Pwma | Self::Pws(_))
    }
    fn run(self, data: &mut std::slice::Iter<'_, u8>) -> Result<(u8, usize), String> {
        let &b = data.next().ok_or("Layer ended early")?;
        let pair = match self {
            Self::Photon | Self::Pws(_) => (if b >= 128 { 255 } else { 0 }, (b & 127) as usize),
            Self::Ctb => {
                let color = b & 127;
                (
                    color * 2 + u8::from(color > 0),
                    if b >= 128 { ctb_length(data)? } else { 1 },
                )
            }
            Self::Pwma => {
                let color = b >> 4;
                let mut n = (b & 15) as usize;
                if color == 0 || color == 15 {
                    n = n * 256 + *data.next().ok_or("Missing PWMA count")? as usize;
                }
                (color * 17, n)
            }
            Self::Protected => return Err("Protected layers unavailable".into()),
        };
        Ok(pair)
    }
}

fn ctb_length(data: &mut std::slice::Iter<'_, u8>) -> Result<usize, String> {
    let &b = data.next().ok_or("Missing CTB count")?;
    let extra = b.leading_ones();
    if extra > 3 {
        return Err("Invalid CTB run".into());
    }
    let mut n = (b & (127 >> extra)) as usize;
    for _ in 0..extra {
        n = n * 256 + *data.next().ok_or("Truncated CTB count")? as usize;
    }
    Ok(n)
}

// Sample directly from runs. No full-resolution 8K/16K mask is allocated.
struct Grid {
    stride: usize,
    width: usize,
    height: usize,
    source_width: usize,
    source_len: usize,
}

impl Grid {
    fn new(job: &Job) -> Result<Self, String> {
        let width = job.width as usize;
        let height = job.height as usize;
        if !(1..=32768).contains(&width)
            || !(1..=32768).contains(&height)
            || width * height > 256 << 20
        {
            return Err("Unsupported resin mask dimensions".into());
        }
        let stride = width.max(height).div_ceil(1536);
        Ok(Self {
            stride,
            width: width.div_ceil(stride),
            height: height.div_ceil(stride),
            source_width: width,
            source_len: width * height,
        })
    }
    fn plane(
        &self,
        data: &mut std::slice::Iter<'_, u8>,
        enc: Encoding,
        mask: &mut [u8],
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let mut end = 0;
        while end < self.source_len {
            if cancel.load(Ordering::Relaxed) {
                return Err("Layer cancelled".into());
            }
            let (gray, n) = enc.run(data)?;
            if n == 0 || n > self.source_len - end {
                return Err("Invalid resin mask run".into());
            }
            let mut at = end;
            end += n;
            // Pool the brightest exposure of every covered tile, including
            // partial tiles on the right and bottom. Split runs at row edges.
            while gray != 0 && at < end {
                let row = at / self.source_width;
                let x = at % self.source_width;
                let span = (end - at).min(self.source_width - x);
                let base = (row / self.stride) * self.width;
                let first = base + x / self.stride;
                let last = base + (x + span).div_ceil(self.stride);
                for cell in &mut mask[first..last] {
                    *cell = (*cell).max(gray);
                }
                at += span;
            }
        }
        Ok(())
    }
}

pub(super) fn mask(
    file: &File,
    offset: u64,
    len: u32,
    job: &Job,
    cancel: &AtomicBool,
) -> Result<Picture, String> {
    let grid = Grid::new(job)?;
    let planes = match job.encoding {
        Encoding::Pws(n) if !(1..=16).contains(&n) => {
            return Err("Too many anti-aliasing planes".into());
        }
        Encoding::Pws(n) => n as u16,
        _ => 1,
    };
    let bytes = payload(file, offset, len, 16 << 20)?;
    let mut data = bytes.iter();
    let mut mask = vec![0; grid.width * grid.height];
    let mut plane = vec![0u8; mask.len()];
    for _ in 0..planes {
        plane.fill(0);
        grid.plane(&mut data, job.encoding, &mut plane, cancel)?;
        for (total, &level) in mask.iter_mut().zip(&plane) {
            *total += u16::from(level);
        }
    }
    let mut rgba = Vec::with_capacity(mask.len() * 4);
    for sample in mask {
        let g = (sample / planes) as u8;
        rgba.extend_from_slice(&[g, g, g, 255]);
    }
    Ok(Picture {
        width: grid.width,
        height: grid.height,
        rgba,
    })
}

#[test]
fn reduction_keeps_thin_features_and_partial_tiles() {
    let grid = Grid {
        stride: 2,
        width: 3,
        height: 2,
        source_width: 5,
        source_len: 15,
    };
    let mut mask = [0; 6];
    // Entire second row exposed, plus bottom right pixel.
    grid.plane(
        &mut [5, 133, 4, 129].iter(),
        Encoding::Photon,
        &mut mask,
        &false.into(),
    )
    .unwrap();
    assert_eq!(mask, [255, 255, 255, 0, 0, 255]);
    mask.fill(0);
    grid.plane(
        &mut [0, 4, 0, 0, 8, 1, 2, 0, 0, 0, 0, 0, 0, 0, 0].iter(),
        Encoding::Ctb,
        &mut mask,
        &false.into(),
    )
    .unwrap();
    assert_eq!(mask, [9, 0, 17, 0, 0, 0]);
}

#[test]
fn ctb_single_exposed_row_survives_either_alignment() {
    let grid = Grid {
        stride: 2,
        width: 1024,
        height: 512,
        source_width: 2048,
        source_len: 2048 * 1024,
    };
    for row in [511, 512] {
        let mut data = Vec::new();
        for (value, n) in [
            (0x80, row * 2048u32),
            (0xff, 2048),
            (0x80, (1023 - row) * 2048),
        ] {
            let [_, a, b, c] = n.to_be_bytes();
            data.extend([value, a | 0xc0, b, c]);
        }
        let mut mask = vec![0; grid.width * grid.height];
        grid.plane(&mut data.iter(), Encoding::Ctb, &mut mask, &false.into())
            .unwrap();
        assert_eq!(mask.iter().filter(|&&level| level == 255).count(), 1024);
        assert_eq!(mask[(row as usize / 2) * grid.width], 255);
    }
}
