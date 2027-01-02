//! Live routes belong to an open editor, never a project or an offline render.
mod controls;
mod events;
pub(in crate::arrangement) use events::label;
mod take;

use super::{
    Document, Id, Ink, Kind, Plan, Playback, Studio, capture,
    ports::{InputEvent, OutputLease, Ports},
};
use clip_timeline::midi::InputMode;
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
    pass: Option<Pass>,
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
            pass: None,
            event: Default::default(),
        }
    }
}

impl Live {
    pub fn recording(&self) -> bool {
        self.pass.is_some()
    }
    pub fn adjust(&self, plan: &mut Plan) {
        if let Some(pass) = &self.pass
            && !pass.ending
        {
            plan.range = pass.span;
            plan.repeat = false;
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
        if self.live.recording() || self.live.shown || self.live.scan.is_some() {
            ctx.request_repaint_after(Duration::from_millis(16));
        } else if self.live.ports.is_some() {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
    }
}
