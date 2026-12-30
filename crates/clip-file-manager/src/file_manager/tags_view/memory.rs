use super::{Source, hex, ndef_editor::Editor};
use crate::ui_appearance::WorkbenchColors;
use egui::{Key, Modifiers, ScrollArea, Ui};
use little_clip_core::engineering::tags::{Format, Memory, MemoryRow, RowRole, ndef};
use std::sync::Arc;

pub(super) struct View {
    memory: Memory,
    coverage: [usize; 2],
    selected: Option<usize>,
    scroll_to: Option<usize>,
    byte: Option<usize>,
    field: Option<usize>,
    reveal_field: bool,
    ndef: Option<ndef::Records>,
    show_records: bool,
    editor: Option<Editor>,
    type2: bool,
}

impl View {
    pub fn new(memory: Memory) -> Self {
        let selected = memory
            .rows
            .iter()
            .position(|row| row.known_bytes() > 0)
            .or_else(|| (!memory.rows.is_empty()).then_some(0));
        let coverage = memory.coverage();
        let ndef = ndef::inspect(&memory);
        let show_records = ndef
            .as_ref()
            .is_some_and(|records| !records.entries.is_empty());
        let editor = ndef.as_ref().map(Editor::new);
        let type2 = memory.format == Format::FlipperNfc
            && memory
                .rows
                .iter()
                .any(|row| row.address == 3 && row.name == "Page 3");
        Self {
            memory,
            coverage,
            selected,
            scroll_to: selected,
            byte: None,
            field: None,
            reveal_field: false,
            ndef,
            show_records,
            editor,
            type2,
        }
    }

    pub fn focus(&mut self, ordinal: u64) {
        if self.memory.rows.is_empty() {
            return;
        }
        let ordinal = ordinal.min(self.memory.rows.len() as u64 - 1) as usize;
        self.selected = Some(ordinal);
        self.show_records = false;
        self.scroll_to = Some(ordinal.saturating_sub(4));
        self.byte = None;
    }

    pub fn dirty(&self) -> bool {
        self.editor.as_ref().is_some_and(Editor::dirty)
    }

    pub fn writes_pending(&self) -> bool {
        self.editor.as_ref().is_some_and(Editor::busy)
    }

    pub fn poll(&mut self) {
        if let Some(editor) = self.editor.as_mut() {
            editor.poll();
        }
    }

