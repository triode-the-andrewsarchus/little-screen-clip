//! Resolve the active project's sample blocks. Do not query undo history,
//! autosave records, external PCM aliases or data named by plug-in state.
use super::{AtomicBool, Block, Connection, Element, Index, Part, Result, check, index, saved};
use crate::{Audio, Bank, Page, Peak, STRIDE, Session};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

const PAGE_MAX: usize = 4 << 20;
const SUMMARY_BUDGET: usize = 128 << 20;
const PCM16: i32 = 0x20001;
const PCM24: i32 = 0x40001;
const FLOAT: i32 = 0x4000f;

fn decode(bytes: &[u8], format: i32, count: usize) -> Result<Vec<f32>> {
    let width = match format {
        PCM16 => 2,
        PCM24 | FLOAT => 4,
        _ => return Err("Unsupported Audacity sample format".into()),
    };
    if count > PAGE_MAX || bytes.len() != count * width {
        return Err("Truncated or oversized Audacity sample block".into());
    }
    let out = match format {
        PCM16 => bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&s| i16::from_le_bytes(s) as f32 / 32768.)
            .collect(),
        // The SQLite format stores 24 significant bits in a signed 32-bit word.
        PCM24 => bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&s| ((i32::from_le_bytes(s) << 8) >> 8) as f32 / 8388608.)
            .collect(),
        _ => bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&s| f32::from_le_bytes(s))
            .collect(),
    };
    Ok(out)
}

fn summary(bytes: &[u8], count: usize) -> Result<Vec<Peak>> {
    let n = count.div_ceil(STRIDE);
    if bytes.len() < n * 12 {
        return Err("Short Audacity waveform summary".into());
    }
    Ok(bytes
        .as_chunks::<12>()
        .0
        .iter()
        .take(n)
        .map(|v| Peak {
            lo: f32::from_le_bytes(v[..4].try_into().unwrap()),
            hi: f32::from_le_bytes(v[4..8].try_into().unwrap()),
        })
        .collect())
}

type Shared = Arc<Mutex<Connection>>;

