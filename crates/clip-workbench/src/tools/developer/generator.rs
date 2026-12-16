//! User-defined records and the smaller, single-column generators share one
//! deterministic row count and seed. Formats only change the serialization.
mod fields;
mod model;

use super::*;
use crate::tools::view::number_size;
use crate::tools::{history, layout};
use fields::Builder;
use model::{Format, Output, Schema};
use rand::{Rng, SeedableRng, rngs::StdRng, seq::IndexedRandom};

#[derive(Clone, PartialEq)]
struct Config {
    schema: Schema,
    first: i64,
    step: i64,
    mode: usize,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            schema: Schema::default(),
            first: 1,
            step: 1,
            mode: 0,
        }
    }
}

#[derive(Default)]
pub(super) struct Generator {
    settings: Config,
    builder: Builder,
    undo: egui::util::undoer::Undoer<Config>,
    output: Cache<Schema, Output>,
    plain: Cache<Config, String>,
    raw: bool,
}
impl Generator {
    pub(super) fn show(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            let mode = self.settings.mode;
            controls(
                ui,
                &mut self.settings.mode,
                &["Table", "Sequence", "Random numbers", "Lorem ipsum"],
            );
            ui.separator();
            if self.settings.mode == 0 {
                counts(ui, &mut self.settings.schema, false, true);
                ui.separator();
            }
            if history(ui, &mut self.undo, &mut self.settings) || mode != self.settings.mode {
                self.builder = Builder::default();
                self.output.cancel();
                self.plain.cancel();
            }
        });
        ui.separator();
        if self.settings.mode == 0 {
            layout::panes(
                ui,
                ui.available_height(),
                (ui.available_width() * 0.41).clamp(384., 715.),
                |left, right| {
                    self.builder.show(left, &mut self.settings.schema.fields);
                    self.table(right);
                },
            );
        } else {
            self.simple(ui);
        }
    }

    fn table(&mut self, ui: &mut Ui) {
        let schema = &mut self.settings.schema;
        let narrow = ui.available_width() < 550.;
        let action = ui
            .horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.raw, false, "Preview");
                ui.selectable_value(&mut self.raw, true, "Text");
                ui.separator();
                let label = schema.format.label();
                let mut formats = |ui: &mut Ui| {
                    for f in Format::ALL {
                        ui.selectable_value(&mut schema.format, f, f.label());
                    }
                };
                if narrow {
                    egui::ComboBox::from_id_salt("records-format")
                        .width(85.)
                        .selected_text(label)
                        .show_ui(ui, formats)
                        .response
                        .accessible_name("Output format");
                } else {
                    formats(ui);
                }
                ui.separator();
                let action = ui
                    .allocate_space(egui::vec2(116., ui.spacing().interact_size.y))
                    .1;
                if schema.format == Format::Sql {
                    ui.allocate_ui_with_layout(
                        egui::vec2(216., ui.spacing().interact_size.y),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            let label = ui.label("Table");
                            ui.add(
                                TextEdit::singleline(&mut schema.table)
                                    .desired_width(146.)
                                    .char_limit(128),
                            )
                            .labelled_by(label.id);
                        },
                    );
                }
                action
            })
            .inner;
        ui.separator();
        if schema.fields.is_empty() {
            self.output.cancel();
            ui.add_space(15.);
            ui.weak("Add a field to preview your rows here.");
            return;
        }
        let immediate = schema.rows * schema.fields.len() <= 512;
        let result = self
            .output
            .get(ui, immediate, schema.clone(), model::generate);
        let Some(result) = result else {
            if self.output.is_pending() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.weak("Generating rows…");
                });
            }
            return;
        };
        let mut copy_ui = ui.new_child(egui::UiBuilder::new().max_rect(action));
        copy(
            &mut copy_ui,
            &format!("Copy {}", schema.format.label()),
            &result.text,
        );
        if self.raw {
            code(ui, &result.text, ui.available_height());
        } else {
            let reveal = self
                .builder
                .pending_column
                .take()
                .and_then(|id| schema.fields.iter().position(|field| field.id == id));
            view::grid(
                ui,
                &result.names,
                &result.rows.iter().collect::<Vec<_>>(),
                reveal,
            );
        }
    }

    fn simple(&mut self, ui: &mut Ui) {
        let cfg = &mut self.settings;
        ui.horizontal_wrapped(|ui| {
            counts(ui, &mut cfg.schema, cfg.mode == 3, cfg.mode != 1);
            if cfg.mode == 1 {
                let label = ui.label("Start");
                ui.add(egui::DragValue::new(&mut cfg.first).min_size(number_size(ui, "−888888")))
                    .labelled_by(label.id);
                let label = ui.label("Step");
                ui.add(egui::DragValue::new(&mut cfg.step).min_size(number_size(ui, "−888888")))
                    .labelled_by(label.id);
            }
        });
        if let Some(text) = self.plain.get(ui, false, cfg.clone(), Config::plain_text) {
            ui.horizontal(|ui| {
                copy(ui, "Copy output", text);
                ui.weak(format!("{} bytes", text.len()));
            });
            code(ui, text, ui.available_height());
        }
    }
}

