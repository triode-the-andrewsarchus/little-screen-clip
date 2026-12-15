use super::*;
use egui::DragValue;

#[derive(Clone, Copy, Default, PartialEq, serde::Serialize, serde::Deserialize)]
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
                    .min_size(number_size(ui, "8888.8"))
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
            ui.add(
                DragValue::new(&mut n.neutral)
                    .min_size(number_size(ui, "88"))
                    .range(0..=24),
            );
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
        let bar_width = (width - 710.).max(90.);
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
                        "{:7.2} {}",
                        self.length(lengths[i]),
                        if self.mm { "mm" } else { "in" }
                    ));
                    let force = s.pounds(n.layout.bass, lengths[i], reference);
                    ui.monospace(format!("{:>9}", self.force(force)));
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
            .min_size(number_size(ui, "C♯−1"))
            .range(0..=100)
            .speed(0.12)
            .custom_formatter(|n, _| tuner::label(n as i32))
            .custom_parser(model::parse_note),
    )
    .on_hover_text("Drag by semitones or enter a note with octave (F#2, Bb1) or MIDI number");
    ui.add(
        DragValue::new(&mut s.cents)
            .min_size(number_size(ui, "−88"))
            .range(-99..=99)
            .speed(0.5),
    );
    ui.add(
        DragValue::new(&mut s.gauge)
            .min_size(number_size(ui, "0.8888"))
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

// Low to high. The two leftmost entries extend the six-course voicing
// downward for eight- and seven-string instruments.
const GUITAR: [(&str, [i32; 8]); 17] = [
    ("All 4ths down", [29, 34, 39, 44, 49, 54, 59, 64]),
    ("All 4ths up", [30, 35, 40, 45, 50, 55, 60, 65]),
    ("All 5ths", [22, 29, 36, 43, 50, 57, 64, 71]),
    ("M3 · Major thirds", [32, 36, 40, 44, 48, 52, 56, 60]),
    ("DADGAD", [26, 33, 38, 45, 50, 55, 57, 62]),
    ("Open C", [28, 31, 36, 43, 48, 55, 60, 64]),
    ("Open C# / Db", [29, 32, 37, 44, 49, 56, 61, 65]),
    ("Open D", [26, 33, 38, 45, 50, 54, 57, 62]),
    ("Open D# / Eb", [27, 34, 39, 46, 51, 55, 58, 63]),
    ("Open E", [28, 35, 40, 47, 52, 56, 59, 64]),
    ("Open F", [29, 36, 41, 45, 48, 53, 60, 65]),
    ("Open F# / Gb", [25, 30, 37, 42, 49, 54, 58, 61]),
    ("Open G", [26, 31, 38, 43, 50, 55, 59, 62]),
    ("Open G# / Ab", [27, 32, 39, 44, 51, 56, 60, 63]),
    ("Open A", [28, 33, 40, 45, 52, 57, 61, 64]),
    ("Open A# / Bb", [29, 34, 41, 46, 53, 58, 62, 65]),
    ("Open B", [30, 35, 42, 47, 51, 54, 59, 63]),
];

fn tunings(layout: Layout) -> Vec<(&'static str, Vec<i32>)> {
    let standard = layout.strings();
    let notes: Vec<_> = standard.iter().map(|s| s.note).collect();
    let mut drop = notes.clone();
    for note in &mut drop[..layout.partners()] {
        *note -= 2;
    }
    let lower = |steps: i32| notes.iter().map(|n| n - steps).collect();
    let mut presets = vec![
        ("Standard", notes.clone()),
        ("Drop lowest", drop),
        ("Half step down", lower(1)),
        ("Whole step down", lower(2)),
    ];
    if !layout.bass {
        for (name, pitches) in GUITAR {
            let offsets = pitches[8 - layout.courses()..]
                .iter()
                .zip(notes.chunks(layout.partners()));
            let tuning = offsets
                .flat_map(|(root, course)| course.iter().map(move |n| root + (n - course[0])))
                .collect();
            presets.push((name, tuning));
        }
    }
    presets
}

pub fn tuning(ui: &mut Ui, n: &mut Neck) {
    let presets = tunings(n.layout);
    let name = presets
        .iter()
        .find(|(_, notes)| {
            n.wires
                .iter()
                .zip(notes)
                .all(|(s, n)| s.note == *n && s.cents == 0)
        })
        .map_or("Custom", |p| p.0);
    let response = egui::ComboBox::from_id_salt("open-tuning")
        .width(150.)
        .height(490.)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .selected_text(name)
        .show_ui(ui, |ui| {
            ui.spacing_mut().interact_size.y = 25.;
            ui.spacing_mut().button_padding = vec2(8., 3.);
            ui.spacing_mut().item_spacing.y = 3.;
            let key = ui.scope_id().with("open-major");
            let mut major = false;
            if !n.layout.bass {
                // Reserve room for either group when the popup is first sized.
                ui.set_min_height(374.);
                major = ui
                    .data(|d| d.get_temp(key))
                    .unwrap_or_else(|| name.starts_with("Open "));
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut major, false, "Standard & alternate");
                    ui.selectable_value(&mut major, true, "Open major");
                });
                ui.data_mut(|d| d.insert_temp(key, major));
                if !major {
                    ui.spacing_mut().item_spacing.y = 8.;
                    ui.spacing_mut().interact_size.y = 28.;
                }
                ui.separator();
            }
            for (title, notes) in presets
                .into_iter()
                .filter(|(title, _)| title.starts_with("Open ") == major)
            {
                if title == "All 4ths down" {
                    ui.separator();
                }
                let pitches = notes
                    .iter()
                    .step_by(n.layout.partners())
                    .map(|&pitch| tuner::label(pitch))
                    .collect::<Vec<_>>()
                    .join(" ");
                let text = RichText::new(format!("{title:<18} {pitches}")).monospace();
                if ui.selectable_label(title == name, text).clicked() {
                    for (s, note) in n.wires.iter_mut().zip(notes) {
                        s.note = note;
                        s.cents = 0;
                    }
                    ui.close();
                }
            }
        });
    response.response.on_hover_text("Low to high by course. Changes pitches and resets cents, keeping gauges and scale lengths.");
}

