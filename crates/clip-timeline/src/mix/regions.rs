//! Render a fixed-rate row on its original sample grid, including gaps.
//! Audacity envelopes are applied before conversion. Starting a fresh filter
//! at each region shifts non-integer offsets and makes cut boundaries audible.
use super::{AudioReader, BLOCK, Frame, Window, check};
use crate::{Bank, Clip, Track};
use soxr::{
    Soxr,
    format::Stereo,
    params::{QualityRecipe, QualitySpec, RuntimeSpec},
};
use std::sync::atomic::AtomicBool;

pub(super) struct Regions {
    playlist: Playlist,
    converter: Option<Box<Converter>>,
}

struct Playlist {
    pending: Vec<usize>,
    playing: Vec<usize>,
}

struct Source<'a> {
    clips: &'a [Clip],
    bank: &'a Bank,
    reader: &'a mut AudioReader,
    cancel: &'a AtomicBool,
}

impl Regions {
    pub(super) fn new(track: &Track, bank: &Bank, rate: f64) -> Result<Self, String> {
        let clips = &track.clips;
        let mut pending: Vec<_> = (0..clips.len()).collect();
        pending.sort_by(|&a, &b| clips[b].start.total_cmp(&clips[a].start));
        // Native timelines may also put unrelated rates on a single row.
        // Their clips keep using the per-voice bandlimited sampler.
        let native = clips
            .first()
            .map(|c| bank[&c.source].rate)
            .filter(|r| *r as f64 != rate && clips.iter().all(|c| bank[&c.source].rate == *r));
        let converter = native
            .map(|r| Converter::new(r, rate, track.end()))
            .transpose()?;
        Ok(Self {
            playlist: Playlist {
                pending,
                playing: vec![],
            },
            converter,
        })
    }

    pub(super) fn add(
        &mut self,
        t: &Track,
        bank: &Bank,
        reader: &mut AudioReader,
        w: Window,
        output: &mut [Frame],
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let mut source = Source {
            clips: &t.clips,
            bank,
            reader,
            cancel,
        };
        if let Some(converter) = &mut self.converter {
            converter.add(&mut self.playlist, &mut source, w, output)
        } else {
            self.playlist.mix(&mut source, w, output)
        }
    }
}

impl Playlist {
    fn mix(&mut self, source: &mut Source<'_>, w: Window, out: &mut [Frame]) -> Result<(), String> {
        let end = w.at + w.n as i64;
        let clips = source.clips;
        while self
            .pending
            .last()
            .is_some_and(|&i| w.frame(clips[i].start) < end)
        {
            self.playing.push(self.pending.pop().unwrap());
        }
        self.playing.retain(|&i| w.frame(clips[i].end()) > w.at);
        for &i in &self.playing {
            check(source.cancel)?;
            source
                .reader
                .add(&clips[i], source.bank, w, out, source.cancel)?;
        }
        Ok(())
    }
}

struct Converter {
    filter: Soxr<Stereo<f32>>,
    rate: f64,
    end: i64,
    position: Option<i64>,
    block: [Frame; BLOCK],
    remaining: std::ops::Range<usize>,
    done: bool,
}

impl Converter {
    fn new(rate: u32, output: f64, end: f64) -> Result<Box<Self>, String> {
        let rate = rate as f64;
        let filter = Soxr::new_with_params(
            1.,
            output / rate,
            QualitySpec::new(QualityRecipe::Bits28),
            RuntimeSpec::new(1),
        )
        .map_err(|e| format!("Cannot convert track sample rate: {e}"))?;
        Ok(Box::new(Self {
            rate,
            end: (end * rate).round() as i64,
            position: None,
            block: [[0.; 2]; BLOCK],
            remaining: 0..0,
            filter,
            done: false,
        }))
    }

    fn refill(
        &mut self,
        playlist: &mut Playlist,
        source: &mut Source<'_>,
        w: Window,
    ) -> Result<(), String> {
        let at = self
            .position
            .get_or_insert_with(|| (w.at as f64 / w.rate * self.rate).round() as i64);
        let n = (self.end - *at).clamp(0, BLOCK as i64) as usize;
        if n == 0 {
            return Ok(());
        }
        self.block[..n].fill([0.; 2]);
        let input = Window {
            at: *at,
            rate: self.rate,
            n,
        };
        playlist.mix(source, input, &mut self.block[..n])?;
        *at += n as i64;
        self.remaining = 0..n;
        Ok(())
    }

    fn add(
        &mut self,
        playlist: &mut Playlist,
        source: &mut Source<'_>,
        w: Window,
        out: &mut [Frame],
    ) -> Result<(), String> {
        let mut scratch = [[0.; 2]; BLOCK];
        let mut written = 0;
        while !self.done && written < out.len() {
            check(source.cancel)?;
            if self.remaining.is_empty() {
                self.refill(playlist, source, w)?;
            }
            let tail = &mut scratch[written..out.len()];
            if self.remaining.is_empty() {
                let n = self.filter.drain(tail).map_err(|e| e.to_string())?;
                self.done = n == 0;
                written += n;
            } else {
                let n = self
                    .filter
                    .process(&self.block[self.remaining.clone()], tail)
                    .map_err(|e| e.to_string())?;
                if n.input_frames + n.output_frames == 0 {
                    return Err("Stalled track resampler".into());
                }
                self.remaining.start += n.input_frames;
                written += n.output_frames;
            }
        }
        for (dst, src) in out.iter_mut().zip(&scratch[..written]) {
            dst[0] += src[0];
            dst[1] += src[1];
        }
        Ok(())
    }
}