    pub fn header_actions(&mut self, ui: &mut Ui) {
        if let Some(editor) = self.editor.as_mut() {
            if ui
                .add(clip_ui::buttons::selection_button(
                    None,
                    "Edit NDEF message",
                    editor.open,
                    clip_ui::ui_appearance::palette_for_ui(ui),
                ))
                .clicked()
            {
                self.show_records = true;
                editor.open = true;
            }
            for (label, records) in [("Memory", false), ("NDEF records", true)] {
                if ui
                    .add(clip_ui::buttons::selection_button(
                        None,
                        label,
                        self.show_records == records && !editor.open,
                        clip_ui::ui_appearance::palette_for_ui(ui),
                    ))
                    .clicked()
                {
                    self.show_records = records;
                    editor.open = false;
                }
            }
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, colors: WorkbenchColors, source: &Arc<Source>) {
        self.title(ui, colors);
        ui.separator();
        if let Some(editor) = self.editor.as_mut().filter(|editor| editor.open) {
            if self.ndef.as_ref().is_some_and(|records| records.partial) {
                ui.weak("Only records read from the partial capture are included.");
            }
            editor.ui(ui, source, self.type2);
            return;
        }
        if self.show_records {
            self.records(ui);
            return;
        }
        self.navigate(ui);
        if self.memory.rows.len() <= 1 {
            self.details(ui, colors);
            return;
        }
        let width = ui.available_width();
        let height = ui.available_height().max(132.0);
        if width > 650.0 {
            egui::Panel::left("tags_view/memory_list")
                .default_size(width * 0.36)
                .size_range(200.0..=width - 240.0)
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    self.list(ui, height, colors);
                });
            self.details(ui, colors);
        } else {
            self.list(ui, (height * 0.42).max(86.0), colors);
            ui.separator();
            self.details(ui, colors);
        }
    }

    fn records(&mut self, ui: &mut Ui) {
        let Some(records) = &self.ndef else { return };
        let mut jump = None;
        ScrollArea::vertical()
            .id_salt("tag NDEF records")
            .show(ui, |ui| {
                if records.partial {
                    ui.weak("Some NDEF data is unread or incomplete");
                } else if records.entries.is_empty() {
                    ui.weak("No NDEF records");
                }
                for record in &records.entries {
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(&record.title);
                        if let Some(row) = self
                            .memory
                            .rows
                            .iter()
                            .find(|row| row.address == record.address)
                            && ui
                                .add(
                                    clip_ui::buttons::ButtonRole::Secondary
                                        .for_ui(ui, format!("Source · {}", row.name))
                                        .small(),
                                )
                                .clicked()
                        {
                            jump = Some(record.address);
                        }
                        if ui
                            .add(
                                clip_ui::buttons::ButtonRole::Secondary
                                    .for_ui(ui, "Copy value")
                                    .small(),
                            )
                            .clicked()
                        {
                            ui.ctx().copy_text(record.value.clone());
                        }
                    });
                    if record.title == "Contact · vCard" {
                        let mut any = false;
                        for line in record.value.lines() {
                            if let Some((key, value)) = line.split_once(':') {
                                let field = key.split(';').next().unwrap_or(key);
                                let label = match field.to_ascii_uppercase().as_str() {
                                    "FN" => "Name",
                                    "TEL" => "Phone",
                                    "EMAIL" => "Email",
                                    "ORG" => "Organization",
                                    "ADR" => "Address",
                                    "URL" => "Website",
                                    _ => continue,
                                };
                                ui.horizontal_wrapped(|ui| {
                                    ui.weak(label);
                                    if field.eq_ignore_ascii_case("ADR") {
                                        ui.label(
                                            value
                                                .split(';')
                                                .filter(|part| !part.is_empty())
                                                .collect::<Vec<_>>()
                                                .join(", "),
                                        );
                                    } else {
                                        ui.label(value);
                                    }
                                });
                                any = true;
                            }
                        }
                        if !any {
                            ui.add(egui::Label::new(&record.value).wrap());
                        }
                    } else {
                        ui.add(egui::Label::new(&record.value).wrap());
                    }
                    ui.separator();
                }
            });
        if let Some(index) =
            jump.and_then(|page| self.memory.rows.iter().position(|row| row.address == page))
        {
            self.show_records = false;
            self.focus(index as u64);
        }
    }

    fn navigate(&mut self, ui: &Ui) {
        let delta = ui.input_mut(|input| {
            let down = input.consume_key(Modifiers::NONE, Key::ArrowDown);
            let up = input.consume_key(Modifiers::NONE, Key::ArrowUp);
            isize::from(down) - isize::from(up)
        });
        if delta == 0 {
            return;
        }
        if self.memory.rows.len() > 1 && self.field.is_none() {
            let index = self
                .selected
                .unwrap_or_default()
                .saturating_add_signed(delta);
            self.focus(index as u64);
        } else if !self.memory.fields.is_empty() {
            let last = self.memory.fields.len() - 1;
            let index = self
                .field
                .map_or(0, |index| index.saturating_add_signed(delta));
            self.field = Some(index.min(last));
            self.reveal_field = true;
        }
    }

    fn title(&self, ui: &mut Ui, colors: WorkbenchColors) {
        ui.horizontal_wrapped(|ui| {
            ui.strong(&self.memory.protocol);
            if let Some(version) = self.memory.version {
                ui.weak(format!("Version {version}"));
            }
            let [known, total] = self.coverage;
            if total > 0 {
                ui.weak(format!("{known} / {total} bytes read"));
            }
            if !self.memory.identifier.is_empty() && self.memory.format != Format::FlipperRfid {
                ui.monospace(hex(self.memory.identifier.iter().copied()));
            }
            if let Some(rom) = self.memory.rom_check {
                let (label, color) = if rom.valid() {
                    ("ROM CRC matches", colors.success)
                } else {
                    ("ROM CRC mismatch", colors.warning)
                };
                ui.colored_label(color, label).on_hover_text(format!(
                    "Recorded {:02X} · Calculated {:02X}",
                    rom.stored, rom.calculated,
                ));
            }
        });
    }

    fn list(&mut self, ui: &mut Ui, height: f32, colors: WorkbenchColors) {
        if self.memory.rows.is_empty() {
            ui.weak("Identifier-only capture");
            return;
        }
        let row_height = ui.text_style_height(&egui::TextStyle::Body) + 5.0;
        let mut area = ScrollArea::vertical()
            .id_salt("tag memory addresses")
            .auto_shrink([false, false])
            .max_height(height);
        if let Some(scroll) = self.scroll_to.take() {
            area = area
                .vertical_scroll_offset(scroll as f32 * (row_height + ui.spacing().item_spacing.y));
        }
        area.show_rows(ui, row_height, self.memory.rows.len(), |ui, range| {
            for index in range {
                let row = &self.memory.rows[index];
                let read = row.known_bytes();
                let text = if read < row.bytes.len() {
                    format!("{} · {read} / {} read", row.name, row.bytes.len())
                } else if row.role == RowRole::SectorTrailer {
                    format!("{} · Trailer", row.name)
                } else {
                    row.name.clone()
                };
                let known = if read == 0 {
                    colors.text_muted
                } else {
                    role_color(row.role, colors)
                };
                let selected = self.selected == Some(index);
                let label = egui::RichText::new(text);
                let label = if selected { label } else { label.color(known) };
                if ui
                    .add_sized(
                        [ui.available_width(), row_height],
                        egui::Button::selectable(selected, label),
                    )
                    .on_hover_text(
                        row.sector
                            .map_or_else(|| row.name.clone(), |sector| format!("Sector {sector}")),
                    )
                    .clicked()
                {
                    self.selected = Some(index);
                    self.byte = None;
                    self.field = None;
                }
            }
        });
    }

    fn details(&mut self, ui: &mut Ui, colors: WorkbenchColors) {
        if let Some(row) = self
            .selected
            .and_then(|selected| self.memory.rows.get(selected))
        {
            if self.memory.format == Format::FlipperRfid {
                let identifier = hex(row.bytes.iter().copied());
                ui.horizontal_wrapped(|ui| {
                    ui.strong("Identifier");
                    ui.monospace(&identifier);
                    if ui
                        .add(clip_ui::buttons::ButtonRole::Secondary.for_ui(ui, "Copy identifier"))
                        .clicked()
                    {
                        ui.ctx().copy_text(identifier);
                    }
                });
            } else {
                row_detail(ui, row, &mut self.byte, colors);
            }
        }
        if !self.memory.fields.is_empty() {
            ui.separator();
            ui.strong("Recorded fields");
            ScrollArea::vertical()
                .id_salt("tag recorded fields")
                .max_height(ui.available_height().max(40.0))
                .show(ui, |ui| {
                    for (index, (name, value)) in self.memory.fields.iter().enumerate() {
                        let field = ui.selectable_label(
                            self.field == Some(index),
                            egui::RichText::new(format!("{name}   {value}")).monospace(),
                        );
                        if field.clicked() {
                            self.field = Some(index);
                        }
                        if self.field == Some(index) && self.reveal_field {
                            field.scroll_to_me(None);
                            self.reveal_field = false;
                        }
                    }
                });
        }
    }
}

