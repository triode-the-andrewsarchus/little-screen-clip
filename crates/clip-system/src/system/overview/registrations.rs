//! Registration names describe a kernel directory, never a physical device count.
use super::{Document, Fact, Focus, Outcome, Section, Value, proportion};
use crate::system::strip::line;
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{Rect, Ui, pos2, vec2};
use std::path::Path;

pub(super) struct Entry<'a> {
    pub name: &'a str,
    root: &'a Path,
    primary: Option<&'a Fact>,
    drivers: Option<&'a Fact>,
}

impl Fact {
    pub(super) fn count(&self) -> Option<u32> {
        if self.retained || !matches!(self.outcome, Outcome::Observed | Outcome::Truncated) {
            return None;
        }
        let Value::Integer(count) = self.semantic.as_ref()? else {
            return None;
        };
        u32::try_from(*count).ok()
    }

    pub(super) fn count_text(&self) -> String {
        match self.count() {
            Some(n) if self.outcome == Outcome::Truncated => format!("≥{n}"),
            Some(n) => n.to_string(),
            None if self.retained => "Last value".into(),
            None => self.outcome.to_string(),
        }
    }
}

impl Entry<'_> {
    pub(super) fn has_drivers(&self) -> bool {
        self.drivers.is_some()
    }

    pub fn summary(&self) -> String {
        let (names, drivers) = self.labels();
        match drivers {
            Some(drivers) => format!("{names} · {drivers}"),
            None => names,
        }
    }

    pub(super) fn labels(&self) -> (String, Option<String>) {
        let label = |fact: &Fact, unit: &str| {
            let plural = if fact.count() == Some(1) { "" } else { "s" };
            format!("{} {unit}{plural}", fact.count_text())
        };
        let names = self
            .primary
            .map_or_else(|| "— names".into(), |f| label(f, "name"));
        (names, self.drivers.map(|f| label(f, "driver")))
    }

    pub(super) fn quantities(&self) -> [Option<u32>; 2] {
        [self.primary, self.drivers].map(|field| field.and_then(Fact::count))
    }
}

pub(super) fn entries(doc: &Document) -> Vec<Entry<'_>> {
    let mut rows: Vec<Entry<'_>> = Vec::new();
    for fact in doc
        .facts
        .iter()
        .filter(|f| f.section() == Section::Registrations)
    {
        if !fact.retained && fact.outcome == Outcome::Observed && fact.count().is_none() {
            return Vec::new();
        }
        let Some((name, kind)) = fact.label.rsplit_once(" · ") else {
            return Vec::new();
        };
        let root = if kind == "Class member names" {
            fact.source.as_path()
        } else {
            fact.source.parent().unwrap_or(&fact.source)
        };
        let index = rows.iter().position(|r| r.root == root).unwrap_or_else(|| {
            rows.push(Entry {
                name,
                root,
                primary: None,
                drivers: None,
            });
            rows.len() - 1
        });
        let field = match kind {
            "Driver directories" => &mut rows[index].drivers,
            "Registered device names" | "Class member names" => &mut rows[index].primary,
            _ => return Vec::new(),
        };
        // An unfamiliar or duplicate field should stay visible in the full table.
        if field.replace(fact).is_some() {
            return Vec::new();
        }
    }
    rows
}

fn count_cell(ui: &mut Ui, rect: Rect, field: Option<&Fact>, peak: u32, colors: WorkbenchColors) {
    let Some(fact) = field else {
        line(ui, rect, "—", 13.0, colors.text_secondary);
        return;
    };
    let color = if fact.incomplete() {
        colors.warning
    } else {
        colors.text_primary
    };
    line(ui, rect, &fact.count_text(), 14.0, color);
    if let Some(count) = fact.count()
        && peak > 0
        && rect.width() > 70.0
    {
        let center = pos2(rect.left() + 52.0, rect.center().y - 3.0);
        let rail = Rect::from_min_size(center, vec2(rect.width() - 64.0, 6.0));
        proportion(
            ui.painter(),
            rail,
            f64::from(count) / f64::from(peak),
            colors,
        );
    }
    ui.interact(
        rect,
        ui.make_persistent_id(&fact.source),
        egui::Sense::hover(),
    )
    .on_hover_ui(|ui| {
        ui.label(&fact.label);
        ui.monospace(fact.source.display().to_string());
        ui.label(format!("{} · {}", fact.display_value(), fact.outcome));
    });
}

