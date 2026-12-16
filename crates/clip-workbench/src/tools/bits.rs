//! Interactive fixed-width calculator. Edits do not mutate the word until committed.
mod custom;
mod details;
mod inspect;
mod word;
use super::{
    AppPalette,
    calculator::expression::{Expr, parse},
};
use crate::Icon;
use clip_ui::buttons::ButtonRole;
use egui::{Button, Color32, RichText, Ui};
use word::{Op, Word};

#[derive(Clone, Copy, Default, PartialEq)]
enum Input {
    #[default]
    Integer,
    Bytes {
        little: bool,
    },
    Float(u32),
    Fixed(u32),
}

fn float_expression<T: num_traits::Float + std::str::FromStr>(
    text: &str,
    x: T,
) -> Result<T, String> {
    fn eval<T: num_traits::Float + std::str::FromStr>(e: &Expr, x: T) -> Option<T> {
        match (e.0.as_str(), e.1.as_slice()) {
            ("x", []) => Some(x),
            (s, []) => s.parse().ok(),
            ("neg", [a]) => Some(-eval(a, x)?),
            (op, [a, b]) => {
                let (a, b) = (eval(a, x)?, eval(b, x)?);
                Some(match op {
                    "+" => a + b,
                    "-" => a - b,
                    "*" => a * b,
                    "/" => a / b,
                    _ => return None,
                })
            }
            _ => None,
        }
    }
    if let Ok(n) = text.parse() {
        return Ok(n);
    }
    eval(&parse(text)?, x).ok_or_else(|| {
        "Use decimal values, x, +, −, *, / and parentheses for floating point.".into()
    })
}

impl Input {
    fn name(self) -> &'static str {
        match self {
            Self::Integer => "Integer",
            Self::Bytes { little: false } => "Bytes BE",
            Self::Bytes { little: true } => "Bytes LE",
            Self::Float(32) => "Float32",
            Self::Float(_) => "Float64",
            Self::Fixed(16) => "Q15",
            Self::Fixed(_) => "Q31",
        }
    }
    fn auto(text: &str, current: Word, little: bool) -> Result<Word, String> {
        let text = text.trim();
        if let Some((prefix, value)) = text.split_once(':') {
            let kind = match prefix.to_ascii_lowercase().as_str() {
                "f32" => Self::Float(32),
                "f64" => Self::Float(64),
                "q15" => Self::Fixed(16),
                "q31" => Self::Fixed(32),
                _ => return Err("Use f32:, f64:, Q15: or Q31: before a value.".into()),
            };
            return kind.parse(value, current);
        }
        if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
            return current.hex_input(hex, little);
        }
        if text.contains('.')
            || (!text.to_ascii_lowercase().contains("0x") && text.contains(['e', 'E']))
        {
            return Self::Float(current.width.max(32)).parse(text, current);
        }
        current.eval(text)
    }
    fn parse(self, text: &str, current: Word) -> Result<Word, String> {
        let text = text.trim();
        match self {
            Self::Integer => current.eval(text),
            Self::Bytes { little } => Word::parse_bytes(text, little),
            Self::Float(32) => float_expression(text, f32::from_bits(current.raw as u32))
                .map(|n| Word::new(n.to_bits().into(), 32)),
            Self::Float(_) => float_expression(text, f64::from_bits(current.raw))
                .map(|n| Word::new(n.to_bits(), 64)),
            Self::Fixed(width) => {
                let v = text
                    .parse::<f64>()
                    .ok()
                    .filter(|n| (-1.0..=1.0).contains(n))
                    .ok_or("Enter a fraction from −1 to 1. Positive unity saturates.")?;
                let scale = (1u64 << (width - 1)) as f64;
                Ok(Word::new(
                    (v * scale).round().min(scale - 1.) as i64 as u64,
                    width,
                ))
            }
        }
    }
}

