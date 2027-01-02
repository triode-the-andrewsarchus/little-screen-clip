use super::{
    Ink, InputMode, Kind, Live, Studio,
    capture::{self, Channels},
};
use crate::arrangement::{
    ports::{InputPort, OutputPort, PortInfo, PortStatus, Ports},
    surface::timecode,
};
use clip_timeline::{Id, Project};
use egui::{Color32, ComboBox, Context, DragValue, RichText, Ui};

impl Studio {
    pub(in crate::arrangement) fn record_controls(&mut self, ui: &mut Ui, ink: Ink) {
        let running = self.live.recording();
        let armed = self.track.is_some() && self.track == self.live.armed;
        let title = if running { "Stop take" } else { "Rec" };
        let color = if armed || running { ink.red } else { ink.soft };
        if ui
            .add(
                egui::Button::new(RichText::new(format!("● {title}")).color(color)).fill(
                    if running {
                        ink.panel.lerp_to_gamma(ink.red, 0.12)
                    } else {
                        ink.raised
                    },
                ),
            )
            .on_hover_text(
                "Record the armed track  ·  R\nDrag on the ruler first to punch into a range.",
            )
            .clicked()
        {
            self.toggle_record();
        }
        if ui
            .selectable_label(self.live.shown, "I/O")
            .on_hover_text("Arm a track, connect MIDI or OSC and edit controller events")
            .clicked()
        {
            self.live.shown = !self.live.shown;
        }
    }
    pub(in crate::arrangement) fn io_window(&mut self, ctx: &Context, ink: Ink) {
        if !self.live.shown {
            return;
        }
        let mut shown = true;
        let r = ctx.content_rect();
        egui::Window::new("Recording & routing")
            .id(egui::Id::unique("timeline_io"))
            .open(&mut shown)
            .default_width(416.)
            .default_height(550.)
            .default_pos(egui::pos2((r.right() - 443.).max(r.left()), r.top() + 42.))
            .resizable(true)
            .collapsible(false)
            .vscroll(true)
            .show(ctx, |ui| {
                if self.live.unplaced() {
                    self.retry_take(ui, ink);
                }
                let session = self.doc.snapshot();
                let p = &session.project;
                let row = self
                    .live
                    .pass
                    .as_ref()
                    .map(|pass| pass.row)
                    .or(self.track)
                    .and_then(|id| p.track(id));
                if let Some(row) = row.filter(|t| t.kind != Kind::Bus) {
                    ui.add_enabled_ui(!self.live.recording(), |ui| {
                        self.live
                            .record_source(ui, row.id, &row.name, row.kind, ink);
                    });
                    self.live_status(ui, ink);
                } else {
                    ui.label("Select an audio or instrument track to record.");
                }
                ui.separator();
                if self.live.ports.is_none() {
                    match Ports::new() {
                        Ok(p) => self.live.ports = Some(p),
                        Err(err) => {
                            ui.colored_label(ink.warm, err);
                            return;
                        }
                    }
                }
                if let Err(e) = self.live.connect(ui, p, ink, self.player.is_some()) {
                    self.warning = Some(e);
                }
                if let Some(row) = row.filter(|t| t.kind == Kind::Instrument) {
                    ui.separator();
                    self.controller_events(ui, row, ink);
                }
            });
        self.live.shown = shown;
    }
    fn retry_take(&mut self, ui: &mut Ui, ink: Ink) {
        ui.colored_label(
            ink.warm,
            "Last take is in memory only. It isn’t in saved files yet.",
        );
        ui.horizontal(|ui| {
            if ui.button("Try placing again").clicked()
                && let Some(take) = self.live.held.take()
            {
                self.place_take(take);
            }
            ui.menu_button("Discard…", |ui| {
                if ui.button("Permanently discard take").clicked() {
                    self.live.held = None;
                    ui.close();
                }
            });
        });
        ui.separator();
    }
    fn live_status(&mut self, ui: &mut Ui, ink: Ink) {
        // Keep Record and Stop under the same pointer as the meters appear.
        ui.horizontal(|ui| {
            if self.live.recording() {
                if ui.button("Stop & keep take").clicked() {
                    self.stop();
                }
            } else if ui
                .add_enabled(self.live.armed == self.track, egui::Button::new("● Record"))
                .clicked()
            {
                self.toggle_record();
            }
            let origin = self.live.pass.as_ref().map_or(self.cursor, |p| p.span.0);
            ui.small(self.selection.map_or_else(
                || format!("From {}", timecode(origin)),
                |(a, b)| format!("Punch   {}  –  {}", timecode(a), timecode(b)),
            ));
        });
        if let Some(pass) = &self.live.pass {
            ui.horizontal(|ui| {
                ui.colored_label(ink.red, "●");
                ui.label(&pass.status);
            });
            if !pass.peaks.is_empty() {
                let peak = pass.peaks.iter().copied().fold(0., f32::max);
                let fill = if peak >= 0.99 { ink.red } else { ink.focus };
                ui.add(
                    egui::ProgressBar::new(peak)
                        .fill(fill)
                        .text(format!("{:.1} dBFS", 20. * peak.max(0.0001).log10())),
                );
            }
        }
    }
}

