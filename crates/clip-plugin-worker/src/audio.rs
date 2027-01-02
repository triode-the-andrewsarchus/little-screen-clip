use anyhow::{Context, Result, ensure};
use manguebyte_core::{AudioBuffer, ParamId};
use manguebyte_dsp::{ProcessContext, Transport, event::EventBuffer};
use manguebyte_host::any::{Library, Notice, Plugin};
use manguebyte_midi::MidiMessage;
use std::io::{BufRead, Write};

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
    if req.editor {
        return crate::editor::run(
            stream,
            &reply.parameters,
            crate::editor::Instance::Native(&mut plugin),
        );
    }
    let mut processor = plugin.activate(req.rate.into(), BLOCK)?;
    let mut events = EventBuffer::with_capacity(BLOCK);
    let result = stream.render(reply, |block, start, messages, locks| {
        for &(_, id, value) in locks {
            plugin.set_param(ParamId(id), value)?;
        }
        prepare_events(&mut events, start, messages)?;
        let (position, beats) = req.transport(start);
        let transport = Transport {
            playing: req.frames != 0,
            position_samples: Some(position),
            position_beats: beats,
            tempo_bpm: req.tempo,
            ..Default::default()
        };
        processor.process_with(block, &ProcessContext::new(&events, &transport));
        monitor(&mut plugin, start)?;
        Ok(plugin.latency())
    });
    drop(processor);
    plugin.deactivate()?;
    result
}

fn prepare_events(events: &mut EventBuffer, start: u32, messages: &[Message]) -> Result<()> {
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

fn monitor(plugin: &mut Plugin, start: u32) -> Result<()> {
    for notice in plugin.pump() {
        match notice {
            // The initial block establishes latency. Some CLAP plug-ins
            // request a restart as part of that initial report.
            Notice::RestartRequested if start != 0 => anyhow::bail!("Plug-in requires restart"),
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
        mut reply: Reply,
        mut process: impl FnMut(&mut AudioBuffer<f32>, u32, &[Message], &[Lock]) -> Result<u32>,
    ) -> Result<()> {
        let mut messages = self.req.midi.as_slice();
        let mut locks = self.req.locks.as_slice();
        let mut bytes = [0; BLOCK * 8];
        let mut block = AudioBuffer::new(2, BLOCK);
        // A probe exercises the processor with one silent block.
        let probe = self.req.frames == 0;
        let total = if probe { BLOCK } else { self.req.frames };
        let mut start = 0;
        while start < total {
            // Start a fresh block on every automation point. VST2 and LV2
            // have no in-block offsets for changes to scalar controls.
            let count = locks.partition_point(|x| x.0 as usize == start);
            let (changes, later) = locks.split_at(count);
            locks = later;
            let until = locks.first().map_or(total, |x| x.0 as usize);
            let n = BLOCK.min(until - start);
            let data = &mut bytes[..8 * n];
            if !probe {
                self.input.read_exact(data)?;
            }
            block.set_num_frames(n);
            unpack(data, &mut block, reply.inputs)?;
            let end = messages.partition_point(|e| (e.0 as usize) < start + n);
            let latency = process(&mut block, start as u32, &messages[..end], changes)?;
            messages = &messages[end..];
            pack(data, block.channel(0), block.channel(reply.outputs - 1))?;

            if start == 0 {
                reply.latency = latency;
                self.header(&reply, HEADER_BYTES)?;
            } else {
                ensure!(latency == reply.latency, "Latency changed during render");
            }
            if !probe {
                self.out.write_all(data)?;
            }
            start += n;
        }
        Ok(())
    }
}

fn unpack(data: &[u8], block: &mut AudioBuffer<f32>, inputs: usize) -> Result<()> {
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
