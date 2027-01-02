//! Play incoming MIDI through the timeline's built-in instrument and sample rack.

use super::{BLOCK, Frame, Sampler, layer_pan, pitch_step, reference, voice_level};
use crate::{
    Bank, Layer, Note, Sequence, Tuning,
    midi::{InputMode, file_event},
};
use midly::{MidiMessage, TrackEventKind};
use std::collections::VecDeque;

const POLYPHONY: usize = 512;

#[derive(Clone, Copy)]
struct Channel {
    wheel: f32,
    range: [u8; 2],
    rpn: [u8; 2],
    pressure: Option<f32>,
    timbre: Option<f32>,
    pedal: bool,
}

impl Channel {
    fn new(range: u8) -> Self {
        Self {
            wheel: 0.,
            range: [range, 0],
            rpn: [127; 2],
            pressure: None,
            timbre: None,
            pedal: false,
        }
    }

    fn bend(self) -> f64 {
        f64::from(self.wheel) * (f64::from(self.range[0]) + f64::from(self.range[1]) / 100.)
    }

    fn controller(&mut self, controller: u8, value: u8) {
        match controller {
            101 | 100 => self.rpn[usize::from(101 - controller)] = value,
            99 | 98 => self.rpn = [127; 2],
            6 if self.rpn == [0, 0] => self.range[0] = value,
            38 if self.rpn == [0, 0] => self.range[1] = value.min(99),
            74 => self.timbre = Some(unit(value)),
            _ => {}
        }
    }

    fn reset(&mut self) {
        *self = Self {
            range: self.range,
            ..Self::new(2)
        };
    }
}

fn unit(value: u8) -> f32 {
    f32::from(value) / 127.
}

#[derive(Clone, Copy)]
struct Gesture {
    bend: f64,
    pressure: f32,
    timbre: f32,
}

struct Controls {
    channels: [Channel; 16],
    master: Option<usize>,
}

impl Controls {
    fn new(mode: InputMode, bend_range: u8) -> Self {
        let master = match mode {
            InputMode::Midi => None,
            InputMode::Lower => Some(0),
            InputMode::Upper => Some(15),
        };
        let mut channels = [Channel::new(2); 16];
        if let Some(channel) = master {
            channels.fill(Channel::new(bend_range.clamp(1, 96)));
            channels[channel] = Channel::new(2);
        }
        Self { channels, master }
    }

    fn gesture(&self, voice: &LiveVoice) -> Gesture {
        let channel = self.channels[voice.channel];
        let master = self
            .master
            .filter(|&master| master != voice.channel)
            .map(|master| self.channels[master]);
        Gesture {
            bend: channel.bend() + master.map_or(0., Channel::bend),
            pressure: voice
                .pressure
                .or(channel.pressure)
                .or_else(|| master.and_then(|m| m.pressure))
                .unwrap_or(1.),
            timbre: channel
                .timbre
                .or_else(|| master.and_then(|m| m.timbre))
                .unwrap_or(0.),
        }
    }

    fn pedal(&self, channel: usize) -> bool {
        self.channels[channel].pedal || self.master.is_some_and(|m| self.channels[m].pedal)
    }
}

struct Patch {
    tuning: Tuning,
    layers: Vec<Layer>,
    rate: f64,
    fade: i64,
    reference: bool,
}

#[derive(Clone, Copy)]
enum Gate {
    Held,
    Sustained,
    Released { remaining: i64, gesture: Gesture },
}

// Keep note-off pairing even after a voice is stolen, choked, or out of sample data.
#[derive(Clone, Copy, Default)]
struct NoteIds {
    release: u64,
    next: u64,
}

impl NoteIds {
    fn attack(&mut self) -> u64 {
        let id = self.next;
        self.next = self.next.wrapping_add(1);
        id
    }

    fn release(&mut self) -> Option<u64> {
        let id = self.release;
        if id == self.next {
            return None;
        }
        self.release = self.release.wrapping_add(1);
        Some(id)
    }
}

#[derive(Clone, Copy)]
struct LiveVoice {
    attack: u64,
    channel: usize,
    key: u8,
    velocity: f32,
    pressure: Option<f32>,
    layer: Option<usize>,
    gate: Gate,
    position: f64,
    elapsed: i64,
}

