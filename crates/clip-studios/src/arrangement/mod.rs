//! Timeline-only audio and note editing shared by both desktop hosts.
mod arrange;
mod bridge;
mod capture;
mod chrome;
mod cuts;
mod document;
mod files;
mod fx;
pub(crate) mod handoff;
pub(crate) mod input;
mod inspector;
mod live;
mod markers;
mod output;
mod pads;
mod playback;
mod ports;
mod rack;
mod roll;
mod signal;
mod spectral;
mod speed;
mod surface;
mod transfer;
pub use input::{Opened, open, project_path};

use crate::file_source::FileSource;
use arrange::Automation;
use clip_timeline::{Id, Kind, Session};
use document::Document;
use egui::{Context, Ui};
use files::Files;
use little_clip_core::palette::AppPalette;
use playback::{Plan, Playback};
use std::{path::PathBuf, time::Duration};
use surface::{Ink, View};

pub struct Studio {
    doc: Document,
    return_to: Option<&'static str>,
    runtime: signal::Runtime,
    rack: rack::Rack,
    fx: fx::Editor,
    files: Files,
    view: View,
    status: String,
    warning: Option<String>,
    track: Option<Id>,
    clip: Option<Id>,
    cut_choice: Option<(Id, usize)>,
    automation: Automation,
    cursor: f64,
    home: f64,
    selection: Option<(f64, f64)>,
    marker: Option<markers::Draft>,
    clipboard: Option<clip_timeline::Section>,
    repeat: bool,
    follow: bool,
    player: Option<Playback>,
    live: live::Live,
    playing_revision: u64,
    peaks: std::collections::HashMap<Id, f32>,
    drag: Option<arrange::Drag>,
    roll: roll::Roll,
    spectrum: spectral::Spectrum,
    speed: speed::Editor,
    pads: pads::Pads,
    audition: Option<Playback>,
}