#[derive(Default)]
pub(super) struct BitCalculator {
    word: Word,
    details: details::Details,
    syntax: bool,
    check_little: bool,
    custom: Option<custom::Custom>,
    history: Vec<(bool, String)>,
    browsing: Option<(usize, bool, String)>,
    undo: Vec<Word>,
    redo: Vec<Word>,
    count: u32,
    text: String,
    little: bool,
    focus: bool,
    error: Option<String>,
}

impl BitCalculator {
    fn change(&mut self, next: Word) {
        self.details.flags = None;
        self.details.literal = None;
        if self.word.width != next.width {
            self.details.range = None;
        }
        if self.word != next {
            if self.undo.len() == 128 {
                self.undo.remove(0);
            }
            self.undo.push(self.word);
            self.redo.clear();
            self.word = next;
        }
        self.error = None;
    }
    fn header(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Word size");
            for width in [8, 16, 24, 32, 64] {
                if ui
                    .selectable_label(self.word.width == width, format!("{width} bit"))
                    .on_hover_text("Narrowing keeps low bits. Sign extend controls widening.")
                    .clicked()
                {
                    self.change(Word::new(
                        if self.details.sign {
                            self.word.signed() as u64
                        } else {
                            self.word.raw
                        },
                        width,
                    ));
                    self.browsing = None;
                }
            }
            ui.separator();
            let w = self.word;
            ui.checkbox(&mut self.details.sign, "Sign extend");
            ui.label(format!("{} set", w.raw.count_ones()));
            ui.weak(format!(
                "{} leading · {} trailing zeros",
                w.raw.leading_zeros() - (64 - w.width),
                w.raw.trailing_zeros().min(w.width)
            ));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(!self.redo.is_empty(), Button::new("Redo"))
                    .clicked()
                    && let Some(next) = self.redo.pop()
                {
                    self.undo.push(self.word);
                    self.details.range = None;
                    self.details.flags = None;
                    self.details.literal = None;
                    self.word = next;
                    self.error = None;
                }
                if ui
                    .add_enabled(!self.undo.is_empty(), Button::new("Undo"))
                    .clicked()
                    && let Some(prev) = self.undo.pop()
                {
                    self.redo.push(self.word);
                    self.details.range = None;
                    self.details.flags = None;
                    self.details.literal = None;
                    self.word = prev;
                    self.error = None;
                }
            });
        });
    }
    fn board(&mut self, ui: &mut Ui) {
        let w = self.word;
        let per_line = if ui.available_width() < 880. && w.width == 24 {
            12
        } else if ui.available_width() < 880. {
            16.min(w.width)
        } else {
            32.min(w.width)
        };
        let groups = per_line / 4;
        let size = ((ui.available_width() - 10. * (groups - 1) as f32) / per_line as f32).min(57.);
        let offset = ((ui.available_width() - size * per_line as f32 - 10. * (groups - 1) as f32)
            * 0.5)
            .max(0.);
        for line in (0..w.width / per_line).rev() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.;
                ui.add_space(offset);
                for group in (0..groups).rev() {
                    let first = line * per_line + group * 4;
                    let nibble = (w.raw >> first) & 15;
                    ui.vertical(|ui| {
                        ui.set_width(size * 4.);
                        ui.spacing_mut().item_spacing.y = 1.;
                        ui.horizontal(|ui| {
                            for i in (first..first + 4).rev() {
                                ui.add_sized(
                                    [size, 16.],
                                    egui::Label::new(
                                        RichText::new(i.to_string()).monospace().size(12.).weak(),
                                    ),
                                );
                            }
                        });
                        ui.horizontal(|ui| {
                            // Plain buttons reserve more horizontal padding than a 32-cell
                            // row can afford at the fallback window width.
                            ui.spacing_mut().button_padding.x = 3.;
                            for i in (first..first + 4).rev() {
                                let mask = 1u64 << i;
                                let on = w.raw & mask != 0;
                                let color = bit_color(ui, w.width, i);
                                let digit = RichText::new(if on { "1" } else { "0" })
                                    .monospace()
                                    .size(19.)
                                    .strong();
                                let button = if on {
                                    Button::new(digit.color(if ui.visuals().dark_mode {
                                        Color32::from_rgb(14, 22, 30)
                                    } else {
                                        Color32::WHITE
                                    }))
                                    .fill(color)
                                } else {
                                    let button = Button::new(digit.weak());
                                    if w.width >= 32 {
                                        button.stroke((1., color))
                                    } else {
                                        button
                                    }
                                };
                                let r = ui
                                    .add_sized(
                                        [size - 2., 34.],
                                        button.sense(egui::Sense::click_and_drag()),
                                    )
                                    .on_hover_text(format!(
                                        "Bit {i} · 0x{mask:X} · {mask} · drag to select"
                                    ));
                                self.details.mark(&r, w, i);
                                if r.clicked() {
                                    self.change(Word::new(w.raw ^ mask, w.width));
                                }
                                ui.add_space(2.);
                            }
                        });
                        ui.add_sized(
                            [size * 4., 19.],
                            egui::Label::new(
                                RichText::new(format!("{nibble:X}")).monospace().strong(),
                            ),
                        );
                    });
                    if group > 0 {
                        ui.add_space(10.);
                    }
                }
            });
        }
    }
    fn operations(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for (label, op, tip) in [
                ("Invert", Op::Not, "Toggle all bits"),
                (
                    "Reverse bits",
                    Op::Reverse,
                    "Reverse the entire bit sequence",
                ),
                ("Clear", Op::Clear, "Set all bits to zero"),
                ("Fill", Op::Fill, "Set all bits to one"),
            ] {
                if ui.button(label).on_hover_text(tip).clicked() {
                    self.change(self.word.apply(op, 0));
                }
            }
            if ui
                .add_enabled(self.word.width > 8, Button::new("Swap endianness"))
                .on_hover_text("Reverse byte order, preserving bits in each byte")
                .clicked()
            {
                self.change(self.word.apply(Op::Swap, 0));
            }
            ui.separator();
            ui.label("Shift by");
            self.count = self.count.clamp(1, self.word.width);
            ui.add(egui::DragValue::new(&mut self.count).range(1..=self.word.width));
            for (label, op, tip) in [
                ("SHL", Op::Left, "Shift left"),
                ("SHR", Op::Right, "Shift right with zero fill"),
                ("SAR", Op::SignedRight, "Shift right with sign extension"),
                ("ROL", Op::RotateLeft, "Rotate left"),
                ("ROR", Op::RotateRight, "Rotate right"),
            ] {
                if ui.button(label).on_hover_text(tip).clicked() {
                    self.change(self.word.apply(op, self.count));
                }
            }
            ui.separator();
            if ui
                .selectable_label(
                    self.details.pin.is_some(),
                    if self.details.pin.is_some() {
                        "Unpin"
                    } else {
                        "Pin"
                    },
                )
                .on_hover_text("Toggle comparison with the pinned word")
                .clicked()
            {
                self.details.pin = if self.details.pin.is_some() {
                    None
                } else {
                    Some(self.word)
                };
            }
            ui.toggle_value(&mut self.details.open, "Details");
            if ui.button("Copy binary").clicked() {
                ui.ctx().copy_text(format!(
                    "0b{:0width$b}",
                    self.word.raw,
                    width = self.word.width as usize
                ));
            }
        });
    }
    fn editable(&mut self, ui: &mut Ui, kind: Input, label: &str, text: String) {
        if readout(ui, label, &text, true) {
            self.browsing = None;
            self.text = match kind {
                Input::Bytes { little } => {
                    self.little = little;
                    format!("0x{text}")
                }
                Input::Integer => {
                    if text.starts_with("0x") {
                        self.little = false;
                    }
                    text
                }
                Input::Float(width) => format!("f{width}:{text}"),
                Input::Fixed(_) => format!("{}:{text}", kind.name()),
            };
            self.focus = true;
            self.error = None;
        }
    }
    fn byte_order(&mut self, right: &mut Ui) {
        let w = self.word;
        right.strong("Byte order");
        for (label, little) in [("Big-endian", false), ("Little-endian", true)] {
            let bytes = w.bytes(little);
            self.editable(right, Input::Bytes { little }, label, bytes);
        }
        readout(right, "ASCII", &w.ascii(), false);
        let even = w.raw.count_ones() % 2;
        let parity = if even == 0 { "Even" } else { "Odd" };
        right
            .horizontal(|ui| {
                ui.weak("Parity");
                ui.monospace(format!(
                    "{parity}   ·   even bit {even}   odd bit {}",
                    1 - even
                ));
            })
            .response
            .on_hover_text("Append the indicated bit to make the number of set bits even or odd.");
    }
    fn formats(&mut self, ui: &mut Ui) {
        let w = self.word;
        ui.spacing_mut().interact_size.y = ((ui.available_height() - 78.) / 9.).clamp(20., 35.);
        ui.spacing_mut().item_spacing.y = 2.;
        ui.spacing_mut().button_padding.y = 1.;
        let columns = if w.width > 8 && ui.available_width() >= 1110. {
            3
        } else {
            2
        };
        ui.columns(columns, |cols| {
            let left = &mut cols[0];
            left.strong("Integer");
            for (label, value) in [
                ("Hex", w.hex()),
                ("Unsigned", w.raw.to_string()),
                ("Signed", w.signed().to_string()),
                ("Octal", format!("0o{:o}", w.raw)),
            ] {
                self.editable(left, Input::Integer, label, value);
            }

            self.byte_order(&mut cols[1]);
            if columns == 3 {
                inspect::checks(&mut cols[2], w, &mut self.check_little);
            }
        });
        ui.separator();
        ui.columns(columns, |cols| {
            let left = &mut cols[0];
            left.strong("Fixed point").on_hover_text(
                "Signed values from the low 16 or 32 bits. Shorter words are zero extended.",
            );
            for width in [16, 32] {
                let kind = Input::Fixed(width);
                let raw = Word::new(w.raw, width).signed();
                let value = (raw as f64 / (1u64 << (width - 1)) as f64).to_string();
                self.editable(left, kind, kind.name(), value);
            }
            let right = &mut cols[1];
            right
                .strong("IEEE 754")
                .on_hover_text("Uses low bits, zero extending shorter words.");
            for (width, value) in [
                (32, format!("{:?}", f32::from_bits(w.raw as u32))),
                (64, format!("{:?}", f64::from_bits(w.raw))),
            ] {
                let kind = Input::Float(width);
                self.editable(right, kind, kind.name(), value);
            }
            if columns == 3 && w.width >= 32 {
                inspect::unix(&mut cols[2], w);
            }
        });
        if w.width >= 32 {
            float_fields(ui, w, columns);
        }
        if columns == 2 && w.width > 8 {
            ui.separator();
            ui.columns(2, |cols| {
                inspect::checks(&mut cols[0], w, &mut self.check_little);
                if w.width >= 32 {
                    inspect::unix(&mut cols[1], w);
                }
            });
        }
    }
    fn recall(&mut self, older: bool) {
        let len = self.history.len();
        if len == 0 || (!older && self.browsing.is_none()) {
            return;
        }
        let (index, mode, draft) = self
            .browsing
            .take()
            .unwrap_or_else(|| (len, self.little, self.text.clone()));
        let next = if older {
            index.saturating_sub(1)
        } else {
            index + 1
        };
        if let Some(entry) = self.history.get(next) {
            (self.little, self.text) = entry.clone();
            self.browsing = Some((next, mode, draft));
        } else {
            (self.little, self.text) = (mode, draft);
        }
        self.error = None;
    }

    fn history_keys(&mut self, ui: &Ui, id: egui::Id) {
        if ui.memory(|m| m.has_focus(id)) && !egui::Popup::is_any_open(ui.ctx()) {
            for (key, older) in [(egui::Key::ArrowUp, true), (egui::Key::ArrowDown, false)] {
                if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key)) {
                    self.recall(older);
                    if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), id) {
                        let end = egui::text::CCursor::new(self.text.chars().count());
                        state
                            .cursor
                            .set_char_range(Some(egui::text::CCursorRange::one(end)));
                        state.store(ui.ctx(), id);
                    }
                }
            }
        }
    }
    fn selection_key(&mut self, ui: &Ui, id: egui::Id) {
        if self.details.range.is_some()
            && self.text.is_empty()
            && ui.memory(|m| m.focused().is_none_or(|focus| focus == id))
            && !egui::Popup::is_any_open(ui.ctx())
            && ui.input_mut(|i| {
                if !i.consume_key(egui::Modifiers::NONE, egui::Key::Space) {
                    return false;
                }
                i.events
                    .retain(|event| !matches!(event,egui::Event::Text(t) if t==" "));
                true
            })
            && let Some(next) = self.details.inverted(self.word)
        {
            self.change(next);
        }
    }
    fn prompt(&mut self, ui: &mut Ui, palette: &AppPalette) {
        ui.horizontal(|ui| {
            let id = ui.make_persistent_id("bit_expression");
            self.history_keys(ui, id);
            self.selection_key(ui, id);
            ui.label("Hex");
            for (little, label) in [(false, "BE"), (true, "LE")] {
                if ui
                    .selectable_value(&mut self.little, little, label)
                    .on_hover_text("Byte order for standalone hex input. Masks stay numeric.")
                    .changed()
                {
                    self.browsing = None;
                    self.error = None;
                }
            }
            let hint = "-1   ·   1.25   ·   0x1234   ·   (x & 0xFF) << 8";
            let response = ui.add(
                egui::TextEdit::singleline(&mut self.text)
                    .id(id)
                    .font(egui::TextStyle::Monospace)
                    .char_limit(1024)
                    .hint_text(hint)
                    .desired_width((ui.available_width() - 157.).max(80.)),
            );
            let enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if response.changed() {
                self.browsing = None;
                self.error = None;
            }
            if std::mem::take(&mut self.focus)
                || (!egui::Popup::is_any_open(ui.ctx()) && ui.memory(|m| m.focused().is_none()))
            {
                response.request_focus();
            }
            if ui
                .add(ButtonRole::Primary.button("Apply", palette))
                .clicked()
                || enter
            {
                match Input::auto(&self.text, self.word, self.little) {
                    Ok(next) => {
                        let flags = self.word.evaluate(self.text.trim()).ok().and_then(|r| r.1);
                        self.change(next);
                        self.details.flags = flags;
                        let literal = self.text.trim();
                        if literal.starts_with(['f', 'F'])
                            || (literal.contains(['.', 'e', 'E']) && literal.parse::<f64>().is_ok())
                        {
                            self.details.literal = Some(literal.into());
                        }
                        self.browsing = None;
                        if self.history.len() == 128 {
                            self.history.remove(0);
                        }
                        self.history
                            .push((self.little, std::mem::take(&mut self.text)));
                    }
                    Err(e) => self.error = Some(e),
                }
                response.request_focus();
            }
            ui.toggle_value(&mut self.syntax, "Syntax");
        });
    }
    fn syntax(ui: &mut Ui) {
        ui.columns(2, |cols| {
            let ui = &mut cols[0];
            ui.strong("Integers and operators");
            ui.weak("Up and Down recall previous inputs.");
            ui.label("Integer expressions wrap to the word size.");
            ui.label("Click a value to edit it. Click its icon to copy.");
            ui.monospace("0xFF   0b1010   0o77   -1   x");
            ui.monospace("~   &   |   ^   <<   >>   +   -   *   /   %   ( )");
            ui.label("Division and >> are unsigned. SAR preserves the sign.");
            let ui = &mut cols[1];
            ui.strong("Decimals and byte order");
            ui.weak("Decimals use Float64 at 64 bits and Float32 otherwise.");
            ui.monospace("1.123 + 0.123   (x - 0.25) / 2");
            ui.label("Space inverts selected bits when the input is empty.");
            ui.monospace("f32:1   f64:1   Q15:0.5   Q31:-0.5");
            ui.label("Hex BE / LE applies to standalone 0x input only.");
            ui.monospace("0x1234   0x12 34   0x12 0x34");
        });
    }
    fn heading(&mut self, ui: &mut Ui) {
        self.header(ui);
        ui.add_space(2.);
        self.board(ui);
    }
    pub fn poll_save(&mut self, ctx: &egui::Context, closing: bool) -> bool {
        self.custom
            .as_mut()
            .is_some_and(|custom| custom.poll(ctx, closing))
    }

    pub fn show(&mut self, ui: &mut Ui, palette: &AppPalette) {
        egui::Panel::bottom("bit_prompt")
            .resizable(false)
            .exact_size(ui.spacing().interact_size.y + 12.)
            .show(ui, |ui| self.prompt(ui, palette));
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        let pinned = ui.available_height() >= 462.;
        if pinned {
            self.heading(ui);
        }
        ui.spacing_mut().scroll.floating = false;
        egui::ScrollArea::vertical()
            .id_salt(("bit_body", self.syntax))
            .min_scrolled_height(0.)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if ui.available_height() < 520. {
                    ui.spacing_mut().item_spacing.y = 4.;
                }
                if !pinned {
                    self.heading(ui);
                }
                if self.syntax {
                    Self::syntax(ui);
                    ui.separator();
                }
                self.operations(ui);
                self.details.status(ui, self.word);
                if let Some(w) = self.details.summary(ui, self.word) {
                    self.change(w);
                }
                if self.details.open
                    && let Some(w) = self.details.extra(ui, self.word)
                {
                    self.change(w);
                }
                ui.separator();
                self.formats(ui);
                ui.separator();
                self.custom.get_or_insert_with(custom::Custom::load).show(
                    ui,
                    self.word,
                    self.check_little,
                    self.details.open,
                );
            });
    }
}

