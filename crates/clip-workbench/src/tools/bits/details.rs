use super::*;
use num_bigint::BigInt;
use num_rational::BigRational;
use num_traits::ToPrimitive;

#[derive(Default)]
pub(super) struct Details {
    pub open: bool,
    pub sign: bool,
    pub pin: Option<Word>,
    pub flags: Option<(bool, bool)>,
    pub range: Option<(u32, u32)>,
    pub literal: Option<String>,
    dragging: bool,
    field: String,
    frac: u32,
    unsigned: bool,
    fixed: String,
}
fn bounds(a: u32, b: u32) -> (u32, u32, u64) {
    let n = a.abs_diff(b) + 1;
    (a.min(b), n, u64::MAX >> (64 - n))
}
impl Details {
    pub fn mark(&mut self, r: &egui::Response, w: Word, i: u32) {
        if !r.ctx.input(|s| s.pointer.primary_down()) {
            self.dragging = false;
        }
        if r.drag_started() {
            self.dragging = true;
            self.range = Some((i, i));
            self.field.clear();
        }
        if self.dragging
            && r.contains_pointer()
            && r.ctx.input(|s| s.pointer.primary_down())
            && let Some((_, b)) = &mut self.range
        {
            *b = i;
        }
        let painter = r.ctx.layer_painter(r.layer_id).with_clip_rect(r.rect);
        if self
            .range
            .is_some_and(|(a, b)| (a.min(b)..=a.max(b)).contains(&i))
        {
            painter.rect_stroke(
                r.rect,
                4.,
                (2., Color32::from_rgb(198, 110, 251)),
                egui::StrokeKind::Inside,
            );
        }
        if self.pin.is_some_and(|p| (p.raw ^ w.raw) & (1 << i) != 0) {
            painter.circle_filled(
                r.rect.center_top() + egui::vec2(0., 3.),
                3.5,
                Color32::from_rgb(255, 102, 48),
            );
        }
    }
    pub fn inverted(&self, w: Word) -> Option<Word> {
        let (a, b) = self.range?;
        let (lo, _, mask) = bounds(a, b);
        Some(Word::new(w.raw ^ (mask << lo), w.width))
    }
    pub fn status(&self, ui: &mut Ui, w: Word) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Flags");
            for (name, value) in [
                ("Carry / borrow", self.flags.map(|f| f.0)),
                ("Signed overflow", self.flags.map(|f| f.1)),
                ("Zero", Some(w.raw == 0)),
                ("Negative", Some(w.signed() < 0)),
            ] {
                ui.label(name);
                match value {
                    Some(true) => ui.colored_label(ui.visuals().hyperlink_color, "1"),
                    Some(false) => ui.monospace("0"),
                    None => ui
                        .weak("—")
                        .on_hover_text("Available after integer arithmetic"),
                };
            }
            if matches!(w.width, 24 | 32) {
                ui.separator();
                swatch(ui, w);
            }
        });
    }
    pub fn summary(&mut self, ui: &mut Ui, w: Word) -> Option<Word> {
        let mut result = None;
        if let Some(p) = self.pin {
            let xor = p.raw ^ w.raw;
            ui.horizontal_wrapped(|ui| {
                ui.monospace(format!(
                    "Pinned {}   XOR 0x{xor:X}   Hamming distance {}",
                    p.hex(),
                    xor.count_ones()
                ));
                if ui.button("Re-pin").clicked() {
                    self.pin = Some(w);
                }
                if ui.button("Copy XOR").clicked() {
                    ui.ctx().copy_text(format!("0x{xor:X}"));
                }
            });
        }
        if let Some((a, b)) = self.range {
            let (lo, n, mask) = bounds(a, b);
            let v = (w.raw >> lo) & mask;
            let signed = ((v << (64 - n)) as i64) >> (64 - n);
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!("{}:{} · {n} bits", a.max(b), lo));
                if ui.button("Invert · Space").clicked() {
                    result = self.inverted(w);
                }
                let m = format!("0x{:X}", mask << lo);
                if ui
                    .button(format!("Copy mask {m}"))
                    .on_hover_text("Copy a word with ones only in the selected positions")
                    .clicked()
                {
                    ui.ctx().copy_text(m);
                }
                ui.monospace(format!("0x{v:X}   {v}   signed {signed}"));
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut self.field)
                        .desired_width(120.)
                        .hint_text("New value"),
                );
                let parsed = w.eval(&self.field).ok().filter(|x| {
                    x.raw <= mask
                        || (self.field.trim().starts_with('-')
                            && i128::from(x.signed()) >= -(1i128 << (n - 1)))
                });
                if (ui
                    .add_enabled(parsed.is_some(), Button::new("Set"))
                    .clicked()
                    || (edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))))
                    && let Some(x) = parsed
                {
                    result = Some(Word::new(
                        (w.raw & !(mask << lo)) | ((x.raw & mask) << lo),
                        w.width,
                    ));
                }
                if ui.button("Clear selection").clicked() {
                    self.range = None;
                }
            });
        }
        result
    }
    pub fn extra(&mut self, ui: &mut Ui, w: Word) -> Option<Word> {
        let mut result = None;
        ui.horizontal_wrapped(|ui| {
            ui.strong("Fixed point");
            ui.checkbox(&mut self.unsigned, "Unsigned");
            self.frac = self.frac.min(w.width);
            ui.label("Fraction bits");
            ui.add(egui::DragValue::new(&mut self.frac).range(0..=w.width));
            let raw = if self.unsigned {
                w.raw as i128
            } else {
                w.signed() as i128
            };
            let value = fixed_text(raw, self.frac);
            let short = if value.len() > 28 {
                format!("{}…", &value[..27])
            } else {
                value.clone()
            };
            if ui
                .monospace(short)
                .on_hover_text(format!("{value} · click to copy"))
                .interact(egui::Sense::click())
                .clicked()
            {
                ui.ctx().copy_text(value);
            }
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.fixed)
                    .desired_width(130.)
                    .hint_text("New value"),
            );
            let bound = 1i128 << (w.width - u32::from(!self.unsigned));
            let v = decimal(self.fixed.trim())
                .and_then(|v| {
                    (v * BigInt::from(1u128 << self.frac))
                        .round()
                        .to_integer()
                        .to_i128()
                })
                .filter(|v| *v >= if self.unsigned { 0 } else { -bound } && *v < bound);
            if (ui.add_enabled(v.is_some(), Button::new("Encode")).clicked()
                || (edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))))
                && let Some(v) = v
            {
                result = Some(Word::new(v as u64, w.width));
            }
        });
        if w.width >= 32 {
            self.float_neighbors(ui, w);
        }
        result
    }
    fn float_neighbors(&self, ui: &mut Ui, w: Word) {
        let (prev, x, next) = if w.width == 32 {
            let x = f32::from_bits(w.raw as u32);
            (x.next_down() as f64, x as f64, x.next_up() as f64)
        } else {
            let x = f64::from_bits(w.raw);
            (x.next_down(), x, x.next_up())
        };
        ui.horizontal_wrapped(|ui| {
            ui.strong("IEEE 754");
            ui.monospace(format!("Previous {prev:e}   Next {next:e}"));
            if x.is_finite() {
                let ulp = if x.abs() == 0.
                    || (x.is_sign_positive() && next.is_finite())
                    || !prev.is_finite()
                {
                    next - x
                } else {
                    x - prev
                };
                ui.monospace(format!("ULP {ulp:e}"));
                if let Some(error) = self.literal.as_deref().and_then(|s| roundoff(s, x)) {
                    ui.monospace(format!("Stored − input {error:e}"));
                }
            }
        });
    }
}
fn roundoff(text: &str, stored: f64) -> Option<f64> {
    let text = text.split(':').next_back()?.trim();
    (BigRational::from_float(stored)? - decimal(text)?).to_f64()
}
fn fixed_text(raw: i128, frac: u32) -> String {
    if frac == 0 {
        return raw.to_string();
    }
    let units = BigInt::from(raw.unsigned_abs()) * BigInt::from(5).pow(frac);
    let digits = format!("{units:0width$}", width = frac as usize + 1);
    let (whole, tail) = digits.split_at(digits.len() - frac as usize);
    format!("{}{whole}.{tail}", if raw < 0 { "-" } else { "" })
        .trim_end_matches('0')
        .trim_end_matches('.')
        .into()
}
fn decimal(text: &str) -> Option<BigRational> {
    if text.len() > 1024 || !text.parse::<f64>().ok()?.is_finite() {
        return None;
    }
    let (s, e) = if let Some((s, e)) = text.split_once(['e', 'E']) {
        (s, e.parse::<i32>().ok()?)
    } else {
        (text, 0)
    };
    let frac = s.split_once('.').map_or(0, |(_, b)| b.len() as i32);
    let exponent = e.checked_sub(frac)?;
    if exponent.unsigned_abs() > 1500 {
        return None;
    }
    let n = s.replace('.', "").parse::<BigInt>().ok()?;
    let exact = BigRational::from_integer(n) * BigRational::from_integer(10.into()).pow(exponent);
    Some(exact)
}

