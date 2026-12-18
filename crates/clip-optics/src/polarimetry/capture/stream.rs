//! All numeric samples are interleaved RGB in row-major order. Integer
//! words and IEEE floats use little endian. A final SHA-256 covers the
//! original prefix and samples, so changes to calibration are detected too.
use super::{Encoding, Exposure, Manifest};
use crate::archive::checked::{self, BLOCK};
use std::{
    borrow::Cow,
    io::{Read, Write},
    sync::atomic::AtomicBool,
};

#[derive(Debug, PartialEq)]
pub enum Pixels<'a> {
    Byte(Cow<'a, [u8]>),
    Word(Cow<'a, [u16]>),
    Float(Cow<'a, [f32]>),
}

impl Pixels<'_> {
    pub(crate) fn layout(&self) -> (Encoding, usize) {
        match self {
            Self::Byte(data) => (Encoding::Rgb8, data.len()),
            Self::Word(data) => (Encoding::Rgb16, data.len() * 2),
            Self::Float(data) => (Encoding::Rgb32F, data.len() * 4),
        }
    }

    pub(crate) fn blocks(
        &self,
        mut emit: impl FnMut(&[u8]) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut buffer = Vec::with_capacity(BLOCK);
        match self {
            Self::Byte(data) => {
                for block in data.chunks(BLOCK) {
                    emit(block)?;
                }
            }
            Self::Word(data) => {
                for block in data.chunks(BLOCK / 2) {
                    buffer.clear();
                    buffer.extend(block.iter().flat_map(|v| v.to_le_bytes()));
                    emit(&buffer)?;
                }
            }
            Self::Float(data) => {
                for block in data.chunks(BLOCK / 4) {
                    if !block.iter().all(|v| v.is_finite()) {
                        return Err("Non-finite exposure sample.".into());
                    }
                    buffer.clear();
                    buffer.extend(block.iter().flat_map(|v| v.to_le_bytes()));
                    emit(&buffer)?;
                }
            }
        }
        Ok(())
    }
}

/// Write one self-contained measurement set. Each frame can borrow the
/// original native samples. The encoder retains at most one block of scratch.
pub fn encode<'a>(
    output: &mut impl Write,
    manifest: &Manifest,
    cancel: &AtomicBool,
    mut source: impl FnMut(usize) -> Option<Pixels<'a>>,
) -> Result<(), String> {
    checked::write(output, &manifest.prefix()?, cancel, |put| {
        for (i, frame) in manifest.frames() {
            let samples = source(i).ok_or("Missing exposure in capture.")?;
            if samples.layout() != (frame.encoding, frame.bytes()?) {
                return Err(format!("Exposure {} has changed size or encoding.", i + 1));
            }
            samples.blocks(&mut *put)?;
        }
        Ok(())
    })
}

impl Pixels<'static> {
    fn empty(encoding: Encoding, bytes: usize) -> Result<Self, String> {
        fn reserve<T>(size: usize) -> Result<Vec<T>, String> {
            let mut data = Vec::new();
            data.try_reserve_exact(size / std::mem::size_of::<T>())
                .map_err(|e| e.to_string())?;
            Ok(data)
        }
        Ok(match encoding {
            Encoding::Rgb8 => Self::Byte(reserve(bytes)?.into()),
            Encoding::Rgb16 => Self::Word(reserve(bytes)?.into()),
            Encoding::Rgb32F => Self::Float(reserve(bytes)?.into()),
        })
    }

    // BLOCK and the manifest's byte count are multiples of the word
    // size, so a block never leaves an incomplete sample.
    fn append(&mut self, chunk: &[u8]) -> Result<(), String> {
        match self {
            Pixels::Byte(v) => v.to_mut().extend_from_slice(chunk),
            Pixels::Word(v) => v.to_mut().extend(
                chunk
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .copied()
                    .map(u16::from_le_bytes),
            ),
            Pixels::Float(v) => {
                let samples = chunk
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .copied()
                    .map(f32::from_le_bytes);
                let start = v.len();
                v.to_mut().extend(samples);
                if !v[start..].iter().all(|v| v.is_finite()) {
                    return Err("Non-finite exposure sample.".into());
                }
            }
        }
        Ok(())
    }
    pub(crate) fn read(
        reader: &mut checked::Reader<'_, impl Read>,
        encoding: Encoding,
        bytes: usize,
    ) -> Result<Self, String> {
        let mut data = Pixels::empty(encoding, bytes)?;
        reader.read(bytes, |block| data.append(block))?;
        Ok(data)
    }
}

/// Decode one frame at a time. Keep delivered frames private until the
/// final integrity check succeeds. The caller supplies the exact file length.
pub fn decode(
    input: &mut impl Read,
    length: u64,
    cancel: &AtomicBool,
    mut receive: impl FnMut(usize, &Exposure, Pixels<'static>) -> Result<(), String>,
) -> Result<Manifest, String> {
    let (manifest, prefix) = Manifest::parse(input, length)?;
    let mut reader = checked::Reader::new(input, &prefix, cancel)?;
    for (i, frame) in manifest.frames() {
        let samples = Pixels::read(&mut reader, frame.encoding, frame.bytes()?)?;
        receive(i, frame, samples)?;
    }
    reader.finish()?;
    Ok(manifest)
}
