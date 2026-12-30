//! The reader and comparison use the same metric selection and ranking.
use clip_file_formats::inspection::profile::{Metric, Profile, Total};
use egui::{RichText, Ui};
use egui_extras::{Column, TableBuilder};
use std::sync::Arc;

#[derive(Default)]
pub(super) struct View {
    hotspots: bool,
    metric: usize,
    alternate: bool,
    query: String,
    rows: Option<Vec<Row>>,
}

struct Row {
    name: Arc<str>,
    a: Option<f64>,
    b: Option<f64>,
}

impl Row {
    fn change(&self) -> f64 {
        self.b.unwrap_or_default() - self.a.unwrap_or_default()
    }
}

fn measure(metric: &Metric, total: &Total, alternate: bool) -> f64 {
    if !alternate {
        total.value
    } else if metric.sampled {
        total.inclusive
    } else {
        total.value / total.count.max(1) as f64
    }
}

// Equal names can have unrelated dimensions (e.g. bytes and objects). Only
// offer comparisons for the same measure in the same recorded unit.
fn matching<'a>(metric: &Metric, other: &'a Profile) -> Option<&'a Metric> {
    other.metrics.iter().find(|m| m.compatible(metric))
}

fn rank(a: &Metric, b: Option<&Metric>, alternate: bool, query: &str) -> Vec<Row> {
    let needle = query.trim().to_lowercase();
    let from_b = b
        .into_iter()
        .flat_map(|m| m.entries.keys())
        .filter(|k| !a.entries.contains_key(*k));
    let mut rows: Vec<_> = a
        .entries
        .keys()
        .chain(from_b)
        .filter(|name| needle.is_empty() || name.to_lowercase().contains(&needle))
        .map(|name| Row {
            name: name.clone(),
            a: a.entries.get(name).map(|t| measure(a, t, alternate)),
            b: b.and_then(|m| m.entries.get(name))
                .map(|t| measure(a, t, alternate)),
        })
        .collect();
    rows.sort_by(|x, y| {
        y.change()
            .abs()
            .total_cmp(&x.change().abs())
            .then(x.name.cmp(&y.name))
    });
    rows
}

impl View {
    pub(super) fn inspect(&mut self, ui: &mut Ui, profile: &Profile, limited: bool) -> bool {
        ui.horizontal_wrapped(|ui| {
            let label = if profile.sampled() {
                "Flame graph"
            } else {
                "Timeline"
            };
            clip_ui::buttons::choice(ui, &mut self.hotspots, false, label);
            clip_ui::buttons::choice(ui, &mut self.hotspots, true, "Hotspots");
            if !self.hotspots && profile.sampled() {
                ui.weak("Width shows sample weight. Select a frame to inspect its stack.");
            }
        });
        if self.hotspots {
            self.show(ui, profile, None, limited);
        }
        self.hotspots
    }

    pub(super) fn show(&mut self, ui: &mut Ui, a: &Profile, b: Option<&Profile>, limited: bool) {
        let common = |m: &Metric| b.is_none_or(|p| matching(m, p).is_some());
        let Some(first) = a.metrics.iter().position(common) else {
            ui.label("These captures have no matching measurements and units. Compare their decoded fields instead.");
            return;
        };
        let previous = (self.metric, self.alternate);
        if !common(&a.metrics[self.metric]) {
            self.metric = first;
        }
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("metric")
                .selected_text(a.metrics[self.metric].title())
                .show_ui(ui, |ui| {
                    for (i, m) in a.metrics.iter().enumerate().filter(|(_, m)| common(m)) {
                        ui.selectable_value(&mut self.metric, i, m.title());
                    }
                });
            let m = &a.metrics[self.metric];
            if m.sampled || m.unit != "count" {
                let labels = if m.sampled {
                    ["Self", "Inclusive"]
                } else {
                    ["Total", "Mean per event"]
                };
                clip_ui::buttons::choice(ui, &mut self.alternate, false, labels[0]);
                clip_ui::buttons::choice(ui, &mut self.alternate, true, labels[1]);
            } else {
                self.alternate = false;
            }
            if ui
                .add(
                    egui::TextEdit::singleline(&mut self.query)
                        .hint_text("Filter by name")
                        .desired_width(195.),
                )
                .changed()
            {
                self.rows = None;
            }
        });
        if previous != (self.metric, self.alternate) {
            self.rows = None;
        }
        let metric = &a.metrics[self.metric];
        if limited {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Partial capture. Some events or frames are missing.",
            );
        }
        let rows = self.rows.get_or_insert_with(|| {
            rank(
                metric,
                b.and_then(|p| matching(metric, p)),
                self.alternate,
                &self.query,
            )
        });
        let hint = match (metric.sampled, self.alternate) {
            (true, true) => "Includes callees. Recursive frames count once per sample.",
            (true, false) => "Only the innermost frame gets the sample weight.",
            (false, _) if metric.unit == "count" => "Number of recorded events by name.",
            (false, true) => "Average duration of timed events with the same name.",
            _ => "Sum of recorded durations. Nested events can overlap.",
        };
        ui.weak(format!("{} names · {hint}", rows.len()));
        if b.is_some() {
            ui.weak(
                "Largest absolute changes first. Compare similar workloads and capture lengths.",
            );
        }
        table(ui, rows, b.is_some());
    }
}

