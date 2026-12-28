//! Driver levels, discrete cooling states and trigger selection.
use super::{Document, Focus, Kind, Telemetry, Ui, WorkbenchColors, visual};
use crate::system::{
    model::{Fact, Value},
    strip::{draw_fields, map_panel},
};
use egui::{Align2, FontId, Rect, Sense, StrokeKind, pos2, vec2};

struct Level<'a> {
    label: &'static str,
    fact: &'a Fact,
    maximum: &'a Fact,
    current: u64,
    last: u64,
}

impl Level<'_> {
    fn draw(&self, ui: &Ui, bounds: Rect, c: WorkbenchColors) {
        let (current, last) = (self.current, self.last);
        let p = ui
            .painter()
            .with_clip_rect(bounds.intersect(ui.clip_rect()));
        let width = bounds.width() / (last as f32 + 1.0);
        if width >= 9.0 && last < 32 {
            for level in 0..=last {
                let left = bounds.left() + width * level as f32;
                let rect = Rect::from_x_y_ranges(left + 1.5..=left + width - 1.5, bounds.y_range());
                let selected = level == current;
                let (background, text) = if selected {
                    (c.accent, c.panel)
                } else {
                    (c.recessed, c.text_secondary)
                };
                p.rect_filled(rect, 3.0, background);
                if selected {
                    p.rect_stroke(rect, 3.0, (1.0, c.text_primary), StrokeKind::Inside);
                }
                if width >= 26.0 && bounds.height() >= 18.0 {
                    p.text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        if width >= 89.0 && last == 1 && self.fact.source.ends_with("brightness") {
                            ["0 · Off", "1 · On"][level as usize].to_owned()
                        } else {
                            level.to_string()
                        },
                        FontId::monospace(13.0),
                        text,
                    );
                }
            }
        } else {
            let bar = bounds.shrink2(vec2(6.0, bounds.height() * 0.33));
            if !bar.is_positive() {
                return;
            }
            let x = bar.left() + bar.width() * (current as f64 / last as f64) as f32;
            p.rect_filled(bar, 4.0, c.recessed);
            p.circle_filled(pos2(x, bar.center().y), 5.0, c.accent);
        }
    }

    fn reading(&self, cooling: bool) -> String {
        if cooling {
            format!("{} / {}", self.current, self.last)
        } else if self.last == 1 {
            if self.current == 0 {
                "Off · 0 / 1"
            } else {
                "On · 1 / 1"
            }
            .into()
        } else {
            let percent = crate::system::overview::readouts::percentage(
                self.current as f64 / self.last as f64,
            );
            format!("{} / {}  ·  {percent}", self.current, self.last)
        }
    }
}

pub(super) struct Levels<'a> {
    rows: Vec<Level<'a>>,
    cooling: bool,
    trigger: Option<&'a Fact>,
    kind: Option<&'a Fact>,
}

impl<'a> Levels<'a> {
    pub(super) fn read(doc: &'a Document, data: &Telemetry) -> Option<Self> {
        let labels: &[(&str, &str)] = match data.kind {
            Kind::Thermal => &[("cur_state", "Current state")],
            Kind::Led => &[("brightness", "Reported LED brightness")],
            Kind::Backlight => &[
                ("brightness", "Requested brightness"),
                ("actual_brightness", "Actual brightness"),
            ],
            _ => return None,
        };
        let cooling = matches!(data.kind, Kind::Thermal);
        let get = |name| doc.observed_attribute(&data.root, name);
        let maximum = get(if cooling {
            "max_state"
        } else {
            "max_brightness"
        })?;
        let last = maximum.unsigned_value().filter(|n| *n > 0)?;
        let rows: Vec<_> = labels
            .iter()
            .filter_map(|&(key, label)| {
                let fact =
                    get(key).filter(|f| f.observed_generation == maximum.observed_generation)?;
                let current = fact.unsigned_value().filter(|n| *n <= last)?;
                Some(Level {
                    label,
                    fact,
                    maximum,
                    current,
                    last,
                })
            })
            .collect();
        if rows.is_empty() {
            return None;
        }
        Some(Self {
            rows,
            cooling,
            trigger: get("trigger"),
            kind: get("type"),
        })
    }

    pub(super) fn strip(&self, ui: &mut Ui, rect: Rect, c: WorkbenchColors) {
        map_panel(ui, rect, c, None);
        let body = rect.shrink2(vec2(7.0, 2.0));
        let first = &self.rows[0];
        let mut fields = vec![(first.label, first.reading(self.cooling), c.text_primary)];
        if let Some(actual) = self.rows.get(1) {
            fields.push((actual.label, actual.reading(false), c.text_primary));
        } else if let Some(trigger) = self.trigger {
            fields.push((
                "Selected trigger",
                trigger.current_value().to_owned(),
                c.text_primary,
            ));
        }
        if body.width() > 215.0 && self.rows.len() == 1 {
            let (labels, scale) =
                body.split_left_right_at_fraction(if fields.len() == 1 { 0.29 } else { 0.61 });
            let stage = scale.shrink2(vec2(3.0, 6.0));
            first.draw(ui, stage, c);
            draw_fields(ui, labels, &fields, c);
        } else {
            draw_fields(ui, body, &fields, c);
        }
    }

