use crate::{Audio, Id, PageCache};
use rusqlite::{Connection, Statement, params};
use std::collections::{HashMap, hash_map::Entry};
use std::sync::atomic::AtomicBool;

use super::{Result, check_cancel, sql_error};

pub(super) const BLOCK_FRAMES: usize = 262_144;
pub(super) const FLOAT32: i32 = 0x4000f;
const SUMMARY_SMALL: usize = crate::STRIDE;
const SUMMARY_LARGE: usize = 65_536;
const TRIPLE_BYTES: usize = 3 * size_of::<f32>();

pub(super) struct BlockRef {
    pub start: u64,
    pub frames: usize,
    pub row: i64,
}

pub(super) struct SampleBlocks<'a> {
    insert: Statement<'a>,
    sources: HashMap<(Id, usize), Vec<BlockRef>>,
    cancel: &'a AtomicBool,
}

impl<'a> SampleBlocks<'a> {
    pub fn new(db: &'a Connection, cancel: &'a AtomicBool) -> Result<Self> {
        let insert = db
            .prepare(
                "INSERT INTO main.sampleblocks
                 (sampleformat, summin, summax, sumrms, summary256, summary64k, samples)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )
            .map_err(sql_error)?;
        Ok(Self {
            insert,
            sources: HashMap::new(),
            cancel,
        })
    }

    pub fn channel(&mut self, id: Id, audio: &Audio, channel: usize) -> Result<&[BlockRef]> {
        let entry = match self.sources.entry((id, channel)) {
            Entry::Occupied(entry) => return Ok(entry.into_mut()),
            Entry::Vacant(entry) => entry,
        };
        let mut samples = vec![0.; BLOCK_FRAMES];
        let mut cache = PageCache::default();
        let mut blocks = Vec::new();
        let mut start = 0;
        while start < audio.frames() {
            check_cancel(self.cancel)?;
            let count = (audio.frames() - start).min(BLOCK_FRAMES as u64) as usize;
            let samples = &mut samples[..count];
            audio.read_cached(channel, start, samples, &mut cache)?;
            if !samples.iter().all(|sample| sample.is_finite()) {
                return Err("Cannot store nonfinite Audacity audio samples".into());
            }
            let row = insert_block(&mut self.insert, samples)?;
            blocks.push(BlockRef {
                start,
                frames: count,
                row,
            });
            start += count as u64;
        }
        Ok(entry.insert(blocks))
    }
}

#[derive(Clone, Copy)]
struct Stats {
    min: f32,
    max: f32,
    energy: f64,
    count: usize,
}

impl Stats {
    const EMPTY: Self = Self {
        min: f32::MAX,
        max: -f32::MAX,
        energy: 0.,
        count: 0,
    };

    fn samples(samples: &[f32]) -> Self {
        let mut stats = Self::EMPTY;
        for &sample in samples {
            stats.min = stats.min.min(sample);
            stats.max = stats.max.max(sample);
            stats.energy += f64::from(sample).powi(2);
        }
        stats.count = samples.len();
        stats
    }

    fn add(&mut self, other: Self) {
        self.min = self.min.min(other.min);
        self.max = self.max.max(other.max);
        self.energy += other.energy;
        self.count += other.count;
    }

    fn rms(self) -> f64 {
        (self.energy / self.count.max(1) as f64).sqrt()
    }

    fn append(self, bytes: &mut Vec<u8>) {
        for value in [self.min, self.max, self.rms() as f32] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
}

fn insert_block(statement: &mut Statement<'_>, samples: &[f32]) -> Result<i64> {
    let groups = samples.len().div_ceil(SUMMARY_LARGE);
    let mut summary_large = Vec::with_capacity(groups * TRIPLE_BYTES);
    let mut summary_small =
        Vec::with_capacity(groups * SUMMARY_LARGE / SUMMARY_SMALL * TRIPLE_BYTES);
    let mut total = Stats::EMPTY;
    for outer in samples.chunks(SUMMARY_LARGE) {
        let mut group = Stats::EMPTY;
        for inner in outer.chunks(SUMMARY_SMALL) {
            let stats = Stats::samples(inner);
            stats.append(&mut summary_small);
            group.add(stats);
        }
        // Audacity indexes 256 fine summaries per coarse summary regardless
        // of the last block's length. Empty entries are extrema sentinels.
        let unused = (SUMMARY_LARGE - outer.len()) / SUMMARY_SMALL;
        for _ in 0..unused {
            Stats::EMPTY.append(&mut summary_small);
        }
        group.append(&mut summary_large);
        total.add(group);
    }

    let pcm: Vec<_> = samples
        .iter()
        .flat_map(|sample| sample.to_le_bytes())
        .collect();
    statement
        .insert(params![
            FLOAT32,
            total.min,
            total.max,
            total.rms(),
            summary_small,
            summary_large,
            pcm
        ])
        .map_err(sql_error)
}
