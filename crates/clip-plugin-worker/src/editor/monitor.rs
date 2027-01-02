//! A meter feed is disposable. Run these blocks inside the private editor
//! process and throw away its output. Never drive a sound device here.
use super::Instance;
use crate::{BLOCK, Message, Reply, Request, audio, vst2};
use anyhow::{Result, ensure};
use base64::prelude::*;
use manguebyte_core::AudioBuffer;
use manguebyte_dsp::{ProcessContext, Processor, Transport, event::EventBuffer};
use serde::Deserialize;
use std::time::{Duration, Instant};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Block {
    rate: u32,
    audio: String,
    midi: Vec<Message>,
    location: audio::Location,
    tempo: f64,
    reset: bool,
}

impl Block {
    fn unpack(
        &self,
        transport: &mut Transport,
        inputs: usize,
        block: &mut AudioBuffer<f32>,
    ) -> Result<()> {
        ensure!((8000..=192000).contains(&self.rate), "Invalid monitor rate");
        let bytes = BASE64_STANDARD.decode(&self.audio)?;
        ensure!(
            (8..=8 * BLOCK).contains(&bytes.len()) && bytes.len().is_multiple_of(8),
            "Invalid monitor audio"
        );
        let frames = bytes.len() / 8;
        ensure!(self.midi.len() <= BLOCK, "Too many monitor events");
        crate::validate_events(frames, Some(self.tempo), &self.midi, &[])?;
        self.location.set(transport, self.rate)?;
        transport.tempo_bpm = Some(self.tempo);
        block.set_num_frames(frames);
        audio::unpack(&bytes, block, inputs)
    }
}

pub(super) struct Monitor {
    rate: u32,
    inputs: usize,
    midi: bool,
    transport: Transport,
    block: AudioBuffer<f32>,
    events: EventBuffer,
    processor: Option<Box<dyn Processor<f32> + Send>>,
    legacy: vst2::Bus,
    next: Instant,
    active: bool,
}

impl Monitor {
    pub(super) fn new(plugin: &mut Instance<'_>, req: &Request, reply: &Reply) -> Result<Self> {
        let processor = match plugin {
            Instance::Native(p) => Some(p.activate(req.rate.into(), BLOCK)?),
            Instance::Legacy(_) => None,
        };
        Ok(Self {
            processor,
            legacy: vst2::Bus::new(req.rate, reply),
            rate: req.rate,
            inputs: reply.inputs,
            midi: reply.midi,
            transport: req.transport(),
            block: AudioBuffer::new(2, BLOCK),
            events: EventBuffer::with_capacity(BLOCK),
            next: Instant::now(),
            active: false,
        })
    }

    fn process(&mut self, plugin: &mut Instance<'_>, messages: &[Message]) -> Result<()> {
        if let Some(dsp) = &mut self.processor {
            audio::prepare_events(&mut self.events, 0, messages)?;
            dsp.process_with(
                &mut self.block,
                &ProcessContext::new(&self.events, &self.transport),
            );
        } else if let Instance::Legacy(p) = plugin {
            self.legacy
                .process(p, &mut self.block, 0, messages, &self.transport)?;
        }
        Ok(())
    }

    fn release(&mut self, plugin: &mut Instance<'_>) -> Result<()> {
        self.active = false;
        self.transport.playing = false;
        self.transport.recording = false;
        if self.midi {
            let mut events = [(0, 0, 0, 0); 48];
            for (ch, group) in (0..16).zip(events.as_chunks_mut::<3>().0) {
                group.copy_from_slice(&[
                    (0, 0xb0 | ch, 64, 0),
                    (0, 0xb0 | ch, 123, 0),
                    (0, 0xe0 | ch, 0, 64),
                ]);
            }
            self.block.clear();
            self.process(plugin, &events)?;
        }
        Ok(())
    }

    pub(super) fn update(&mut self, plugin: &mut Instance<'_>, blocks: &[Block]) -> Result<()> {
        ensure!(blocks.len() <= 64, "Too many monitor blocks");
        for packet in blocks {
            ensure!(self.midi || packet.midi.is_empty(), "No MIDI input");
            if packet.reset {
                self.release(plugin)?;
            }
            packet.unpack(&mut self.transport, self.inputs, &mut self.block)?;
            if packet.rate == self.rate {
                self.process(plugin, &packet.midi)?;
            } else {
                self.convert(plugin, packet)?;
            }
            self.active = true;
            self.next = Instant::now() + Duration::from_millis(250);
        }
        Ok(())
    }