    pub(super) fn inspector(&self, ui: &mut Ui, c: WorkbenchColors, focus: &mut Focus) {
        for row in &self.rows {
            ui.horizontal_wrapped(|ui| {
                ui.strong(row.label);
                ui.heading(row.reading(self.cooling));
                if ui
                    .small_button("Show field")
                    .on_hover_text(row.fact.source.to_string_lossy())
                    .clicked()
                {
                    focus.query = row.fact.label.clone();
                }
            });
            let (rect, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
            row.draw(ui, rect, c);
        }
        let first = &self.rows[0];
        let maximum = if self.cooling {
            "Maximum state"
        } else {
            "Maximum brightness"
        };
        let mut facts = vec![(
            maximum,
            first.maximum.display_value(),
            first.maximum.label.as_str(),
        )];
        if let Some(kind) = self.kind {
            facts.push(("Device type", kind.display_value(), kind.label.as_str()));
        }
        if let Some(trigger) = self.trigger {
            facts.push((
                "Selected trigger",
                trigger.current_value(),
                trigger.label.as_str(),
            ));
        }
        visual::metrics(ui, c, focus, &facts);
        if let Some(Value::Selection { available, .. }) =
            self.trigger.and_then(|t| t.semantic.as_ref())
        {
            ui.collapsing(
                format!("Trigger/choices · {} available", available.len()),
                |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for choice in available {
                            if self
                                .trigger
                                .is_some_and(|fact| fact.current_value() == choice)
                            {
                                ui.colored_label(c.accent, choice);
                            } else {
                                ui.label(choice);
                            }
                        }
                    });
                },
            );
        }
        if self.cooling {
            ui.weak("Ordinal cooling state. Each numbered position is a driver setting. Fan speed requires a separate sensor.");
        } else {
            ui.weak("The driver reports brightness in levels. Light output can vary, and the readings are collected in sequence.");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::{
        attributes::Context,
        collector::{Reads, registered_fixture},
        telemetry,
    };

    fn level_fixture(subsystem: &str, name: &str, values: &[(&str, &str)]) -> Document {
        let (_temp, root, mut reads, mut doc) = registered_fixture(subsystem, name, values);
        telemetry::collect(&mut doc, &root, &Context::discover(&root), &mut reads);
        doc
    }

    #[test]
    fn binary_strip_separates_level_from_active_trigger_and_hides_the_choice_list() {
        let doc = level_fixture(
            "leds",
            "input0::capslock",
            &[
                ("brightness", "0"),
                ("max_brightness", "1"),
                ("trigger", "other-choice [kbd-capslock] timer"),
            ],
        );
        let data = doc.telemetry.as_ref().unwrap();
        let levels = Levels::read(&doc, data).unwrap();
        for frame in
            crate::system::overview::testing::strips([45., 213., 756.], |ui, rect, c, _| {
                levels.strip(ui, rect, c)
            })
        {
            let rendered = frame.labels.concat();
            assert!(!rendered.contains("other-choice"));
            if frame.rect.width() > 700. {
                assert!(rendered.contains("Off · 0 / 1"));
                assert!(rendered.contains("kbd-capslock"));
            }
        }
    }

    #[test]
    fn failed_level_references_leave_raw_readings_and_no_stale_trigger_in_the_strip() {
        let (_temp, root, mut reads, mut old) = registered_fixture(
            "leds",
            "test-led",
            &[
                ("brightness", "20"),
                ("max_brightness", "100"),
                ("trigger", "none [timer]"),
            ],
        );
        let mut doc = old.clone();
        let context = Context::discover(&root);
        telemetry::collect(&mut old, &root, &context, &mut reads);
        let mut next = Reads::fixture([(root.join("brightness"), b"25".to_vec())].into());
        telemetry::collect(&mut doc, &root, &context, &mut next);
        doc.retain_failed_values(&old);
        assert!(telemetry::named(&doc, &root, "trigger").unwrap().retained);
        let rebuilt = telemetry::assemble(&doc, Kind::Led, &root).unwrap();
        assert_eq!(rebuilt.summary, "test-led · Reported: 25");
        let row = &rebuilt.series[0];
        assert_eq!(row.current.display, "25");
        assert!(row.range.is_none());
        assert!(row.markers[0].retained);
        assert!(!row.notes.iter().any(|s| s.contains("timer")));
        for frame in
            crate::system::overview::testing::strips([98., 284., 740.], |ui, rect, c, p| {
                telemetry::paint(ui, rect, &rebuilt, c, p, &doc);
            })
        {
            let text = frame.labels.concat();
            assert!(
                text.contains("25") && !text.contains('%') && !text.contains("timer"),
                "{text}"
            );
        }
    }

    #[test]
    fn a_missing_or_incompatible_maximum_cannot_define_discrete_states() {
        let mut doc = level_fixture(
            "thermal",
            "cooling_device12",
            &[("cur_state", "2"), ("max_state", "5")],
        );
        let data = doc.telemetry.as_ref().unwrap();
        let levels = Levels::read(&doc, data).unwrap();
        assert_eq!(levels.rows[0].reading(true), "2 / 5");
        let maximum = doc
            .facts
            .iter()
            .position(|fact| fact.source.ends_with("max_state"))
            .unwrap();
        doc.facts[maximum].retained = true;
        assert!(Levels::read(&doc, data).is_none());
        doc.facts[maximum].retained = false;
        doc.facts[maximum].observed_generation = Some(2);
        assert!(Levels::read(&doc, data).is_none());
        doc.facts[maximum].observed_generation = None;
        doc.facts[maximum].semantic = Some(Value::Integer(1));
        assert!(Levels::read(&doc, data).is_none());
    }
}
