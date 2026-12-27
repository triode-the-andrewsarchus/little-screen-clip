//! Overview links are sourced from the same verified relationships as Related.
mod disks;
mod modules;
mod processors;
mod registrations;
mod scheduling;
use super::{Comparison, Document, Focus, readouts::percentage, visual};
use crate::system::strip::line;
use crate::system::{model::BlockMetric, proc_reports::block};
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{RichText, Sense, Ui, vec2};
use little_clip_core::file_inventory::format_size;
use std::path::Path;

impl super::Fact {
    /// Draws additional typed evidence when a filter has isolated one record.
    pub fn focused_detail(&self, ui: &mut Ui, c: WorkbenchColors) -> bool {
        if self.retained || self.outcome != super::Outcome::Observed {
            return false;
        }
        match &self.semantic {
            Some(super::Value::CpuTime(cpu)) => cpu.detail(ui, c),
            Some(super::Value::Block(row)) => match &row.metric {
                BlockMetric::Io(io) => io.detail(ui, c),
                BlockMetric::Capacity(bytes) => {
                    ui.label(format!("{bytes} bytes · {} KiB", bytes / 1024));
                }
            },
            _ => return false,
        }
        true
    }
}

pub(super) fn strip(ui: &mut Ui, rect: egui::Rect, doc: &Document, c: WorkbenchColors) -> bool {
    match doc.path.to_str() {
        Some("/proc/filesystems" | "/proc/devices") => registrations::strip(ui, rect, doc, c),
        Some("/proc/cpuinfo") => processors::strip(ui, rect, doc, c),
        Some("/proc/modules") => modules::strip(ui, rect, doc, c),
        Some("/proc/stat") => scheduling::strip(ui, rect, doc, c),
        Some(block::IO | block::PARTITIONS) => disks::strip(ui, rect, doc, c),
        _ => false,
    }
}

pub(super) fn inspector(
    ui: &mut Ui,
    doc: &Document,
    c: WorkbenchColors,
    focus: &mut Focus,
    history: &Comparison,
) -> bool {
    let Some(guide) = doc.report_guide() else {
        return false;
    };
    if let Some(failure) = doc.facts.iter().find(|f| {
        !f.interface
            && !f.retained
            && matches!(
                f.outcome,
                super::Outcome::Truncated
                    | super::Outcome::TimedOut
                    | super::Outcome::PermissionDenied
            )
    }) {
        ui.colored_label(
            c.warning,
            format!(
                "{} · {} · {}",
                failure.label,
                failure.outcome,
                failure.error.as_deref().unwrap_or_default()
            ),
        );
    }
    match doc.path.to_str() {
        Some("/proc" | "/proc/pressure") => {
            index(ui, doc, c, focus);
            return true;
        }
        Some("/proc/filesystems" | "/proc/devices") => {
            registrations::inspector(ui, doc, c, focus);
            return true;
        }
        Some("/proc/cpuinfo") => processors::inspector(ui, doc, c, focus),
        Some("/proc/modules") => {
            modules::inspector(ui, doc, c, focus);
            return true;
        }
        Some("/proc/stat") => scheduling::inspector(ui, doc, c, focus, history),
        Some(block::IO | block::PARTITIONS) => {
            disks::inspector(ui, doc, c, focus);
            return true;
        }
        Some("/proc/meminfo") => memory(ui, doc, c, focus, history),
        Some("/proc/loadavg") => load(ui, doc, c, focus, history),
        Some("/proc/pressure/cpu" | "/proc/pressure/memory" | "/proc/pressure/io") => {
            stalls(ui, doc, c, focus, history)
        }
        _ => return false,
    }
    ui.add_space(3.0);
    ui.colored_label(c.text_secondary, guide);
    navigation(ui, doc, focus);
    true
}

pub(super) fn navigation(ui: &mut Ui, doc: &Document, focus: &mut Focus) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 18.0;
        for r in doc.relations.iter().filter(|r| {
            r.target != doc.path
                && r.label != "Kernel object"
                && !r.target.starts_with("/sys/dev/block")
                && r.target.parent() != Some(Path::new("/sys/module"))
        }) {
            focus.link(ui, doc, &r.target, &r.label);
        }
    });
}

fn bar(
    ui: &mut Ui,
    c: WorkbenchColors,
    width: f32,
    name: &str,
    amount: Option<u64>,
    maximum: u64,
    format: impl Fn(u64) -> String,
) {
    let (bounds, _) = ui.allocate_exact_size(vec2(width, 23.0), Sense::hover());
    let (label, rest) = bounds.split_left_right_at_x(bounds.left() + 43.);
    let (track, value) = rest.split_left_right_at_x((rest.right() - 102.).max(rest.left()));
    line(ui, label, name, 12., c.text_secondary);
    if track.width() > 16. {
        let fraction = amount.unwrap_or_default() as f64 / maximum.max(1) as f64;
        super::proportion(ui.painter(), track.shrink2(vec2(4., 7.5)), fraction, c);
    }
    line(
        ui,
        value,
        &amount.map_or_else(|| "—".into(), format),
        14.,
        c.text_primary,
    );
}