impl LiveVoice {
    fn release(&mut self, patch: &Patch, controls: &Controls) {
        let remaining = if self.layer.is_some_and(|i| patch.layers[i].one_shot) {
            i64::MAX
        } else if controls.pedal(self.channel) {
            self.gate = Gate::Sustained;
            return;
        } else if self.elapsed == 0 {
            0
        } else {
            patch.fade
        };
        self.gate = Gate::Released {
            remaining,
            gesture: controls.gesture(self),
        };
    }

    fn mix(
        &mut self,
        patch: &Patch,
        controls: &Controls,
        media: &Bank,
        sampler: &mut Sampler,
        out: &mut [Frame],
    ) -> Result<bool, String> {
        let (remaining, gesture) = match self.gate {
            Gate::Released { remaining, gesture } => (remaining, gesture),
            _ => (i64::MAX, controls.gesture(self)),
        };
        let n = remaining.min(out.len() as i64) as usize;
        if n == 0 {
            return Ok(false);
        }
        let layer = self.layer.map(|i| &patch.layers[i]);
        let source = layer
            .map(|layer| media.get(&layer.source).ok_or("Live sample is missing"))
            .transpose()?;
        let pitch = patch.tuning.pitch(self.key) + gesture.bend;
        let rate = source.map_or(patch.rate, |s| f64::from(s.rate));
        let step = pitch_step(&patch.tuning, pitch, layer, rate, patch.rate);
        if !(1e-9..=1024.).contains(&step) {
            return Ok(false);
        }
        let mut values = [[0.; 2]; BLOCK];
        let mut position = self.position;
        let finished = if let Some(audio) = source {
            let mut positions = [0.; BLOCK];
            for frame in &mut positions[..n] {
                *frame = position;
                position += step;
            }
            sampler.sample(audio, &positions[..n], step, &mut values[..n])?;
            self.position = position;
            position >= audio.frames() as f64
        } else {
            for (i, value) in values[..n].iter_mut().enumerate() {
                *value = [reference(
                    position,
                    step,
                    self.elapsed + i as i64,
                    remaining - i as i64,
                    patch.rate,
                    gesture.timbre,
                ); 2];
                position += step;
            }
            self.position = position.fract();
            false
        };
        let [left, right] = layer_pan(layer);
        let level = voice_level(self.velocity, gesture.pressure);
        for (i, (out, sample)) in out.iter_mut().zip(&values[..n]).enumerate() {
            let edge = if layer.is_some() {
                (remaining - i as i64).min(patch.fade) as f32 / patch.fade as f32
            } else {
                1.
            };
            out[0] += sample[0] * left * level * edge;
            out[1] += sample[1] * right * level * edge;
        }
        self.elapsed = (self.elapsed + n as i64).min(patch.fade);
        if let Gate::Released { remaining, .. } = &mut self.gate {
            *remaining -= n as i64;
        }
        Ok(!finished && n as i64 != remaining)
    }
}

/// A block-edge live MIDI monitor for timeline sample layers and reference tones.
///
/// Holds up to 512 voices and steals the oldest voices when necessary.
pub struct Monitor {
    patch: Patch,
    controls: Controls,
    voices: VecDeque<LiveVoice>,
    notes: Box<[[NoteIds; 128]; 16]>,
    sampler: Sampler,
}

impl Monitor {
    /// Creates a monitor using the tuning and sample layers of a sequence.
    ///
    /// With no layers, `reference` enables the built-in reference tone.
    /// MPE member wheels use `bend_range` semitones, while plain MIDI and MPE
    /// master wheels start with a range of two semitones.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid sample rate, tuning, or sample layer.
    pub fn new(
        seq: &Sequence,
        rate: u32,
        mode: InputMode,
        bend_range: u8,
        reference: bool,
    ) -> Result<Self, String> {
        if !(1000..=768_000).contains(&rate) || !seq.tuning.valid() || seq.layers.len() > 256 {
            return Err("Invalid live monitor sample rate or instrument configuration".into());
        }
        let config = Sequence {
            layers: seq.layers.clone(),
            tuning: seq.tuning.clone(),
            ..Sequence::default()
        };
        if !config.valid() {
            return Err("Invalid live monitor sample layer".into());
        }
        let rate = f64::from(rate);
        Ok(Self {
            patch: Patch {
                tuning: config.tuning,
                reference: reference && config.layers.is_empty(),
                layers: config.layers,
                rate,
                fade: (rate * 0.003).ceil() as i64,
            },
            controls: Controls::new(mode, bend_range),
            voices: VecDeque::with_capacity(POLYPHONY),
            notes: Box::new([[NoteIds::default(); 128]; 16]),
            sampler: Sampler::default(),
        })
    }

