//! One render path for playback, stems, offline bounces and plug-in processing.
//! Run this on a producer thread. No decoding or DSP ever runs from the GUI or
//! the device callback.
mod audio;
mod chain;
mod listen;
pub use chain::Chain;
mod regions;
mod routing;
mod sampler;
mod voice;

use crate::{Id, Kind, Session, Track};
use audio::AudioReader;
pub use routing::pan;
use routing::{Graph, Tone};
use std::{
    collections::HashMap,
    sync::atomic::{AtomicBool, Ordering},
};
pub use voice::Monitor;
use voice::Voices;

pub type Frame = [f32; 2];
pub const BLOCK: usize = 512;

/// An already authorized runtime. Deserializing a project cannot load code.
pub trait Processor: Send + std::any::Any {
    fn latency(&self) -> usize;
    fn finish(&mut self, _cancel: &AtomicBool) -> Result<(), String> {
        Ok(())
    }
    /// Channel input arriving before the next block, on the producer thread.
    fn input(&mut self, _message: &[u8]) -> Result<(), String> {
        Ok(())
    }
    fn instrument(&self) -> bool {
        false
    }
    fn process(
        &mut self,
        start_frame: i64,
        frames: &mut [Frame],
        cancel: &AtomicBool,
    ) -> Result<(), String>;
}
pub type Racks = HashMap<Id, Box<dyn Processor>>;

/// Host-supplied compatibility DSP. A single isolated worker can service a
/// complete render, without exposing the source database or any audio paths.
pub trait AudacityEngine: Send {
    fn pitch(
        &mut self,
        clip: &crate::Clip,
        rate: u32,
        input: &[Vec<f32>],
        output: &mut [Vec<f32>],
        cancel: &AtomicBool,
    ) -> Result<(), String>;

    fn finish(&mut self, cancel: &AtomicBool) -> Result<(), String>;
}

