//! Search and display the observations already present in this inspector.
use super::{
    Document, Relation,
    model::{Fact, Outcome, Value},
    overview::{Change, Comparison, Section},
};
use crate::{file_manager::display_path, icons::Icon, ui_appearance::WorkbenchColors};
use clip_ui::{buttons, ui_ext};
use egui::{Key, Modifiers, RichText, Ui, vec2};
use little_clip_core::palette::AppPalette;
use std::collections::BTreeMap;

type Rows<'a> = BTreeMap<Section, Vec<(usize, &'a Fact)>>;

#[derive(Default, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Scope {
    #[default]
    All,
    Fields,
    Related,
    Gaps,
    Changes,
}

#[derive(Default)]
pub(super) struct View {
    pub scope: Scope,
    pub paused: bool,
    pub namespace: bool,
    pub(super) query: String,
    pub comparison: Comparison,
    needle: String,
    pub reveal_matches: bool,
    sources: bool,
}

impl View {
    pub fn new(doc: &Document) -> Self {
        Self {
            comparison: Comparison::start(doc),
            ..Self::default()
        }
    }

    pub fn overview(&self) -> bool {
        self.scope == Scope::All && self.needle.is_empty()
    }

    pub fn show_topology(&self) -> bool {
        matches!(self.scope, Scope::All | Scope::Related) && self.needle.is_empty()
    }

