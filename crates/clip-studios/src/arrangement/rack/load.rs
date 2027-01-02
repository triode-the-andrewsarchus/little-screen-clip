//! Approvals live only in this editor. Even a matching fingerprint in a
//! project is insufficient to start a module without a fresh local choice.
use super::{Id, Studio};
use crate::arrangement::bridge::{self, Authorized};
use clip_timeline::{Kind, Track};
use little_clip_core::{
    BackgroundJobs,
    jobs::task::{AsyncSlot, Task},
};
use std::path::PathBuf;

#[derive(Clone, Copy)]
pub(in crate::arrangement) struct Choose {
    pub(super) track: Id,
    pub(super) replace: Option<Id>,
    pub windows: bool,
}
impl Choose {
    pub fn start_path(self) -> PathBuf {
        if self.windows {
            std::env::var_os("HOME").map_or_else(|| PathBuf::from("."), PathBuf::from)
        } else {
            "/usr/lib".into()
        }
    }
    pub fn help(self) -> &'static str {
        if self.windows {
            "Choose a 64-bit Windows .dll, .clap or .vst3. Starts Wine in a private prefix."
        } else {
            "Choose a .clap or VST2 .so file, or an LV2 .lv2 or VST3 .vst3 bundle."
        }
    }
}

pub(super) type Probe = AsyncSlot<(Choose, u64), Result<Authorized, String>>;

impl Studio {
    fn allowed(&self, auth: &Authorized, chosen: Choose) -> Result<(), String> {
        let project = self.doc.project();
        let mut bytes = auth.bytes();
        let mut devices = 1;
        let mut windows = usize::from(auth.windows());
        for s in project
            .tracks
            .iter()
            .flat_map(|t| &t.rack)
            .filter(|s| Some(s.id) != chosen.replace)
        {
            if let Some(a) = self.runtime.approved(s) {
                devices += 1;
                windows += usize::from(a.windows());
                bytes += a.bytes();
            }
        }
        if bytes > 1 << 30 || devices > 32 || windows > 4 {
            return Err(
                "Device limit reached (32 connected, 4 Windows, 1 GiB of sealed modules)".into(),
            );
        }
        Ok(())
    }
    pub(in crate::arrangement) fn probe_plugin(&mut self, path: PathBuf, target: Choose) {
        let rate = self.doc.project().rate.clamp(8000, 192000);
        self.rack.probe = Some(AsyncSlot::new(
            (target, self.doc.id()),
            Task::start_unbounded(BackgroundJobs::global(), move |cancel| {
                let probe = if target.windows {
                    bridge::probe_windows
                } else {
                    bridge::probe
                };
                probe(&path, rate, cancel)
            }),
        ));
        self.warning = None;
        self.status = "Loading plug-in…".into();
    }
    pub(super) fn poll_probe(&mut self) {
        let Some(((target, revision), result)) = AsyncSlot::take_ready(&mut self.rack.probe) else {
            return;
        };
        self.status.clear();
        let result = result
            .map_err(|e| e.to_string())
            .and_then(|r| r)
            .and_then(|auth| {
                if revision != self.doc.id() {
                    return Err(
                        "Timeline changed during plug-in load. Select the device again.".into(),
                    );
                }
                self.install_plugin(target, auth)
            });
        if let Err(e) = result {
            self.warning = Some(e);
        }
    }
    fn install_plugin(&mut self, target: Choose, auth: Authorized) -> Result<(), String> {
        self.allowed(&auth, target)?;
        let track = self
            .doc
            .project()
            .track(target.track)
            .ok_or("Track removed")?;
        let id = if let Some(id) = target.replace {
            let s = track
                .rack
                .iter()
                .find(|s| s.id == id)
                .ok_or("Device removed")?;
            if !auth.matches(s) {
                return Err("This module differs from the saved device. Choose the original version or add a new device.".into());
            }
            id
        } else {
            check_track(track, &auth)?;
            let project = &mut self.doc.edit().project;
            let id = project.allocate();
            let slot = auth.slot(id);
            let row = project.track_mut(target.track).unwrap();
            let at = if slot.instrument() {
                row.rack.partition_point(|s| s.instrument())
            } else {
                row.rack.len()
            };
            row.rack.insert(at, slot);
            self.doc.finish()?;
            id
        };
        let project = self.doc.project();
        self.runtime.approved.retain(|id, _| {
            project
                .tracks
                .iter()
                .any(|t| t.rack.iter().any(|s| s.id == *id))
        });
        self.runtime.approved.insert(id, auth);
        self.rack.tiles.remove(&id);
        self.rack.reveal(target.track, id);
        if target.replace.is_some() {
            self.refresh_playback();
        }
        Ok(())
    }
}

fn check_track(track: &Track, auth: &Authorized) -> Result<(), String> {
    let s = auth.slot(0);
    if s.device.inputs == 0 && !s.device.midi {
        return Err("Generators without MIDI input are unavailable".into());
    }
    if s.instrument() && track.kind != Kind::Instrument {
        return Err("Add instruments on an instrument track".into());
    }
    Ok(())
}
