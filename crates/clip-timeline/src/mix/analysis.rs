//! Read only visible source windows. Sparse zoomed-out views never decode the
//! intervening hours of audio. Adjacent columns share their overlapping PCM.
use super::{AudacityEngine, AudioReader, BLOCK, Frame, Window, check};
use crate::{
    Id, Kind, Session,
    spectral::analysis::{Analyzer, Scale},
};
use std::sync::atomic::AtomicBool;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spectrogram {
    pub track: Id,
    pub start: f64,
    pub end: f64,
    pub scale: Scale,
    pub width: usize,
    pub height: usize,
}

impl Spectrogram {
    /// Return 0..255 for -120..0 dBFS. This is the actual region sum, with
    /// pitch, fades and trim, before spectral edits and track inserts.
    pub fn compute(
        self,
        s: &Session,
        engine: Option<Box<dyn AudacityEngine>>,
        cancel: &AtomicBool,
    ) -> Result<Vec<u8>, String> {
        let rate = s.project.rate;
        self.validate(rate)?;
        let track = s
            .project
            .track(self.track)
            .filter(|t| t.kind == Kind::Audio)
            .ok_or("Choose an audio track")?;
        let window = track.spectral.window;
        let mut reader = AudioReader::default();
        reader.engine = engine;
        let mut fft = Analyzer::new(window)?;
        let mut samples = vec![[0.; 2]; window];
        let bins = self.bins(window, rate);
        let mut map = vec![0; self.width * self.height];
        let mut clips: Vec<_> = track.clips.iter().filter(|c| !c.muted).collect();
        clips.sort_by(|a, b| a.start.total_cmp(&b.start));
        let mut clips = clips.into_iter().peekable();
        let mut active = vec![];
        let mut cursor = i64::MIN;
        for x in 0..self.width {
            check(cancel)?;
            let center =
                self.start + (self.end - self.start) * (x as f64 + 0.5) / self.width as f64;
            let start = (center * rate as f64).round() as i64 - window as i64 / 2;
            let new = start.saturating_sub(cursor).min(window as i64) as usize;
            if new == 0 {
                for y in 0..self.height {
                    let i = y * self.width + x;
                    map[i] = map[i - 1];
                }
                continue;
            }
            samples.rotate_left(new);
            let mut at = start + (window - new) as i64;
            for chunk in samples[window - new..].chunks_mut(BLOCK) {
                let w = Window {
                    at,
                    rate: rate.into(),
                    n: chunk.len(),
                };
                while let Some(c) = clips.next_if(|c| w.frame(c.start) < at + chunk.len() as i64) {
                    active.push(c);
                }
                fill(&mut reader, s, w, &mut active, chunk, cancel)?;
                at += chunk.len() as i64;
            }
            cursor = start;
            let spectrum = fft.power(&samples)?;
            for (y, range) in bins.iter().enumerate() {
                let power = spectrum[range.clone()]
                    .iter()
                    .copied()
                    .fold(1e-12, f32::max);
                map[y * self.width + x] = (255. + (255. / 12.) * power.log10()).round() as u8;
            }
        }
        if let Some(mut engine) = reader.engine.take() {
            engine.finish(cancel)?;
        }
        Ok(map)
    }

    fn validate(self, rate: u32) -> Result<(), String> {
        if !(2..=2048).contains(&self.width)
            || !(2..=768).contains(&self.height)
            || !self.start.is_finite()
            || !self.end.is_finite()
            || self.end <= self.start
            || self.start.abs() > crate::MAX_TIME * 2.
            || self.end.abs() > crate::MAX_TIME * 2.
            || !self.scale.valid(rate)
        {
            return Err("Invalid spectrogram bounds".into());
        }
        Ok(())
    }
    fn bins(&self, window: usize, rate: u32) -> Vec<std::ops::Range<usize>> {
        let bin = |y: usize| {
            let hz = self.scale.hz(1. - y as f32 / self.height as f32);
            ((hz * window as f32 / rate as f32).round() as usize).min(window / 2)
        };
        (0..self.height).map(|y| bin(y + 1)..(bin(y) + 1)).collect()
    }
}

fn fill(
    reader: &mut AudioReader,
    s: &Session,
    w: Window,
    active: &mut Vec<&crate::Clip>,
    chunk: &mut [Frame],
    cancel: &AtomicBool,
) -> Result<(), String> {
    chunk.fill([0.; 2]);
    active.retain(|c| w.frame(c.end()) > w.at);
    for clip in active.iter() {
        check(cancel)?;
        reader.add(clip, &s.media, w, chunk, cancel)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sparse_and_contiguous_views_keep_frequency_and_reversed_time_aligned() {
        let mut s = Session::new("test", 8192);
        let input = (0..8192)
            .map(|i| {
                if i < 4096 {
                    (std::f32::consts::TAU * i as f32 / 8.).sin()
                } else {
                    0.
                }
            })
            .collect();
        s.append(
            crate::Audio::planar(8192, vec![input]).unwrap(),
            "test",
            0.,
            None,
        );
        let t = &mut s.project.tracks[0];
        t.spectral.window = 256;
        t.clips[0].reverse = true;
        let track = t.id;
        for width in [8, 256] {
            let map = Spectrogram {
                track,
                start: 0.,
                end: 1.,
                scale: Scale {
                    low: 0.,
                    high: 4096.,
                    log: false,
                },
                width,
                height: 128,
            };
            let px = map.compute(&s, None, &false.into()).unwrap();
            assert_eq!(px[96 * width + width / 4], 0);
            assert!(px[96 * width + 3 * width / 4] >= 254);
            assert!(px[50 * width + 3 * width / 4] < 30);
        }
    }
}
