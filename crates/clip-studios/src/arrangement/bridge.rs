//! Linux device runtime. Probe only an explicitly selected module.
//! All operations including finalization belong on the owning background
//! thread. The bundled helper and its private display die with that thread.
pub(super) mod ara;
pub(super) mod audacity;
mod channel;
mod feed;
mod sandbox;
mod snapshot;
mod touch;
pub(super) use touch::Gesture;
mod wine;

use base64::prelude::*;
use channel::{Channel, Deadline};
use clip_timeline::{Device, Id, Slot};
use serde::{Deserialize, Serialize};
use snapshot::Module;
use std::{
    collections::HashSet,
    io::{self, Error},
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};

/// Session-only authority. A serialized slot alone cannot launch code.
#[derive(Clone, Debug)]
pub struct Authorized {
    module: Arc<Module>,
    touch: Arc<touch::Surface>,
    feed: Arc<feed::Feed>,
    device: Arc<Device>,
}

pub fn probe(path: &Path, rate: u32, cancel: &AtomicBool) -> Result<Authorized, String> {
    let module = Module::capture(path, &Deadline::new(cancel, 30)).map_err(|e| e.to_string())?;
    describe(module, rate, cancel)
}

/// A separate import action is required to start Wine. A saved slot or a PE
/// file accidentally selected through the native picker cannot opt in.
pub fn probe_windows(path: &Path, rate: u32, cancel: &AtomicBool) -> Result<Authorized, String> {
    let module =
        Module::capture_windows(path, &Deadline::new(cancel, 30)).map_err(|e| e.to_string())?;
    describe(module, rate, cancel)
}

fn describe(module: Module, rate: u32, cancel: &AtomicBool) -> Result<Authorized, String> {
    let mut channel = Channel::open(
        &module,
        "",
        serde_json::json!({"path": module.path, "rate": rate}),
        cancel,
    )
    .map_err(|e| e.to_string())?;
    let device: Device = channel.exchange(cancel, |io, deadline| io.reply(512 << 10, deadline))?;
    channel.finish(cancel).map_err(|e| e.to_string())?;
    if !device.valid() {
        return Err("Invalid plug-in metadata".into());
    }
    Ok(Authorized {
        module: Arc::new(module),
        touch: Arc::default(),
        feed: Arc::default(),
        device: Arc::new(device),
    })
}

fn validate_state(state: Option<&str>) -> io::Result<()> {
    if let Some(s) = state
        && (s.is_empty()
            || s.len() > 5_592_408
            || !BASE64_STANDARD.decode(s).is_ok_and(|v| v.len() <= 4 << 20))
    {
        return Err(Error::other("Invalid plug-in state (maximum 4 MiB)"));
    }
    Ok(())
}

impl Authorized {
    pub fn fingerprint(&self) -> &str {
        &self.module.fingerprint
    }
    pub fn bytes(&self) -> u64 {
        self.module.bytes
    }
    pub fn windows(&self) -> bool {
        self.module.windows
    }
    pub fn slot(&self, id: Id) -> Slot {
        Slot::new(
            id,
            (*self.device).clone(),
            self.module.format.into(),
            self.fingerprint().into(),
        )
    }
    pub fn matches(&self, slot: &Slot) -> bool {
        slot.fingerprint == self.fingerprint()
            && slot.format == self.module.format
            && slot.device == self.device
    }

    fn open(
        &self,
        mode: &str,
        slot: &Slot,
        rate: u32,
        position: i64,
        tempo: f64,
        cancel: &AtomicBool,
    ) -> Result<Channel, String> {
        if !self.matches(slot) || !slot.valid() {
            return Err("Plug-in does not match the approved device".into());
        }
        validate_state(slot.state.as_deref()).map_err(|e| e.to_string())?;
        let init = serde_json::json!({
            "path": self.module.path, "rate": rate, "position": position, "tempo": tempo,
            "parameters": slot.values.iter().collect::<Vec<_>>(),
            "state": slot.state.as_deref(), "latency": self.device.latency
        });
        Channel::open(&self.module, mode, init, cancel).map_err(|e| e.to_string())
    }

    pub fn stream(
        &self,
        slot: &Slot,
        rate: u32,
        position: i64,
        tempo: f64,
        cancel: &AtomicBool,
    ) -> Result<Stream, String> {
        self.open("--stream", slot, rate, position, tempo, cancel)
            .map(Stream)
    }