/// Returns false when the regular property rows should be used instead.
pub fn inventory(ui: &mut Ui, doc: &Document, colors: WorkbenchColors) -> bool {
    let rows = entries(doc);
    // The full-width overview combines these counts with their links. During a
    // partial observation the topology may not yet have reached the UI.
    if doc.panoramic() && !rows.is_empty() {
        return true;
    }
    if rows.is_empty() || ui.available_width() < 440.0 {
        return false;
    }
    table(ui, doc, colors, &rows, None);
    true
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Order {
    #[default]
    Captured,
    Name,
    Members,
    Drivers,
}

pub(super) fn explore(
    ui: &mut Ui,
    doc: &Document,
    colors: WorkbenchColors,
    focus: &mut Focus,
    mut rows: Vec<Entry<'_>>,
) {
    if let [bus] = rows.as_slice()
        && doc
            .topology
            .as_ref()
            .and_then(|t| t.nodes.first())
            .is_some_and(|node| node.path == bus.root)
    {
        ui.heading(bus.name);
        for field in [bus.primary, bus.drivers].into_iter().flatten() {
            ui.separator();
            let label = field
                .label
                .rsplit_once(" · ")
                .map_or(field.label.as_str(), |(_, kind)| kind);
            ui.horizontal_wrapped(|ui| {
                focus.link(ui, doc, &field.source, label);
                ui.strong(field.count_text());
            });
        }
        return;
    }
    let id = ui.make_persistent_id("registration-order");
    let mut order = ui.data(|data| data.get_temp(id)).unwrap_or_default();
    ui.horizontal_wrapped(|ui| {
        ui.label("Sort");
        ui.selectable_value(&mut order, Order::Captured, "Default");
        ui.selectable_value(&mut order, Order::Name, "A–Z");
        ui.selectable_value(&mut order, Order::Members, "Most names");
        if rows.iter().any(Entry::has_drivers) {
            ui.selectable_value(&mut order, Order::Drivers, "Most drivers");
        }
    });
    ui.data_mut(|data| data.insert_temp(id, order));
    match order {
        Order::Captured => {}
        Order::Name => {
            rows.sort_by(|a, b| little_clip_core::natural_sort::natural_cmp(a.name, b.name))
        }
        Order::Members | Order::Drivers => {
            let i = usize::from(order == Order::Drivers);
            rows.sort_by_key(|row| std::cmp::Reverse(row.quantities()[i]));
        }
    }
    table(ui, doc, colors, &rows, Some(focus));
}

fn table(
    ui: &mut Ui,
    doc: &Document,
    colors: WorkbenchColors,
    rows: &[Entry<'_>],
    mut focus: Option<&mut Focus>,
) {
    let buses = rows.iter().any(Entry::has_drivers);
    if ui.available_width() < 500.0
        && let Some(focus) = &mut focus
    {
        for entry in rows {
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                focus.link(ui, doc, entry.root, entry.name);
                ui.label(entry.summary());
            });
        }
        return;
    }
    let peak = rows
        .iter()
        .flat_map(|r| [r.primary, r.drivers])
        .flatten()
        .filter_map(Fact::count)
        .max()
        .unwrap_or(0);
    let width = ui.available_width();
    let split = |rect: Rect| {
        let (name, data) = rect.split_left_right_at_fraction(0.23);
        let (first, second) = data.split_left_right_at_fraction(if buses { 0.56 } else { 1.0 });
        (name, first, second)
    };
    let (header, _) = ui.allocate_exact_size(vec2(width, 25.0), egui::Sense::hover());
    let (key, names, drivers) = split(header);
    line(
        ui,
        key,
        if buses { "Bus" } else { "Class" },
        13.0,
        colors.text_secondary,
    );
    line(
        ui,
        names,
        if buses {
            "Registered device names"
        } else {
            "Class member names"
        },
        13.0,
        colors.text_secondary,
    );
    if buses {
        line(
            ui,
            drivers,
            "Driver directories",
            13.0,
            colors.text_secondary,
        );
    }
    for (index, entry) in rows.iter().enumerate() {
        let (rect, _) = ui.allocate_exact_size(vec2(width, 24.0), egui::Sense::hover());
        if index % 2 == 0 {
            ui.painter().rect_filled(rect, 2.0, colors.recessed);
        }
        let (name, first, second) = split(rect);
        let name = name.shrink2(vec2(4.0, 0.0));
        if let Some(focus) = &mut focus {
            let child = egui::UiBuilder::new()
                .max_rect(name)
                .layout(egui::Layout::left_to_right(egui::Align::Center));
            ui.scope_builder(child, |ui| {
                ui.set_clip_rect(name.intersect(ui.clip_rect()));
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                focus.link(ui, doc, entry.root, entry.name);
            });
        } else {
            line(ui, name, entry.name, 14.0, colors.text_primary);
        }
        count_cell(ui, first, entry.primary, peak, colors);
        if buses {
            count_cell(ui, second, entry.drivers, peak, colors);
        }
    }
    ui.small("Bars use one scale. ≥ marks a lower bound. Counts cover registration names, including aliases.");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_match_by_directory_and_ambiguous_rows_stay_in_the_field_table() {
        let mut doc = crate::system::retained_provenance_fixture();
        doc.facts.clear();
        for (bus, key, count, path) in [
            ("usb", "Registered device names", 128, "devices"),
            ("pci", "Driver directories", 8, "drivers"),
            ("usb", "Driver directories", 2, "drivers"),
        ] {
            let mut field = Fact::text(
                format!("{bus} · {key}"),
                count.to_string(),
                Path::new("/sys/bus").join(bus).join(path),
            );
            field.origin = "sysfs registration count".into();
            field.semantic = Some(Value::Integer(count));
            doc.facts.push(field);
        }
        doc.facts[0].outcome = Outcome::Truncated;
        let rows = entries(&doc);
        assert_eq!(rows[0].summary(), "≥128 names · 2 drivers");
        assert_eq!(rows[1].summary(), "— names · 8 drivers");
        doc.facts[0].retained = true;
        assert!(entries(&doc)[0].summary().starts_with("Last value"));
        doc.facts.push(doc.facts[1].clone());
        assert!(entries(&doc).is_empty());
        doc.facts.pop();
        doc.facts[1].semantic = None;
        assert!(entries(&doc).is_empty());
    }
}