impl Live {
    fn record_source(&mut self, ui: &mut Ui, row: Id, name: &str, kind: Kind, ink: Ink) {
        ui.horizontal(|ui| {
            let armed = self.armed == Some(row);
            let label = if armed {
                RichText::new("● Armed").color(ink.red)
            } else {
                RichText::new("Arm")
            };
            let mut button = egui::Button::new(label);
            if armed {
                button = button.fill(ink.panel.lerp_to_gamma(ink.red, 0.12));
            }
            if ui.add(button).clicked() {
                self.armed = (!armed).then_some(row);
            }
            ui.add(egui::Label::new(RichText::new(name).strong()).truncate());
        });
        if kind == Kind::Audio {
            self.audio_source(ui);
        } else {
            ui.horizontal_wrapped(|ui| {
                for (mode, title) in [
                    (InputMode::Midi, "MIDI"),
                    (InputMode::Lower, "MPE lower"),
                    (InputMode::Upper, "MPE upper"),
                ] {
                    ui.selectable_value(&mut self.mode, mode, title);
                }
                if self.mode != InputMode::Midi {
                    ui.add(DragValue::new(&mut self.bend).range(1..=96).suffix(" st"))
                        .on_hover_text("Member channel pitch bend range");
                }
            });
            ui.checkbox(&mut self.hear, "Monitor armed instrument").on_hover_text(
                "Play incoming MIDI or OSC through the instrument, inserts and buses, even with the transport stopped."
            );
        }
    }
    fn audio_source(&mut self, ui: &mut Ui) {
        let selected = self
            .devices
            .iter()
            .find(|device| self.input.device.as_ref() == Some(&device.id));
        let max = selected.map_or(32, |s| s.channels);
        ui.horizontal(|ui| {
            ComboBox::from_id_salt("audio_device")
                .width(235.)
                .selected_text(selected.map_or("System default", |d| d.name.as_str()))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.input.device, None, "System default");
                    for d in &self.devices {
                        let star = if d.is_default { "   ·   default" } else { "" };
                        ui.selectable_value(
                            &mut self.input.device,
                            Some(d.id.clone()),
                            format!("{}   ·   {} ch{}", d.name, d.channels, star),
                        );
                    }
                })
                .response
                .accessible_name("Audio input");
            if ui
                .add_enabled(self.scan.is_none(), egui::Button::new("Find inputs"))
                .clicked()
            {
                self.scan = Some(capture::discover());
            }
        });
        ui.horizontal_wrapped(|ui| {
            channels(ui, &mut self.input.channels, max);
        });
    }
    fn connect(&mut self, ui: &mut Ui, p: &Project, ink: Ink, playing: bool) -> Result<(), String> {
        let ports = self.ports.as_ref().unwrap();
        let status = ports.status();
        ui.horizontal(|ui| {
            ui.strong("MIDI & local OSC");
            if ui.button("Find MIDI ports").clicked() {
                ports.refresh()?;
            }
            if ui
                .button("Panic")
                .on_hover_text("Silence external notes and switch off instrument monitoring")
                .clicked()
            {
                ports.silence();
                self.hear = false;
                self.monitor = None;
            }
            Ok::<(), String>(())
        })
        .inner?;
        if let Some(error) = &status.error {
            ui.colored_label(ink.warm, error);
        }
        ui.add_enabled_ui(!self.recording(), |ui| {
            connect_input(ui, ports, &status, &mut self.receive)
        })
        .inner?;
        if let Some(event) = &self.recent {
            let bytes = &event.bytes[..event.bytes.len().min(10)];
            ui.monospace(format!("Received   {bytes:02X?}"));
        }
        ui.add_enabled_ui(!playing, |ui| {
            connect_output(ui, ports, &status, &mut self.send)?;
            output_track(ui, &mut self.route, p);
            Ok::<(), String>(())
        })
        .inner?;
        if status.output.is_some() {
            let mut allow = ports.sysex_allowed();
            if ui
                .checkbox(&mut allow, "Allow SysEx on this connection")
                .on_hover_text(
                    "SysEx can change hardware settings. Only enable it for a trusted project.",
                )
                .changed()
            {
                ports.set_sysex_allowed(allow);
            }
        }
        if playing {
            ui.small("Stop playback to change the output route.");
        }
        ui.small("OSC on 127.0.0.1   ·   /midi ,m   ·   /sysex ,b");
        Ok(())
    }
}