    pub fn editor(&self, slot: &Slot, rate: u32, cancel: &AtomicBool) -> Result<Editor, String> {
        if self.module.format == "LV2" {
            return Err("LV2 native editors are unavailable".into());
        }
        let channel = self.open("--editor", slot, rate, 0, 120., cancel)?;
        Ok(Editor {
            channel,
            monitor: self.feed.listen(slot.id),
            device: self.device.clone(),
        })
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Location {
    pub frame: i64,
    pub beat: f64,
    pub bar: i64,
    pub downbeat: f64,
    pub meter: [u8; 2],
    pub cycle: Option<(f64, f64)>,
    pub recording: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub playing: Option<bool>,
}

pub struct Stream(Channel);

impl Stream {
    /// Interleaved stereo frames. Event offsets are relative to this packet.
    /// Preserve the dry buffer if the plug-in crashes, stalls or emits junk.
    pub fn process(
        &mut self,
        audio: &mut [[f32; 2]],
        midi: &[(u32, u8, u8, u8)],
        locks: &[(u32, u32, f64)],
        tempo: f64,
        location: Option<Location>,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        #[derive(Serialize)]
        struct Packet<'a> {
            frames: usize,
            midi: &'a [(u32, u8, u8, u8)],
            locks: &'a [(u32, u32, f64)],
            tempo: f64,
            location: Option<Location>,
        }
        let frames = audio.len();
        if !(1..=512).contains(&frames) || midi.len() > 16384 || locks.len() > 8192 {
            return Err("Invalid audio packet size".into());
        }
        self.0.exchange(cancel, |io, deadline| {
            io.send(
                Packet {
                    frames,
                    midi,
                    locks,
                    tempo,
                    location,
                },
                deadline,
            )?;
            let mut packet = [[0.; 2]; 512];
            let packet = &mut packet[..frames];
            for (dst, src) in packet.iter_mut().zip(audio.iter()) {
                *dst = src.map(|x| f32::from_bits(x.to_bits().to_le()));
            }
            io.write(bytemuck::cast_slice(packet), deadline)?;
            io.read(bytemuck::cast_slice_mut(packet), deadline)?;
            for pair in packet.iter_mut() {
                *pair = pair.map(|x| f32::from_bits(u32::from_le(x.to_bits())));
                if pair.iter().any(|x| !x.is_finite() || x.abs() > 128.) {
                    return Err(Error::other("Invalid samples from plug-in"));
                }
            }
            deadline.check()?;
            audio.copy_from_slice(packet);
            Ok(())
        })
    }

    pub fn finish(self, cancel: &AtomicBool) -> Result<(), String> {
        self.0.finish(cancel).map_err(|e| e.to_string())
    }
}

pub struct Editor {
    channel: Channel,
    monitor: feed::Monitor,
    device: Arc<Device>,
}

#[derive(Deserialize)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub parameters: Vec<(u32, f64)>,
    pub state: Option<Arc<str>>,
    #[serde(skip)]
    pub bgrx: Vec<u8>,
    capture: bool,
}

impl Frame {
    fn validate(&self, device: &Device, capture: bool, snapshot: bool) -> io::Result<()> {
        if self.capture != capture
            || (!snapshot && self.state.is_some())
            || !(1..=3072).contains(&self.width)
            || !(1..=2048).contains(&self.height)
            || self.parameters.len() > device.parameters.len()
        {
            return Err(Error::other("Invalid editor response"));
        }
        let mut seen = HashSet::new();
        for &(id, value) in &self.parameters {
            if !seen.insert(id)
                || !device
                    .parameter(id)
                    .is_some_and(|p| (p.min..=p.max).contains(&value))
            {
                return Err(Error::other("Invalid editor parameter"));
            }
        }
        validate_state(self.state.as_deref())
    }
}

impl Editor {
    /// Zero width restores natural size. Motion uses clamped editor pixels,
    /// followed by button (1/2) or X keysym (3/4) press/release events.
    pub fn poll(
        &mut self,
        width: u32,
        events: &[[u32; 3]],
        capture: bool,
        snapshot: bool,
        cancel: &AtomicBool,
    ) -> Result<Frame, String> {
        #[derive(Serialize)]
        struct Poll<'a> {
            width: u32,
            events: &'a [[u32; 3]],
            capture: bool,
            snapshot: bool,
            #[serde(skip_serializing_if = "Vec::is_empty")]
            blocks: Vec<feed::Block<'a>>,
        }
        if events.len() > 1024 {
            return Err("Too many editor events".into());
        }
        self.channel.exchange(cancel, |io, deadline| {
            io.send(
                Poll {
                    width,
                    events,
                    capture,
                    snapshot,
                    blocks: self.monitor.take(),
                },
                deadline,
            )?;
            let mut frame: Frame = io.reply(8 << 20, deadline)?;
            frame.validate(&self.device, capture, snapshot)?;
            if capture {
                frame
                    .bgrx
                    .resize((frame.width * frame.height * 4) as usize, 0);
                io.read(&mut frame.bgrx, deadline)?;
            }
            deadline.check()?;
            Ok(frame)
        })
    }

    pub fn finish(self, cancel: &AtomicBool) -> Result<(), String> {
        self.channel.finish(cancel).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests;