    pub fn controls(&mut self, ui: &mut Ui, doc: &Document, close: &mut bool) -> bool {
        let focus = ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F));
        let escape = !ui_ext::popup_open(ui.ctx())
            && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        let search = ui.make_persistent_id("system-filter");
        if escape {
            if !self.query.is_empty() || ui.memory(|m| m.has_focus(search)) {
                self.query.clear();
                ui.memory_mut(|m| m.surrender_focus(search));
            } else {
                *close = true;
            }
        }
        let gaps = doc.facts.iter().filter(|f| gap(f)).count();
        let fields = doc
            .facts
            .iter()
            .filter(|f| f.section() != Section::Missing)
            .count();
        let previous_scope = self.scope;
        let compact = ui.available_width() < 825.;
        let tracking = ui
            .horizontal_wrapped(|ui| {
                if compact {
                    ui.spacing_mut().item_spacing.x = ui_ext::SPACE_XS;
                    ui.spacing_mut().button_padding.x = 6.;
                }
                for (scope, label) in [
                    (Scope::All, "Overview".into()),
                    (Scope::Fields, format!("Fields {fields}")),
                    (Scope::Related, format!("Related {}", doc.relations.len())),
                    (Scope::Gaps, format!("Gaps {gaps}")),
                    (
                        Scope::Changes,
                        format!("Changes {}", self.comparison.earlier.len()),
                    ),
                ] {
                    let choice = buttons::choice(ui, &mut self.scope, scope, label);
                    if scope == Scope::Gaps {
                        choice.on_hover_text(
                            "Retained values, failed reads and fields the kernel did not expose",
                        );
                    } else if scope == Scope::Changes {
                        choice.on_hover_text(
                            "Compare displayed values with the first reading of this object",
                        );
                    }
                }
                buttons::toggle(ui, &mut self.sources, "Sources")
                    .on_hover_text("Show source paths, raw values and observation times");
                let tracking = super::trend::selector(ui, doc, &mut self.comparison);
                self.filter(ui, search, focus);
                tracking
            })
            .inner;
        let next = self.query.trim().to_lowercase();
        let changed = self.needle != next;
        self.reveal_matches = (changed || self.scope != previous_scope) && !next.is_empty();
        self.needle = next;
        changed || tracking
    }

    fn filter(&mut self, ui: &mut Ui, search: egui::Id, focus: bool) {
        let clear = if self.query.is_empty() {
            0.
        } else {
            ui_ext::equal_button_width(ui, &["Clear"], false) + ui.spacing().item_spacing.x
        };
        let remaining = ui.available_size_before_wrap().x - clear - 10.;
        let width = if remaining < 80. {
            195.
        } else {
            remaining.min(195.)
        };
        let hint = if width < 105. {
            "Filter"
        } else {
            "Filter · Ctrl+F"
        };
        let response = ui
            .add(
                egui::TextEdit::singleline(&mut self.query)
                    .id(search)
                    .hint_text(hint)
                    .desired_width(width),
            )
            .on_hover_text("Filter this view · Ctrl+F");
        if focus {
            response.request_focus();
        }
        if !self.query.is_empty() && ui.small_button("Clear").clicked() {
            self.query.clear();
            response.request_focus();
        }
    }

    pub(super) fn compare_controls(&mut self, ui: &mut Ui, doc: &Document) {
        let Some(since) = self.comparison.since_ms else {
            ui.label("Comparison needs a verified object and namespace.");
            return;
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("Since {} · {} fields compared", local_time(since), self.comparison.compared))
                .on_hover_text("Only values observed at both times are compared. Gaps and scan diagnostics are excluded.");
            if ui.small_button("Compare from now").clicked() {
                self.comparison.reset_reference(doc);
            }
        });
    }

    pub fn empty_message(&self) -> &'static str {
        match self.scope {
            _ if !self.needle.is_empty() => "No matches in this view.",
            Scope::Changes if self.comparison.compared == 0 => {
                "Waiting for two comparable readings."
            }
            Scope::Changes => "No displayed values have changed since the reference reading.",
            Scope::Gaps => "No gaps in this observation.",
            Scope::Related => "No related objects were reported.",
            _ => "No fields were reported.",
        }
    }

    fn contains(&self, text: &str) -> bool {
        text.to_lowercase().contains(&self.needle)
    }

    pub fn relation(&self, relation: &Relation) -> bool {
        matches!(self.scope, Scope::All | Scope::Related)
            && (self.needle.is_empty()
                || self.contains(&relation.label)
                || self.contains(&display_path(&relation.target)))
    }

    fn matches(&self, fact: &Fact) -> bool {
        if self.scope == Scope::Gaps && !gap(fact) {
            return false;
        }
        if self.scope == Scope::Fields && fact.section() == Section::Missing {
            return false;
        }
        if self.needle.is_empty() {
            return self.scope == Scope::Gaps || fact.section() != Section::Missing;
        }
        [
            Some(fact.label.as_str()),
            fact.value.as_deref(),
            fact.raw.as_deref(),
            fact.error.as_deref(),
            Some(&fact.origin),
        ]
        .into_iter()
        .flatten()
        .any(|s| self.contains(s))
            || self.contains(&display_path(&fact.source))
            || self.contains(&fact.outcome.to_string())
    }

    fn rows<'a>(&self, doc: &'a Document) -> Rows<'a> {
        let focus = doc.selected_fact();
        let mut rows = Rows::new();
        for (index, fact) in doc.facts.iter().enumerate() {
            let selected = focus.is_some_and(|f| std::ptr::eq(f, fact));
            let earlier = self.comparison.earlier.get(&index);
            if self.scope == Scope::Changes && earlier.is_none() {
                continue;
            }
            let old_match = self.scope == Scope::Changes
                && earlier.is_some_and(|change| self.contains(&change.before));
            if self.matches(fact) || old_match || (selected && self.overview()) {
                let section = if selected {
                    Section::Selected
                } else {
                    doc.section_for(fact)
                };
                rows.entry(section).or_default().push((index, fact));
            }
        }
        rows
    }

    fn annotations(
        &self,
        ui: &mut Ui,
        fact: &Fact,
        palette: &AppPalette,
        now: u64,
        focused: bool,
        show_path: bool,
    ) {
        let colors = WorkbenchColors::from_palette(palette);
        let detail = focused && fact.focused_detail(ui, colors);
        let matched_source = !self.needle.is_empty()
            && !self.contains(&fact.label)
            && !self.contains(fact.display_value());
        if detail || self.sources || matched_source {
            sources(ui, fact, palette, colors, now);
        } else if show_path {
            path_label(ui, &display_path(&fact.source), true);
        }
    }

    pub fn facts(
        &self,
        ui: &mut Ui,
        doc: &Document,
        palette: &AppPalette,
        mut overview: impl FnMut(&mut Ui) -> bool,
    ) -> usize {
        if self.scope == Scope::Related {
            return 0;
        }
        let rows = self.rows(doc);
        // An observed property and a missing one can share a label across
        // sections. Distinguish their sources even when Sources is off.
        let mut labels = BTreeMap::new();
        for (_, fact) in rows.values().flatten() {
            *labels.entry(fact.label.as_str()).or_default() += 1;
        }
        let count = rows.values().map(Vec::len).sum();
        let focused = count == 1 && !self.needle.is_empty();
        let colors = WorkbenchColors::from_palette(palette);
        let compact = self.overview() && !self.sources;
        if self.scope == Scope::Gaps {
            ui.colored_label(colors.text_secondary,
                "Optional fields can be absent. Last observations are marked when a refresh failed.");
        }
        let mut summarized = false;
        for (group, heading) in [
            (Section::Selected, "Selected attribute"),
            (Section::Registrations, "Registration counts"),
            (Section::Properties, "Properties"),
            (Section::Ancestors, "Parent devices"),
            (Section::BusDevices, "Other devices on this bus"),
            (Section::Processes, "Process associations"),
            (Section::Interface, "Interface access"),
            (Section::Notes, "Scope and interpretation"),
            (Section::Missing, "Not exposed"),
        ] {
            if group == Section::Registrations
                && compact
                && super::overview::inventory(ui, doc, colors)
            {
                continue;
            }
            if group == Section::Properties && self.overview() {
                summarized = overview(ui);
            }
            let Some(group_rows) = rows.get(&group) else {
                continue;
            };
            if compact && summarized {
                egui::CollapsingHeader::new(format!("{heading} · {}", group_rows.len()))
                    .id_salt((&doc.path, heading))
                    .show(ui, |ui| {
                        self.section(ui, group_rows, group, focused, &labels, palette)
                    });
            } else {
                ui_ext::section_header(ui, heading, palette);
                self.section(ui, group_rows, group, focused, &labels, palette);
            }
        }
        count
    }

    fn section(
        &self,
        ui: &mut Ui,
        rows: &[(usize, &Fact)],
        group: Section,
        focused: bool,
        labels: &BTreeMap<&str, usize>,
        palette: &AppPalette,
    ) {
        let colors = WorkbenchColors::from_palette(palette);
        let now = super::model::now_ms();
        let tabular = self.scope == Scope::Changes && change_header(ui);
        let selected = group == Section::Selected && self.overview() && !self.sources;
        let fold = self.overview()
            && !self.sources
            && matches!(group, Section::Properties | Section::Ancestors);
        for (row, (index, fact)) in rows.iter().enumerate() {
            let fill = if selected || row % 2 == 0 {
                colors.panel
            } else {
                colors.canvas
            };
            ui.push_id(("fact", index, &fact.source, &fact.label), |ui| {
                egui::Frame::NONE
                    .fill(fill)
                    .inner_margin(egui::Margin::symmetric(7, 3))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        if self.scope == Scope::Changes
                            && let Some(old) = self.comparison.earlier.get(index)
                        {
                            change_row(ui, fact, old, tabular, palette, colors);
                        } else {
                            fact_row(ui, fact, selected, fold, palette, colors, now);
                        }
                        let show_path =
                            group == Section::BusDevices || labels[fact.label.as_str()] > 1;
                        self.annotations(ui, fact, palette, now, focused, show_path);
                    });
            });
        }
    }
}