fn channels(ui: &mut Ui, mapping: &mut Channels, max: usize) {
    let (mut first, mut count) = match *mapping {
        Channels::Mono(a) => (a + 1, 1),
        Channels::Stereo(a, _) => (a + 1, 2),
        Channels::Range { first, count } => (first + 1, count),
    };
    ui.label("Input");
    ui.add(DragValue::new(&mut first).range(1..=max.max(1)));
    let limit = max
        .saturating_sub(first - 1)
        .clamp(1, clip_timeline::MAX_CHANNELS);
    ui.selectable_value(&mut count, 1, "Mono");
    ui.add_enabled_ui(limit >= 2, |ui| {
        ui.selectable_value(&mut count, 2, "Stereo");
    });
    ui.add(DragValue::new(&mut count).range(1..=limit).suffix(" ch"));
    *mapping = match count {
        1 => Channels::Mono(first - 1),
        2 => Channels::Stereo(first - 1, first),
        _ => Channels::Range {
            first: first - 1,
            count,
        },
    }
}

fn output_track(ui: &mut Ui, route: &mut Option<Id>, p: &Project) {
    ComboBox::from_label("Send track")
        .selected_text(route.and_then(|id| p.track(id)).map_or("Off", |t| &t.name))
        .show_ui(ui, |ui| {
            ui.selectable_value(route, None, "Off");
            for t in p.tracks.iter().filter(|t| t.kind == Kind::Instrument) {
                ui.selectable_value(route, Some(t.id), &t.name);
            }
        });
}

fn midi_dropdown(
    ui: &mut Ui,
    label: &str,
    devices: &[PortInfo],
    current: Option<&str>,
) -> Option<String> {
    let name = devices
        .iter()
        .find(|d| Some(d.id.as_str()) == current)
        .map_or("MIDI", |d| &d.name);
    let mut new = None;
    ComboBox::from_id_salt(label)
        .selected_text(name)
        .width(132.)
        .show_ui(ui, |ui| {
            if devices.is_empty() {
                ui.small("Click Find MIDI ports first");
            }
            for d in devices {
                if ui
                    .selectable_label(Some(d.id.as_str()) == current, &d.name)
                    .clicked()
                {
                    new = Some(d.id.clone());
                }
            }
        })
        .response
        .accessible_name(label);
    new
}

fn connect_input(
    ui: &mut Ui,
    ports: &Ports,
    status: &PortStatus,
    port: &mut u16,
) -> Result<(), String> {
    ui.horizontal_wrapped(|ui| {
        ui.label("In   ");
        if ui.selectable_label(status.input.is_none(), "Off").clicked() {
            ports.set_input(None)?;
        }
        let midi = match &status.input {
            Some(InputPort::Midi(id)) => Some(id.as_str()),
            _ => None,
        };
        if let Some(id) = midi_dropdown(ui, "MIDI input", &status.inputs, midi) {
            ports.set_input(Some(InputPort::Midi(id)))?;
        }
        if osc_button(ui, port, status.input == Some(InputPort::Osc(*port))) {
            ports.set_input(Some(InputPort::Osc(*port)))?;
        }
        Ok(())
    })
    .inner
}

fn connect_output(
    ui: &mut Ui,
    ports: &Ports,
    status: &PortStatus,
    port: &mut u16,
) -> Result<(), String> {
    ui.horizontal_wrapped(|ui| {
        ui.label("Out");
        if ui
            .selectable_label(status.output.is_none(), "Off")
            .clicked()
        {
            ports.set_output(None)?;
        }
        let midi = match &status.output {
            Some(OutputPort::Midi(id)) => Some(id.as_str()),
            _ => None,
        };
        if let Some(id) = midi_dropdown(ui, "MIDI output", &status.outputs, midi) {
            ports.set_output(Some(OutputPort::Midi(id)))?;
        }
        if osc_button(ui, port, status.output == Some(OutputPort::Osc(*port))) {
            ports.set_output(Some(OutputPort::Osc(*port)))?;
        }
        Ok(())
    })
    .inner
}

fn osc_button(ui: &mut Ui, port: &mut u16, connected: bool) -> bool {
    ui.add(DragValue::new(port).range(1..=u16::MAX));
    ui.selectable_label(connected, "OSC")
        .on_hover_text("Connect loopback port")
        .clicked()
}

impl Live {
    pub(in crate::arrangement) fn arm_color(&self, id: Id, ink: Ink) -> Option<Color32> {
        (self.armed == Some(id)).then_some(ink.red)
    }
    pub(in crate::arrangement) fn draw(
        &self,
        ui: &Ui,
        id: Id,
        lane: crate::arrangement::surface::Axis,
        cursor: f64,
        ink: Ink,
    ) {
        let Some(pass) = self.pass.as_ref().filter(|p| p.row == id) else {
            return;
        };
        let x = lane.x(pass.span.0);
        let end = lane.x(cursor).clamp(x, lane.x(pass.span.1));
        let p = ui.painter();
        let mut area = lane.rect;
        area.min.x = x;
        area.max.x = end;
        p.rect_filled(area, 0, ink.red.gamma_multiply(0.2));
        p.hline(x..=end, lane.rect.bottom() - 1., (2., ink.red));
        p.text(
            lane.rect.intersect(ui.clip_rect()).left_top() + egui::vec2(7., 5.),
            egui::Align2::LEFT_TOP,
            format!("●  {}", pass.status),
            egui::FontId::monospace(12.),
            ink.red,
        );
    }
}