fn number(value: f64) -> String {
    if value.fract() == 0. {
        format!("{value:.0}")
    } else if value.abs() < 0.001 {
        format!("{value:.3e}")
    } else {
        format!("{value:.3}")
    }
}

fn table(ui: &mut Ui, rows: &[Row], compare: bool) {
    let headers: &[&str] = if compare {
        &["A", "B", "B − A", "Change"]
    } else {
        &["Value", "Relative to peak"]
    };
    let width = (ui.available_width() / (headers.len() + 2) as f32).clamp(72., 155.);
    let peak = rows
        .first()
        .map_or(0., |r| r.change().abs())
        .max(f64::MIN_POSITIVE);
    let table = TableBuilder::new(ui)
        .striped(true)
        .resizable(true)
        .column(Column::remainder().at_least(100.).clip(true))
        .columns(Column::initial(width).clip(true), headers.len());
    table
        .header(24., |mut row| {
            row.col(|ui| {
                ui.strong("Name");
            });
            for title in headers {
                row.col(|ui| {
                    ui.strong(*title);
                });
            }
        })
        .body(|body| {
            body.rows(23., rows.len(), |mut row| {
                let item = &rows[row.index()];
                row.col(|ui| {
                    ui.add(egui::Label::new(&*item.name).truncate())
                        .on_hover_text(&*item.name);
                });
                for value in [item.a, item.b].iter().take(if compare { 2 } else { 1 }) {
                    row.col(|ui| {
                        ui.monospace(value.map_or_else(|| "—".into(), number));
                    });
                }
                if compare {
                    row.col(|ui| {
                        let delta = item.change();
                        let value = if delta > 0. {
                            format!("+{}", number(delta))
                        } else {
                            number(delta)
                        };
                        ui.label(RichText::new(value).monospace().strong());
                    });
                    row.col(|ui| {
                        let label = match (item.a, item.b) {
                            (None, _) => "New".into(),
                            (_, None) => "Absent".into(),
                            (Some(a), _) if a > 0. => format!("{:+.1}%", item.change() / a * 100.),
                            _ => "—".into(),
                        };
                        ui.monospace(label);
                    });
                } else {
                    row.col(|ui| {
                        ui.add(
                            egui::ProgressBar::new((item.change().abs() / peak) as f32)
                                .desired_height(8.),
                        );
                    });
                }
            })
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    fn metric(unit: &str, items: &[(&str, f64, u64)]) -> Metric {
        Metric {
            name: "duration".into(),
            unit: unit.into(),
            sampled: false,
            entries: items
                .iter()
                .map(|&(key, value, count)| {
                    (
                        key.into(),
                        Total {
                            value,
                            count,
                            ..Default::default()
                        },
                    )
                })
                .collect(),
        }
    }
    #[test]
    fn changed_means_unmatched_events_and_units_are_distinct() {
        let a = metric("ns", &[("old", 50., 1), ("resize", 60., 2)]);
        let b = metric("ns", &[("new", 35., 1), ("resize", 100., 10)]);
        let rows = rank(&a, Some(&b), false, "");
        assert_eq!(rows[0].name.as_ref(), "old");
        assert_eq!(rows[0].b, None);
        assert_eq!(rows[1].change(), 40.);
        assert_eq!(rows[2].a, None);
        assert_eq!(rank(&a, Some(&b), true, "SIZE")[0].change(), -20.);
        let other = Profile {
            metrics: vec![metric("ms", &[])],
        };
        assert!(matching(&a, &other).is_none());
    }
}