pub(super) use super::overview::local_time;

fn change_header(ui: &mut Ui) -> bool {
    if ui.available_width() < 564. {
        return false;
    }
    egui::Frame::NONE
        .inner_margin(egui::Margin::symmetric(7, 0))
        .show(ui, |ui| {
            ui.columns(4, |cols| {
                for (col, title) in cols
                    .iter_mut()
                    .zip(["Field", "Earlier", "Now", "Difference"])
                {
                    col.strong(title);
                }
            });
        });
    true
}

fn change_row(
    ui: &mut Ui,
    fact: &Fact,
    change: &Change,
    tabular: bool,
    palette: &AppPalette,
    colors: WorkbenchColors,
) {
    let field = |ui: &mut Ui| {
        ui.horizontal_top(|ui| {
            if let Some(current) = &fact.value {
                copy(ui, current, "Copy current value", palette);
            }
            ui.add(egui::Label::new(RichText::new(&fact.label).strong()).wrap());
        });
    };
    let value = |ui: &mut Ui, label: &str, text: &str, color| {
        if !tabular {
            ui.weak(label);
        }
        ui.add(
            egui::Label::new(RichText::new(text).color(color))
                .wrap()
                .selectable(true),
        )
    };
    let earlier = |ui: &mut Ui| value(ui, "Earlier", &change.before, colors.text_secondary);
    let now = |ui: &mut Ui| value(ui, "Now", fact.display_value(), colors.accent);
    let difference = |ui: &mut Ui| {
        if let Some(delta) = &change.difference {
            value(ui, "Difference", delta, colors.text_primary).on_hover_text(
                "Now minus earlier, using the underlying readings. Changes in percentages are in percentage points (pp).",
            );
        } else if tabular {
            ui.weak("—")
                .on_hover_text("No comparable quantity with the same unit");
        }
    };
    if tabular {
        ui.columns(4, |cols| {
            field(&mut cols[0]);
            earlier(&mut cols[1]);
            now(&mut cols[2]);
            difference(&mut cols[3]);
        });
    } else {
        field(ui);
        if ui.available_width() >= 420. {
            ui.columns(if change.difference.is_some() { 3 } else { 2 }, |cols| {
                earlier(&mut cols[0]);
                now(&mut cols[1]);
                if let Some(column) = cols.get_mut(2) {
                    difference(column);
                }
            });
        } else {
            earlier(ui);
            now(ui);
            difference(ui);
        }
    }
}

