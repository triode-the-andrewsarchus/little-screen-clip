use crate::{BLOCK, Message, PARAM_LIMIT, Parameter, Reply, audio::Stream, label};
use anyhow::{Context, Result, ensure};
use effekt::{
    core::{
        AudioBuffer, Event, EventBody, EventList, MidiData, Plugin, PluginCore, PluginScanner,
        ProcessContext, ProcessStatus, TransportInfo, buffer::BusRange, info::ParameterFlags,
    },
    vst2::{Vst2Plugin, Vst2Scanner},
};

pub fn process(stream: &mut Stream<'_>) -> Result<()> {
    let req = stream.req;
    let scanner = Vst2Scanner::new();
    let list = scanner.scan_path(&req.path)?;
    let mut plugin = scanner.load(list.first().context("No VST2 plug-in found")?)?;
    if let Some(state) = &req.state {
        plugin.load_state(state)?;
    }
    let layout = plugin
        .supported_layouts()
        .first()
        .context("No VST2 audio layout")?
        .clone();
    let inputs = layout.total_input_channels() as usize;
    let outputs = layout.total_output_channels() as usize;
    let mut reply = Reply {
        name: label(&plugin.info().name),
        midi: plugin.info().accepts_midi,
        ara: false,
        inputs,
        outputs,
        parameters: controls(&plugin)?,
        frames: req.frames,
        latency: 0,
    };
    reply.configure(req, |id, v| Ok(plugin.set_parameter(id as usize, v)?))?;
    plugin.activate(layout, req.rate.into(), BLOCK)?;
    let result = if req.mode == crate::Mode::Editor {
        crate::editor::run(stream, &reply, crate::editor::Instance::Legacy(&mut plugin))
    } else {
        let bus = Bus::new(req.rate, &reply);
        stream.render(reply, |block, start, messages, locks, transport| {
            for &(_, id, value) in locks {
                plugin.set_parameter(id as usize, value)?;
            }
            bus.process(&mut plugin, block, start, messages, transport)
        })
    };
    plugin.deactivate();
    result
}

pub struct Bus {
    rate: u32,
    inputs: usize,
    outputs: usize,
}

impl Bus {
    pub fn new(rate: u32, reply: &Reply) -> Self {
        Self {
            rate,
            inputs: reply.inputs,
            outputs: reply.outputs,
        }
    }

    pub fn process(
        &self,
        plugin: &mut Vst2Plugin,
        block: &mut manguebyte_core::AudioBuffer<f32>,
        start: u32,
        messages: &[Message],
        transport: &manguebyte_dsp::Transport,
    ) -> Result<u32> {
        let (inputs, outputs) = (self.inputs, self.outputs);
        let events = midi_events(start, messages)?;
        let n = block.num_frames();
        let (left, right) = block.channel_pair_mut(0, 1);
        let mut l = [0.; BLOCK];
        let mut r = [0.; BLOCK];
        let ins = [&left[..], &right[..]];
        let mut outs = [&mut l[..n], &mut r[..n]];
        let ib = [BusRange::new(0, inputs)];
        let ob = [BusRange::new(0, outputs)];
        let mut buffer = AudioBuffer::new(
            &ins[..inputs],
            &mut outs[..outputs],
            n,
            &ib[..usize::from(inputs != 0)],
            &ob,
        );
        let mut context = ProcessContext {
            sample_rate: self.rate.into(),
            max_block_size: BLOCK,
            transport: Some(TransportInfo {
                song_position_samples: transport.position_samples,
                song_position_beats: transport.position_beats,
                tempo_bpm: transport.tempo_bpm,
                playing: transport.playing,
                ..Default::default()
            }),
            output_events: &mut EventList::new(),
        };
        ensure!(
            plugin.process(&mut buffer, &events, &mut context)? != ProcessStatus::Error,
            "VST2 processing error"
        );
        left.copy_from_slice(&l[..n]);
        right.copy_from_slice(&r[..n]);
        Ok(plugin.latency_samples())
    }
}

fn midi_events(start: u32, messages: &[Message]) -> Result<EventList> {
    // The adapter stops appending at capacity. Never lose a note-off.
    ensure!(
        messages.len() <= effekt::vst2::MAX_EVENTS,
        "Too many VST2 events in block"
    );
    let mut events = EventList::new();
    for &(pos, status, a, b) in messages {
        let len = if (0xc0..0xe0).contains(&status) { 2 } else { 3 };
        events.push(Event {
            sample_offset: pos - start,
            body: EventBody::Midi(MidiData::Raw {
                len,
                data: [status, a, b, 0, 0, 0, 0, 0],
            }),
        });
    }
    Ok(events)
}

fn controls(plugin: &impl PluginCore) -> Result<Vec<Parameter>> {
    let mut parameters = Vec::new();
    for index in 0..plugin.parameter_count().min(PARAM_LIMIT) {
        let p = plugin.parameter_info(index)?;
        if !p
            .flags
            .intersects(ParameterFlags::READ_ONLY | ParameterFlags::HIDDEN)
        {
            parameters.push(Parameter {
                id: index as u32,
                name: label(&p.name),
                min: p.min,
                max: p.max,
                default: p.default,
            });
        }
    }
    Ok(parameters)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_mpe_setup_and_initial_voices_fit_without_dividing_a_single_sample() {
        let packet = vec![(0, 0xb0, 101, 0); 16 * 6 + 4 * 15];
        assert_eq!(midi_events(0, &packet).unwrap().len(), packet.len());
        let too_many = vec![(0, 0xb0, 123, 0); effekt::vst2::MAX_EVENTS + 1];
        assert!(midi_events(0, &too_many).is_err());
    }
}