fn index(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    let root = doc.path == Path::new("/proc");
    if root {
        visual::panel(ui, c, |ui| {
            ui.label("Numbered folders are processes. Open one to see its CPU use, memory and related tasks.");
            visual::metrics(
                ui,
                c,
                focus,
                &[
                    (
                        "Available RAM",
                        doc.reading("Available RAM").unwrap_or("—"),
                        "Available RAM",
                    ),
                    (
                        "Total RAM",
                        doc.reading("Total RAM").unwrap_or("—"),
                        "Total RAM",
                    ),
                    (
                        "Load · 1 minute",
                        doc.reading("1 minute").unwrap_or("—"),
                        "1 minute",
                    ),
                    (
                        "Runnable tasks",
                        doc.reading("Runnable tasks").unwrap_or("—"),
                        "Runnable tasks",
                    ),
                ],
            );
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 20.0;
                for (path, label) in [
                    ("/proc/meminfo", "Memory and swap"),
                    ("/proc/loadavg", "System load"),
                ] {
                    focus.link(ui, doc, Path::new(path), label);
                }
            });
        });
        ui.add_space(4.0);
    }
    visual::panel(ui, c, |ui| {
        ui.strong("Time with a stalled task · last 10 seconds");
        for (resource, label) in [
            ("cpu", "CPU pressure"),
            ("memory", "Memory pressure"),
            ("io", "I/O pressure"),
        ] {
            let name = format!("{label} · 10 s");
            let path = Path::new("/proc/pressure").join(resource);
            ui.horizontal(|ui| {
                ui.allocate_ui(egui::vec2(148.0, 22.0), |ui| {
                    ui.set_min_width(148.0);
                    focus.link(ui, doc, &path, label);
                });
                let Some(n) = doc.number(&name) else {
                    ui.weak("Unavailable");
                    return;
                };
                let (bar, _) = ui.allocate_exact_size(
                    egui::vec2((ui.available_width() - 90.0).max(1.0), 10.0),
                    egui::Sense::hover(),
                );
                super::proportion(ui.painter(), bar, n / 100.0, c);
                ui.label(doc.reading(&name).unwrap_or("—"));
            });
        }
        ui.weak("0–100% of time · open a resource to compare longer averages.");
    });
    if root {
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for r in &doc.relations {
                if r.target != doc.path
                    && r.label != "Kernel object"
                    && !r.target.starts_with("/proc/pressure")
                    && !matches!(r.target.to_str(), Some("/proc/meminfo" | "/proc/loadavg"))
                {
                    focus.link(ui, doc, &r.target, &r.label);
                }
            }
        });
    }
}

fn memory(
    ui: &mut Ui,
    doc: &Document,
    c: WorkbenchColors,
    focus: &mut Focus,
    history: &Comparison,
) {
    let amount = |key| doc.observed_fact(key)?.unsigned_value();
    let total = amount("Total RAM").filter(|n| *n > 0);
    visual::panel(ui, c, |ui| {
        let main = |ui: &mut Ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong("Available RAM");
                ui.label(
                    RichText::new(doc.reading("Available RAM").unwrap_or("—"))
                        .size(23.0)
                        .strong()
                        .color(c.accent),
                );
                ui.weak(format!(
                    "Total RAM  {}",
                    doc.reading("Total RAM").unwrap_or("—")
                ));
            });
            history.trace(ui, "Available RAM", c, 0.0);
        };
        let balance = |ui: &mut Ui| {
            if let (Some(ram), Some(avail)) = (total, amount("Available RAM"))
                && ram >= avail
            {
                ui.strong(format!(
                    "{} available",
                    percentage(avail as f64 / ram as f64)
                ));
                visual::distribution(
                    ui,
                    &[
                        (
                            "In use (est.)",
                            (ram - avail) as f64,
                            &format_size(ram - avail),
                            c.text_muted,
                        ),
                        ("Available", avail as f64, &format_size(avail), c.accent),
                    ],
                );
            }
            match (amount("Total swap"), amount("Free swap")) {
                (Some(0), _) => {
                    ui.label("Free swap · no swap configured");
                }
                (Some(size), Some(free)) if size >= free => {
                    ui.label(format!(
                        "Free swap  {} / {}",
                        format_size(free),
                        format_size(size)
                    ));
                    let (bar, _) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 8.0),
                        egui::Sense::hover(),
                    );
                    super::proportion(ui.painter(), bar, free as f64 / size as f64, c);
                }
                _ => {
                    ui.weak("Swap information unavailable");
                }
            }
        };
        if ui.available_width() > 685.0 {
            ui.columns(2, |col| {
                main(&mut col[0]);
                balance(&mut col[1]);
            });
        } else {
            main(ui);
            balance(ui);
        }
    });
    ui.add_space(4.0);
    visual::panel(ui, c, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Memory categories");
            ui.weak("Share of total RAM · categories overlap");
        });
        let show = |ui: &mut Ui, keys: &[&str]| {
            let amounts: Vec<_> = keys
                .iter()
                .filter_map(|&key| Some((key, doc.number(key)?, doc.reading(key)?)))
                .collect();
            visual::measures(ui, c, &amounts, total.unwrap_or(0) as f64);
        };
        let left = ["Anonymous pages", "Page cache", "Kernel slab", "Free RAM"];
        let right = ["Active pages", "Inactive pages", "Shared memory", "Buffers"];
        if ui.available_width() > 720.0 {
            ui.columns(2, |col| {
                show(&mut col[0], &left);
                show(&mut col[1], &right);
            });
        } else {
            show(ui, &left);
            show(ui, &right);
        }
        ui.separator();
        visual::metrics(
            ui,
            c,
            focus,
            &[
                (
                    "Dirty pages",
                    doc.reading("Dirty pages").unwrap_or("—"),
                    "Dirty pages",
                ),
                (
                    "In writeback",
                    doc.reading("In writeback").unwrap_or("—"),
                    "In writeback",
                ),
                (
                    "Reclaimable slab",
                    doc.reading("Reclaimable slab").unwrap_or("—"),
                    "Reclaimable slab",
                ),
            ],
        );
    });
}

