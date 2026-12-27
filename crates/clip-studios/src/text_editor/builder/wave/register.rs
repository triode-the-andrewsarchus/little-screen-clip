//! Bit-addressed register editing. A dragged boundary transfers bits
//! between its two fields without changing register size or later offsets.
use super::*;
use little_clip_core::diagram::wavejson::register::{Edit as Action, Field, MAX_LANES, Register};

mod map;
use map::Drag;

pub(super) struct Editor {
    data: Register,
    index: usize,
    name: String,
    attr: String,
    kind: u8,
    width: usize,
    next: String,
    more: usize,
    split: bool,
    drag: Option<Drag>,
    error: Option<String>,
    focus_name: bool,
}

impl Editor {
    pub(super) fn new(data: Register) -> Self {
        let mut editor = Self {
            data,
            index: 0,
            name: String::new(),
            attr: String::new(),
            kind: 0,
            width: 1,
            next: String::new(),
            more: 1,
            split: false,
            drag: None,
            error: None,
            focus_name: false,
        };
        editor.select(0);
        editor
    }

    fn select(&mut self, index: usize) {
        self.index = index.min(self.data.fields.len() - 1);
        let field = &self.data.fields[self.index];
        self.name.clone_from(&field.name);
        self.attr.clone_from(&field.attribute);
        self.kind = field.kind;
        self.width = field.bits.len();
        self.focus_name = false;
        self.error = None;
    }

    fn apply(&mut self, source: &str, view: &mut View, action: Action) -> Option<String> {
        let index = match &action {
            Action::Split(..) => self.index + 1,
            Action::MoveTo(i) => *i,
            Action::Append(..) => self.data.fields.len(),
            _ => self.index,
        };
        proposal(
            source,
            view,
            index.into(),
            self.data.edit(source, self.index, action),
            &mut self.error,
        )
    }

    fn toolbar(&mut self, ui: &mut Ui, p: &AppPalette, view: &mut View) -> Option<Action> {
        let mut change = None;
        ui.horizontal_wrapped(|ui| {
            if ui.available_width() < 568. {
                ui.spacing_mut().item_spacing.x = 4.;
                ui.strong(units(self.data.width, "bit"));
            } else {
                ui.strong(format!("{}-bit register", self.data.width));
            }
            ui.separator();
            let (mut lanes, mut low_left, mut low_first) =
                (self.data.lanes, self.data.low_left, self.data.low_first);
            ui.label("Rows");
            egui::ComboBox::from_id_salt("register_rows")
                .width(42.)
                .selected_text(lanes.to_string())
                .show_ui(ui, |ui| {
                    for n in 1..=self.data.width.min(MAX_LANES) {
                        ui.selectable_value(&mut lanes, n, n.to_string());
                    }
                });
            ui.checkbox(&mut low_left, "Low bit left");
            ui.add_enabled(
                lanes > 1,
                egui::Checkbox::new(&mut low_first, "Low row first"),
            );
            if (lanes, low_left, low_first)
                != (self.data.lanes, self.data.low_left, self.data.low_first)
            {
                change = Some(Action::Layout {
                    lanes,
                    low_left,
                    low_first,
                });
            }
            ui.separator();
            if let Some(delta) = View::scale_controls(ui, p) {
                view.steps = if delta == 0 {
                    0
                } else {
                    (view.steps + delta).clamp(-18, 16)
                };
                view.manual = true;
            }
        });
        ui.horizontal_wrapped(|ui| {
            choice(ui, &mut self.split, false, "Arrange")
                .on_hover_text("Drag fields to reorder or drag a divider to resize");
            choice(ui, &mut self.split, true, "Split")
                .on_hover_text("Click the bit boundary that will start the new field");
            ui.separator();
            field(ui, &mut self.next, "New field name", 128.);
            ui.label("Bits");
            let room = self.data.available();
            ui.add_enabled(
                room > 0 && !self.split,
                egui::DragValue::new(&mut self.more).range(1..=room.max(1)),
            );
            if ui
                .add_enabled(
                    room > 0 && !self.split,
                    Secondary.button("+ Field", p).compact(),
                )
                .on_hover_text("Append at the high end of the register")
                .on_disabled_hover_text("Split a field or free bits to append")
                .clicked()
            {
                change = Some(Action::Append(self.more, self.next.clone()));
            }
            if self.data.fixed {
                ui.small(format!("{} free", units(room, "bit")));
            }
        });
        change
    }