    /// Applies one complete MIDI channel message at the next block edge.
    ///
    /// # Errors
    ///
    /// Returns an error for a malformed or non-channel message.
    pub fn push(&mut self, bytes: &[u8]) -> Result<(), String> {
        if !matches!(bytes, [0x80..=0xef, ..]) {
            return Err("Only MIDI channel messages can be monitored".into());
        }
        let TrackEventKind::Midi { channel, message } = file_event(bytes)? else {
            return Err("Only MIDI channel messages can be monitored".into());
        };
        let channel = usize::from(channel.as_int());
        match message {
            MidiMessage::NoteOn { key, vel } if vel.as_int() != 0 => {
                self.attack(channel, key.as_int(), vel.as_int());
            }
            MidiMessage::NoteOff { key, .. } | MidiMessage::NoteOn { key, .. } => {
                self.release(channel, key.as_int());
            }
            MidiMessage::PitchBend { bend } => {
                self.controls.channels[channel].wheel = bend.as_f32()
            }
            MidiMessage::ChannelAftertouch { vel } => {
                self.controls.channels[channel].pressure = Some(unit(vel.as_int()));
                self.clear_poly_pressure(channel);
            }
            MidiMessage::Aftertouch { key, vel } => {
                for voice in self.voices.iter_mut().filter(|voice| {
                    voice.channel == channel
                        && voice.key == key.as_int()
                        && !matches!(voice.gate, Gate::Released { .. })
                }) {
                    voice.pressure = Some(unit(vel.as_int()));
                }
            }
            MidiMessage::Controller { controller, value } => {
                self.controller(channel, controller.as_int(), value.as_int());
            }
            MidiMessage::ProgramChange { .. } => {}
        }
        Ok(())
    }

    /// Adds active voices to a stereo block and advances their playback.
    ///
    /// # Errors
    ///
    /// Returns an error for blocks outside `1..=BLOCK` or unreadable samples.
    pub fn mix(&mut self, media: &Bank, out: &mut [Frame]) -> Result<(), String> {
        if !(1..=BLOCK).contains(&out.len()) {
            return Err("Invalid live monitor block length".into());
        }
        let mut result = Ok(());
        self.voices.retain_mut(|voice| {
            match voice.mix(&self.patch, &self.controls, media, &mut self.sampler, out) {
                Ok(active) => active,
                Err(message) => {
                    if result.is_ok() {
                        result = Err(message);
                    }
                    false
                }
            }
        });
        result
    }

    /// Stops all voices and clears transient channel controls.
    pub fn silence(&mut self) {
        self.voices.clear();
        self.notes.fill([NoteIds::default(); 128]);
        for channel in &mut self.controls.channels {
            channel.reset();
        }
    }

    fn attack(&mut self, channel: usize, key: u8, velocity: u8) {
        let attack = self.notes[channel][usize::from(key)].attack();
        let velocity = unit(velocity);
        let note = Note::new(0, 0., 1., key, velocity);
        let layers = self
            .patch
            .layers
            .iter()
            .enumerate()
            .filter(|(_, layer)| layer.matches(&note));
        let chokes = layers
            .clone()
            .filter(|(_, layer)| layer.choke != 0)
            .fold(0_u64, |mask, (_, layer)| mask | 1 << layer.choke);
        if chokes != 0 {
            self.voices.retain(|voice| {
                voice
                    .layer
                    .is_none_or(|i| chokes & (1 << self.patch.layers[i].choke) == 0)
            });
        }
        for layer in self
            .patch
            .reference
            .then_some(None)
            .into_iter()
            .chain(layers.map(|(index, _)| Some(index)))
        {
            if self.voices.len() == POLYPHONY {
                self.voices.pop_front();
            }
            self.voices.push_back(LiveVoice {
                attack,
                channel,
                key,
                velocity,
                pressure: None,
                layer,
                gate: Gate::Held,
                position: 0.,
                elapsed: 0,
            });
        }
    }