fn load(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus, history: &Comparison) {
    visual::panel(ui, c, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Load averages");
            ui.weak("Tasks · same scale across all three windows");
        });
        let labels = ["1 minute", "5 minutes", "15 minutes"];
        let amounts: Vec<_> = labels
            .iter()
            .filter_map(|&key| Some((key, doc.number(key)?, doc.reading(key)?)))
            .collect();
        let peak = amounts.iter().map(|r| r.1).fold(1.0, f64::max);
        visual::measures(ui, c, &amounts, peak);
    });
    ui.add_space(4.0);
    visual::panel(ui, c, |ui| {
        visual::metrics(
            ui,
            c,
            focus,
            &[
                (
                    "Load · 1 minute",
                    doc.reading("1 minute").unwrap_or("—"),
                    "1 minute",
                ),
                (
                    "Runnable tasks",
                    doc.reading("Runnable tasks").unwrap_or("—"),
                    "Runnable tasks",
                ),
                (
                    "Total tasks",
                    doc.reading("Total tasks").unwrap_or("—"),
                    "Total tasks",
                ),
            ],
        );
        let draw = |ui: &mut Ui, key, title| {
            ui.weak(title);
            history.trace(ui, key, c, 0.0);
        };
        if ui.available_width() > 624.0 {
            ui.columns(2, |col| {
                draw(&mut col[0], "1 minute", "1-minute average over time");
                draw(
                    &mut col[1],
                    "Runnable tasks",
                    "Running or ready at each reading",
                );
            });
        } else {
            draw(ui, "1 minute", "1-minute average over time");
            draw(ui, "Runnable tasks", "Running or ready at each reading");
        }
    });
}

fn stalls(
    ui: &mut Ui,
    doc: &Document,
    c: WorkbenchColors,
    focus: &mut Focus,
    history: &Comparison,
) {
    let cpu = doc.path.ends_with("cpu");
    visual::panel(ui, c, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Time with a stalled task");
            ui.weak("Share of each window · 0–100%");
        });
        let windows = |ui: &mut Ui, kind: &str, explanation: &str| {
            ui.label(explanation);
            let keys = ["10 s", "60 s", "5 min"].map(|window| format!("{kind} · {window}"));
            let rows: Vec<_> = keys
                .iter()
                .filter_map(|key| Some((key.as_str(), doc.number(key)?, doc.reading(key)?)))
                .collect();
            if rows.is_empty() {
                ui.weak("Unavailable");
            }
            visual::measures(ui, c, &rows, 100.0);
        };
        let some = |ui: &mut Ui| windows(ui, "Some", "At least one task");
        let full = |ui: &mut Ui| windows(ui, "Full", "All non-idle tasks together");
        if !cpu && ui.available_width() > 705.0 {
            ui.columns(2, |col| {
                some(&mut col[0]);
                full(&mut col[1]);
            });
        } else {
            some(ui);
            if !cpu {
                full(ui);
            }
        }
    });
    ui.add_space(4.0);
    visual::panel(ui, c, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Recent pressure");
            ui.colored_label(
                c.accent,
                RichText::new(doc.reading("Some · 10 s").unwrap_or("—")).size(21.0),
            );
            ui.weak("Some · 10-second average");
            if ui.small_button("Show fields").clicked() {
                focus.query = "procfs pressure".into();
            }
        });
        history.trace(ui, "Some · 10 s", c, 0.0);
    });
}