fn counts(ui: &mut Ui, schema: &mut Schema, paragraphs: bool, seed: bool) {
    let label = ui.label(if paragraphs { "Paragraphs" } else { "Rows" });
    ui.add(
        egui::DragValue::new(&mut schema.rows)
            .min_size(number_size(ui, "8888"))
            .range(1..=5000),
    )
    .labelled_by(label.id);
    if seed {
        let label = ui.label("Seed");
        ui.add(
            egui::DragValue::new(&mut schema.seed)
                .min_size(number_size(ui, "8888888888"))
                .range(0..=u32::MAX as u64),
        )
        .labelled_by(label.id)
        .on_hover_text("Reuse a seed to reproduce the same output");
        if ui.button("Shuffle").clicked() {
            schema.seed = u64::from(rand::random::<u32>());
        }
    }
}

impl Config {
    fn plain_text(self, cancel: &AtomicBool) -> Result<String> {
        let mut rng = StdRng::seed_from_u64(self.schema.seed);
        let separator = if self.mode == 3 { "\n\n" } else { "\n" };
        let mut text = String::new();
        for i in 0..self.schema.rows {
            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            if i > 0 {
                text.push_str(separator);
            }
            text.push_str(&match self.mode {
                1 => (i128::from(self.first) + i128::from(self.step) * i as i128).to_string(),
                2 => rng.random::<f64>().to_string(),
                _ => lorem_paragraph(&mut rng, i == 0),
            });
        }
        Ok(text)
    }
}

fn lorem_paragraph(rng: &mut StdRng, first: bool) -> String {
    const STARTS: &[&str] = &[
        "Sed posuere urna",
        "Integer cursus",
        "Praesent tincidunt",
        "Fusce elementum ante",
        "Aenean tempor",
        "Donec mattis",
        "Curabitur rhoncus",
        "Vestibulum tristique",
        "Aliquam interdum magna",
        "Maecenas porttitor",
        "Phasellus ornare",
        "Proin fermentum dolor",
        "Pellentesque tincidunt, lorem vel blandit gravida,",
        "Nunc dignissim",
        "Cras imperdiet",
        "Vivamus euismod",
        "Quisque lobortis nisl",
        "Nam varius",
        "Etiam luctus lectus",
        "Suspendisse condimentum",
        "Morbi convallis",
        "Duis ultricies",
        "Sed pulvinar sapien",
        "Mauris accumsan",
    ];
    const ENDS: &[&str] = &[
        "vel justo pretium, ac tempus ligula consequat.",
        "erat in sem pharetra, vitae consequat arcu dapibus.",
        "id est a libero consequat gravida.",
        "vitae neque euismod scelerisque.",
        "quis risus at felis aliquam vulputate.",
        "eget tortor sed lorem commodo fringilla.",
        "in massa non enim suscipit luctus.",
        "augue vel sapien dignissim, nec malesuada metus ultricies.",
        "quam a dolor tincidunt sagittis.",
        "a mi non turpis volutpat interdum.",
        "at tellus ut sem malesuada blandit.",
        "sit amet nisl at justo vehicula finibus.",
        "ut est nec diam aliquet volutpat.",
        "sed ligula nec augue bibendum placerat.",
        "nibh in urna egestas, non tincidunt purus varius.",
        "ac ipsum et nisi dictum consectetur.",
        "nec lacus eu nulla iaculis ornare.",
        "ex sed enim ullamcorper auctor.",
        "ante in eros semper, ut eleifend ex aliquet.",
        "mauris vel nisi pellentesque rutrum.",
        "non tortor eget orci faucibus sodales.",
        "suscipit libero, eget luctus erat mollis in.",
        "metus at velit sodales venenatis.",
        "dui sit amet odio mollis, quis imperdiet ligula tempus.",
    ];

    // Sample both halves without replacement within a paragraph. Consuming
    // only this paragraph's draws keeps the prefix stable as the count grows.
    let count = rng.random_range(3..=6);
    let starts = STARTS.choose_multiple(rng, count);
    let ends = ENDS.choose_multiple(rng, count);
    let mut text = String::with_capacity(count * 72);
    if first {
        text.push_str("Lorem ipsum dolor sit amet, consectetur adipiscing elit.");
    }
    for (start, end) in starts.zip(ends) {
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(start);
        text.push(' ');
        text.push_str(end);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lorem_adds_varied_paragraphs_without_rewriting_the_previous_ones() {
        let mut config = Config {
            mode: 3,
            ..Config::default()
        };
        config.schema.rows = 3;
        let short = config.clone().plain_text(&AtomicBool::new(false)).unwrap();
        assert!(short.starts_with("Lorem ipsum dolor sit amet, consectetur adipiscing elit."));
        assert_eq!(short.split("\n\n").count(), 3);
        assert_eq!(
            short,
            config.clone().plain_text(&AtomicBool::new(false)).unwrap()
        );

        config.schema.rows = 5000;
        let long = config.clone().plain_text(&AtomicBool::new(false)).unwrap();
        assert!(long.strip_prefix(&short).unwrap().starts_with("\n\n"));
        let paragraphs: Vec<_> = long.split("\n\n").collect();
        assert_eq!(paragraphs.len(), 5000);
        assert!(
            paragraphs
                .iter()
                .all(|p| p.ends_with('.') && !p.contains('\n'))
        );
        assert_eq!(
            paragraphs
                .iter()
                .collect::<std::collections::HashSet<_>>()
                .len(),
            5000
        );

        config.schema.rows = 3;
        config.schema.seed += 1;
        assert_ne!(
            config.clone().plain_text(&AtomicBool::new(false)).unwrap(),
            short
        );
    }
}
