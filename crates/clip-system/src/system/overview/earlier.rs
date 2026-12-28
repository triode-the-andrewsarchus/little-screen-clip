//! A failed refresh can leave an earlier topology and observations of the same
//! object. Keep them out of current indicators, links and derived comparisons.
use super::{
    Document, Fact, Focus, Section, WorkbenchColors, local_time, peripherals::pairs, visual,
};
use crate::system::buses::Topology;
use egui::{Rect, Ui};

fn snapshot(doc: &Document) -> Option<&Topology> {
    if doc.cpu.is_some() || doc.storage.is_some() || doc.telemetry.is_some() || doc.numa.is_some() {
        return None;
    }
    // Directory membership is an inventory, not a reading from one device.
    doc.topology
        .as_ref()
        .filter(|tree| tree.retained && tree.directory.is_none())
}

fn readings(doc: &Document) -> Vec<&Fact> {
    let object = doc.shared_object().unwrap_or(&doc.path);
    let previous = doc.facts.iter().filter(|f| {
        f.retained
            && f.value.is_some()
            && !f.interface
            && f.observed_generation == Some(doc.generation)
            && (f.source == object || f.source.parent() == Some(object))
            && f.section() == Section::Properties
    });
    doc.ranked_fields(None, previous)
}

pub(super) fn headline(doc: &Document) -> Option<String> {
    Some(snapshot(doc)?.heading.clone())
}

pub(super) fn strip(ui: &mut Ui, rect: Rect, doc: &Document, c: WorkbenchColors) -> bool {
    if snapshot(doc).is_none() {
        return false;
    }
    let fields = readings(doc);
    let labels: Vec<_> = fields
        .iter()
        .map(|f| format!("Last · {}", f.label))
        .collect();
    pairs(
        ui,
        rect,
        c,
        labels
            .iter()
            .zip(fields)
            .map(|(label, f)| (label.as_str(), f.display_value())),
    )
}

pub(super) fn inspector(
    ui: &mut Ui,
    doc: &Document,
    c: WorkbenchColors,
    focus: &mut Focus,
) -> bool {
    let Some(tree) = snapshot(doc) else {
        return false;
    };
    visual::panel(ui, c, |ui| {
        ui.colored_label(c.warning, "Earlier snapshot");
        ui.strong(&tree.summary);
        ui.label("The last refresh could not confirm these connections.");
        for fact in readings(doc) {
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.monospace(local_time(fact.observed_ms));
                if ui
                    .link(&fact.label)
                    .on_hover_text("Show this reading in Fields")
                    .clicked()
                {
                    focus.query.clone_from(&fact.label);
                }
                ui.add(egui::Label::new(fact.display_value()).wrap());
            });
        }
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::overview::testing;
    use egui_kittest::kittest::Queryable;
    use std::path::Path;

    #[test]
    fn failed_refresh_keeps_times_and_sources_without_reviving_a_link_state() {
        let mut previous = testing::sysfs_fixture(
            Path::new("/sys/devices/fixture/lan0"),
            "Network interface",
            "Network relationships",
        );
        previous.topology.as_mut().unwrap().summary = "lan0 · 1 address".into();
        let mut carrier = Fact::text("Carrier", "Up", previous.path.join("carrier"));
        carrier.observed_ms = 456000;
        let mut older = Fact::text("MTU", "9000", previous.path.join("mtu"));
        older.observed_generation = Some(previous.generation - 1);
        previous.facts = vec![
            carrier,
            older,
            Fact::text("Driver", "sibling", previous.path.join("child/driver")),
        ];
        previous.stamp_fact_generations();
        let mut failed = previous.clone();
        failed.topology = None;
        failed.facts.clear();
        failed.last_error = Some("Interrupted".into());
        failed.retain_failed_values(&previous);
        assert!(failed.highlights().is_empty());
        assert_eq!(readings(&failed).len(), 1);
        for frame in testing::full_strips(&failed, [148., 300., 700.]) {
            assert!(frame.labels.iter().any(|s| s == "Last · Carrier"));
            assert!(
                frame
                    .labels
                    .iter()
                    .all(|s| !s.contains("sibling") && s != "9000")
            );
        }
        for width in [245., 820.] {
            let mut h = testing::panel(&failed, width);
            h.run();
            h.get_by_label("Earlier snapshot");
            h.get_by_label(&local_time(456000));
            h.get_by_label("Carrier").click();
            h.run();
            assert_eq!(h.state().query, "Carrier");
            assert!(h.state().inspect.is_none());
        }
        assert!(snapshot(&previous).is_none());
    }
}