impl Studio {
    pub fn opened(opened: Opened) -> Self {
        Self::new(opened.session, Some(opened.source), None)
    }
    pub fn blank(directory: PathBuf) -> Self {
        let mut s = Session::new("Untitled", 48000);
        s.project.add_track(Kind::Audio, "Audio 1");
        s.project.add_track(Kind::Instrument, "Instrument 1");
        Self::new(s, None, Some(directory))
    }
    pub(crate) fn new(
        session: Session,
        source: Option<FileSource>,
        directory: Option<PathBuf>,
    ) -> Self {
        let track = session.project.tracks.first().map(|t| t.id);
        let cursor = session.project.start();
        let warning = session.project.warnings.first().cloned();
        Self {
            doc: Document::new(session),
            return_to: None,
            runtime: Default::default(),
            rack: Default::default(),
            fx: Default::default(),
            files: Files::new(source, directory),
            view: View::default(),
            status: String::new(),
            warning,
            track,
            clip: None,
            cut_choice: None,
            automation: Automation::Off,
            cursor,
            home: cursor,
            selection: None,
            marker: None,
            clipboard: None,
            repeat: false,
            follow: true,
            player: None,
            live: Default::default(),
            playing_revision: 0,
            peaks: Default::default(),
            drag: None,
            roll: Default::default(),
            spectrum: Default::default(),
            speed: Default::default(),
            pads: Default::default(),
            audition: None,
        }
    }
    pub fn has_unsaved_changes(&self) -> bool {
        self.doc.dirty() || self.rack.pending() || self.live.recording() || self.live.unplaced()
    }
    pub fn writes_pending(&self) -> bool {
        self.files.pending.is_some()
            || self.files.waiting.is_some()
            || self.rack.pending()
            || self.live.recording()
    }
    pub fn source(&self) -> Option<FileSource> {
        self.files.source.clone()
    }
    pub fn relocate(&mut self, source: FileSource) {
        if self.files.replace == self.files.source {
            self.files.replace = source
                .path()
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case(clip_timeline::native::EXT))
                .then(|| source.clone());
        }
        self.files.source = Some(source);
    }
    pub fn require_save_as(&mut self, directory: PathBuf) {
        self.files.folder = directory;
        self.files.replace = None;
    }
    pub fn stop(&mut self) {
        self.finish_pass();
        self.player = None;
        self.audition = None;
        self.peaks.clear();
    }
    fn seek(&mut self, time: f64) {
        if self.live.recording() {
            self.stop();
        }
        self.cursor = time.clamp(-clip_timeline::MAX_TIME, clip_timeline::MAX_TIME);
        self.home = self.cursor;
        if self.player.is_some() {
            self.play();
        }
    }
    fn duration(&self) -> (f64, f64) {
        let p = self.doc.project();
        (p.start(), p.end().max(p.clock.seconds(p.clock.bar())))
    }
    fn plan(&self) -> Plan {
        let mut plan = Plan {
            session: self.doc.snapshot(),
            runtime: self.runtime.clone(),
            range: self.selection.unwrap_or_else(|| self.duration()),
            repeat: self.repeat,
            recording: false,
            include_tails: self.selection.is_none(),
        };
        self.live.adjust(&mut plan);
        plan
    }
    fn play(&mut self) {
        let plan = self.plan();
        let (a, b) = plan.range;
        if self.cursor < a || self.cursor >= b {
            self.cursor = a;
        }
        self.playing_revision = self.doc.id();
        self.player = None;
        self.player = Some(Playback::play_wired(
            plan,
            self.cursor,
            self.live.output(&self.doc),
        ));
    }
    fn toggle_play(&mut self) {
        if self.player.is_some() || self.live.recording() || self.audition.is_some() {
            self.stop()
        } else {
            self.play()
        }
    }
    fn tick_player(&mut self) {
        let Some(player) = self.player.as_mut() else {
            return;
        };
        self.cursor = player.cursor();
        match player.playing() {
            Ok(true) => (),
            result => {
                self.stop();
                if let Err(e) = result {
                    self.warning = Some(e);
                }
                return;
            }
        }
        if self.playing_revision != self.doc.id() && self.drag.is_none() && !self.doc.editing() {
            self.playing_revision = self.doc.id();
            if let Some(player) = &self.player {
                player.refresh(self.plan());
            }
        }
    }
    fn refresh_playback(&self) {
        if let Some(player) = self.player.as_ref() {
            player.refresh(self.plan());
        }
        if let Some(player) = self.live.monitoring() {
            player.refresh(Plan::input(
                self.doc.snapshot(),
                self.runtime.clone(),
                self.cursor,
            ));
        }
    }
    fn tick_peaks(&mut self) {
        let monitor = self.live.monitoring();
        if self.player.is_none() && monitor.is_none() {
            self.peaks.clear();
            return;
        }
        for id in self.doc.project().tracks.iter().map(|t| t.id).chain([0]) {
            let level = self.peaks.entry(id).or_default();
            let peak = |p: &Playback| p.peak((id != 0).then_some(id));
            *level = (*level * 0.87)
                .max(self.player.as_ref().map_or(0., peak))
                .max(monitor.map_or(0., peak));
        }
    }
    pub fn tick(&mut self, ctx: &Context) {
        self.poll_files();
        self.tick_rack(ctx);
        self.tick_live(ctx);
        self.tick_player();
        self.tick_peaks();
        self.tick_audition();
        if self.player.is_some() || self.audition.is_some() || self.files.busy() {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }
    pub fn render(&mut self, ui: &mut Ui, palette: &AppPalette, close: &mut bool) {
        let ink = Ink::new(palette);
        let ctx = ui.ctx().clone();
        if self.marker.is_none() && self.files.dialog.is_none() && !ctx.egui_wants_keyboard_input()
        {
            self.shortcuts(&ctx, close);
        }
        self.chrome(ui, palette, ink, close);
        let height = (ui.available_height() - 27.).max(1.);
        let (mut rect, _) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), height),
            egui::Sense::hover(),
        );
        if self.view.inspector && rect.width() > 516. {
            rect = self.inspector(ui, rect, ink, palette);
        }
        rect = self.speed_lane(ui, rect, ink);
        if self.spectrum.open && rect.height() >= 230. {
            self.spectrum_view(ui, rect, ink);
        } else {
            self.arrange_and_roll(ui, rect, ink);
        }
        self.footer(ui, ink);
        self.device_windows(&ctx, ink);
        self.effect_window(&ctx, ink);
        self.io_window(&ctx, ink);
        self.file_dialog(ui, palette);
        self.label_dialog(ui, ink);
        if !ui.input(|i| i.pointer.any_down()) {
            self.drag = None;
            self.roll.release();
            if let Err(e) = self.doc.finish() {
                self.warning = Some(e);
            }
            self.finish_effects();
            self.reconcile();
        }
        if *close {
            self.stop();
        }
    }
    fn reconcile(&mut self) {
        let p = self.doc.project();
        if !self.track.is_some_and(|id| p.track(id).is_some()) {
            self.track = p.tracks.first().map(|t| t.id);
        }
        self.clip = self.clip.filter(|id| p.clip(*id).is_some());
        if !self.automation.available(p, self.clip) {
            self.automation = Automation::Off;
        }
    }
    fn select_track(&mut self, id: Id) {
        if self.track != Some(id) {
            self.clip = None;
        }
        self.track = Some(id);
        if self.roll.active().is_some() {
            if self
                .doc
                .project()
                .track(id)
                .is_some_and(|t| t.kind == Kind::Instrument)
            {
                self.open_roll(id);
            } else {
                self.roll.close();
            }
        }
    }
    fn add_track(&mut self, kind: Kind) {
        let count = self
            .doc
            .project()
            .tracks
            .iter()
            .filter(|t| t.kind == kind)
            .count()
            + 1;
        let id = self
            .doc
            .edit()
            .project
            .add_track(kind, format!("{kind:?} {count}"));
        self.select_track(id);
        if kind == Kind::Instrument {
            self.open_roll(id);
        }
        self.view.scroll = (self.doc.project().tracks.len() as f32 * self.view.height).max(0.);
    }
}
