//! Explicit control changes, with no implied MIDI-thru or hardware probing.
use super::{Ink, Instant, Studio};
use clip_timeline::{Event, Track};
use egui::{DragValue, Ui};

#[derive(Default, PartialEq, Eq, Clone, Copy)]
enum Command {
    #[default]
    Program,
    Control,
    Bend,
    Sysex,
}
pub(super) struct Editor {
    command: Command,
    channel: u8,
    number: u8,
    value: u8,
    bend: i16,
    hex: String,
}

impl Default for Editor {
    fn default() -> Self {
        Self {
            command: Command::Program,
            channel: 1,
            number: 1,
            value: 0,
            bend: 0,
            hex: String::new(),
        }
    }
}

impl Editor {
    fn message(&self) -> Result<Vec<u8>, String> {
        let ch = self.channel - 1;
        Ok(match self.command {
            Command::Program => vec![0xc0 | ch, self.value],
            Command::Control => vec![0xb0 | ch, self.number, self.value],
            Command::Bend => {
                let offset = (self.bend + 8192) as u16;
                vec![0xe0 | ch, (offset & 127) as u8, (offset >> 7) as u8]
            }
            Command::Sysex => {
                let message = self
                    .hex
                    .split_whitespace()
                    .map(|s| u8::from_str_radix(s, 16))
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|_| "Enter space-separated hex bytes.")?;
                if !matches!(message.as_slice(),[0xf0,body @ ..,0xf7] if !body.is_empty() && body.len()<=4094 && body.iter().all(|&b|b<128))
                {
                    return Err("SysEx needs F0, up to 4094 seven-bit bytes and F7.".into());
                }
                message
            }
        })
    }
    fn controls(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for (cmd, title) in [
                (Command::Program, "Program"),
                (Command::Control, "CC"),
                (Command::Bend, "Bend"),
                (Command::Sysex, "SysEx"),
            ] {
                ui.selectable_value(&mut self.command, cmd, title);
            }
        });
        if self.command == Command::Sysex {
            ui.add(
                egui::TextEdit::singleline(&mut self.hex)
                    .char_limit(12288)
                    .hint_text("F0 … F7")
                    .desired_width(f32::INFINITY),
            )
            .accessible_name("SysEx bytes");
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.add(
                DragValue::new(&mut self.channel)
                    .range(1..=16)
                    .prefix("Ch "),
            );
            if self.command == Command::Control {
                ui.add(
                    DragValue::new(&mut self.number)
                        .range(0..=127)
                        .prefix("CC "),
                );
            }
            if self.command == Command::Bend {
                ui.add(
                    DragValue::new(&mut self.bend)
                        .range(-8192..=8191)
                        .prefix("Pitch "),
                );
            } else {
                ui.add(
                    DragValue::new(&mut self.value)
                        .range(0..=127)
                        .prefix("Value "),
                );
            }
        });
    }
}

pub(in crate::arrangement) fn label(data: &[u8]) -> String {
    match data {
        [0xf0, ..] => format!("SysEx   {} bytes", data.len()),
        [ch @ 0xc0..=0xcf, n] => format!("Ch {}   PC {n}", (ch & 15) + 1),
        [ch @ 0xb0..=0xbf, n, v] => format!("Ch {}   CC {n}  →  {v}", (ch & 15) + 1),
        [ch @ 0xe0..=0xef, a, b] => format!(
            "Ch {}   Bend {:+}",
            (ch & 15) + 1,
            *b as i32 * 128 + *a as i32 - 8192
        ),
        _ => format!("{data:02X?}"),
    }
}

impl Studio {
    pub(super) fn controller_events(&mut self, ui: &mut Ui, row: &Track, ink: Ink) {
        let clock = &self.doc.project().clock;
        let beat = clock.beat(self.cursor);
        ui.strong(format!("At beat {:.3}   ·   {}", beat + 1., row.name));
        self.live.event.controls(ui);
        ui.horizontal(|ui| {
            if ui.button("Insert at playhead").clicked() {
                match self.live.event.message() {
                    Ok(data) => {
                        let events = &mut self.doc.track(row.id).unwrap().sequence.events;
                        let at = events.partition_point(|e| e.beat <= beat);
                        events.insert(at, Event { beat, data });
                    }
                    Err(err) => self.warning = Some(err),
                }
            }
            if let Some(port) = &self.live.ports
                && ui
                    .add_enabled(
                        port.status().output.is_some(),
                        egui::Button::new("Send now"),
                    )
                    .clicked()
                && let Err(err) = self
                    .live
                    .event
                    .message()
                    .and_then(|msg| port.schedule(vec![(Instant::now(), msg)]))
            {
                self.warning = Some(err);
            }
        });
        let events = &row.sequence.events;
        if events.is_empty() {
            return;
        }
        ui.small("Click a beat to jump there");
        egui::ScrollArea::vertical()
            .id_salt("commands")
            .max_height(122.)
            .show_rows(ui, 24., events.len(), |ui, range| {
                for i in range {
                    let e = &events[i];
                    ui.horizontal(|ui| {
                        if ui.link(format!("{:8.3}", e.beat + 1.)).clicked() {
                            self.seek(self.doc.project().clock.seconds(e.beat));
                        }
                        ui.colored_label(ink.soft, label(&e.data));
                        if ui.small_button("Remove").clicked() {
                            self.doc.track(row.id).unwrap().sequence.events.remove(i);
                        }
                    });
                }
            });
    }
}
