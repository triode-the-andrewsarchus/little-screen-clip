//! Compare successive interface snapshots. A first observation isn't evidence
//! that a device was connected or that a route changed at that time.
use super::{Ui, table, view};
use egui_extras::Column;
use std::collections::{BTreeMap, VecDeque};

type Facts = BTreeMap<String, String>;
const MAX_EVENTS: usize = 500;

struct Event {
    time: String,
    subject: String,
    kind: &'static str,
    before: String,
    after: String,
}
impl Event {
    fn cells(&self) -> [&str; 5] {
        [
            &self.time,
            self.kind,
            &self.subject,
            &self.before,
            &self.after,
        ]
    }
}

#[derive(Default)]
pub(super) struct Log {
    facts: Option<Facts>,
    entries: VecDeque<Event>,
    cleared: VecDeque<Event>,
    filter: String,
    changes_only: bool,
}

impl Log {
    pub(super) fn record(&mut self, facts: Facts) {
        let time = chrono::Local::now().format("%F  %T").to_string();
        let previous = self.facts.as_ref();
        for (subject, value) in &facts {
            let old = previous.and_then(|prev| prev.get(subject));
            if old == Some(value) {
                continue;
            }
            let kind = match (previous, old) {
                (None, _) => "Initial",
                (_, None) => "Added",
                _ => "Changed",
            };
            self.entries.push_front(Event {
                time: time.clone(),
                subject: subject.clone(),
                kind,
                before: old.cloned().unwrap_or_default(),
                after: value.clone(),
            });
        }
        if let Some(previous) = previous {
            for (subject, old) in previous.iter().filter(|(k, _)| !facts.contains_key(*k)) {
                self.entries.push_front(Event {
                    time: time.clone(),
                    subject: subject.clone(),
                    kind: "Removed",
                    before: old.clone(),
                    after: String::new(),
                });
            }
        }
        self.facts = Some(facts);
        self.entries.truncate(MAX_EVENTS);
    }

    fn controls(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.filter)
                    .hint_text("Filter interface, address or event")
                    .desired_width((305_f32).min((ui.available_width() - 72.).max(80.))),
            );
            view::clear_text(ui, &mut self.filter);
            ui.selectable_value(&mut self.changes_only, false, "All");
            ui.selectable_value(&mut self.changes_only, true, "Changes only");
            ui.separator();
            if ui
                .add_enabled(!self.entries.is_empty(), egui::Button::new("Clear log"))
                .clicked()
            {
                self.cleared = std::mem::take(&mut self.entries);
            }
            if !self.cleared.is_empty() && ui.button("Undo clear").clicked() {
                self.entries.append(&mut self.cleared);
                self.entries.truncate(MAX_EVENTS);
            }
        });
    }

    pub(super) fn show(&mut self, ui: &mut Ui) {
        self.controls(ui);
        let q = self.filter.trim().to_lowercase();
        let rows: Vec<_> = self
            .entries
            .iter()
            .filter(|e| !self.changes_only || e.kind != "Initial")
            .filter(|e| q.is_empty() || e.cells().iter().any(|v| v.to_lowercase().contains(&q)))
            .collect();
        if rows.is_empty() {
            let text = if !q.is_empty() {
                "No matching events"
            } else if self.facts.is_some() {
                "Waiting for network changes"
            } else {
                "Reading the current network"
            };
            view::notice(
                ui,
                crate::Icon::Clock,
                text,
                "Interface, DNS and route details refresh every five seconds on this page.",
            );
            return;
        }
        ui.horizontal_wrapped(|ui| {
            let unit = if rows.len() == 1 { "observation" } else { "observations" };
            ui.strong(format!("{} {unit}", rows.len()));
            view::copy_action(ui, "Copy table", true, || {
                rows.iter().map(|e| e.cells().join("\t").replace(['\r','\n'],"  ")).collect::<Vec<_>>().join("\n")
            });
            ui.weak("Detected when interface details refresh · newest first")
                .on_hover_text("Includes updates from other Networking pages that refresh the interface list. Keeps the latest 500 entries.");
        });
        let w = ui.available_width();
        table(
            ui,
            ["Detected", "Event", "Source", "Previous", "Observed"],
            [
                Column::initial(197.),
                Column::initial(92.),
                Column::initial(139.),
                Column::initial(((w - 480.) * 0.4).max(95.)),
                Column::remainder(),
            ],
            &rows,
            Event::cells,
        );
    }
}

#[test]
fn initial_facts_are_not_changes_and_removals_retain_the_previous_value() {
    let mut log = Log::default();
    let first = Facts::from([("test".into(), "UP".into())]);
    log.record(first.clone());
    log.record(first);
    assert_eq!(log.entries.len(), 1);
    assert_eq!(log.entries[0].kind, "Initial");
    log.record(Facts::from([("test".into(), "DOWN".into())]));
    assert_eq!(log.entries[0].before, "UP");
    assert_eq!(log.entries[0].after, "DOWN");
    log.record(Facts::default());
    assert_eq!(log.entries[0].before, "DOWN");
    assert_eq!(log.entries[0].kind, "Removed");
}

#[test]
fn changes_filter_and_undo_preserve_observations_received_while_cleared() {
    use egui_kittest::{Harness, kittest::Queryable};

    let link = |state: &str| Facts::from([("example0".to_owned(), state.to_owned())]);
    let mut log = Log::default();
    log.record(link("UP"));
    let mut h = Harness::builder()
        .with_size([942., 450.])
        .build_ui_state(|ui, state| state.show(ui), log);
    h.get_by_label("Changes only").click();
    h.run();
    h.get_by_label("Waiting for network changes");
    h.state_mut().record(link("DOWN"));
    h.run();
    h.get_by_label("1 observation");
    h.get_by_label("Clear log").click();
    h.run();
    h.state_mut().record(link("UP"));
    h.run();
    h.get_by_label("Undo clear").click();
    h.run();
    h.get_by_label("2 observations");
    h.get_by_label("Copy table").click();
    h.step();
    let text = clip_ui::test_support::copied_text(&h.output().platform_output);
    let events: Vec<_> = text
        .lines()
        .map(|s| s.split_once('\t').unwrap().1)
        .collect();
    assert_eq!(
        events,
        ["Changed\texample0\tDOWN\tUP", "Changed\texample0\tUP\tDOWN"]
    );
    h.state_mut().filter = "removed".into();
    h.run();
    h.get_by_label("No matching events");
    h.state_mut().record(Facts::default());
    h.run();
    h.get_by_label("Removed");
}