fn gap(fact: &Fact) -> bool {
    fact.incomplete() || fact.outcome == Outcome::Missing
}

pub(super) fn copy(ui: &mut Ui, value: &str, label: &str, palette: &AppPalette) {
    let colors = WorkbenchColors::from_palette(palette);
    let button = ui_ext::icon_button(
        Icon::Copy,
        14.0,
        colors.panel,
        Some(colors.text_secondary),
        palette,
    )
    .small()
    .min_size(vec2(24.0, 22.0));
    let response = ui.add(button).on_hover_text(label);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
    if response.clicked() {
        ui.ctx().copy_text(value.to_owned());
    }
}

fn provenance(fact: &Fact, now: u64) -> String {
    let generation = fact
        .observed_generation
        .map_or_else(|| "unknown".into(), |g| g.to_string());
    format!(
        "{}\n{} · {} · {} ms ago · generation {}",
        display_path(&fact.source),
        fact.origin,
        fact.outcome,
        now.saturating_sub(fact.observed_ms),
        generation
    )
}

fn outcome(ui: &mut Ui, fact: &Fact, colors: WorkbenchColors) {
    let mut detail = fact.error.as_deref();
    if fact.outcome != Outcome::Observed || fact.retained {
        let status = fact.outcome.to_string();
        let message = if fact.retained {
            format!("Last observation · {status}")
        } else if let Some(error) = detail
            && error.starts_with(&status)
        {
            detail = None;
            error.to_owned()
        } else {
            status
        };
        let color = if fact.incomplete() {
            colors.warning
        } else {
            colors.text_secondary
        };
        ui.add(egui::Label::new(RichText::new(message).color(color)).wrap());
    }
    if let Some(error) = detail {
        ui.add(egui::Label::new(RichText::new(error).small().color(colors.text_secondary)).wrap());
    }
}

fn fact_row(
    ui: &mut Ui,
    fact: &Fact,
    selected: bool,
    fold: bool,
    palette: &AppPalette,
    colors: WorkbenchColors,
    now: u64,
) {
    let width = ui.available_width();
    let stacked = selected || width < 440.0;
    let label = if fact.label == "Owner" {
        "Owner · UID:GID"
    } else {
        &fact.label
    };
    let key = RichText::new(label).color(colors.text_secondary);
    if stacked {
        ui.add(egui::Label::new(key.clone()).wrap());
    }
    ui.horizontal_top(|ui| {
        if !stacked {
            let label_width = (width * 0.34).clamp(124.0, 300.0);
            ui.allocate_ui_with_layout(
                vec2(label_width, 20.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(label_width);
                    ui.add(egui::Label::new(key).wrap());
                },
            );
        }
        let value_width = (ui.available_width() - 32.0 - ui.spacing().item_spacing.x).max(32.0);
        ui.allocate_ui_with_layout(
            vec2(value_width, 20.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_width(value_width);
                if let Some(value) = &fact.value {
                    let fold = fold && !fact.incomplete();
                    reading(ui, fact, value, selected, fold, colors)
                        .on_hover_text(provenance(fact, now));
                }
                outcome(ui, fact, colors);
                if selected && let Some(note) = fact.explanation() {
                    ui.add(
                        egui::Label::new(RichText::new(note).color(colors.text_secondary)).wrap(),
                    );
                }
            },
        );
        if let Some(value) = &fact.value {
            copy(ui, value, "Copy value", palette);
        }
    });
}