    fn fields(&mut self, ui: &mut Ui, p: &AppPalette) -> Option<Action> {
        let f = &self.data.fields[self.index];
        let mut change = None;
        let mut submit = false;
        for (label, text, editable) in [
            ("Name", &mut self.name, f.plain_name),
            ("Attribute", &mut self.attr, f.plain_attribute),
        ] {
            ui.horizontal_wrapped(|ui| {
                ui.label(label);
                if editable {
                    submit |= panel::text_field(ui, text, label, &mut self.focus_name, 162.);
                } else {
                    ui.weak(short(text, 20))
                        .on_hover_text("Formatted value. Edit in Source.");
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Type");
            egui::ComboBox::from_id_salt("register_kind")
                .width(114.)
                .selected_text(kind(self.kind))
                .show_ui(ui, |ui| {
                    for n in [0, 2, 3, 4, 5, 6, 7] {
                        ui.selectable_value(&mut self.kind, n, kind(n));
                    }
                });
            let changed = f.name != self.name || f.attribute != self.attr || f.kind != self.kind;
            if action(ui, p, "Apply", changed) || changed && submit {
                change = Some(Action::Describe {
                    name: self.name.clone(),
                    attribute: self.attr.clone(),
                    kind: self.kind,
                });
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Bits");
            let max = f.bits.len() + self.data.available();
            ui.add(egui::DragValue::new(&mut self.width).range(1..=max));
            if action(ui, p, "Resize", self.width != f.bits.len()) {
                change = Some(Action::Width(self.width));
            }
            if ui
                .add_enabled(
                    self.data.fields.len() > 1,
                    Destructive.button("Remove", p).compact(),
                )
                .clicked()
            {
                change = Some(Action::Remove);
            }
        });
        change
    }
}

fn kind(n: u8) -> &'static str {
    match n {
        2 => "2   Red",
        3 => "3   Lime",
        4 => "4   Aqua",
        5 => "5   Gold",
        6 => "6   Green",
        7 => "7   Blue",
        _ => "Default",
    }
}

impl Surface for Editor {
    fn cancel(&mut self) {
        self.drag = None;
        self.split = false;
    }

    fn selected(&self) -> Option<Pick> {
        Some(self.index.into())
    }

    fn show(
        &mut self,
        ui: &mut Ui,
        source: &str,
        p: &AppPalette,
        view: &mut View,
    ) -> Option<String> {
        if let Some(at) = view.field_focus.take() {
            self.select(at.node);
        }
        ui.add_space(6.);
        let action = self.toolbar(ui, p, view);
        ui.add_space(6.);
        let action = self.map(ui, p, view).or(action);
        view.moving = self.drag.is_some();
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().warn_fg_color, error);
        } else if self.split {
            ui.small(
                "Click a boundary inside a field. Its lower part keeps its name and attributes.",
            );
        } else {
            ui.small("Drag dividers to resize or fields to reorder  ·  Double-click to rename");
        }
        action.and_then(|change| self.apply(source, view, change))
    }

    fn properties(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<String> {
        let f = &self.data.fields[self.index];
        ui.horizontal_wrapped(|ui| {
            let lo = self.data.offset + f.bits.start as i64;
            let hi = lo + f.bits.len() as i64 - 1;
            ui.strong(format!(
                "Field {}   ·   {}",
                self.index + 1,
                if lo == hi {
                    format!("Bit {lo}")
                } else {
                    format!("Bits {hi}–{lo}")
                }
            ));
            panel.line(ui, f.span.clone());
        });
        ui.add_space(4.);
        let edit = ui
            .push_id(self.index, |ui| self.fields(ui, panel.palette))
            .inner;
        edit.and_then(|action| self.apply(panel.source, panel.view, action))
    }
}