pub fn swatch(ui: &mut Ui, w: Word) {
    let [r, g, b, a] = if w.width == 24 {
        ((w.raw as u32) << 8 | 255).to_be_bytes()
    } else {
        (w.raw as u32).to_be_bytes()
    };
    ui.strong(if w.width == 24 {
        "RGB color"
    } else {
        "RGBA color"
    });
    let (rect, res) = ui.allocate_exact_size(egui::vec2(100., 34.), egui::Sense::click());
    ui.painter()
        .rect_filled(rect, 3., Color32::from_rgb(r, g, b));
    if a < 255 {
        let mut half = rect;
        half.min.x = rect.center().x;
        for row in 0..4 {
            for col in 0..6 {
                let cell = half.size() / egui::vec2(6., 4.);
                let pos = half.min + cell * egui::vec2(col as f32, row as f32);
                ui.painter().rect_filled(
                    egui::Rect::from_min_size(pos, cell),
                    0.,
                    Color32::from_gray(if (row + col) % 2 == 0 { 160 } else { 215 }),
                );
            }
        }
        ui.painter()
            .rect_filled(half, 2., Color32::from_rgba_unmultiplied(r, g, b, a));
    }
    ui.painter().rect_stroke(
        rect,
        3.,
        ui.visuals().widgets.noninteractive.fg_stroke,
        egui::StrokeKind::Inside,
    );
    let hex = format!("#{}", &w.hex()[2..]);
    ui.monospace(&hex);
    if res
        .on_hover_text(format!(
            "{hex} · RGB {r} {g} {b} · alpha {a} · opaque left, with alpha right · click to copy"
        ))
        .clicked()
    {
        ui.ctx().copy_text(hex);
    }
}
#[test]
fn invert_selected_bits_in_either_direction() {
    for (range, mask) in [
        ((9, 15), 0xfe00),
        ((15, 9), 0xfe00),
        ((63, 0), u64::MAX),
        ((63, 63), 1 << 63),
    ] {
        let details = Details {
            range: Some(range),
            ..Default::default()
        };
        let word = Word::new(0x12345678, 64);
        let next = details.inverted(word).unwrap();
        assert_eq!(next.raw, word.raw ^ mask);
        assert_eq!(details.inverted(next), Some(word));
    }
}
#[test]
fn fields_and_float_errors() {
    assert_eq!(fixed_text(-3, 2), "-0.75");
    assert_eq!(fixed_text(u64::MAX as i128, 0), "18446744073709551615");
    assert_eq!(bounds(15, 7), (7, 9, 511));
    assert_eq!(bounds(0, 63).2, u64::MAX);
    assert!(roundoff("0.1", 0.1).unwrap() > 0.);
}
