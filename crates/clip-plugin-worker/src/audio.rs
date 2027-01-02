use anyhow::{Context, Result, ensure};
use manguebyte_core::{AudioBuffer, ParamId};
use manguebyte_dsp::{ProcessContext, Transport, event::EventBuffer};
use manguebyte_host::any::{Library, Notice, Plugin};
use manguebyte_midi::MidiMessage;
use serde::Deserialize;
use std::io::{BufRead, Read, Write};

use crate::{BLOCK, HEADER_BYTES, Lock, Message, Parameter, Reply, Request, label};

pub struct Stream<'a> {
    pub req: &'a Request,
    pub input: &'a mut dyn BufRead,
    pub out: &'a mut dyn Write,
    pub started: &'a mut bool,
}

pub fn process(lib: &Library, stream: &mut Stream<'_>) -> Result<()> {
    let req = stream.req;
    let entry = lib.plugins().first().context("No loadable plug-in found")?;
    let mut plugin = lib.create(&entry.id)?;
    if let Some(state) = &req.state {
        plugin.load_state(state)?;
    }
    let mut reply = describe(lib, &plugin, req.frames);
    reply.configure(req, |id, v| Ok(plugin.set_param(ParamId(id), v)?))?;
    if req.mode == crate::Mode::Editor {
        return crate::editor::run(stream, &reply, crate::editor::Instance::Native(&mut plugin));
    }
    let mut processor = plugin.activate(req.rate.into(), BLOCK)?;
    let mut events = EventBuffer::with_capacity(BLOCK);
    let result = stream.render(reply, |block, start, messages, locks, transport| {
        for &(_, id, value) in locks {
            plugin.set_param(ParamId(id), value)?;
        }
        prepare_events(&mut events, start, messages)?;
        processor.process_with(block, &ProcessContext::new(&events, transport));
        monitor(
            &mut plugin,
            transport.position_samples == Some(req.position),
        )?;
        Ok(plugin.latency())
    });
    drop(processor);
    plugin.deactivate()?;
    result
}

pub(crate) fn prepare_events(
    events: &mut EventBuffer,
    start: u32,
    messages: &[Message],
) -> Result<()> {
    events.clear();
    for &(pos, status, a, b) in messages {
        let msg = MidiMessage::from_bytes(&[status, a, b]).context("Invalid MIDI message")?;
        ensure!(
            events.push_midi(pos - start, msg).is_ok(),
            "Too many MIDI events in block"
        );
    }
    Ok(())
}

fn monitor(plugin: &mut Plugin, first: bool) -> Result<()> {
    for notice in plugin.pump() {
        match notice {
            // The initial block establishes latency. Some CLAP plug-ins
            // request a restart as part of that initial report.
            Notice::RestartRequested if !first => anyhow::bail!("Plug-in requires restart"),
            Notice::ProcessFailed(_) => anyhow::bail!("Plug-in rejected audio block"),
            _ => {}
        }
    }
    ensure!(plugin.failed_blocks() == 0, "Plug-in rejected audio block");
    ensure!(
        plugin.lost_events() == 0 && plugin.undeliverable_events() == 0,
        "Plug-in could not receive all events"
    );
    Ok(())
}

fn describe(lib: &Library, plugin: &Plugin, frames: usize) -> Reply {
    let entry = plugin.entry();
    let ara = entry
        .categories
        .iter()
        .any(|s| matches!(s.as_str(), "ara:supported" | "ara:required"))
        || lib.as_vst3().is_some_and(|module| {
            module
                .classes()
                .iter()
                .any(|c| c.category == "ARA Main Factory Class" && c.name == entry.name)
        });
    // Only main audio is routed. The adapter silences sidechains and discards auxiliary outputs.
    Reply {
        name: label(&entry.name),
        midi: plugin.takes_notes(),
        ara,
        inputs: plugin
            .audio_inputs()
            .first()
            .map_or(0, |bus| bus.channels as usize),
        outputs: plugin
            .audio_outputs()
            .first()
            .map_or(0, |bus| bus.channels as usize),
        parameters: plugin
            .params()
            .into_iter()
            .filter(|p| !p.read_only && !p.hidden)
            .take(crate::PARAM_LIMIT)
            .map(|p| Parameter {
                id: p.id.0,
                name: label(&p.name),
                min: p.min,
                max: p.max,
                default: p.default,
            })
            .collect(),
        frames,
        latency: 0,
    }
}

