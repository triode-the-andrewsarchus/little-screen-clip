//! Percentages always share a denominator. Once an interval is available, a
//! newly online CPU without a second sample stays blank until the next read.
use super::{Comparison, Document, Focus, Ui, WorkbenchColors, visual};
use crate::system::{
    model::CpuTime,
    proc_reports::scheduler::{self, Shares},
    strip,
};
use egui::{Align2, FontId, Rect, Sense, pos2, vec2};

fn shares(row: &CpuTime, recent: bool) -> Option<Shares> {
    Shares::from_ticks(if recent {
        row.interval.as_ref()?
    } else {
        &row.ticks
    })
}

fn summary(doc: &Document) -> Option<(bool, Shares)> {
    let all = scheduler::times(doc).find(|row| row.number.is_none())?;
    let recent = all.interval.is_some();
    Some((recent, shares(all, recent)?))
}

pub(super) fn strip(ui: &mut Ui, rect: Rect, doc: &Document, c: WorkbenchColors) -> bool {
    let Some((_, s)) = summary(doc) else {
        return false;
    };
    let mut cells = vec![("CPU busy", format!("{:.1}%", s.busy()), c.accent)];
    for name in ["Runnable tasks", "Waiting for I/O", "CPU rows"] {
        if let Some(value) = doc.reading(name) {
            cells.push((name, value.to_owned(), c.text_primary));
        }
    }
    strip::draw_fields(ui, rect, &cells, c);
    true
}

pub(super) fn inspector(
    ui: &mut Ui,
    doc: &Document,
    c: WorkbenchColors,
    focus: &mut Focus,
    history: &Comparison,
) {
    let Some((recent, totals)) = summary(doc) else {
        ui.weak("CPU accounting unavailable");
        return;
    };
    visual::panel(ui, c, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.heading("CPU busy");
            ui.label(
                egui::RichText::new(format!("{:.1}%", totals.busy()))
                    .strong()
                    .size(24.0)
                    .color(c.accent),
            );
            ui.weak(if recent {
                "Last interval · all CPUs"
            } else {
                "Since boot · waiting for a second reading"
            });
        });
        breakdown(ui, c, totals);
        history.trace(ui, "CPU busy", c, 100.0);
    });
    ui.add_space(4.0);
    visual::panel(ui, c, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!(
                "Logical CPUs · {} reported",
                doc.reading("CPU rows").unwrap_or("—")
            ));
            ui.weak("Busy time · 0–100% each · select a CPU for its counters");
        });
        let rows: Vec<_> = scheduler::times(doc)
            .filter_map(|row| Some((row.number?, shares(row, recent))))
            .collect();
        let columns = ((ui.available_width() + 6.) / 65.) as usize;
        let columns = columns.clamp(1, 16).min(rows.len().max(1));
        for chunk in rows.chunks(columns) {
            let width = ((ui.available_width() + 6.) / columns as f32 - 6.).min(112.);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.;
                for &(id, activity) in chunk {
                    if tile(ui, c, width, id, activity) {
                        focus.query = format!("CPU {id} · time");
                    }
                }
            });
        }
        ui.separator();
        let values: Vec<_> = [
            ("Runnable tasks", "Runnable tasks"),
            ("Waiting for I/O", "Waiting for I/O"),
            ("Switches · total", "Context switches"),
            ("Tasks created", "Tasks created"),
        ]
        .into_iter()
        .filter_map(|(caption, key)| Some((caption, doc.reading(key)?, key)))
        .collect();
        visual::metrics(ui, c, focus, &values);
    });
}

fn breakdown(ui: &mut Ui, c: WorkbenchColors, total: Shares) {
    let parts = [
        ("User", total.user, c.accent),
        ("Kernel", total.kernel, c.success),
        ("I/O wait", total.wait, c.warning),
        ("Steal", total.stolen, c.danger),
        ("Idle", total.idle, c.text_muted),
    ];
    let values = parts.map(|(_, n, _)| format!("{n:.1}%"));
    let labels = std::array::from_fn::<_, 5, _>(|i| {
        (parts[i].0, parts[i].1, values[i].as_str(), parts[i].2)
    });
    visual::distribution(ui, &labels);
}

impl CpuTime {
    /// Displays the current interval alongside the accumulated counters for a filtered CPU.
    pub(in crate::system) fn detail(&self, ui: &mut Ui, c: WorkbenchColors) {
        if let Some(current) = shares(self, true) {
            ui.strong(format!("Last interval · {:.1}% busy", current.busy()));
            breakdown(ui, c, current);
        }
        ui.strong("Clock ticks since boot");
        let labels = [
            "User",
            "Nice",
            "System",
            "Idle",
            "I/O wait",
            "Interrupts",
            "Soft interrupts",
            "Steal",
        ];
        let values = self.ticks.map(|amount| amount.to_string());
        let rows = std::array::from_fn::<_, 8, _>(|i| {
            (labels[i], self.ticks[i] as f64, values[i].as_str())
        });
        visual::measures(
            ui,
            c,
            &rows,
            self.ticks.into_iter().max().unwrap_or(0) as f64,
        );
    }
}

fn tile(ui: &mut Ui, c: WorkbenchColors, width: f32, id: u32, activity: Option<Shares>) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 48.), Sense::click());
    let painter = ui.painter();
    let bg = if response.hovered() {
        c.hover
    } else {
        c.recessed
    };
    painter.rect_filled(rect, 4., bg);
    if response.has_focus() || response.hovered() {
        painter.rect_stroke(rect, 4., (1.0, c.accent), egui::StrokeKind::Inside);
    }
    let value = activity.map_or_else(
        || "—".into(),
        |s| super::super::readouts::percentage(s.busy() / 100.),
    );
    let center = rect.center().x;
    for (y, text, size, color) in [
        (11., id.to_string(), 12., c.text_secondary),
        (29., value.clone(), 14., c.text_primary),
    ] {
        painter.text(
            pos2(center, rect.top() + y),
            Align2::CENTER_CENTER,
            text,
            FontId::proportional(size),
            color,
        );
    }
    if let Some(s) = activity {
        let bar = Rect::from_min_max(
            pos2(rect.left() + 4., rect.bottom() - 7.),
            rect.max - vec2(4., 3.),
        );
        painter.rect_filled(
            bar.split_left_right_at_fraction((s.busy() / 100.).clamp(0., 1.) as f32)
                .0,
            1.,
            c.accent,
        );
    }
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Button,
            ui.is_enabled(),
            format!("CPU {id} · {value} busy"),
        )
    });
    let tip=activity.map_or_else(||format!("CPU {id} · no comparable counter sample"),|s|format!("CPU {id} · {:.1}% busy\nUser {:.1}% · kernel {:.1}%\nI/O wait {:.1}% · steal {:.1}% · idle {:.1}%",s.busy(),s.user,s.kernel,s.wait,s.stolen,s.idle));
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tip)
        .clicked()
}
