//! Audio source mapping and stretch preparation run on the render worker.
use super::{Frame, Window, sampler::Sampler};
use crate::{Audio, Bank, Clip, Id, PageCache, stretch};
use std::{
    collections::HashMap,
    sync::{Arc, atomic::AtomicBool},
};

#[derive(Hash, PartialEq, Eq)]
struct Key(Id, u64, u64);

#[derive(Default)]
pub(super) struct AudioReader {
    pub sampler: Sampler,
    prepared: HashMap<Key, Arc<Audio>>,
    samples: usize,
}

impl AudioReader {
    fn source(
        &mut self,
        clip: &Clip,
        media: &Bank,
        cancel: &AtomicBool,
    ) -> Result<Arc<Audio>, String> {
        let original = media.get(&clip.source).ok_or("Missing audio source")?;
        if !clip.transformed() {
            return Ok(original.clone());
        }
        let key = Key(clip.source, clip.stretch.to_bits(), clip.cents.to_bits());
        if let Some(audio) = self.prepared.get(&key) {
            return Ok(audio.clone());
        }
        // Work in source coordinates so two trimmed regions of one take
        // get exactly the same transform, including across a split point.
        let total = original.frames() * original.channels() as u64;
        if total > 32 << 20 || total as f64 * clip.stretch > (32 << 20) as f64 {
            return Err("This source is too long for the in-memory pitch and stretch pass".into());
        }
        let audio = prepare(original, clip, &mut self.sampler.cache, cancel)?;
        let size = audio.frames() as usize * audio.channels();
        if self.samples + size > 64 << 20 {
            self.prepared.clear();
            self.samples = 0;
        }
        self.samples += size;
        self.prepared.insert(key, audio.clone());
        Ok(audio)
    }
    pub fn add(
        &mut self,
        clip: &Clip,
        media: &Bank,
        w: Window,
        out: &mut [Frame],
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let first = w.frame(clip.start);
        let (i, j) = w.overlap(first, w.frame(clip.end()));
        if i >= j || clip.muted || clip.gain == 0. {
            return Ok(());
        }
        let audio = self.source(clip, media, cancel)?;
        let rate = audio.rate as f64;
        let step = rate / w.rate;
        let origin = if clip.reverse {
            clip.source_end() * clip.stretch * rate - 1.
        } else {
            clip.offset * clip.stretch * rate
        };
        let sign = if clip.reverse { -1. } else { 1. };
        let mut positions = [0.; super::BLOCK];
        let mut scratch = [[0.; 2]; super::BLOCK];
        for k in i..j {
            positions[k - i] = origin + sign * (w.at + k as i64 - first) as f64 * step;
        }
        self.sampler
            .sample(&audio, &positions[..j - i], step, &mut scratch[..j - i])?;
        for k in i..j {
            let at = clip.start + (w.at + k as i64 - first) as f64 / w.rate;
            let src = positions[k - i] / rate / clip.stretch;
            let level = f64::from(clip.gain * clip.fades(at))
                * clip.envelope.amplitude(src, 1. / (w.rate * clip.stretch));
            let [a, b] = scratch[k - i];
            out[k][0] += (f64::from(a) * level) as f32;
            out[k][1] += (f64::from(b) * level) as f32;
        }
        Ok(())
    }
}

fn prepare(
    audio: &Audio,
    clip: &Clip,
    cache: &mut PageCache,
    cancel: &AtomicBool,
) -> Result<Arc<Audio>, String> {
    let mut pcm = vec![vec![0.; audio.frames() as usize]; audio.channels()];
    for (channel, data) in pcm.iter_mut().enumerate() {
        for (i, chunk) in data.chunks_mut(65536).enumerate() {
            super::check(cancel)?;
            audio.read_cached(channel, (i * 65536) as u64, chunk, cache)?;
        }
    }
    let channels: Vec<_> = pcm.iter().map(Vec::as_slice).collect();
    let data = stretch::transform(&channels, audio.rate, clip.stretch, clip.cents, cancel)?;
    drop(pcm);
    Audio::planar(audio.rate, data).map(Arc::new)
}
