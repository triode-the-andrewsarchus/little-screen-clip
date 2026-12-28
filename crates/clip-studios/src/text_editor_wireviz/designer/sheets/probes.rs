//! Manual test records refer to the original report indices, even after sorting.
use super::*;

struct Run {
    passed: usize,
    failed: usize,
    pending: Option<usize>,
    previous: usize,
    next: usize,
}

impl Run {
    fn read(table: &Table, order: &[usize], current: usize) -> Self {
        let at = order.iter().position(|&i| i == current).unwrap_or(0);
        let len = order.len();
        let mut run = Run {
            previous: order[(at + len - 1) % len],
            next: order[(at + 1) % len],
            pending: None,
            failed: 0,
            passed: 0,
        };
        for offset in 1..=len {
            let i = order[(at + offset) % len];
            match table.rows[i].cells[3].as_str() {
                "Pass" => run.passed += 1,
                "Fail" => run.failed += 1,
                _ if i != current && run.pending.is_none() => run.pending = Some(i),
                _ => {}
            }
        }
        run
    }

    fn progress(&self, ui: &mut Ui, total: usize) {
        let done = self.passed + self.failed;
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{done} of {total} recorded"));
            ui.add(
                egui::ProgressBar::new(done as f32 / total as f32)
                    .desired_width(ui.available_width().clamp(55., 152.))
                    .desired_height(8.),
            );
            ui.label(format!("{} passed", self.passed));
            let mut label = RichText::new(format!("{} failed", self.failed));
            if self.failed > 0 {
                label = label.color(ui.visuals().error_fg_color).strong();
            }
            ui.label(label);
            ui.weak(format!("{} pending", total - done));
        });
    }
}

fn record(b: &mut Build, revision: &str, i: usize, status: &str) {
    if b.revision != revision {
        b.results.clear();
        b.revision = revision.to_owned();
    }
    if status == "Pending" {
        b.results.remove(&i.to_string());
    } else {
        b.results.insert(i.to_string(), status.into());
    }
}

fn probe(ui: &mut Ui, m: &Model, side: &str, e: Endpoint, height: f32) {
    let Endpoint::Pin { connector, pin } = e else {
        return;
    };
    let c = &m.editable.harness().connectors[connector];
    let item = &m.build.items[&c.name];
    let label = c.pins[pin].label.as_deref().unwrap_or_default();
    let text = format!("Probe {side}    {}    {label}", m.report.names[&e]);
    ui.add(egui::Label::new(RichText::new(&text).strong()).truncate())
        .on_hover_text(text);
    let Some(def) = item.definition() else {
        ui.weak("Housing unassigned")
            .on_hover_text("Confirm the part in Properties to see the cavity on its mating face.");
        return;
    };
    let Some(cavity) = item.cavity(&c.pins[pin].id) else {
        ui.colored_label(ui.visuals().warn_fg_color, "No matching cavity");
        return;
    };
    if height >= 98. {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        faces::draw_connector(
            ui,
            rect,
            def,
            def.profile(&item.profile),
            &faces::RenderOptions {
                gender: item.gender(),
                selected_pin: Some(cavity),
                dim_unhighlighted: true,
                ..Default::default()
            },
        );
    }
}

impl WireEditor {
    fn controls(&mut self, ui: &mut Ui, r: &Report, run: &Run, i: usize) {
        let row = &r.test.rows[i];
        let button = |ui: &mut Ui, name: &str, enabled: bool| {
            ui.add_enabled(enabled, ButtonRole::Secondary.for_ui(ui, name).compact())
                .clicked()
        };
        ui.horizontal_wrapped(|ui| {
            // Keep the result buttons under the pointer when advancing.
            ui.add_sized(
                [145., 24.],
                egui::Label::new(
                    RichText::new(format!("{}  ·  {}", row.cells[0], row.cells[3])).strong(),
                )
                .truncate(),
            );
            for (label, status) in [
                ("Pass", "Pass"),
                ("Fail", "Fail"),
                ("Clear result", "Pending"),
            ] {
                if button(ui, label, row.cells[3] != status) {
                    self.save_build(|b| record(b, &r.revision, i, status));
                    if status != "Pending" && self.busy() {
                        self.designer.after_test = run.pending;
                    }
                }
            }
            if button(ui, "Previous", run.previous != i) {
                self.designer.probe = run.previous;
            }
            if button(ui, "Next", run.next != i) {
                self.designer.probe = run.next;
            }
            if button(ui, "Next pending", run.pending.is_some()) {
                self.designer.probe = run.pending.unwrap_or(i);
            }
            if button(ui, "Copy report", true) {
                ui.ctx().copy_text(r.test.csv());
            }
        });
    }

    pub(super) fn probes(&mut self, ui: &mut Ui, m: &Model) {
        let r = &m.report;
        if r.probes.is_empty() {
            ui.label("Connect pins to build a test plan.");
            return;
        }
        if r.stale {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Connections or parts changed. Recording starts a new test run.",
            );
        }
        let i = self.designer.probe.min(r.probes.len() - 1);
        let order = self.designer.sheet.project(&r.test);
        let run = Run::read(&r.test, order, i);
        run.progress(ui, r.probes.len());
        ui.small("Manual record · check continuity or isolation with the assembly disconnected and unpowered.");
        self.controls(ui, r, &run, i);
        let j = self.designer.probe.min(r.probes.len() - 1);
        let (a, z) = r.probes[j];
        let height = (ui.available_height() - 167.).min(195.);
        ui.columns(2, |cols| {
            probe(&mut cols[0], m, "A", a, height);
            probe(&mut cols[1], m, "B", z, height);
        });
        if let Some(picked) = self
            .designer
            .sheet
            .show(ui, m, &r.test, &self.connected, Some(j))
        {
            self.designer.probe = picked;
        }
        if i != self.designer.probe {
            self.pick(r.probes[self.designer.probe].0);
            ui.ctx().request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn next_pending_follows_the_display_and_skips_complete_and_current_rows() {
        let mut m = Model::parse(&clip_harness::examples::example(0)).unwrap();
        let t = &mut m.report.test;
        assert_eq!(t.rows.len(), 6);
        record(&mut m.build, "old", 0, "Pass");
        for i in [2, 1, 4, 3] {
            let status = if i == 3 { "Fail" } else { "Pass" };
            record(&mut m.build, "new", i, status);
            t.rows[i].cells[3] = status.to_owned();
        }
        assert_eq!(m.build.results.len(), 4);
        let order = [2, 4, 5, 0, 3, 1];
        let run = Run::read(t, &order, 0);
        assert_eq!((run.passed, run.failed), (3, 1));
        assert_eq!((run.previous, run.next, run.pending), (5, 3, Some(5)));
        t.rows[5].cells[3] = "Pass".into();
        assert_eq!(Run::read(t, &order, 0).pending, None);
        record(&mut m.build, "new", 3, "Pending");
        assert!(!m.build.results.contains_key("3"));
    }

    #[test]
    fn reviewing_a_result_survives_undo_but_not_a_different_circuit() {
        let mic = Model::parse(&clip_harness::examples::example(0)).unwrap();
        let loom = Model::parse(&clip_harness::examples::example(2)).unwrap();
        let mut designer = Designer {
            probe: 2,
            ..Default::default()
        };
        designer.reset();
        designer.refresh_report(Some(&mic), &mic);
        assert_eq!(designer.probe, 2);
        designer.refresh_report(Some(&mic), &loom);
        assert_eq!(designer.probe, 0);
    }
}