fn query<T>(
    db: &Shared,
    id: i64,
    sql: &str,
    get: impl FnOnce(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> Result<T> {
    let db = db.lock().map_err(|_| "Audacity snapshot is unavailable")?;
    let mut stmt = db
        .prepare_cached(sql)
        .map_err(|e| format!("Invalid sample block index: {e}"))?;
    stmt.query_row([id], get)
        .map_err(|e| format!("Cannot read Audacity sample block {id}: {e}"))
}

fn database_page(db: Shared, id: i64, count: usize) -> Result<Arc<Page>> {
    let (format, bytes): (i32, Vec<u8>) = query(
        &db,
        id,
        "SELECT sampleformat, summary256 FROM main.sampleblocks WHERE blockid = ?1",
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if !matches!(format, PCM16 | PCM24 | FLOAT) {
        return Err("Unsupported Audacity sample format".into());
    }
    let peaks = summary(&bytes, count)?;
    Page::deferred(count as u64, peaks, move || {
        let pcm: Vec<u8> = query(
            &db,
            id,
            "SELECT samples FROM main.sampleblocks WHERE blockid = ?1",
            |r| r.get(0),
        )?;
        decode(&pcm, format, count)
    })
}

/// Use the committed document of a private, immutable, read-restricted snapshot.
/// The connection stays alive as long as one deferred sample page references it.
pub fn load(db: Connection, title: &str, cancel: &AtomicBool) -> Result<Session> {
    let info = index(&saved(&db, cancel)?, title, cancel)?;
    let db = Arc::new(Mutex::new(db));
    resolve(info, cancel, |part, _| match part.block {
        Block::Database(id) => database_page(db.clone(), id, part.frames as usize),
        _ => Err("Unexpected external media in an Audacity database".into()),
    })
}

fn resolve(
    info: Index,
    cancel: &AtomicBool,
    mut page: impl FnMut(&Part, u32) -> Result<Arc<Page>>,
) -> Result<Session> {
    let mut media = Bank::new();
    let mut unique: HashMap<Part, Arc<Page>> = HashMap::new();
    let mut remaining = SUMMARY_BUDGET;
    for (source, id) in info.sources {
        let mut channels = Vec::new();
        for seq in source.channels {
            let mut pages = Vec::with_capacity(seq.len());
            for part in seq {
                check(cancel)?;
                if let Some(p) = unique.get(&part) {
                    pages.push(p.clone());
                    continue;
                }
                let data = if part.block == Block::Silence {
                    Page::silent(part.frames)
                } else {
                    if part.frames > PAGE_MAX as u64 {
                        return Err("Oversized Audacity block".into());
                    }
                    let cost = (part.frames as usize).div_ceil(STRIDE) * size_of::<Peak>();
                    remaining = remaining
                        .checked_sub(cost)
                        .ok_or("Audacity overview exceeds memory budget")?;
                    page(&part, source.rate)?
                };
                pages.push(data.clone());
                unique.insert(part, data);
            }
            channels.push(pages);
        }
        media.insert(id, Arc::new(Audio::pages(source.rate, channels)?));
    }
    let session = Session {
        project: info.project,
        media,
    };
    session.validate()?;
    Ok(session)
}

/// Load an XML AUP with a caller-provided, guarded reader for adjacent AU
/// block files. The caller receives a single filename, never a relative path.
pub fn load_legacy(
    root: &Element,
    title: &str,
    cancel: &AtomicBool,
    mut read: impl FnMut(&str) -> Result<Vec<u8>>,
) -> Result<Session> {
    let info = index(root, title, cancel)?;
    let mut remaining = 512usize << 20;
    resolve(info, cancel, |part, rate| {
        let Block::Legacy(filename) = &part.block else {
            return Err("Audacity project uses an external media alias. Save a self-contained copy in Audacity.".into());
        };
        let frames = part.frames as usize;
        remaining = remaining
            .checked_sub(frames * 4)
            .ok_or("Legacy Audacity audio exceeds 512 MiB")?;
        let bytes = read(filename)?;
        Page::samples(au(&bytes, frames, rate)?)
    })
}

fn au(bytes: &[u8], count: usize, rate: u32) -> Result<Vec<f32>> {
    let header = bytes.get(..24).ok_or("Short Audacity AU header")?;
    let little = match &header[..4] {
        b".snd" => false,
        b"dns." => true,
        _ => return Err("Missing Audacity AU header".into()),
    };
    let word = |i: usize| {
        let v = header[i..i + 4].try_into().unwrap();
        if little {
            u32::from_le_bytes(v)
        } else {
            u32::from_be_bytes(v)
        }
    };
    let start = word(4) as usize;
    if start < 24 || word(16) != rate || word(20) != 1 {
        return Err("Mismatched legacy Audacity source".into());
    }
    let encoding = word(12);
    let width = match encoding {
        3 => 2,
        4 => 3,
        6 => 4,
        _ => return Err("Unsupported Audacity AU encoding".into()),
    };
    let data = bytes
        .get(start..)
        .filter(|s| s.len() == width * count)
        .ok_or("Invalid legacy Audacity sample count")?;
    Ok(data
        .chunks_exact(width)
        .map(|s| {
            let mut b = [0u8; 4];
            b[..width].copy_from_slice(s);
            if !little {
                b[..width].reverse();
            }
            match encoding {
                3 => (u32::from_le_bytes(b) as i16) as f32 / 32768.,
                4 => ((i32::from_le_bytes(b) << 8) >> 8) as f32 / 8388608.,
                _ => f32::from_le_bytes(b),
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn formats_decode_without_changing_headroom() {
        assert_eq!(decode(&i16::MIN.to_le_bytes(), PCM16, 1).unwrap(), [-1.]);
        assert_eq!(
            decode(&[0, 0, 128, 255, 0, 0, 64, 0], PCM24, 2).unwrap(),
            [-1., 0.5]
        );
        assert_eq!(decode(&1.5f32.to_le_bytes(), FLOAT, 1).unwrap(), [1.5]);
        assert!(decode(&[1, 2], FLOAT, 1).is_err());
        assert!(decode(&[], 42, 1).is_err());
    }
    #[test]
    fn xml_block_and_silence_only_permit_a_basename() {
        let xml = r#"<project><wavetrack><waveclip><sequence numsamples="4">
        <waveblock start="0"><simpleblockfile filename="e0011abc.au"/></waveblock>
        <waveblock start="2"><silentblockfile len="2"/></waveblock></sequence></waveclip></wavetrack></project>"#;
        let read = |s: &str| super::super::legacy(s.as_bytes(), &false.into()).unwrap();
        let session = load_legacy(&read(xml), "test", &false.into(), |name| {
            assert_eq!(name, "e0011abc.au");
            let bytes = [0x2e736e64u32, 24, 4, 3, 44100, 1, 0xc0004000]
                .into_iter()
                .flat_map(u32::to_le_bytes)
                .collect();
            Ok(bytes)
        })
        .unwrap();
        let mut pcm = [0.; 4];
        session
            .media
            .values()
            .next()
            .unwrap()
            .read(0, 0, &mut pcm)
            .unwrap();
        assert_eq!(pcm, [0.5, -0.5, 0., 0.]);
        let bad = xml.replace("e0011abc.au", "../file.au");
        assert!(
            load_legacy(&read(&bad), "test", &false.into(), |_| panic!(
                "external read"
            ))
            .is_err()
        );
        assert!(load_legacy(&read(xml), "test", &false.into(), |_| Err("missing".into())).is_err());
    }
}