fn readout(ui: &mut Ui, label: &str, value: &str, editable: bool) -> bool {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(94., ui.spacing().interact_size.y),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(94.);
                ui.weak(label);
            },
        );
        let icon = Icon::Copy.image_tinted(15., ui.visuals().text_color());
        if ui
            .add(Button::image(icon).frame(false))
            .on_hover_text(format!("Copy {label}"))
            .clicked()
        {
            ui.ctx().copy_text(value.into());
        }
        let text = RichText::new(value).monospace();
        if !editable {
            ui.label(text);
            false
        } else {
            ui.add(
                egui::Label::new(text)
                    .selectable(false)
                    .wrap()
                    .sense(egui::Sense::click()),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Edit this value in the input below")
            .clicked()
        }
    })
    .inner
}
fn bit_color(ui: &Ui, width: u32, i: u32) -> Color32 {
    if width >= 32 {
        if i == width - 1 {
            return if ui.visuals().dark_mode {
                Color32::from_rgb(255, 139, 131)
            } else {
                Color32::from_rgb(165, 39, 51)
            };
        }
        if i >= if width == 32 { 23 } else { 52 } {
            return if ui.visuals().dark_mode {
                Color32::from_rgb(255, 198, 95)
            } else {
                Color32::from_rgb(134, 78, 4)
            };
        }
    }
    ui.visuals().selection.bg_fill
}
fn float_fields(ui: &mut Ui, w: Word, columns: usize) {
    let (bits, bias) = if w.width == 32 { (23, 127) } else { (52, 1023) };
    let exp = ((w.raw >> bits) as i32) & (bias * 2 + 1);
    let fraction = w.raw & ((1 << bits) - 1);
    let class = match (exp, fraction) {
        (0, 0) => "Zero".into(),
        (0, _) => format!("Subnormal · exponent {}", 1 - bias),
        (e, 0) if e == 2 * bias + 1 => "Infinity".into(),
        (e, _) if e == 2 * bias + 1 => "NaN".into(),
        _ => format!("Exponent {:+}", exp - bias),
    };
    ui.horizontal_wrapped(|ui| {
        if columns == 3 {
            ui.add_space((ui.available_width() + ui.spacing().item_spacing.x) / 3.);
        }
        ui.colored_label(
            bit_color(ui, w.width, w.width - 1),
            if w.signed() < 0 { "Sign −" } else { "Sign +" },
        );
        ui.colored_label(bit_color(ui, w.width, bits), class);
        ui.colored_label(
            bit_color(ui, w.width, 0),
            format!("Fraction 0x{fraction:X}"),
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recall_restores_input_mode_and_draft_without_changing_word() {
        let mut calc = BitCalculator {
            history: vec![(true, "0x1234".into()), (false, "x + 1".into())],
            text: "unfinished".into(),
            ..Default::default()
        };
        calc.recall(true);
        assert_eq!(calc.text, "x + 1");
        calc.recall(true);
        calc.recall(true);
        assert!(calc.little);
        assert_eq!(calc.text, "0x1234");
        calc.recall(false);
        calc.recall(false);
        assert_eq!(calc.text, "unfinished");
        assert!(!calc.little);
        assert_eq!(calc.word, Word::default());
    }

    #[test]
    fn automatic_literals_follow_width_and_preserve_expression_masks() {
        let parse = |s, width, le| Input::auto(s, Word::new(0, width), le).unwrap();
        assert_eq!(
            parse("1.123", 32, false),
            Word::new(1.123f32.to_bits().into(), 32)
        );
        assert_eq!(parse("1e-3", 64, false), Word::new(1e-3f64.to_bits(), 64));
        assert_eq!(parse("-1", 16, true).raw, 65535);
        assert_eq!(parse("0x1234", 32, true).raw, 0x3412);
        assert_eq!(parse("0x12 0x34", 32, true), Word::new(0x3412, 16));
        assert_eq!(parse("0xFF00 | x", 32, true).raw, 0xff00);
        assert_eq!(parse("0xDEAD", 32, false).raw, 0xdead);
        assert_eq!(parse("Q15:0.5", 32, false).raw, 16384);
        assert_eq!(parse("f64:1", 32, false).raw, 1f64.to_bits());
        assert!(Input::auto("12 34", Word::default(), false).is_err());
    }

    #[test]
    fn floating_arithmetic_uses_word_precision() {
        let eval = |s, width| Input::auto(s, Word::new(0, width), false).unwrap().raw;
        assert_eq!(
            eval("1.123 + 0.123", 32),
            (1.123_f32 + 0.123).to_bits() as u64
        );
        assert_eq!(eval("1.123 + 0.123", 64), (1.123_f64 + 0.123).to_bits());
        assert_eq!(eval("f32:(16777216 + 1) - 16777216", 64), 0);
        assert_eq!(eval("-(1e-3 + 2) / 2", 64), (-1.0005_f64).to_bits());
        assert_eq!(eval("x | 0xDEAD", 32), 0xDEAD);
    }
    #[test]
    fn float_inputs_preserve_sign_and_subnormals() {
        let w = Word::default();
        assert_eq!(
            Input::Float(32).parse("-0.0", w).unwrap(),
            Word::new(1 << 31, 32)
        );
        assert_eq!(
            Input::Float(64).parse("-1", w).unwrap(),
            Word::new(0xbff0000000000000, 64)
        );
        assert_eq!(Input::Float(32).parse("1e-45", w).unwrap().raw, 1);
        assert_eq!(Input::Integer.parse("-1", w).unwrap().raw, 0xffff_ffff);
    }

    #[test]
    fn fixed_point_saturates_at_positive_unity() {
        for width in [16, 32] {
            let kind = Input::Fixed(width);
            let one = 1i64 << (width - 1);
            for (text, expected) in [
                ("-1", -one),
                ("-0.5", -one / 2),
                ("0.5", one / 2),
                ("1", one - 1),
            ] {
                let result = kind.parse(text, Word::default()).unwrap();
                assert_eq!(result.width, width);
                assert_eq!(result.signed(), expected);
            }
            assert!(kind.parse("NaN", Word::default()).is_err());
        }
    }
}
