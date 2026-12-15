//! Interactive note map and string setup. Each instrument layout keeps its
//! own edits and undo stack while the workbench is open.
mod audition;
mod board;
mod library;
mod midi;
mod model;
mod pickup;
mod preview;
mod scales;
mod strings;
mod vibration;
use vibration::{Mode, StringModel};

use super::*;
use board::{Board, Position};
use egui::util::undoer::Undoer;
use model::{Layout, Neck, Wire};
use scales::Key;

#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq)]
struct Instrument {
    neck: Neck,
    pickups: pickup::Rig,
}

struct Bank {
    instrument: Instrument,
    undo: Undoer<Instrument>,
}

impl Bank {
    fn new(layout: Layout) -> Self {
        Self {
            instrument: Instrument {
                neck: Neck::new(layout),
                pickups: Default::default(),
            },
            undo: Default::default(),
        }
    }
}

#[derive(Default)]
pub(in crate::tools::live_audio) struct Fretboard {
    banks: BTreeMap<Layout, Bank>,
    bass: bool,
    variant: [usize; 2],
    board: Board,
    units: strings::Units,
    pickups: bool,
    preview: preview::Preview,
    audition: [audition::Audition; 2],
    midi: midi::Midi,
    library: library::Library,
}

impl Fretboard {
    pub(in crate::tools::live_audio) fn stop_preview(&mut self) {
        self.preview.stop();
        self.audition[self.bass as usize].stop();
        self.midi = Default::default();
    }

    fn choices(bass: bool) -> &'static [usize] {
        if bass {
            &[4, 5, 6, 8, 12][..]
        } else {
            &[6, 7, 8, 12][..]
        }
    }
    fn layout(&self) -> Layout {
        Layout {
            bass: self.bass,
            count: Self::choices(self.bass)[self.variant[self.bass as usize]],
        }
    }

    fn instrument(&mut self, ui: &mut Ui, music: &mut music::Music) -> bool {
        let old = self.layout();
        let audition_in_header = ui
            .horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.bass, false, "Guitar");
                ui.selectable_value(&mut self.bass, true, "Bass");
                ui.separator();
                ui.weak("Strings");
                let choices = if self.bass {
                    &["4", "5", "6", "8 (4×2)", "12 (4×3)"][..]
                } else {
                    &["6", "7", "8", "12 (6×2)"][..]
                };
                for (i, name) in choices.iter().enumerate() {
                    ui.selectable_value(&mut self.variant[self.bass as usize], i, *name);
                }
                let layout = self.layout();
                if layout.bass != old.bass {
                    self.preview.stop();
                    self.audition[old.bass as usize].stop();
                }
                if layout != old {
                    self.library.switch_layout(old, layout, &mut self.board);
                    self.board.select(
                        Position {
                            wire: 0,
                            fret: self.board.selection.fret.min(self.board.frets),
                        },
                        false,
                        layout,
                    );
                }
                let bank = self
                    .banks
                    .entry(layout)
                    .or_insert_with(|| Bank::new(layout));
                ui.separator();
                strings::tuning(ui, &mut bank.instrument.neck);
                music.reference(ui);
                ui.separator();
                crate::tools::history(ui, &mut bank.undo, &mut bank.instrument);
                if ui
                    .button("Reset")
                    .on_hover_text("Restore this instrument’s strings, scale and pickups")
                    .clicked()
                {
                    bank.instrument = Bank::new(layout).instrument;
                }
                if ui.available_size_before_wrap().x < 260. {
                    ui.end_row();
                } else {
                    ui.separator();
                }
                self.saved_controls(ui, music);
                let room = ui.available_size_before_wrap().x >= audition::Audition::WIDTH;
                if room {
                    self.audition[self.bass as usize].controls(ui);
                }
                room
            })
            .inner;
        self.edit_name(ui, music);
        audition_in_header
    }

    pub(in crate::tools::live_audio) fn show(&mut self, ui: &mut Ui, music: &mut music::Music) {
        let space = ui.is_enabled()
            && !ui.ctx().text_edit_focused()
            && dynamics::can_pluck(ui.ctx())
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Space));
        let compact = ui.available_height() < 900.;
        if compact {
            ui.spacing_mut().interact_size.y = 25.;
            ui.spacing_mut().button_padding = vec2(7., 3.);
            ui.spacing_mut().item_spacing = vec2(6., 4.);
        }
        let audition_in_header = self.instrument(ui, music);
        let layout = self.layout();
        let audition = &mut self.audition[self.bass as usize];
        let instrument = &mut self.banks.get_mut(&layout).unwrap().instrument;
        let neck = &mut instrument.neck;
        ui.horizontal_wrapped(|ui| {
            self.units.geometry(ui, neck);
            ui.separator();
            self.board.controls(ui, layout);
            self.midi.control(ui);
            if !audition_in_header {
                audition.controls(ui);
            }
        });
        audition.update(ui);
        ui.separator();
        self.board.key.controls(ui);
        let reference = music.reference_hz;
        self.midi
            .poll(ui, &mut self.board, instrument, reference, audition);
        let neck = &mut instrument.neck;
        let clicked = self.board.show(ui, neck, reference);
        let pos = self.board.selection;
        let wire = neck.wires[pos.wire];
        let string = StringModel::new(neck, pos, reference);
        let hz = string.hz;
        let pitch = self.board.key.spelling(wire.note + pos.fret);
        let id = layout.id(pos.wire);
        let trigger = ui
            .horizontal_wrapped(|ui| {
                self.board.key.intervals(ui);
                if ui.available_size_before_wrap().x < 510. {
                    ui.end_row();
                } else {
                    ui.separator();
                }

                ui.colored_label(trace_color(ui, BLUE), format!("{pitch}   {hz:.2} Hz"));
                ui.label(format!("String {id}   ·   fret {}", pos.fret));
                ui.separator();
                self.preview
                    .controls(ui, clicked, self.board.notes(layout).count())
            })
            .inner;
        ui.separator();
        let both = ui.available_width() >= 1800.;
        ui.horizontal_wrapped(|ui| {
            if both {
                ui.strong("Strings & tension");
            } else {
                ui.selectable_value(&mut self.pickups, false, "Strings & tension");
                ui.selectable_value(&mut self.pickups, true, "Pickups & harmonics");
            }
            ui.separator();
            self.units.summary(ui, neck, reference);
            if both || self.pickups {
                ui.separator();
                let tension = self.units.force(string.tension / 4.44822);
                ui.label(format!(
                    "String {id}   ·   {:.4}″ {:?}   ·   {tension}",
                    wire.gauge / 1000.,
                    wire.wrap
                ));
            }
        });
        let rig = &mut instrument.pickups;

        let solo = format!("String {id} only  ·  {pitch}");
        if both {
            ui.columns(2, |cols| {
                self.units
                    .table(&mut cols[0], neck, &mut self.board, reference);
                cols[1].strong("Pickups & harmonics");
                rig.show(&mut cols[1], string, pos.fret, reference, &solo)
            })
        } else if self.pickups {
            rig.show(ui, string, pos.fret, reference, &solo)
        } else {
            self.units.table(ui, neck, &mut self.board, reference);
        };
        self.preview.update(
            trigger || space,
            &self.board,
            instrument,
            reference,
            audition,
        );
        self.remember(ui.ctx(), music);
        if trigger || space {
            ui.ctx().request_repaint();
        }
    }
}
