use super::*;
use egui::DragValue;

#[derive(Default)]
pub struct Units {
    mm: bool,
    newtons: bool,
}

impl Units {
    fn length(&self, inches: f32) -> f32 {
        if self.mm { inches * 25.4 } else { inches }
    }
    pub(super) fn force(&self, pounds: f32) -> String {
        if self.newtons {
            format!("{:.1} N", pounds * 4.44822)
        } else {
            format!("{pounds:.1} lb")
        }
    }
    fn edit(&self, ui: &mut Ui, value: &mut f32) {
        let mut scaled = self.length(*value);
        if ui
            .add(
                DragValue::new(&mut scaled)
                    .range(self.length(12.)..=self.length(48.))
                    .speed(self.length(0.025))
                    .fixed_decimals(if self.mm { 1 } else { 2 }),
            )
            .changed()
        {
            *value = scaled / self.length(1.);
        }
    }
    pub fn geometry(&mut self, ui: &mut Ui, n: &mut Neck) {
        ui.checkbox(&mut n.fan, "Multiscale");
        if n.fan {
            ui.label("Bass");
            self.edit(ui, &mut n.bass_end);
            ui.label("Treble");
        } else {
            ui.label("Scale");
        }
        self.edit(ui, &mut n.treble_end);
        ui.selectable_value(&mut self.mm, false, "in");
        ui.selectable_value(&mut self.mm, true, "mm");
        if n.fan {
            ui.label("Neutral fret")
                .on_hover_text("The fret perpendicular to the centerline");
            ui.add(DragValue::new(&mut n.neutral).range(0..=24));
        }
    }
    pub fn summary(&mut self, ui: &mut Ui, n: &Neck, reference: f32) {
        let total = n
            .wires
            .iter()
            .enumerate()
            .map(|(i, s)| s.pounds(n.layout.bass, n.length(i), reference))
            .sum();
        ui.strong(format!("≈ {} total",self.force(total))).on_hover_text("Estimated from plain steel, nickel roundwound and stainless flatwound unit weights. Winding and core construction vary by set.");
        ui.selectable_value(&mut self.newtons, false, "lb");
        ui.selectable_value(&mut self.newtons, true, "N");
    }
    pub fn table(&self, ui: &mut Ui, n: &mut Neck, board: &mut Board, reference: f32) {
        let width = ui.available_width();
        let bar_width = (width - 670.).max(90.);
        let lengths: Vec<_> = (0..n.wires.len()).map(|i| n.length(i)).collect();
        let max = n
            .wires
            .iter()
            .zip(&lengths)
            .map(|(s, l)| s.pounds(n.layout.bass, *l, reference))
            .fold(if n.layout.bass { 50. } else { 22. }, f32::max);
        let row = (ui.available_height() / (n.wires.len() + 1) as f32 - 4.).clamp(24., 76.);
        let group = n.layout.partners();
        egui::Grid::new(("wires", n.layout))
            .with_row_color(move |row, style| {
                (row > 0 && ((row - 1) / group).is_multiple_of(2))
                    .then_some(style.visuals.faint_bg_color)
            })
            .spacing(vec2(12., 4.))
            .min_row_height(row)
            .show(ui, |ui| {
                for title in [
                    "String",
                    "Open",
                    "Cents",
                    "Gauge (in)",
                    "Wrap",
                    "Pitch",
                    "Scale",
                    "Tension",
                ] {
                    ui.weak(title);
                }
                ui.end_row();
                for (i, s) in n.wires.iter_mut().enumerate().rev() {
                    let label = n.layout.id(i);
                    if ui
                        .selectable_label(board.notes(n.layout).any(|p| p.wire == i), label)
                        .on_hover_text("Inspect this string at the selected fret")
                        .clicked()
                    {
                        board.select(
                            Position {
                                wire: i,
                                fret: board.selection.fret,
                            },
                            ui.input(|i| i.modifiers.shift),
                            n.layout,
                        );
                    }
                    let before = *s;
                    wire_controls(ui, s, i);
                    if before != *s {
                        board.select(Position { wire: i, fret: 0 }, false, n.layout);
                    }
                    ui.monospace(format!("{:6.1} Hz", s.hz(0, reference)));
                    ui.monospace(format!(
                        "{:.2} {}",
                        self.length(lengths[i]),
                        if self.mm { "mm" } else { "in" }
                    ));
                    let force = s.pounds(n.layout.bass, lengths[i], reference);
                    ui.monospace(self.force(force));
                    let (r, _) = ui.allocate_exact_size(
                        vec2(bar_width, (row * 0.32).clamp(9., 18.)),
                        Sense::hover(),
                    );
                    ui.painter().rect_filled(r, 4., plot_grid(ui));
                    let mut fill = r;
                    fill.set_width(r.width() * force / max);
                    let color = if board.selection.wire == i {
                        GOLD
                    } else {
                        AQUA
                    };
                    ui.painter().rect_filled(fill, 4., trace_color(ui, color));
                    ui.end_row();
                }
            });
    }
}

