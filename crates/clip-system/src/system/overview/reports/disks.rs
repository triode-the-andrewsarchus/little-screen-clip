//! A disk and its partitions can describe the same requests. Show independent
//! rows and compare them on one scale, with no total across device layers.
use super::{Document, Focus, Ui, WorkbenchColors, format_size, visual};
use crate::system::{
    model::{BlockMetric, BlockRecord, IoSample},
    proc_reports::block,
    strip::{draw_fields, line},
};
use egui::{Rect, Sense, vec2};
use std::cmp::Reverse;

#[derive(Clone, Copy, PartialEq)]
enum Measure {
    Capacity,
    Totals,
    Rates,
}

impl Measure {
    fn amount(self, record: &BlockRecord) -> Option<(u64, u64)> {
        match (self, &record.metric) {
            (Self::Capacity, BlockMetric::Capacity(size)) => Some((*size, 0)),
            (Self::Totals, BlockMetric::Io(io)) => Some((io.read_bytes, io.written_bytes)),
            (Self::Rates, BlockMetric::Io(io)) => io.per_second,
            _ => None,
        }
    }

    fn format(self, n: u64) -> String {
        let size = format_size(n);
        if self == Self::Rates {
            format!("{size}/s")
        } else {
            size
        }
    }
}

fn measure(doc: &Document) -> Measure {
    if doc.path == std::path::Path::new(block::PARTITIONS) {
        Measure::Capacity
    } else if block::records(doc).any(|r| Measure::Rates.amount(r).is_some()) {
        Measure::Rates
    } else {
        Measure::Totals
    }
}

pub(super) fn strip(ui: &mut Ui, rect: Rect, doc: &Document, c: WorkbenchColors) -> bool {
    let mode = measure(doc);
    let Some(n) = doc.reading("Block rows") else {
        return false;
    };
    let mut cells = vec![("Device rows", n.to_owned(), c.text_primary)];
    for (name, value, key) in highlights(doc, mode) {
        cells.push((
            name,
            value,
            if key.is_empty() {
                c.text_secondary
            } else {
                c.accent
            },
        ));
    }
    draw_fields(ui, rect, &cells, c);
    true
}

fn highlights(doc: &Document, mode: Measure) -> Vec<(&'static str, String, String)> {
    let labels: &[_] = match mode {
        Measure::Capacity => &["Largest row"],
        Measure::Totals => &["Most read · total", "Most written · total"],
        Measure::Rates => &["Top read rate", "Top write rate"],
    };
    labels
        .iter()
        .enumerate()
        .filter_map(|(i, &label)| {
            let (row, value) = block::records(doc)
                .filter_map(|row| {
                    let (read, write) = mode.amount(row)?;
                    Some((row, [read, write][i]))
                })
                .max_by_key(|(_, value)| *value)?;
            let size = mode.format(value);
            if value == 0 {
                Some((label, size, String::new()))
            } else {
                Some((label, format!("{} · {size}", row.name), row.key()))
            }
        })
        .collect()
}

pub(super) fn inspector(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    let mut rows: Vec<_> = block::records(doc).collect();
    if rows.is_empty() {
        ui.label("No block rows available.");
        return;
    }
    visual::panel(ui, c, |ui| {
        let id = ui.make_persistent_id(("disk table", &doc.path, doc.generation));
        let (mut totals, mut ranked) = ui
            .data(|d| d.get_temp::<(bool, bool)>(id))
            .unwrap_or((false, true));
        let available = measure(doc);
        let capacity = available == Measure::Capacity;
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{} device rows", rows.len()));
            if !capacity {
                ui.add_enabled_ui(available == Measure::Rates, |ui| {
                    ui.selectable_value(&mut totals, false, "Throughput");
                });
                ui.selectable_value(&mut totals, true, "Counter totals");
            }
            ui.checkbox(
                &mut ranked,
                if capacity {
                    "Largest first"
                } else {
                    "Busiest first"
                },
            )
            .on_hover_text(if capacity {
                "Order by reported size"
            } else {
                "Order by read plus written bytes. Pause to hold the order while inspecting a row."
            });
        });
        ui.data_mut(|d| d.insert_temp(id, (totals, ranked)));
        let mode = if !capacity && totals {
            Measure::Totals
        } else {
            available
        };
        let leaders = highlights(doc, mode);
        let readings: Vec<_> = leaders
            .iter()
            .map(|(name, value, key)| (*name, value.as_str(), key.as_str()))
            .collect();
        visual::metrics(ui, c, focus, &readings);
        if ranked {
            rows.sort_by_key(|row| {
                Reverse(mode.amount(row).map(|(r, w)| u128::from(r) + u128::from(w)))
            });
        }
        let maximum = rows
            .iter()
            .filter_map(|row| mode.amount(row))
            .map(|(a, b)| a.max(b))
            .max()
            .unwrap_or(0);
        let key = match mode {
            Measure::Rates => "Read and write rates · last interval",
            Measure::Totals => "Cumulative bytes at this reading",
            Measure::Capacity => "Reported capacity",
        };
        ui.horizontal_wrapped(|ui| {
            ui.strong(key);
            if maximum > 0 {
                ui.weak(format!("Common scale  0 – {}", mode.format(maximum)));
            }
            if available == Measure::Totals && !totals {
                ui.weak("Waiting for comparable counters");
            }
        });
        ui.weak(doc.report_guide().unwrap_or_default());
        super::navigation(ui, doc, focus);
        ui.separator();
        for row in rows {
            ui.push_id(row.device, |ui| {
                row_ui(ui, doc, row, c, mode, maximum, focus);
            });
        }
    });
}