fn check(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err("Audio render cancelled".into())
    } else {
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct Window {
    at: i64,
    rate: f64,
    n: usize,
}
impl Window {
    fn frame(&self, time: f64) -> i64 {
        (time * self.rate).round() as i64
    }
    fn overlap(&self, first: i64, last: i64) -> (usize, usize) {
        let at = |x: i64| x.saturating_sub(self.at).clamp(0, self.n as i64) as usize;
        (at(first), at(last))
    }
}

struct Row {
    voices: Voices,
    live: Option<Box<Monitor>>,
    pan: Frame,
    tone: Tone,
    rack: Option<Box<dyn Processor>>,
    incoming: usize,
    peak: Frame,
    regions: regions::Regions,
}
impl Row {
    fn new(
        track: &Track,
        s: &Session,
        rate: f64,
        rack: Option<Box<dyn Processor>>,
        delay: usize,
    ) -> Result<Self, String> {
        let instrument = rack.as_ref().is_some_and(|p| p.instrument());
        let monitor = track.kind == Kind::Instrument
            && !instrument
            && !track.rack.iter().any(crate::Slot::instrument);
        let mono = track.kind == Kind::Audio
            && track
                .clips
                .iter()
                .all(|c| s.media[&c.source].channels() == 1);
        let incoming = delay - rack.as_ref().map_or(0, |p| p.latency());
        Ok(Self {
            live: None,
            voices: Voices::new(&track.sequence, &s.project.clock, rate, monitor)?,
            pan: pan(track, mono),
            tone: Tone::new(rate, track.eq),
            rack,
            incoming,
            peak: [0.; 2],
            regions: regions::Regions::new(track, &s.media, rate)?,
        })
    }

    fn sources(
        &mut self,
        track: &Track,
        s: &Session,
        reader: &mut AudioReader,
        w: Window,
        out: &mut [Frame],
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        self.regions.add(track, &s.media, reader, w, out, cancel)?;
        self.voices.add(
            &track.sequence,
            &s.project.clock,
            &s.media,
            &mut reader.sampler,
            w,
            out,
        )?;
        if let Some(live) = &mut self.live {
            live.mix(&s.media, out)?;
        }
        if let Some(processor) = self.rack.as_mut() {
            processor.process(w.at - self.incoming as i64, out, cancel)?;
        }
        self.tone.process(out);
        Ok(())
    }

    fn fader(&mut self, t: &Track, w: Window, delay: usize, out: &mut [Frame]) {
        for (i, frame) in out.iter_mut().enumerate() {
            let sec = (w.at + i as i64 - delay as i64) as f64 / w.rate;
            let level = t.gain * t.volume.at(sec, 1.);
            for (c, sample) in frame.iter_mut().enumerate() {
                *sample *= level * self.pan[c];
                self.peak[c] = self.peak[c].max(sample.abs());
            }
        }
    }
}

pub struct Renderer {
    session: Session,
    rows: Vec<Row>,
    graph: Graph,
    reader: AudioReader,
    inputs: Vec<Vec<Frame>>,
    w: Window,
    skip: usize,
    end: i64,
}

impl Renderer {
    pub fn new(session: Session, rate: u32, start: f64) -> Result<Self, String> {
        Self::with_racks(session, rate, start, Racks::new())
    }
    pub fn with_racks(
        session: Session,
        rate: u32,
        start: f64,
        mut racks: Racks,
    ) -> Result<Self, String> {
        session.validate()?;
        if !(1000..=768000).contains(&rate) || !start.is_finite() || start.abs() > crate::MAX_TIME {
            return Err("Invalid playback rate or start position".into());
        }
        let graph = Graph::build(&session.project, &racks)?;
        let rate = rate as f64;
        let mut rows = Vec::with_capacity(graph.order.len());
        for (i, t) in session.project.tracks.iter().enumerate() {
            rows.push(Row::new(
                t,
                &session,
                rate,
                racks.remove(&t.id),
                graph.delay[i],
            )?);
        }
        let inputs = vec![vec![[0.; 2]; BLOCK]; rows.len() + 1];
        let w = Window {
            at: (start * rate).round() as i64,
            rate,
            n: 0,
        };
        let mut end = w.frame(session.project.end());
        for (i, row) in rows.iter().enumerate().filter(|(i, _)| graph.active[*i]) {
            let seq = &session.project.tracks[i].sequence;
            if !seq.layers.is_empty() {
                end = end.max(
                    row.voices
                        .tails(seq, &session.media, &session.project.clock, w)?,
                );
            }
        }
        Ok(Self {
            session,
            rows,
            end,
            skip: graph.master,
            graph,
            reader: AudioReader::default(),
            inputs,
            w,
        })
    }
    /// Install before the first read, on the render thread.
    pub fn use_audacity(&mut self, engine: Box<dyn AudacityEngine>) {
        self.reader.engine = Some(engine);
    }
    /// End of the arrangement including unchoked sample tails, in output frames.
    pub fn end_frame(&self) -> i64 {
        self.end
    }
    pub fn latency(&self) -> usize {
        self.graph.master
    }
    pub fn frame(&self) -> i64 {
        self.w.at - (self.graph.master - self.skip) as i64
    }
    pub fn rate(&self) -> u32 {
        self.w.rate as u32
    }
    /// Transfer the running processors when rebuilding a graph after a
    /// timeline edit. Audio workers remain owned by the render thread.
    pub fn take_racks(&mut self) -> Racks {
        self.session
            .project
            .tracks
            .iter()
            .zip(&mut self.rows)
            .filter_map(|(t, row)| Some((t.id, row.rack.take()?)))
            .collect()
    }
    /// Require clean plug-in termination before publishing an offline bounce.
    pub fn finish(&mut self, cancel: &AtomicBool) -> Result<(), String> {
        for row in &mut self.rows {
            if let Some(mut rack) = row.rack.take() {
                rack.finish(cancel)?;
            }
        }
        if let Some(mut engine) = self.reader.engine.take() {
            engine.finish(cancel)?;
        }
        Ok(())
    }
    /// Includes solo propagation through sends and buses.
    pub fn audible(&self, id: Id) -> bool {
        self.session
            .project
            .tracks
            .iter()
            .position(|t| t.id == id)
            .is_some_and(|i| self.graph.active[i])
    }
    pub fn peaks(&self) -> impl Iterator<Item = (Id, Frame)> + '_ {
        self.session
            .project
            .tracks
            .iter()
            .zip(&self.rows)
            .map(|(track, row)| (track.id, row.peak))
    }

    /// Mix exactly the requested frame count. Plugin latency is discarded
    /// once, so timeline frame zero and the first emitted frame coincide.
    pub fn read(&mut self, out: &mut [Frame], cancel: &AtomicBool) -> Result<(), String> {
        for row in &mut self.rows {
            row.peak = [0.; 2];
        }
        while self.skip > 0 {
            let n = BLOCK.min(self.skip);
            self.block(n, cancel)?;
            self.skip -= n;
        }
        let master = self.session.project.master;
        for chunk in out.chunks_mut(BLOCK) {
            self.block(chunk.len(), cancel)?;
            for (dst, s) in chunk.iter_mut().zip(&self.inputs[self.rows.len()]) {
                *dst = [s[0] * master, s[1] * master];
                if !dst.iter().all(|x| x.is_finite()) {
                    return Err("Non-finite mixer output".into());
                }
            }
        }
        Ok(())
    }

    fn block(&mut self, n: usize, cancel: &AtomicBool) -> Result<(), String> {
        check(cancel)?;
        self.w.n = n;
        for input in &mut self.inputs {
            input[..n].fill([0.; 2]);
        }
        for &i in &self.graph.order {
            if !self.graph.active[i] {
                continue;
            }
            let t = &self.session.project.tracks[i];
            let row = &mut self.rows[i];
            let mut buf = std::mem::take(&mut self.inputs[i]);
            let data = &mut buf[..n];
            let result = row.sources(t, &self.session, &mut self.reader, self.w, data, cancel);
            if result.is_ok() {
                let edges = &mut self.graph.routes[i];
                for edge in edges.iter_mut().filter(|e| e.pre) {
                    edge.sum(data, &mut self.inputs[edge.to]);
                }
                row.fader(t, self.w, self.graph.delay[i], data);
                for edge in edges.iter_mut().filter(|e| !e.pre) {
                    edge.sum(data, &mut self.inputs[edge.to]);
                }
            }
            self.inputs[i] = buf;
            result?;
        }
        self.w.at += n as i64;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