fn wire_controls(ui: &mut Ui, s: &mut Wire, index: usize) {
    ui.add(
        DragValue::new(&mut s.note)
            .range(0..=100)
            .speed(0.12)
            .custom_formatter(|n, _| tuner::label(n as i32))
            .custom_parser(model::parse_note),
    )
    .on_hover_text("Drag by semitones or enter a note with octave (F#2, Bb1) or MIDI number");
    ui.add(DragValue::new(&mut s.cents).range(-99..=99).speed(0.5));
    ui.add(
        DragValue::new(&mut s.gauge)
            .range(5.0..=200.)
            .speed(0.2)
            .custom_formatter(|v, _| format!("{:.4}", v / 1000.))
            .custom_parser(|s| {
                s.trim()
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .map(|v| if v < 1. { 1000. * v } else { v })
            }),
    )
    .on_hover_text("Diameter in inches. Enter 0.046 or 46 for a .046 string");
    use model::Wrap::*;
    egui::ComboBox::from_id_salt(("wrap", index))
        .width(90.)
        .selected_text(format!("{:?}", s.wrap))
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut s.wrap, Plain, "Plain");
            ui.selectable_value(&mut s.wrap, Round, "Round");
            ui.selectable_value(&mut s.wrap, Flats, "Flats");
        })
        .response
        .on_hover_text("Plain steel, nickel roundwound or stainless flatwound");
}

pub fn tuning(ui: &mut Ui, n: &mut Neck) {
    let standard = n.layout.strings();
    let mut presets = vec![
        ("Standard", vec![0; 8]),
        ("Drop lowest", vec![-2]),
        ("Half step down", vec![-1; 8]),
        ("Whole step down", vec![-2; 8]),
    ];
    if !n.layout.bass && n.layout.courses() == 6 {
        presets.extend([
            ("DADGAD", vec![-2, 0, 0, 0, -2, -2]),
            ("Open G", vec![-2, -2, 0, 0, 0, -2]),
            ("Open D", vec![-2, 0, 0, -1, -2, -2]),
        ]);
    }
    let partners = n.layout.partners();
    let note = |d: &[i32], i: usize| standard[i].note + d.get(i / partners).copied().unwrap_or(0);
    let name = presets
        .iter()
        .find(|(_, d)| {
            n.wires
                .iter()
                .enumerate()
                .all(|(i, s)| s.note == note(d, i) && s.cents == 0)
        })
        .map_or("Custom", |p| p.0);
    egui::ComboBox::from_id_salt("open-tuning")
        .width(145.)
        .selected_text(name)
        .show_ui(ui, |ui| {
            for (title, d) in presets {
                if ui.selectable_label(title == name, title).clicked() {
                    for (i, s) in n.wires.iter_mut().enumerate() {
                        s.note = note(&d, i);
                        s.cents = 0;
                    }
                }
            }
        })
        .response
        .on_hover_text("Replace open pitches while keeping gauges and scale lengths");
}