fn reading(
    ui: &mut Ui,
    fact: &Fact,
    value: &str,
    selected: bool,
    fold: bool,
    colors: WorkbenchColors,
) -> egui::Response {
    if (fact.label == "Child device inventory" || fact.section() == Section::Processes)
        && let Some((summary, detail)) = value.split_once('\n')
    {
        let response = value_label(ui, RichText::new(summary).color(colors.text_primary), false);
        value_label(
            ui,
            RichText::new(detail).small().color(colors.text_secondary),
            false,
        );
        return response;
    }
    let text = if let Some(bits) = fact.mode_bits() {
        RichText::new(format!("{value}   {bits}")).monospace()
    } else if selected {
        let reading = fact.attribute_value();
        let size = if reading.chars().count() <= 72 {
            21.0
        } else {
            16.0
        };
        RichText::new(reading).size(size).strong()
    } else {
        RichText::new(fact.current_value())
    }
    .color(colors.text_primary);
    if let Some(Value::Selection { available, .. }) = &fact.semantic {
        let response = value_label(ui, text.strong(), false);
        if selected && (1..=12).contains(&available.len()) {
            ui.horizontal_wrapped(|ui| {
                ui.weak(format!("{} available", available.len()));
                for choice in available {
                    if choice == fact.current_value() {
                        ui.label(RichText::new(choice).strong().color(colors.accent));
                    } else {
                        ui.label(choice);
                    }
                }
            });
        } else if !available.is_empty() {
            let choices = format!(
                "{} available · {}",
                available.len(),
                available.join("  ·  ")
            );
            let choices = RichText::new(choices).small().color(colors.text_secondary);
            value_label(ui, choices, fold);
        }
        return response;
    }
    let inventory = value.len() > 100 || value.lines().count() > 3;
    value_label(ui, text, fold && inventory)
}

/// Keep long inventories from burying the rest of the object. Filtering,
/// source inspection and Copy always operate on the complete value.
fn value_label(ui: &mut Ui, text: RichText, fold: bool) -> egui::Response {
    if !fold {
        return ui.add(egui::Label::new(text).wrap().selectable(true));
    }
    let id = ui.make_persistent_id("expanded");
    let expanded = ui.data(|data| data.get_temp::<bool>(id).unwrap_or_default());
    let mut job = std::sync::Arc::unwrap_or_clone(egui::WidgetText::from(text).into_layout_job(
        ui.style(),
        egui::FontSelection::Default,
        ui.text_valign(),
    ));
    job.wrap.max_width = ui.available_width();
    if !expanded {
        job.wrap.max_rows = 3;
    }
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let elided = galley.elided;
    let response = ui.add(
        egui::Label::new(galley)
            .selectable(true)
            .show_tooltip_when_elided(false),
    );
    if (expanded || elided)
        && ui
            .small_button(if expanded { "Show less" } else { "Show all" })
            .clicked()
    {
        ui.data_mut(|data| data.insert_temp(id, !expanded));
    }
    response
}

/// Keep the distinguishing end of long sysfs paths visible. Only the display
/// string is shortened, never the path used for actions or verification.
pub(super) fn path_label(ui: &mut Ui, path: &str, small: bool) {
    let mut font = egui::TextStyle::Monospace.resolve(ui.style());
    if small {
        font.size = egui::TextStyle::Small.resolve(ui.style()).size;
    }
    let width = ui.available_width();
    let suffix = ui.fonts_mut(|fonts| {
        let mut remaining = width;
        let mut start = path.len();
        let ellipsis = fonts.glyph_width(&font, '…') + 1.0;
        for (offset, ch) in path.char_indices().rev() {
            remaining -= fonts.glyph_width(&font, ch);
            if remaining >= ellipsis {
                start = offset;
            } else if remaining < 0.0 {
                return format!("…{}", &path[start..]);
            }
        }
        path.to_owned()
    });
    ui.add(egui::Label::new(RichText::new(suffix).font(font)).truncate())
        .on_hover_text(path);
}

fn sources(ui: &mut Ui, fact: &Fact, palette: &AppPalette, colors: WorkbenchColors, now: u64) {
    if let Some(raw) = fact
        .raw
        .as_ref()
        .filter(|raw| Some(*raw) != fact.value.as_ref())
    {
        ui.horizontal_top(|ui| {
            copy(ui, raw, "Copy raw value", palette);
            ui.add(
                egui::Label::new(RichText::new(format!("Raw  {raw}")).monospace())
                    .wrap()
                    .selectable(true),
            );
        });
    }
    ui.add(
        egui::Label::new(
            RichText::new(provenance(fact, now))
                .small()
                .color(colors.text_secondary),
        )
        .wrap()
        .selectable(true),
    );
}
