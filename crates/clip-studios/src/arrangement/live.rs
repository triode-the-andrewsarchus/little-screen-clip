//! Live routes belong to an open editor, never a project or an offline render.
mod controls;
mod events;
pub(in crate::arrangement) use events::label;
mod take;

use super::{
    Document, Id, Ink, Kind, Plan, Playback, Studio, capture,
    ports::{InputEvent, OutputLease, Ports},
};
use clip_timeline::{Sequence, midi::InputMode, pitch::Guide};
use egui::Context;
use std::time::{Duration, Instant};
use take::Pass;

pub(super) struct Live {
    ports: Option<Ports>,
    shown: bool,
    route: Option<Id>,
    receive: u16,
    send: u16,
    mode: InputMode,
    bend: u8,
    recent: Option<InputEvent>,
    input: capture::Options,
    scan: Option<capture::Discovery>,
    devices: Vec<capture::Device>,
    armed: Option<Id>,
    hear: bool,
    monitor: Option<Listening>,
    pass: Option<Pass>,
    held: Option<take::Held>,
    overlay: Option<(Sequence, Guide)>,
    event: events::Editor,
}
impl Default for Live {
    fn default() -> Self {
        Self {
            ports: None,
            shown: false,
            route: None,
            receive: 9000,
            send: 9001,
            mode: InputMode::Midi,
            bend: 48,
            recent: None,
            input: Default::default(),
            scan: None,
            devices: vec![],
            armed: None,
            hear: true,
            monitor: None,
            pass: None,
            held: None,
            overlay: None,
            event: Default::default(),
        }
    }
}

struct Listening {
    arm: super::signal::Arm,
    port: usize,
    revision: u64,
    player: Playback,
}

impl Live {
    pub fn monitoring(&self) -> Option<&Playback> {
        self.monitor.as_ref().map(|m| &m.player)
    }
    pub fn monitor_at(&self, revision: u64) -> Option<&Playback> {
        self.monitor
            .as_ref()
            .filter(|m| m.revision == revision)
            .map(|m| &m.player)
    }

    pub fn commit_insert(
        &mut self,
        old: u64,
        revision: u64,
        plan: Plan,
        change: clip_timeline::mix::Adjustment,
    ) {
        if let Some(m) = self.monitor.as_mut().filter(|m| m.revision == old) {
            m.player.adjust(Some(plan), change);
            m.revision = revision;
        }
    }

    fn listen(&mut self, plan: impl FnOnce() -> Plan, doc: &Document) -> Result<(), String> {
        let track = self.armed.filter(|&id| {
            self.hear
                && doc
                    .project()
                    .track(id)
                    .is_some_and(|t| t.kind == Kind::Instrument)
        });
        let connection = self
            .ports
            .as_ref()
            .and_then(|p| p.input_revision().map(|revision| (p, revision)));
        let Some((track, (ports, port))) = track.zip(connection) else {
            self.monitor = None;
            return Ok(());
        };
        let arm = super::signal::Arm {
            track,
            mode: self.mode,
            range: self.bend,
        };
        if let Some(m) = self
            .monitor
            .as_mut()
            .filter(|m| m.arm == arm && m.port == port)
        {
            if !m.player.playing()? {
                return Err("Input monitor stopped. Re-enable Monitor to resume.".into());
            }
            if !doc.editing() && m.revision != doc.id() {
                m.player.refresh(plan());
                m.revision = doc.id();
            }
        } else {
            self.monitor = None;
            let tap = ports.monitor_tap()?;
            self.monitor = Some(Listening {
                arm,
                port,
                revision: doc.id(),
                player: Playback::listen(plan(), arm, tap),
            });
        }
        Ok(())
    }
    pub fn on_track(&self, id: Id) -> bool {
        self.pass.as_ref().is_some_and(|pass| pass.row == id)
    }
    pub fn take_layer(&self, id: Id) -> Option<&(Sequence, Guide)> {
        self.overlay.as_ref().filter(|_| self.on_track(id))
    }
    pub fn unplaced(&self) -> bool {
        self.held.is_some()
    }
    pub fn recording(&self) -> bool {
        self.pass.is_some()
    }
    pub fn adjust(&self, plan: &mut Plan) {
        if let Some(pass) = &self.pass
            && !pass.ending
        {
            plan.range = pass.span;
            plan.repeat = false;
            plan.recording = true;
            plan.include_tails = false;
        }
    }
    pub fn output(&self, doc: &Document) -> Option<(Id, OutputLease)> {
        let ports = self.ports.as_ref()?;
        let row = doc.project().track(self.route?)?;
        (row.kind == Kind::Instrument && ports.status().output.is_some())
            .then(|| (row.id, ports.lease()))
    }
    fn drain(&mut self) -> Result<(), String> {
        let Some(ports) = &self.ports else {
            return Ok(());
        };
        let dropped = ports.take_dropped_input();
        for event in ports.drain_input() {
            if let Some(pass) = self.pass.as_mut() {
                pass.push(&event)?;
            }
            self.recent = Some(event);
        }
        if dropped > 0 {
            return Err(format!(
                "Dropped {dropped} input messages. Check the MIDI take."
            ));
        }
        Ok(())
    }
}

impl Studio {
    pub(super) fn tick_live(&mut self, ctx: &Context) {
        if let Some(done) = self.live.scan.as_mut().and_then(capture::Discovery::poll) {
            self.live.scan = None;
            match done {
                Ok(devices) => self.live.devices = devices,
                Err(e) => self.warning = Some(e),
            }
        }
        if let Some(pass) = &mut self.live.pass {
            pass.sync(self.player.as_ref());
        }
        if let Err(error) = self.live.drain() {
            self.warning = Some(error);
            if self.live.recording() {
                self.stop();
            }
        }
        self.poll_audio();
        self.live.overlay = self.live.pass.as_ref().and_then(|p| {
            let seq = &self.doc.project().track(p.row)?.sequence;
            let take = p.preview(
                self.player.as_ref().map_or(self.cursor, Playback::cursor),
                seq,
            )?;
            let guide = Guide::new(&take);
            Some((take, guide))
        });
        let make = || Plan::input(self.doc.snapshot(), self.runtime.clone(), self.cursor);
        if let Err(error) = self.live.listen(make, &self.doc) {
            self.live.hear = false;
            self.live.monitor = None;
            self.warning = Some(error);
        }
        if self.live.recording()
            || self.live.shown
            || self.live.scan.is_some()
            || self.live.monitor.is_some()
        {
            ctx.request_repaint_after(Duration::from_millis(16));
        } else if self
            .live
            .ports
            .as_ref()
            .and_then(Ports::input_revision)
            .is_some()
        {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
    }
}
