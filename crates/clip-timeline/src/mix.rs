//! One render path for playback, stems, offline bounces and plug-in processing.
//! Run this on a producer thread. No decoding or DSP ever runs from the GUI or
//! the device callback.
mod analysis;
pub use analysis::Spectrogram;
mod audio;
mod chain;
mod listen;
pub use chain::Chain;
mod regions;
mod routing;
mod sampler;
mod strip;
mod transport;
pub use strip::{Observation, Observer};
pub use transport::Transport;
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
    fn process(
        &mut self,
        setup: &AudacityInsert,
        frames: &mut [Frame],
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let _ = (setup, frames, cancel);
        Err("Missing Audacity processor".into())
    }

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

pub struct AudacityInsert {
    pub id: usize,
    pub effect: crate::audacity::Effect,
    pub channels: usize,
    pub rate: u32,
    pub latency: usize,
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
    channels: usize,
    spectral: Option<crate::spectral::Editor>,
    peak: Frame,
    regions: regions::Regions,
}
impl Row {
    fn new(
        track: &Track,
        s: &Session,
        rate: f64,
        rack: Option<Box<dyn Processor>>,
        build: &mut strip::Build<'_>,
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
        if rack.as_ref().is_some_and(|r| r.latency() > 4_000_000) {
            return Err("The effect chain reports excessive delay".into());
        }
        let layer = &track.spectral;
        let spectral = if layer.latency() == 0 {
            None
        } else {
            build.charge(layer.window * (128 + 4 * layer.edits.len()))?;
            Some(crate::spectral::Editor::new(
                &layer.edits,
                build.rate,
                layer.window,
            )?)
        };
        Ok(Self {
            live: None,
            voices: Voices::new(&track.sequence, &s.project.clock, rate, monitor)?,
            pan: pan(track, mono),
            tone: Tone::new(rate, track.eq),
            rack,
            incoming: 0,
            channels: if mono && track.rack.is_empty() { 1 } else { 2 },
            spectral,
            peak: [0.; 2],
            regions: regions::Regions::new(track, &s.media, rate)?,
        })
    }

    fn latency(&self) -> usize {
        self.rack.as_ref().map_or(0, |p| p.latency())
            + self.spectral.as_ref().map_or(0, |s| s.latency())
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
        let mut at = w.at - self.incoming as i64;
        if let Some(spectral) = &mut self.spectral {
            spectral.process(at, out)?;
            at -= spectral.latency() as i64;
        }
        if let Some(processor) = self.rack.as_mut() {
            processor.process(at, out, cancel)?;
        }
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
    observer: Option<Box<dyn Observer>>,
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
        racks: Racks,
    ) -> Result<Self, String> {
        Self::build(session, rate, start, racks, &false.into())
    }

    pub fn build(
        session: Session,
        rate: u32,
        start: f64,
        mut racks: Racks,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        session.validate()?;
        if !(1000..=768000).contains(&rate) || !start.is_finite() || start.abs() > crate::MAX_TIME {
            return Err("Invalid playback rate or start position".into());
        }
        let mut build = strip::Build::new(rate, cancel);
        let rate = rate as f64;
        let mut rows = Vec::with_capacity(session.project.tracks.len());
        for t in &session.project.tracks {
            check(cancel)?;
            rows.push(Row::new(
                t,
                &session,
                rate,
                racks.remove(&t.id),
                &mut build,
            )?);
        }
        let graph = Graph::build(&session.project, &rows, &mut build)?;
        for (r, &at) in rows.iter_mut().zip(&graph.inputs) {
            r.incoming = at;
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
            end: end + graph.tail(),
            skip: graph.latency(),
            observer: None,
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
    pub fn observe(&mut self, tap: Box<dyn Observer>) {
        self.observer = Some(tap);
    }

    /// Monitoring only. The user's spectral edits remain unmodified.
    pub fn listen_removed(&mut self, track: Id) {
        for (row, t) in self.rows.iter_mut().zip(&self.session.project.tracks) {
            if let Some(s) = &mut row.spectral {
                s.set_audition_removed(t.id == track);
            }
        }
    }

    /// End of the arrangement including sample and effect tails, in output frames.
    pub fn end_frame(&self) -> i64 {
        self.end
    }
    pub fn latency(&self) -> usize {
        self.graph.latency()
    }
    pub fn frame(&self) -> i64 {
        self.w.at - (self.graph.latency() - self.skip) as i64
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

    fn render_track(
        &mut self,
        i: usize,
        data: &mut [Frame],
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let track = &self.session.project.tracks[i];
        let row = &mut self.rows[i];
        row.sources(track, &self.session, &mut self.reader, self.w, data, cancel)?;
        let mut state = strip::Render {
            clock: &self.session.project.clock,
            engine: &mut self.reader.engine,
            observer: &mut self.observer,
            cancel,
        };
        self.graph
            .process(i, &track.effects, self.w.at, data, &mut state)?;
        row.tone.process(data);
        self.graph.distribute(i, data);
        if !self.graph.active[i] {
            return Ok(());
        }
        let edges = &mut self.graph.routes[i];
        for edge in edges.iter_mut().filter(|e| e.pre) {
            edge.sum(data, &mut self.inputs[edge.to]);
        }
        row.fader(track, self.w, self.graph.delay[i], data);
        for edge in edges.iter_mut().filter(|e| !e.pre) {
            edge.sum(data, &mut self.inputs[edge.to]);
        }
        Ok(())
    }

    fn block(&mut self, n: usize, cancel: &AtomicBool) -> Result<(), String> {
        check(cancel)?;
        self.w.n = n;
        for input in &mut self.inputs {
            input[..n].fill([0.; 2]);
        }
        for index in 0..self.graph.order.len() {
            let i = self.graph.order[index];
            if !self.graph.needed(i) {
                continue;
            }
            let mut buf = std::mem::take(&mut self.inputs[i]);
            let result = self.render_track(i, &mut buf[..n], cancel);
            self.inputs[i] = buf;
            result?;
        }
        let master = self.rows.len();
        let mut state = strip::Render {
            clock: &self.session.project.clock,
            engine: &mut self.reader.engine,
            observer: &mut self.observer,
            cancel,
        };
        self.graph.process(
            master,
            &self.session.project.master_effects,
            self.w.at,
            &mut self.inputs[master][..n],
            &mut state,
        )?;
        self.w.at += n as i64;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
