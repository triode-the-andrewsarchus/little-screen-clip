//! Read only visible source windows. Sparse zoomed-out views never decode the
//! intervening hours of audio. Adjacent columns share their overlapping PCM.
use super::{AudacityEngine, AudioReader, BLOCK, Frame, Window, check};
use crate::spectral::noise::{Learner, MAX_PROFILE_WINDOWS, Profile};
use crate::{
    Id, Kind, Session,
    spectral::analysis::{Analyzer, Scale},
};
use std::{ops::Range, sync::atomic::AtomicBool};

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
        let mut scan = Source::new(s, self.track, engine)?;
        let window = scan.window;
        let mut fft = Analyzer::new(window)?;
        let mut samples = vec![[0.; 2]; window];
        let bins = self.bins(window, rate);
        let mut map = vec![0; self.width * self.height];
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
            let at = start + (window - new) as i64;
            scan.read(at, &mut samples[window - new..], cancel)?;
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
        scan.finish(cancel)?;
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

/// The same guarded source feeds spectral display and room-tone learning.
/// Reads advance monotonically but can skip unneeded intervals.
struct Source<'a> {
    session: &'a Session,
    window: usize,
    reader: AudioReader,
    clips: std::iter::Peekable<std::vec::IntoIter<&'a crate::Clip>>,
    active: Vec<&'a crate::Clip>,
}
impl<'a> Source<'a> {
    fn new(
        session: &'a Session,
        track: Id,
        engine: Option<Box<dyn AudacityEngine>>,
    ) -> Result<Self, String> {
        let t = session
            .project
            .track(track)
            .filter(|t| t.kind == Kind::Audio)
            .ok_or("Choose an audio track")?;
        let mut reader = AudioReader::default();
        reader.engine = engine;
        let mut clips: Vec<_> = t.clips.iter().filter(|c| !c.muted).collect();
        clips.sort_by(|a, b| a.start.total_cmp(&b.start));
        Ok(Self {
            session,
            window: t.spectral.window,
            reader,
            clips: clips.into_iter().peekable(),
            active: vec![],
        })
    }
    fn read(&mut self, mut at: i64, out: &mut [Frame], cancel: &AtomicBool) -> Result<(), String> {
        for chunk in out.chunks_mut(BLOCK) {
            check(cancel)?;
            let w = Window {
                at,
                rate: self.session.project.rate.into(),
                n: chunk.len(),
            };
            while let Some(c) = self
                .clips
                .next_if(|c| w.frame(c.start) < at + chunk.len() as i64)
            {
                self.active.push(c);
            }
            self.active.retain(|c| w.frame(c.end()) > at);
            chunk.fill([0.; 2]);
            for clip in &self.active {
                self.reader
                    .add(clip, &self.session.media, w, chunk, cancel)?;
            }
            at += chunk.len() as i64;
        }
        Ok(())
    }
    fn finish(mut self, cancel: &AtomicBool) -> Result<(), String> {
        if let Some(mut engine) = self.reader.engine.take() {
            engine.finish(cancel)?;
        }
        Ok(())
    }
}

impl Session {
    /// Learn the source signal before any track processing. Limit analysis
    /// to the first few seconds and never materialize a complete recording.
    pub fn learn_noise(
        &self,
        track: Id,
        range: Range<f64>,
        engine: Option<Box<dyn AudacityEngine>>,
        cancel: &AtomicBool,
    ) -> Result<Profile, String> {
        if range.is_empty()
            || range.start.abs() > crate::MAX_TIME
            || range.end.abs() > crate::MAX_TIME
        {
            return Err("Select a time range containing only background noise".into());
        }
        let rate = self.project.rate;
        let frame = |t: f64| (t * f64::from(rate)).round() as i64;
        let mut source = Source::new(self, track, engine)?;
        let mut learner = Learner::new(rate, source.window)?;
        let mut at = frame(range.start);
        let limit = ((source.window / 4) * (MAX_PROFILE_WINDOWS + 4)).min(rate as usize * 20);
        let end = frame(range.end).min(at + limit as i64);
        let mut chunk = [[0.; 2]; BLOCK];
        while at < end {
            let n = BLOCK.min((end - at) as usize);
            source.read(at, &mut chunk[..n], cancel)?;
            learner.push(at, &chunk[..n])?;
            at += n as i64;
        }
        source.finish(cancel)?;
        let profile = learner.finish()?;
        if !profile.power.iter().flatten().any(|&v| v > 0.) {
            return Err(
                "No sound detected in this range. Select a short stretch of room tone.".into(),
            );
        }
        Ok(profile)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn learn_noise_reads_only_the_selected_source_and_honors_mutes() {
        let mut s = Session::new("Test", 48000);
        let source = crate::Audio::planar(48000, vec![vec![0.5; 48000]]).unwrap();
        s.append(source, "Sample", 1., None);
        let id = s.project.tracks[0].id;
        let cancel = false.into();
        assert!(s.learn_noise(id, 0.0..0.9, None, &cancel).is_err());
        let profile = s.learn_noise(id, 1.2..1.7, None, &cancel).unwrap();
        assert!(profile.valid());
        assert!(s.learn_noise(id, 1.2..1.3, None, &true.into()).is_err());
        s.project.tracks[0].clips[0].muted = true;
        assert!(s.learn_noise(id, 1.2..1.3, None, &cancel).is_err());
    }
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
