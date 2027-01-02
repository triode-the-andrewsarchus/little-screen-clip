//! The Audacity helper receives bounded PCM and saved control values only.
//! Its lifetime belongs to one render, including the final export drain.
use super::Channel;
use clip_timeline::{
    Clip, PitchMode,
    mix::{AudacityEngine, AudacityInsert, Frame},
};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Default)]
pub(in crate::arrangement) struct Engine {
    channel: Option<Channel>,
    initialized: std::collections::HashSet<usize>,
}

impl Engine {
    fn open(&mut self, cancel: &AtomicBool) -> Result<&mut Channel, String> {
        if cancel.load(Ordering::Relaxed) {
            return Err("Audacity audio processing cancelled".into());
        }
        if self.channel.is_none() {
            self.channel = Some(Channel::audacity().map_err(|e| e.to_string())?);
        }
        self.channel
            .as_mut()
            .ok_or_else(|| "Missing Audacity worker".into())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ready {}

#[derive(Serialize)]
struct Pitch {
    op: &'static str,
    rate: u32,
    channels: usize,
    stretch: f64,
    cents: f64,
    voice: bool,
    input: usize,
    output: usize,
}

#[derive(Serialize)]
struct Create<'a> {
    op: &'static str,
    id: usize,
    channels: usize,
    rate: u32,
    effect: &'a clip_timeline::audacity::Effect,
}

#[derive(Deserialize)]
struct Created {
    latency: usize,
}

#[derive(Serialize)]
struct Block {
    op: &'static str,
    id: usize,
    frames: usize,
}

impl AudacityEngine for Engine {
    fn process(
        &mut self,
        setup: &AudacityInsert,
        pcm: &mut [Frame],
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let create = self.initialized.insert(setup.id);
        self.open(cancel)?
            .exchange(cancel, |worker, deadline| {
                if create {
                    worker.send(
                        Create {
                            op: "create",
                            id: setup.id,
                            rate: setup.rate,
                            channels: setup.channels,
                            effect: &setup.effect,
                        },
                        deadline,
                    )?;
                    let reply: Created = worker.reply(4096, deadline)?;
                    if reply.latency != setup.latency {
                        return Err(std::io::Error::other("The reported effect latency changed"));
                    }
                }
                worker.send(
                    Block {
                        op: "block",
                        id: setup.id,
                        frames: pcm.len(),
                    },
                    deadline,
                )?;
                worker.write(bytemuck::cast_slice(pcm), deadline)?;
                worker.reply::<Ready>(4096, deadline)?;
                worker.read(bytemuck::cast_slice_mut(pcm), deadline)?;
                if !pcm.iter().flatten().all(|s| s.is_finite()) {
                    return Err(std::io::Error::other("Non-finite effect output"));
                }
                Ok(())
            })
            .map_err(|e| format!("{} · {e}", setup.effect.kind.name()))
    }

    fn pitch(
        &mut self,
        clip: &Clip,
        rate: u32,
        input: &[Vec<f32>],
        output: &mut [Vec<f32>],
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let request = Pitch {
            op: "pitch",
            rate,
            channels: input.len(),
            stretch: clip.stretch,
            cents: clip.cents,
            voice: clip.pitch_mode == PitchMode::Voice,
            input: input[0].len(),
            output: output[0].len(),
        };
        self.open(cancel)?
            .exchange_for(cancel, 120, |worker, deadline| {
                worker.send(request, deadline)?;
                for plane in input {
                    worker.write(bytemuck::cast_slice(plane), deadline)?;
                }
                worker.reply::<Ready>(4096, deadline)?;
                for plane in output {
                    worker.read(bytemuck::cast_slice_mut(plane), deadline)?;
                    if !plane.iter().all(|s| s.is_finite()) {
                        return Err(std::io::Error::other(
                            "Invalid audio returned by the pitch engine",
                        ));
                    }
                }
                Ok(())
            })
            .map_err(|e| format!("Pitch and speed · {e}"))
    }

    fn finish(&mut self, cancel: &AtomicBool) -> Result<(), String> {
        if let Some(worker) = self.channel.take() {
            worker.finish(cancel).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}