impl Stream<'_> {
    // A partial reply is never followed by another JSON error line.
    // The host must discard it when the child fails.
    pub fn header(&mut self, reply: &impl serde::Serialize, limit: usize) -> Result<()> {
        let line = serde_json::to_vec(reply)?;
        ensure!(line.len() < limit, "Oversized plug-in reply");
        *self.started = true;
        self.out.write_all(&line)?;
        self.out.write_all(b"\n")?;
        Ok(())
    }

    pub fn render(
        &mut self,
        reply: Reply,
        mut process: impl FnMut(
            &mut AudioBuffer<f32>,
            u32,
            &[Message],
            &[Lock],
            &Transport,
        ) -> Result<u32>,
    ) -> Result<()> {
        let req = self.req;
        let mut expected = req.latency;
        let mut block = AudioBuffer::new(2, BLOCK);
        // The transport and DSP buffers outlive every packet. Event offsets
        // are local to the enclosing packet or one-shot render.
        let (inputs, outputs) = (reply.inputs, reply.outputs);
        let run = |data: &mut [u8], part: &Part<'_>, clock: &mut Transport| {
            block.set_num_frames(data.len() / 8);
            unpack(data, &mut block, inputs)?;
            let latency = process(&mut block, part.start, part.midi, part.locks, clock)?;
            ensure!(
                latency == *expected.get_or_insert(latency),
                "Latency changed during render"
            );
            clock.advance(block.num_frames(), req.rate.into());
            pack(data, block.channel(0), block.channel(outputs - 1))?;
            Ok::<u32, anyhow::Error>(latency)
        };
        let mut render = Render {
            run,
            reply,
            bytes: [0; BLOCK * 8],
            transport: req.transport(),
        };
        if req.mode == crate::Mode::Stream {
            render.packets(self)
        } else {
            render.one_shot(self)
        }
    }
}

struct Render<F> {
    run: F,
    reply: Reply,
    bytes: [u8; BLOCK * 8],
    transport: Transport,
}

