//! MD reports role counts separately from its member inventory. A spare has
//! no role, and a partial listing cannot establish how many roles are missing.
use super::{
    Document, Focus, Rect, Sense, Ui, WorkbenchColors, line, map_panel, percentage, vec2, visual,
};
use crate::system::{
    model::{Fact, Outcome},
    overview::proportion,
    storage,
};
use clip_ui::ui_appearance::palette_for_ui;

const ARRAY: &[(&str, &str)] = &[
    ("Level", "RAID level"),
    ("Array state", "Array state"),
    ("Configured roles", "Configured RAID roles"),
    ("Degraded roles", "Degraded RAID roles"),
];
const MEMBER: &[(&str, &str)] = &[
    ("Member state", "MD member state"),
    ("Role", "MD member role"),
];
const ACTION: &str = "Recovery/check action";
const SECTORS: &str = "Recovery/check sectors";

struct Progress<'a> {
    sectors: &'a str,
    fraction: f64,
}

impl<'a> Progress<'a> {
    fn read(fact: &'a Fact) -> Option<Self> {
        let sectors = fact.raw.as_deref()?.trim();
        let (completed, total) = sectors.split_once('/')?;
        let completed = completed.trim().parse::<u64>().ok()?;
        let total = total.trim().parse::<u64>().ok()?;
        if total == 0 || completed > total {
            return None;
        }
        Some(Self {
            sectors,
            fraction: completed as f64 / total as f64,
        })
    }

    fn percent(&self) -> String {
        let value = 100.0 * self.fraction;
        if !(1.0..=99.0).contains(&value) || value.fract() == 0.0 {
            percentage(self.fraction)
        } else {
            format!("{value:.1}%")
        }
    }
}

pub(super) struct Md<'a> {
    doc: &'a Document,
    primary: &'a Fact,
    fields: &'static [(&'static str, &'static str)],
}

impl<'a> Md<'a> {
    pub(super) fn new(doc: &'a Document) -> Option<Self> {
        let primary = doc.facts.iter().find(|f| {
            (matches!(f.label.as_str(), ACTION | SECTORS)
                || ARRAY.iter().chain(MEMBER).any(|&(_, key)| key == f.label))
                && f.outcome == Outcome::Observed
                && !f.retained
                && f.observed_generation.is_none_or(|g| g == doc.generation)
        })?;
        let fields = if primary.label.starts_with("MD member ") {
            MEMBER
        } else {
            ARRAY
        };
        Some(Self {
            doc,
            primary,
            fields,
        })
    }

    fn field(&self, key: &str) -> Option<&'a Fact> {
        let fact = self.doc.observed_fact(key)?;
        (fact.source.parent()? == self.primary.source.parent()?
            && fact.observed_generation == self.primary.observed_generation)
            .then_some(fact)
    }

    fn role_count(&self) -> Option<String> {
        let degraded = self.field("Degraded RAID roles")?.unsigned_value()?;
        let roles = self
            .field("Configured RAID roles")
            .and_then(Fact::unsigned_value);
        Some(match roles {
            Some(total) if total > 0 && degraded <= total => {
                format!("{degraded} of {total} roles degraded")
            }
            _ => format!("Degraded roles · {degraded}"),
        })
    }

    fn operation(&self) -> Option<(&'a str, Option<Progress<'a>>)> {
        let action = self.field(ACTION)?.display_value();
        let label = match action {
            "recover" => "Rebuilding onto a spare",
            "resync" => "Resynchronizing",
            "check" => "Checking redundancy",
            "repair" => "Checking and repairing",
            "reshape" => "Reshaping array",
            "idle" => return Some(("Idle", None)),
            _ => return Some((action, None)),
        };
        Some((label, self.field(SECTORS).and_then(Progress::read)))
    }

    pub(super) fn headline(&self) -> String {
        if self.fields == MEMBER {
            return "Software RAID member".into();
        }
        let mut labels = vec![
            self.field("RAID level")
                .map_or("MD array", Fact::display_value)
                .to_string(),
        ];
        if let Some(state) = self.field("Array state") {
            labels.push(state.display_value().into());
        }
        labels.extend(self.role_count());
        if self.doc.storage.as_ref().is_some_and(|s| s.has_layout())
            && let Some((label, progress)) = self.operation()
        {
            labels.push(label.into());
            labels.extend(progress.map(|p| p.percent()));
        }
        labels.join(" · ")
    }

    pub(super) fn strip(&self, ui: &mut Ui, rect: Rect, c: WorkbenchColors) -> bool {
        let Some((action, progress)) = self.operation() else {
            return false;
        };
        let Some(painter) = map_panel(ui, rect, c, None) else {
            return false;
        };
        let mut inside = rect.shrink2(vec2(7., 2.));
        let caption = if let Some(progress) = progress {
            let (text, bar) = inside.split_top_bottom_at_fraction(0.78);
            proportion(&painter, bar, progress.fraction, c);
            inside = text;
            format!(
                "{} · {action} · {} sectors",
                progress.percent(),
                progress.sectors
            )
        } else {
            format!("Operation · {action}")
        };
        line(ui, inside, &caption, 14., c.text_primary);
        true
    }

    pub(super) fn inspector(&self, ui: &mut Ui, c: WorkbenchColors, focus: &mut Focus) {
        visual::panel(ui, c, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.heading(if self.fields == MEMBER {
                    "RAID member"
                } else {
                    "Software RAID"
                });
                if self
                    .field("Degraded RAID roles")
                    .and_then(Fact::unsigned_value)
                    .is_some_and(|n| n > 0)
                {
                    ui.colored_label(c.warning, "Degraded");
                }
            });
            let values: Vec<_> = self
                .fields
                .iter()
                .filter_map(|&(name, key)| Some((name, self.field(key)?.display_value(), key)))
                .collect();
            visual::metrics(ui, c, focus, &values);
            self.recovery(ui, c, focus);
        });
        if let Some(disk) = &self.doc.storage {
            ui.add_space(4.0);
            storage::inspector(ui, disk, palette_for_ui(ui), self.doc, focus);
        }
    }

    fn recovery(&self, ui: &mut Ui, c: WorkbenchColors, focus: &mut Focus) {
        let Some((action, progress)) = self.operation() else {
            return;
        };
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.label("Array operation");
            ui.strong(action);
            if let Some(value) = &progress {
                ui.strong(value.percent());
                ui.label(format!("{} sectors", value.sectors));
            }
            if ui.small_button("Operation fields").clicked() {
                focus.query = "Recovery/check".into();
            }
        });
        if let Some(value) = progress {
            let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 10.0), Sense::hover());
            proportion(ui.painter(), bar, value.fraction, c);
        }
    }
}