#[test]
fn guitar_intervals_directions_and_open_triads_include_all_courses() {
    for count in [6, 7, 8, 12] {
        let layout = Layout { bass: false, count };
        let presets = tunings(layout);
        let k = layout.partners();
        let standard = &presets[0].1;
        for (i, (_, notes)) in presets.iter().enumerate().skip(4) {
            assert_eq!(notes.len(), count);
            for (j, course) in notes.chunks(k).enumerate() {
                if k == 2 {
                    assert_eq!(course[1] - course[0], if j < 4 { 12 } else { 0 });
                }
            }
            let roots: Vec<_> = notes.iter().step_by(k).copied().collect();
            if i < 8 {
                assert!(roots.windows(2).all(|w| w[1] - w[0] == [5, 5, 7, 4][i - 4]));
            }
            if i == 4 {
                assert!(notes.iter().zip(standard).all(|(a, b)| a <= b));
            }
            if i == 5 {
                assert!(notes.iter().zip(standard).all(|(a, b)| a >= b));
            }
            if i >= 9 {
                let key = (i - 9) as i32;
                let intervals: std::collections::BTreeSet<_> =
                    roots.iter().map(|n| (n - key).rem_euclid(12)).collect();
                assert_eq!(intervals, [0, 4, 7].into());
            }
        }
        if count == 6 {
            assert_eq!(presets[6].1, [36, 43, 50, 57, 64, 71]);
            assert_eq!(presets[7].1, [40, 44, 48, 52, 56, 60]);
            assert_eq!(presets[8].1, [38, 45, 50, 55, 57, 62]);
        }
    }
}