impl<F> Render<F>
where
    F: FnMut(&mut [u8], &Part<'_>, &mut Transport) -> Result<u32>,
{
    fn packets(&mut self, stream: &mut Stream<'_>) -> Result<()> {
        let mut line = Vec::new();
        while let Some(packet) = Packet::read(stream.input, &mut line)? {
            packet.prepare(&self.reply, &mut self.transport, stream.req.rate)?;
            let data = &mut self.bytes[..packet.frames * 8];
            stream.input.read_exact(data)?;
            for part in parts(packet.frames, &packet.midi, &packet.locks) {
                let offset = part.start as usize * 8;
                (self.run)(
                    &mut data[offset..offset + part.len * 8],
                    &part,
                    &mut self.transport,
                )?;
            }
            // A rejected sub-block must not leak a partial packet.
            stream.out.write_all(data)?;
            stream.out.flush()?;
        }
        Ok(())
    }

    fn one_shot(&mut self, stream: &mut Stream<'_>) -> Result<()> {
        let req = stream.req;
        let probe = req.frames == 0;
        let total = if probe { BLOCK } else { req.frames };
        for part in parts(total, &req.midi, &req.locks) {
            let data = &mut self.bytes[..part.len * 8];
            if !probe {
                stream.input.read_exact(data)?;
            }
            let latency = (self.run)(data, &part, &mut self.transport)?;
            if part.start == 0 {
                self.reply.latency = latency;
                stream.header(&self.reply, HEADER_BYTES)?;
            }
            if !probe {
                stream.out.write_all(data)?;
            }
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Packet {
    frames: usize,
    #[serde(default)]
    midi: Vec<Message>,
    #[serde(default)]
    locks: Vec<Lock>,
    tempo: Option<f64>,
    location: Option<Location>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Location {
    frame: i64,
    beat: f64,
    bar: i64,
    downbeat: f64,
    meter: [u8; 2],
    cycle: Option<(f64, f64)>,
    recording: bool,
    playing: Option<bool>,
}

impl Location {
    pub(crate) fn set(&self, t: &mut Transport, rate: u32) -> Result<()> {
        let valid = |v: f64| v.abs() < 1e9;
        ensure!(
            valid(self.beat)
                && valid(self.downbeat)
                && self.downbeat <= self.beat + 1e-8
                && self.bar.unsigned_abs() < 1_000_000_000,
            "Invalid musical position"
        );
        ensure!(
            (1..=64).contains(&self.meter[0])
                && self.meter[1].is_power_of_two()
                && self.meter[1] <= 64,
            "Invalid time signature"
        );
        ensure!(
            self.cycle
                .is_none_or(|(a, b)| valid(a) && valid(b) && a < b),
            "Invalid transport loop"
        );
        t.position_samples = Some(self.frame);
        t.position_beats = Some(self.beat);
        t.position_seconds = Some(self.frame as f64 / rate as f64);
        t.bar_number = Some(self.bar);
        t.bar_start_beats = Some(self.downbeat);
        t.time_signature = Some((self.meter[0].into(), self.meter[1].into()));
        t.loop_beats = self.cycle;
        t.recording = self.recording;
        t.playing = self.playing.unwrap_or(true);
        Ok(())
    }
}

impl Packet {
    fn read(input: &mut dyn BufRead, line: &mut Vec<u8>) -> Result<Option<Self>> {
        line.clear();
        if input.take(HEADER_BYTES as u64).read_until(b'\n', line)? == 0 {
            return Ok(None);
        }
        ensure!(
            line.pop() == Some(b'\n'),
            "Incomplete or oversized packet header"
        );
        let packet: Self = serde_json::from_slice(line)?;
        ensure!((1..=BLOCK).contains(&packet.frames), "Invalid packet size");
        crate::validate_events(packet.frames, packet.tempo, &packet.midi, &packet.locks)?;
        Ok(Some(packet))
    }

    fn prepare(&self, reply: &Reply, transport: &mut Transport, rate: u32) -> Result<()> {
        ensure!(reply.midi || self.midi.is_empty(), "No MIDI input");
        reply.check_changes(&[], &self.locks)?;
        if let Some(p) = &self.location {
            p.set(transport, rate)?;
        }
        let pos = transport
            .position_samples
            .context("Missing transport position")?;
        ensure!(
            pos.checked_add(self.frames as i64).is_some(),
            "Transport position overflow"
        );
        if let Some(tempo) = self.tempo {
            transport.tempo_bpm = Some(tempo);
            transport
                .position_beats
                .get_or_insert(pos as f64 / f64::from(rate) * tempo / 60.);
        }
        Ok(())
    }
}

// Split each render or packet at parameter changes for VST2 and LV2,
// which cannot assign in-block offsets to scalar controls.
struct Part<'a> {
    start: u32,
    len: usize,
    midi: &'a [Message],
    locks: &'a [Lock],
}

fn parts<'a>(
    frames: usize,
    mut midi: &'a [Message],
    mut locks: &'a [Lock],
) -> impl Iterator<Item = Part<'a>> {
    let mut start = 0;
    std::iter::from_fn(move || {
        if start == frames {
            return None;
        }
        let (changes, later) = locks.split_at(locks.partition_point(|x| x.0 as usize == start));
        locks = later;
        let end = locks
            .first()
            .map_or(frames, |x| x.0 as usize)
            .min(start + BLOCK);
        let (now, later) = midi.split_at(midi.partition_point(|x| (x.0 as usize) < end));
        midi = later;
        let part = Part {
            start: start as u32,
            len: end - start,
            midi: now,
            locks: changes,
        };
        start = end;
        Some(part)
    })
}

pub(crate) fn unpack(data: &[u8], block: &mut AudioBuffer<f32>, inputs: usize) -> Result<()> {
    let (left, right) = block.channel_pair_mut(0, 1);
    for (i, frame) in data.as_chunks::<8>().0.iter().enumerate() {
        let l = f32::from_le_bytes(frame[..4].try_into()?);
        let r = f32::from_le_bytes(frame[4..].try_into()?);
        ensure!(l.is_finite() && r.is_finite(), "Non-finite input");
        left[i] = match inputs {
            0 => 0.,
            1 => l * 0.5 + r * 0.5,
            _ => l,
        };
        right[i] = if inputs == 2 { r } else { 0. };
    }
    Ok(())
}

fn pack(data: &mut [u8], left: &[f32], right: &[f32]) -> Result<()> {
    for (i, frame) in data.as_chunks_mut::<8>().0.iter_mut().enumerate() {
        ensure!(
            left[i].is_finite() && right[i].is_finite(),
            "Non-finite plug-in output"
        );
        frame[..4].copy_from_slice(&left[i].to_le_bytes());
        frame[4..].copy_from_slice(&right[i].to_le_bytes());
    }
    Ok(())
}
