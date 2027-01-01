use super::Document;
use clip_file_formats::inspection::binary::{Builder, Layout, Profile, uf2_payload_size};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

const BINS: usize = 65536;

pub(super) fn inspect(path: &Path, cancelled: &AtomicBool) -> Result<Document, String> {
    let (mut file, source) =
        crate::file_source::ReadCheck::default().open(path, None, cancelled)?;
    let doc = inspect_held(&mut file, cancelled)?;
    source.check_file(&file)?;
    source.check()?;
    Ok(doc)
}
pub(in crate::file_manager) fn inspect_held(
    file: &mut File,
    cancelled: &AtomicBool,
) -> Result<Document, String> {
    let Layout {
        size,
        sections,
        icon,
        description,
        uf2,
    } = Layout::read(file)?;
    file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    let Summary {
        values,
        hash,
        payloads,
        profile,
    } = summarize(file, size, uf2, cancelled)?;
    Ok(Document {
        profile,
        size,
        description,
        sections,
        values,
        hash,
        icon,
        uf2: uf2 && !payloads.is_empty(),
        uf2_payload: payloads,
    })
}
struct Summary {
    values: Vec<u8>,
    hash: String,
    payloads: Vec<u16>,
    profile: Box<Profile>,
}

fn summarize(
    file: &mut File,
    size: u64,
    uf2: bool,
    cancelled: &AtomicBool,
) -> Result<Summary, String> {
    let mut profile = Builder::new(size);
    let bins = (size.min(BINS as u64) as usize).max(1);
    let mut sums = vec![0u64; bins];
    let mut counts = vec![0u64; bins];
    let mut hash = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    let mut offset = 0u64;
    let mut payloads = Vec::new();
    loop {
        if cancelled.load(Ordering::Relaxed) {
            return Err("Preview cancelled".into());
        }
        let count = (size.saturating_sub(offset)).min(buffer.len() as u64) as usize;
        if count == 0 {
            break;
        }
        file.read_exact(&mut buffer[..count])
            .map_err(|e| e.to_string())?;
        if uf2 && size / 512 <= 1_000_000 {
            for block in buffer[..count].as_chunks::<512>().0.iter() {
                payloads.push(uf2_payload_size(block).unwrap_or(0));
            }
        }
        profile.push(&buffer[..count]);
        hash.update(&buffer[..count]);
        let mut consumed = 0;
        while consumed < count {
            let bin =
                ((offset as u128 * bins as u128 / size.max(1) as u128) as usize).min(bins - 1);
            let boundary = (((bin + 1) as u128 * size as u128).div_ceil(bins as u128)) as u64;
            let length = (boundary.saturating_sub(offset) as usize)
                .max(1)
                .min(count - consumed);
            sums[bin] += buffer[consumed..consumed + length]
                .iter()
                .map(|&b| u64::from(b))
                .sum::<u64>();
            counts[bin] += length as u64;
            offset += length as u64;
            consumed += length;
        }
    }
    if offset != size {
        return Err("Binary changed while reading".into());
    }
    Ok(Summary {
        profile: Box::new(profile.finish()),
        values: sums
            .into_iter()
            .zip(counts)
            .map(|(sum, n)| sum.checked_div(n).unwrap_or(0) as u8)
            .collect(),
        hash: format!("{:x}", hash.finalize()),
        payloads,
    })
}