fn row_ui(
    ui: &mut Ui,
    doc: &Document,
    row: &BlockRecord,
    c: WorkbenchColors,
    mode: Measure,
    maximum: u64,
    focus: &mut Focus,
) {
    let available = ui.available_width();
    let wide = available > 700.0;
    let amount = mode.amount(row);
    ui.horizontal_wrapped(|ui| {
        ui.set_min_height(25.);
        let name_width = if wide {
            194.0
        } else {
            ui.available_width().min(160.0)
        };
        ui.allocate_ui(vec2(name_width, 22.0), |ui| {
            ui.set_width(name_width);
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
            focus.link(ui, doc, &row.sysfs(), &row.key());
        });
        if !wide && ui.small_button("Fields").clicked() {
            focus.query = row.key();
        }
        let width = if wide {
            available - name_width - 91.0
        } else {
            available
        };
        match &row.metric {
            BlockMetric::Capacity(size) => bar(ui, c, width, "Size", Some(*size), maximum, mode),
            BlockMetric::Io(io) => {
                let half = if wide { (width - 130.0) * 0.5 } else { width };
                bar(ui, c, half, "Read", amount.map(|a| a.0), maximum, mode);
                bar(ui, c, half, "Write", amount.map(|a| a.1), maximum, mode);
                let pending = format!("{} in flight", io.pending);
                if wide {
                    ui.add_sized(
                        vec2(108., 22.),
                        egui::Label::new(egui::RichText::new(&pending).weak()).truncate(),
                    )
                    .on_hover_text(pending);
                } else {
                    ui.weak(pending);
                }
            }
        }
        if wide && ui.small_button("Fields").clicked() {
            focus.query = row.key();
        }
    });
    if !wide {
        ui.separator();
    }
}

fn bar(
    ui: &mut Ui,
    c: WorkbenchColors,
    width: f32,
    name: &str,
    amount: Option<u64>,
    maximum: u64,
    mode: Measure,
) {
    let (bounds, _) = ui.allocate_exact_size(vec2(width, 23.0), Sense::hover());
    let (label, rest) = bounds.split_left_right_at_x(bounds.left() + 43.);
    let (track, value) = rest.split_left_right_at_x((rest.right() - 102.).max(rest.left()));
    line(ui, label, name, 12., c.text_secondary);
    if track.width() > 16. {
        let fraction = amount.unwrap_or_default() as f64 / maximum.max(1) as f64;
        super::super::proportion(ui.painter(), track.shrink2(vec2(4., 7.5)), fraction, c);
    }
    line(
        ui,
        value,
        &amount.map_or_else(|| "—".into(), |n| mode.format(n)),
        14.,
        c.text_primary,
    );
}

impl IoSample {
    pub(super) fn detail(&self, ui: &mut Ui, c: WorkbenchColors) {
        if let Some((r, w)) = self.per_second {
            ui.strong("Last interval");
            visual::measures(
                ui,
                c,
                &[
                    ("Read", r as f64, &Measure::Rates.format(r)),
                    ("Written", w as f64, &Measure::Rates.format(w)),
                ],
                r.max(w) as f64,
            );
        }
        ui.strong("Completed requests");
        visual::measures(
            ui,
            c,
            &[
                ("Reads", self.reads as f64, &self.reads.to_string()),
                ("Writes", self.writes as f64, &self.writes.to_string()),
            ],
            self.reads.max(self.writes) as f64,
        );
        ui.label(format!(
            "{} read · {} written · {} in flight",
            format_size(self.read_bytes),
            format_size(self.written_bytes),
            self.pending
        ));
    }
}
