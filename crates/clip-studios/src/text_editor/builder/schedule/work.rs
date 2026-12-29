//! Index the literal calendar directives independently of authored dates.
//! Edits only touch an unambiguous token or add a standalone directive.
use super::*;
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Rules {
    at: usize,
    skips: HashMap<String, Vec<Range<usize>>>,
    weekend: Option<Range<usize>>,
    inclusive: Vec<Range<usize>>,
    top: Vec<Range<usize>>,
}

#[derive(Clone, Copy)]
pub(super) enum Rule {
    Skip(&'static str),
    Weekend,
    Inclusive,
    Top,
}

fn split<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let tail = text.strip_prefix(tag)?;
    tail.starts_with(char::is_whitespace)
        .then(|| tail.trim_start())
}

impl Rules {
    pub fn read(s: &str, at: usize) -> Self {
        let mut rules = Self {
            at,
            ..Default::default()
        };
        for (text, start, line) in mermaid_source::gantt_lines(s) {
            if text.contains("%%") || text.contains(';') {
                continue;
            }
            match text {
                "inclusiveEndDates" => rules.inclusive.push(line),
                "topAxis" => rules.top.push(line),
                _ => rules.directive(text, start, line),
            }
        }
        rules
    }
    fn directive(&mut self, text: &str, start: usize, line: Range<usize>) {
        if split(text, "dateFormat").is_some() {
            self.at = line.end;
        }
        let end = start + text.len();
        if let Some(value) = split(text, "weekend") {
            self.weekend = Some(end - value.len()..end);
        }
        let Some(values) = split(text, "excludes") else {
            return;
        };
        let mut at = end - values.len();
        let spans: Vec<_> = values
            .split_inclusive(|c: char| c.is_whitespace() || c == ',')
            .filter_map(|word| {
                let value = word.trim_end_matches(|c: char| c.is_whitespace() || c == ',');
                let span = at..at + value.len();
                at += word.len();
                (!value.is_empty()).then_some((value, span))
            })
            .collect();
        for (i, (word, span)) in spans.iter().enumerate() {
            let cut = if spans.len() == 1 {
                line.clone()
            } else if i == 0 {
                span.start..spans[1].1.start
            } else {
                spans[i - 1].1.end..span.end
            };
            self.skips
                .entry(word.to_ascii_lowercase())
                .or_default()
                .push(cut);
        }
    }
}

impl Schedule {
    pub(super) fn calendar_edit(&self, s: &str, rule: Rule) -> Option<String> {
        let rules = &self.rules;
        let add = |value: &str| insert(s, rules.at, &format!("{}{value}", self.indent));
        let toggle = |present: bool, spans: &[Range<usize>], new: &str| {
            if !present {
                return Some(add(new));
            }
            let [span] = spans else { return None };
            Some(replace(s, span.clone(), ""))
        };
        match rule {
            Rule::Skip(day) => toggle(
                self.calendar.excludes.contains(day),
                rules.skips.get(day).map(Vec::as_slice).unwrap_or_default(),
                &format!("excludes {day}"),
            ),
            Rule::Weekend => {
                let value = if self.calendar.weekend == 5 {
                    "saturday"
                } else {
                    "friday"
                };
                match &rules.weekend {
                    Some(span) => Some(replace(s, span.clone(), value)),
                    None => Some(add(&format!("weekend {value}"))),
                }
            }
            Rule::Inclusive => toggle(
                self.calendar.inclusive,
                &rules.inclusive,
                "inclusiveEndDates",
            ),
            Rule::Top => toggle(self.calendar.top_axis, &rules.top, "topAxis"),
        }
    }

    pub(super) fn work_options(
        &mut self,
        ui: &mut Ui,
        p: &AppPalette,
        s: &str,
        view: &mut View,
    ) -> Option<String> {
        let width = ui.available_rect_before_wrap().width();
        let label = if width < 96. { "Days" } else { "Calendar" };
        let button = ui
            .add(ButtonRole::Secondary.button(label, p).compact())
            .on_hover_text("Choose working days and date options");
        let mut action = None;
        egui::Popup::menu(&button).show(|ui| {
            ui.strong("Work calendar");
            let mut skip = self.calendar.excludes.contains("weekends");
            if ui.checkbox(&mut skip, "Exclude weekends").changed() {
                action = Some(Rule::Skip("weekends"));
            }
            ui.horizontal(|ui| {
                ui.label("Weekend");
                for (start, label) in [(6, "Sat / Sun"), (5, "Fri / Sat")] {
                    if ui
                        .selectable_label(self.calendar.weekend == start, label)
                        .clicked()
                        && self.calendar.weekend != start
                    {
                        action = Some(Rule::Weekend);
                    }
                }
            });
            action = self.weekday_controls(ui).or(action);
            ui.separator();
            let mut inclusive = self.calendar.inclusive;
            let mut top = self.calendar.top_axis;
            if ui
                .checkbox(&mut inclusive, "Inclusive fixed end dates")
                .changed()
            {
                action = Some(Rule::Inclusive);
            }
            if ui
                .checkbox(&mut top, "Show upper axis in preview")
                .changed()
            {
                action = Some(Rule::Top);
            }
        });
        let edit = self.calendar_edit(s, action?);
        if edit.is_some() {
            view.focus = self.selected.map(|i| self.jobs[i].task.id.clone());
        } else {
            self.note = Some("Use Source for repeated or compound calendar rules.".into());
        }
        edit
    }
    fn weekday_controls(&self, ui: &mut Ui) -> Option<Rule> {
        let mut action = None;
        ui.label("Additional days off");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            for name in [
                "monday",
                "tuesday",
                "wednesday",
                "thursday",
                "friday",
                "saturday",
                "sunday",
            ] {
                let skip = self.calendar.excludes.contains(name);
                if ui
                    .selectable_label(skip, name[..2].to_uppercase())
                    .on_hover_text(format!("Toggle {name} exclusion"))
                    .clicked()
                {
                    action = Some(Rule::Skip(name));
                }
            }
        });
        action
    }
}
