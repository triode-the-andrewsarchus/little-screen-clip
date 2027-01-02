//! Audio source mapping and stretch preparation run on the render worker.
use super::{Frame, Window, sampler::Sampler};
use crate::{Audio, Bank, Clip, Id, PageCache, PitchMode, stretch};
use std::{
    collections::HashMap,
    sync::{Arc, atomic::AtomicBool},
};

#[derive(Hash, PartialEq, Eq)]
struct Key(Id, u64, u64, Option<Windowed>);

/// Clip playback uses visible PCM only. Trims influence both transient analysis
/// and latency priming so they must participate in the prepared-source key.
#[derive(Clone, Copy, Hash, PartialEq, Eq)]
struct Windowed {
    from: u64,
    input: u64,
    output: u64,
    voice: bool,
}

impl Windowed {
    fn for_clip(clip: &Clip, audio: &Audio) -> Option<Self> {
        if clip.pitch_mode == PitchMode::General
            || clip.cents.fract() != 0.
            || clip.cents.abs() > 1200.
            || audio.channels() > 2
        {
            return None;
        }
        let rate = f64::from(audio.rate);
        let from = (clip.offset * rate).round() as u64;
        let end = (clip.source_end() * rate).round() as u64;
        Some(Self {
            from,
            input: end.min(audio.frames()).saturating_sub(from),
            output: (clip.duration * rate).round().max(1.) as u64,
            voice: clip.pitch_mode == PitchMode::Voice,
        })
    }
}

#[derive(Default)]
pub(super) struct AudioReader {
    pub sampler: Sampler,
    pub engine: Option<Box<dyn super::AudacityEngine>>,
    prepared: HashMap<Key, Arc<Audio>>,
    samples: usize,
}

impl AudioReader {
    fn source(
        &mut self,
        clip: &Clip,
        media: &Bank,
        cancel: &AtomicBool,
    ) -> Result<(Arc<Audio>, f64), String> {
        let original = media.get(&clip.source).ok_or("Missing audio source")?;
        if !clip.transformed() {
            return Ok((original.clone(), 0.));
        }
        let portion = self
            .engine
            .as_ref()
            .and_then(|_| Windowed::for_clip(clip, original));
        let key = Key(
            clip.source,
            clip.stretch.to_bits(),
            clip.cents.to_bits(),
            portion,
        );
        let origin = if portion.is_some() { clip.offset } else { 0. };
        if let Some(audio) = self.prepared.get(&key) {
            return Ok((audio.clone(), origin));
        }
        let (from, n, output) = match portion {
            Some(p) => (p.from, p.input, p.output),
            None => (
                0,
                original.frames(),
                (original.frames() as f64 * clip.stretch).ceil() as u64,
            ),
        };
        if n.max(output) > (32 << 20) / original.channels() as u64 {
            return Err("This region is too long for the in-memory pitch and stretch pass".into());
        }
        let input = read(original, from, n as usize, &mut self.sampler.cache, cancel)?;
        let data = if let (Some(_), Some(engine)) = (portion, &mut self.engine) {
            let mut data = vec![vec![0.; output as usize]; input.len()];
            engine.pitch(clip, original.rate, &input, &mut data, cancel)?;
            data
        } else {
            let channels: Vec<_> = input.iter().map(Vec::as_slice).collect();
            stretch::transform(&channels, original.rate, clip.stretch, clip.cents, cancel)?
        };
        drop(input);
        let audio = Arc::new(Audio::planar(original.rate, data)?);
        let size = audio.frames() as usize * audio.channels();
        if self.samples + size > 64 << 20 {
            self.prepared.clear();
            self.samples = 0;
        }
        self.samples += size;
        self.prepared.insert(key, audio.clone());
        Ok((audio, origin))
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
        let (audio, trim) = self.source(clip, media, cancel)?;
        let rate = audio.rate as f64;
        let step = rate / w.rate;
        let origin = if clip.reverse {
            (clip.source_end() - trim) * clip.stretch * rate - 1.
        } else {
            (clip.offset - trim) * clip.stretch * rate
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
            let src = trim + positions[k - i] / rate / clip.stretch;
            let level = f64::from(clip.gain * clip.fades(at))
                * clip.envelope.amplitude(src, 1. / (w.rate * clip.stretch));
            let [a, b] = scratch[k - i];
            out[k][0] += (f64::from(a) * level) as f32;
            out[k][1] += (f64::from(b) * level) as f32;
        }
        Ok(())
    }
}

fn read(
    audio: &Audio,
    start: u64,
    n: usize,
    cache: &mut PageCache,
    cancel: &AtomicBool,
) -> Result<Vec<Vec<f32>>, String> {
    let mut pcm = vec![vec![0.; n]; audio.channels()];
    for (channel, data) in pcm.iter_mut().enumerate() {
        for (i, chunk) in data.chunks_mut(65536).enumerate() {
            super::check(cancel)?;
            audio.read_cached(channel, start + (i * 65536) as u64, chunk, cache)?;
        }
    }
    Ok(pcm)
}