    // An armed input can run at the hardware monitoring rate. Only this
    // disposable meter copy uses linear interpolation. Keep the key events
    // attached to the same instant even if conversion crosses a block.
    fn convert(&mut self, plugin: &mut Instance<'_>, packet: &Block) -> Result<()> {
        let ratio = f64::from(self.rate) / f64::from(packet.rate);
        let mut source = [[0.; BLOCK]; 2];
        let n = self.block.num_frames();
        for (i, samples) in source.iter_mut().enumerate() {
            samples[..n].copy_from_slice(self.block.channel(i));
        }
        let length = ((n as f64 * ratio).round() as usize).max(1);
        let start = self.transport.position_seconds.unwrap_or(0.) * f64::from(self.rate);
        self.transport.position_samples = Some(start.round() as i64);
        let mut midi = packet.midi.clone();
        for (at, ..) in &mut midi {
            *at = ((f64::from(*at) * ratio).round() as u32).min(length as u32 - 1);
        }
        let mut remaining = midi.as_mut_slice();
        for first in (0..length).step_by(BLOCK) {
            let count = (length - first).min(BLOCK);
            self.block.set_num_frames(count);
            for (i, samples) in source.iter().enumerate() {
                for (j, dst) in self.block.channel_mut(i).iter_mut().enumerate() {
                    let x = ((first + j) as f64 / ratio).min((n - 1) as f64);
                    let k = x as usize;
                    *dst =
                        samples[k] + (samples[(k + 1).min(n - 1)] - samples[k]) * x.fract() as f32;
                }
            }
            let split = remaining.partition_point(|e| (e.0 as usize) < first + count);
            let (events, tail) = remaining.split_at_mut(split);
            for (at, ..) in &mut *events {
                *at -= first as u32;
            }
            self.process(plugin, events)?;
            remaining = tail;
            self.transport.advance(count, self.rate.into());
        }
        Ok(())
    }

    // Some editors exchange parameter changes via their processor even
    // while stopped. Keep a silent heartbeat outside playback.
    pub(super) fn tick(&mut self, plugin: &mut Instance<'_>, force: bool) -> Result<()> {
        let due = Instant::now() >= self.next;
        if !due && !force {
            return Ok(());
        }
        if self.active && due {
            self.release(plugin)?;
        }
        self.block.set_num_frames(BLOCK);
        self.block.clear();
        self.process(plugin, &[])?;
        if !self.active {
            self.next =
                Instant::now() + Duration::from_secs_f64(BLOCK as f64 / f64::from(self.rate));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monitor_checks_the_exact_block_and_uses_the_same_downmix_and_clock_as_dsp() {
        let mut packet: Block = serde_json::from_value(serde_json::json!({
            "rate": 48000, "tempo": 146.0, "reset": false,
            "location": {"frame": 24000, "beat": 1.0, "bar": 1, "downbeat": 0.0,
                "meter":[3,4], "cycle":null, "recording":true},
            "audio": BASE64_STANDARD.encode([0.5f32.to_le_bytes(), 0.25f32.to_le_bytes()].concat()),
            "midi":[[0,145,60,72]]
        }))
        .unwrap();
        let mut block = AudioBuffer::new(2, BLOCK);
        let mut transport = Transport::playing_at(120.);
        packet.unpack(&mut transport, 1, &mut block).unwrap();
        assert_eq!(transport.position_seconds, Some(0.5));
        assert_eq!(transport.tempo_bpm, Some(146.));
        assert_eq!(block.channel(0), &[0.375]);
        assert_eq!(block.channel(1), &[0.]);
        packet.midi[0].0 = 1;
        assert!(packet.unpack(&mut transport, 2, &mut block).is_err());
        packet.midi.clear();
        for bytes in [&[0u8; 7][..], &[0u8; 8 * BLOCK + 8], &[0xff; 8]] {
            packet.audio = BASE64_STANDARD.encode(bytes);
            assert!(packet.unpack(&mut transport, 2, &mut block).is_err());
        }
    }
}