    fn release(&mut self, channel: usize, key: u8) {
        let Some(attack) = self.notes[channel][usize::from(key)].release() else {
            return;
        };
        for voice in self.voices.iter_mut().filter(|voice| {
            voice.channel == channel
                && voice.key == key
                && voice.attack == attack
                && matches!(voice.gate, Gate::Held)
        }) {
            voice.release(&self.patch, &self.controls);
        }
    }

    fn clear_poly_pressure(&mut self, channel: usize) {
        for voice in self.voices.iter_mut().filter(|v| v.channel == channel) {
            voice.pressure = None;
        }
    }

    fn release_sustained(&mut self) {
        for voice in self
            .voices
            .iter_mut()
            .filter(|v| matches!(v.gate, Gate::Sustained) && !self.controls.pedal(v.channel))
        {
            voice.release(&self.patch, &self.controls);
        }
    }

    fn controller(&mut self, channel: usize, controller: u8, value: u8) {
        let global = self.controls.master == Some(channel);
        if matches!(controller, 120 | 123..=127) {
            let channels = if global {
                &mut self.notes[..]
            } else {
                &mut self.notes[channel..=channel]
            };
            channels.fill([NoteIds::default(); 128]);
        }
        match controller {
            64 => {
                self.controls.channels[channel].pedal = value >= 64;
                self.release_sustained();
            }
            120 => self.voices.retain(|v| !global && v.channel != channel),
            121 => {
                self.controls.channels[channel].reset();
                self.clear_poly_pressure(channel);
                self.release_sustained();
            }
            123..=127 => {
                for voice in self
                    .voices
                    .iter_mut()
                    .filter(|v| (global || v.channel == channel) && matches!(v.gate, Gate::Held))
                {
                    voice.release(&self.patch, &self.controls);
                }
            }
            _ => self.controls.channels[channel].controller(controller, value),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Audio;
    use std::sync::Arc;

    #[test]
    fn both_mpe_zones_apply_member_and_master_bend_to_microtonal_pitch() {
        let seq = Sequence {
            tuning: Tuning::equal(24),
            ..Sequence::default()
        };
        for (mode, master, member, other) in
            [(InputMode::Lower, 0, 1, 2), (InputMode::Upper, 15, 14, 13)]
        {
            let mut m = Monitor::new(&seq, 48_000, mode, 12, true).unwrap();
            m.push(&[0x90 | member, 70, 127]).unwrap();
            m.push(&[0x90 | other, 70, 127]).unwrap();
            m.push(&[0xe0 | master, 0, 96]).unwrap();
            m.push(&[0xe0 | member, 0, 96]).unwrap();
            let mut out = [[0.; 2]; 64];
            m.mix(&Bank::new(), &mut out).unwrap();
            for (voice, cents) in m.voices.iter().zip([700., 100.]) {
                let want = (seq.tuning.hz(70, cents) * 64. / 48_000.).fract();
                assert!((voice.position - want).abs() < 1e-12);
            }
            assert!(out.iter().any(|f| f[0].abs() > 0.01));

            for (controller, value) in [(101, 0), (100, 0), (6, 2), (38, 50), (99, 0), (6, 12)] {
                m.push(&[0xb0 | member, controller, value]).unwrap();
            }
            assert_eq!(m.controls.gesture(&m.voices[0]).bend, 2.25);
            assert_eq!(m.controls.gesture(&m.voices[1]).bend, 1.);
        }
    }

    #[test]
    fn pad_velocity_pan_one_shot_and_choke_match_the_rack() {
        let mut low = Layer::pad(1, 10, String::new(), 36);
        low.velocity = [1, 80];
        low.choke = 32;
        low.pan = -1.;
        let mut high = Layer::pad(2, 11, String::new(), 36);
        high.velocity = [81, 127];
        let mut close = Layer::pad(3, 11, String::new(), 42);
        close.choke = 32;
        close.pan = 1.;
        let seq = Sequence {
            layers: vec![low, high, close],
            ..Sequence::default()
        };
        let mut media = Bank::new();
        let mut open = vec![0.; 32];
        open[0] = 1.;
        open[4] = 0.5;
        open[8] = 0.25;
        media.insert(10, Arc::new(Audio::planar(48_000, vec![open]).unwrap()));
        media.insert(
            11,
            Arc::new(Audio::planar(48_000, vec![vec![0.75, 0.]]).unwrap()),
        );
        let mut m = Monitor::new(&seq, 48_000, InputMode::Midi, 48, true).unwrap();
        m.push(&[0x99, 36, 80]).unwrap();
        let mut out = [[0.125; 2]; 4];
        m.mix(&media, &mut out).unwrap();
        assert_eq!(out[0], [0.125 + unit(80), 0.125]);

        m.push(&[0x89, 36, 0]).unwrap();
        out.fill([0.; 2]);
        m.mix(&media, &mut out).unwrap();
        assert_eq!(out[0], [0.5 * unit(80), 0.]);

        m.push(&[0x99, 42, 127]).unwrap();
        out.fill([0.; 2]);
        m.mix(&media, &mut out).unwrap();
        assert_eq!(out[0], [0., 0.75]);
        assert!(m.voices.is_empty());
    }

    #[test]
    fn repeated_notes_release_in_order_and_sustain_defers_release() {
        let mut m = Monitor::new(&Sequence::default(), 48_000, InputMode::Lower, 48, true).unwrap();
        let media = Bank::new();
        let mut out = [[0.; 2]; BLOCK];
        m.push(&[0x91, 69, 127]).unwrap();
        m.push(&[0x91, 69, 64]).unwrap();
        m.mix(&media, &mut out).unwrap();
        m.push(&[0xb0, 64, 127]).unwrap();
        m.push(&[0x91, 69, 0]).unwrap();
        assert!(matches!(m.voices[0].gate, Gate::Sustained));
        assert!(matches!(m.voices[1].gate, Gate::Held));
        m.push(&[0x81, 69, 0]).unwrap();
        assert!(m.voices.iter().all(|v| matches!(v.gate, Gate::Sustained)));

        m.push(&[0xb0, 64, 0]).unwrap();
        out.fill([0.; 2]);
        m.mix(&media, &mut out).unwrap();
        assert!(out[..144].iter().any(|f| f[0] != 0.));
        assert!(out[144..].iter().all(|f| *f == [0.; 2]));
        assert!(m.voices.is_empty());
    }

    #[test]
    fn poly_pressure_distinguishes_keys_and_timbre_follows_channel() {
        let mut m = Monitor::new(&Sequence::default(), 48_000, InputMode::Midi, 48, true).unwrap();
        m.push(&[0x90, 60, 127]).unwrap();
        m.push(&[0x90, 64, 127]).unwrap();
        m.push(&[0xa0, 60, 32]).unwrap();
        m.push(&[0xb0, 74, 80]).unwrap();
        let first = m.controls.gesture(&m.voices[0]);
        let second = m.controls.gesture(&m.voices[1]);
        assert_eq!((first.pressure, second.pressure), (unit(32), 1.));
        assert_eq!((first.timbre, second.timbre), (unit(80), unit(80)));
    }

    #[test]
    fn monitor_bounds_polyphony_and_silence_clears_held_state() {
        let mut m = Monitor::new(&Sequence::default(), 48_000, InputMode::Midi, 48, true).unwrap();
        for _ in 0..4 * POLYPHONY {
            m.push(&[0x90, 69, 127]).unwrap();
        }
        assert_eq!(m.voices.len(), POLYPHONY);
        assert_eq!(m.voices[0].attack, (3 * POLYPHONY) as u64);
        m.push(&[0x80, 69, 0]).unwrap();
        assert!(matches!(m.voices[0].gate, Gate::Held));
        assert!(m.push(&[0xe0, 0]).is_err());
        assert!(m.push(&[0xb0, 0xff, 0]).is_err());
        assert!(m.push(&[0xf0, 0x7d, 0xf7]).is_err());
        m.push(&[0xc0, 19]).unwrap();
        m.push(&[0xe0, 0, 96]).unwrap();
        assert_eq!(m.controls.gesture(&m.voices[0]).bend, 1.);
        m.push(&[0xb0, 64, 127]).unwrap();

        m.silence();
        let mut out = [[0.125; 2]; 2];
        m.mix(&Bank::new(), &mut out).unwrap();
        assert_eq!(out, [[0.125; 2]; 2]);
        assert!(m.voices.is_empty());
        assert!(!m.controls.pedal(0));
    }
}