fn role_color(role: RowRole, colors: WorkbenchColors) -> egui::Color32 {
    match role {
        RowRole::Manufacturer | RowRole::Rom => colors.link,
        RowRole::SectorTrailer => colors.warning,
        RowRole::Data => colors.text_primary,
    }
}

fn row_detail(ui: &mut Ui, row: &MemoryRow, selected: &mut Option<usize>, colors: WorkbenchColors) {
    ui.horizontal_wrapped(|ui| {
        ui.strong(&row.name);
        if let Some(sector) = row.sector {
            ui.weak(format!("Sector {sector}"));
        }
        let kind = match row.role {
            RowRole::Manufacturer => Some("Manufacturer data"),
            RowRole::SectorTrailer => Some("Sector trailer"),
            RowRole::Rom | RowRole::Data => None,
        };
        if let Some(kind) = kind {
            ui.colored_label(role_color(row.role, colors), kind);
        }
    });
    for (offset, chunk) in row.bytes.chunks(16).enumerate() {
        ui.horizontal_wrapped(|ui| {
            for (index, &byte) in chunk.iter().enumerate() {
                let index = index + offset * 16;
                let label = byte.map_or_else(|| "··".to_owned(), |value| format!("{value:02X}"));
                if ui
                    .selectable_label(
                        *selected == Some(index),
                        egui::RichText::new(label).monospace(),
                    )
                    .on_hover_text(format!("Byte {index}"))
                    .clicked()
                {
                    *selected = Some(index);
                }
            }
        });
    }
    let ascii: String = row
        .bytes
        .iter()
        .map(|byte| {
            byte.filter(|value| value.is_ascii_graphic() || *value == b' ')
                .map_or('·', char::from)
        })
        .collect();
    ui.monospace(ascii);
    if let Some(index) = *selected {
        let value = row.bytes.get(index).copied().flatten().map_or_else(
            || "Unread".into(),
            |value| format!("0x{value:02X} · {value} · {value:08b}"),
        );
        ui.weak(format!("Byte {index}   {value}"));
    }
}

#[test]
fn sparse_memory_opens_on_the_first_known_block() {
    use little_clip_core::engineering::tags::{Document, preview};
    let input = b"Filetype: Flipper NFC device\nVersion: 4\nDevice type: Mifare Classic\nUID: 00 12 34 56\nMifare Classic type: 4K\nATQA: 00 04\nBlock 143: 00 01 02 03 04 05 ?? XX 08 09 0A 0B 0C 0D 0E 0F\n";
    let Document::Memory(memory) = preview(
        std::path::Path::new("label.nfc"),
        std::io::Cursor::new(input),
        &std::sync::atomic::AtomicBool::new(false),
    )
    .unwrap() else {
        panic!()
    };
    let view = View::new(memory);
    assert_eq!(view.selected, Some(143));
    assert_eq!(view.scroll_to, Some(143));
}
