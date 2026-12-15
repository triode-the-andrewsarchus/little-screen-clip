//! Interactive note map and string setup. Each instrument layout keeps its
//! own edits and undo stack while the workbench is open.
mod board;
mod library;
mod model;
mod pickup;
mod preview;
mod scales;
mod strings;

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
    library: library::Library,
}

impl Fretboard {
    pub(in crate::tools::live_audio) fn stop_preview(&mut self) {
        self.preview.stop();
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

    fn instrument(&mut self, ui: &mut Ui, music: &mut music::Music) {
        let old = self.layout();
        ui.horizontal_wrapped(|ui| {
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
            if layout != old {
                self.board.selection.wire = 0;
                self.library.clear_selection();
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
        });
        self.edit_name(ui, music);
    }

    pub(in crate::tools::live_audio) fn show(&mut self, ui: &mut Ui, music: &mut music::Music) {
        let compact = ui.available_height() < 900.;
        if compact {
            ui.spacing_mut().interact_size.y = 25.;
            ui.spacing_mut().button_padding = vec2(7., 3.);
            ui.spacing_mut().item_spacing = vec2(6., 4.);
        }
        self.instrument(ui, music);
        let layout = self.layout();
        let instrument = &mut self.banks.get_mut(&layout).unwrap().instrument;
        let neck = &mut instrument.neck;
        ui.horizontal_wrapped(|ui| {
            self.units.geometry(ui, neck);
            ui.separator();
            ui.label("Frets");
            ui.add(egui::DragValue::new(&mut self.board.frets).range(5..=30));
            self.board.selection.fret = self.board.selection.fret.min(self.board.frets);
            ui.checkbox(&mut self.board.physical, "True spacing")
                .on_hover_text("Use actual fret distances instead of even columns");
            ui.checkbox(&mut self.board.lefty, "Left-handed");
        });
        ui.separator();
        self.board.key.controls(ui);
        let reference = music.reference_hz;
        let clicked = self.board.show(ui, neck, reference);
        let pos = self.board.selection;
        let wire = neck.wires[pos.wire];
        let hz = wire.hz(pos.fret, reference);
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
                self.preview.controls(ui, clicked)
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
        });
        let rig = &mut instrument.pickups;
        let length = 25.4 * neck.length(pos.wire) * 2f32.powf(-pos.fret as f32 / 12.);
        let solo = format!("String {id} only  ·  {pitch}");
        let levels = if both {
            ui.columns(2, |cols| {
                self.units
                    .table(&mut cols[0], neck, &mut self.board, reference);
                cols[1].strong("Pickups & harmonics");
                rig.show(&mut cols[1], length, pos.fret, hz, reference, &solo)
            })
        } else if self.pickups {
            rig.show(ui, length, pos.fret, hz, reference, &solo)
        } else {
            self.units.table(ui, neck, &mut self.board, reference);
            rig.partials(length, hz)
        };
        self.preview.update(trigger, (layout, pos, hz), &levels);
        if trigger {
            ui.ctx().request_repaint();
        }
    }
}
