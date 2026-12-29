//! Pie sectors are keyed by their original source spans. Moving a boundary
//! reallocates only the adjacent pair. Individual amounts use the shared
//! bar scale from the data editor.
use super::*;
use canvas::{Pick, View};
use clip_diagrams::diagram::mermaid_source::Model;
use drawing::{Inspector, Surface};
use egui::{Color32, Pos2};
use numbers::{Extent, compact_number};
use std::f32::consts::{FRAC_PI_2, TAU};

mod panel;
mod wheel;

pub(super) fn parse(_: Format, s: &str) -> Result<Box<dyn Surface>, String> {
    Ok(Box::new(Pie::read(s)?))
}

struct Slice {
    name: String,
    amount: f64,
    label: Range<usize>,
    value: Range<usize>,
    line: Option<Range<usize>>,
}

struct Pie {
    title: drawing::Title,
    sections: Vec<Slice>,
    toggle: Range<usize>,
    selected: Option<usize>,
    rename: String,
    number: String,
    new_label: String,
    new_value: String,
    drag: Option<Drag>,
    live: Option<Vec<f64>>,
}
#[derive(Clone, Copy)]
enum Drag {
    Divider { index: usize, origin: f32 },
    Amount(usize),
}

fn amount(value: &str) -> Option<f64> {
    let v = value.trim().parse::<f64>().ok()?;
    (v.is_finite() && (0.0..=1e15).contains(&v)).then_some(v)
}

impl Pie {
    fn read(s: &str) -> Result<Self, String> {
        let (model, facts) = little_clip_core::diagram::mermaid::capture(s, "pie")?;
        let Model::Pie(pie) = model else {
            return Err("Expected a pie chart.".into());
        };
        let symbols: Vec<_> = facts
            .symbols
            .iter()
            .filter(|n| n.detail.as_deref() == Some("pie section"))
            .collect();
        if symbols.len() != pie.sections.len() {
            return Err("Give every slice a unique label in Source.".into());
        }
        if symbols.len() > 128 {
            return Err("The chart supports up to 128 slices.".into());
        }
        let mut sections = Vec::new();
        for (section, symbol) in pie.sections.into_iter().zip(symbols) {
            let label = symbol.selection.start..symbol.selection.end;
            let span = symbol.span.start..symbol.span.end;
            let value = facts
                .expected_syntax
                .iter()
                .map(|v| v.span.start..v.span.end)
                .find(|r| {
                    r.start > label.end
                        && r.end <= span.end
                        && s.get(r.clone()).and_then(amount) == Some(section.value)
                })
                .ok_or("Use nonnegative numbers up to 10¹⁵ for slices.")?;
            if s.get(label.clone()).is_none() || section.label != symbol.name {
                return Err("Ambiguous pie label.".into());
            }
            sections.push(Slice {
                name: section.label,
                amount: section.value,
                label,
                value,
                line: drawing::entry_line(s, span),
            });
        }
        let (header, offset, _) = statements(s)
            .find(|(t, ..)| {
                t.trim_start_matches('\u{feff}').split_whitespace().next() == Some("pie")
            })
            .ok_or("Missing pie header.")?;
        let at = offset + header.find("pie").unwrap() + 3;
        let toggle = if pie.show_data {
            let raw = &s[at..];
            let rest = raw.trim_start();
            if !rest.starts_with("showData") {
                return Err("Use Source to change the pie header.".into());
            }
            at..s.len() - rest.len() + 8
        } else {
            at..at
        };
        let mut chart = Self {
            title: drawing::Title::read(s, pie.title),
            sections,
            toggle,
            selected: None,
            rename: String::new(),
            number: String::new(),
            new_label: String::new(),
            new_value: "1".into(),
            drag: None,
            live: None,
        };
        if !chart.sections.is_empty() {
            chart.select(0);
        }
        Ok(chart)
    }
    fn select(&mut self, i: usize) {
        self.selected = Some(i);
        self.rename = self.sections[i].name.clone();
        self.number = self.sections[i].amount.to_string();
    }
    fn values(&self) -> Vec<f64> {
        self.sections.iter().map(|s| s.amount).collect()
    }
    fn save_values(&self, s: &str, values: &[f64]) -> String {
        let changes = self
            .sections
            .iter()
            .zip(values)
            .filter(|(entry, v)| entry.amount != **v)
            .map(|(entry, v)| (entry.value.clone(), v.to_string()))
            .collect();
        patches(s, changes)
    }
    fn valid_label(&self, label: &str) -> bool {
        plain(label) && self.sections.iter().all(|slice| slice.name != label.trim())
    }
    fn append(&self, s: &str) -> String {
        let pad = self
            .sections
            .first()
            .and_then(|section| section.line.clone())
            .map_or("    ", |r| {
                let t = &s[r];
                &t[..t.len() - t.trim_start().len()]
            });
        insert(
            s,
            s.len(),
            &format!(
                "{pad}\"{}\" : {}",
                self.new_label.trim(),
                amount(&self.new_value).unwrap()
            ),
        )
    }
    fn show_values(&self, s: &str) -> String {
        let name = if self.toggle.is_empty() {
            " showData"
        } else {
            ""
        };
        replace(s, self.toggle.clone(), name)
    }
    fn reorder(&self, s: &str, view: &mut View, i: usize, j: usize) -> Option<String> {
        let ranges = [
            self.sections[i].line.clone()?,
            self.sections[j].line.clone()?,
        ];
        view.focus = Some(j.to_string());
        Some(swap(s, ranges))
    }
}

fn share(values: &mut [f64], index: usize, fraction: f32) {
    let total = values.iter().sum::<f64>();
    let a = values[index];
    let b = values[index + 1];
    let pair = a + b;
    let precision = if pair >= 10. && a.fract() == 0. && b.fract() == 0. {
        1.
    } else if pair >= 1. {
        100.
    } else {
        10f64.powf(3. - pair.max(1e-10).log10().floor())
    };
    let left = ((a + f64::from(fraction) * total) * precision).round() / precision;
    values[index] = left.clamp(0., pair);
    let rest = pair - values[index];
    let clean = (rest * precision).round() / precision;
    values[index + 1] = if (clean - rest).abs() < 1e-12 * pair {
        clean
    } else {
        rest
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    const LOAD: &str = include_str!("../../../../../docs/examples/diagrams/build-time.mermaid");
    fn checked(s: &str) -> Pie {
        let chart = Pie::read(s).unwrap_or_else(|error| panic!("{s}\n{error}"));
        super::super::tests::render(Format::Mermaid, s);
        chart
    }
    #[test]
    fn redistributing_a_pair_touches_only_their_values() {
        let s = LOAD
            .replace("32", "32  %% keep")
            .replace("Package", "Über")
            .replace('\n', "\r\n");
        let chart = checked(&s);
        let mut values = chart.values();
        share(&mut values, 0, 0.1);
        assert_eq!(values, [38., 12., 10.]);
        let result = chart.save_values(&s, &values);
        assert_eq!(result, s.replace("32", "38").replace("18", "12"));
        checked(&result);
        share(&mut values, 1, -0.95);
        assert_eq!(values, [38., 0., 22.]);
        checked(&chart.save_values(&s, &values));
    }
    #[test]
    fn reorder_rename_toggle_and_append_retain_untouched_text() {
        let mut chart = checked(LOAD);
        let mut view = View::default();
        let reordered = chart.reorder(LOAD, &mut view, 1, 2).unwrap();
        assert_eq!(checked(&reordered).sections[1].name, "Package");
        let changed = replace(LOAD, chart.sections[0].label.clone(), "Compile v2");
        assert_eq!(changed, LOAD.replace("Compile", "Compile v2"));
        checked(&changed);
        let toggled = chart.show_values(LOAD);
        assert_eq!(toggled, LOAD.replacen(" showData", "", 1));
        assert_eq!(checked(&toggled).show_values(&toggled), LOAD);
        chart.new_label = "Deploy".into();
        chart.new_value = "3.25".into();
        let new = chart.append(LOAD);
        assert_eq!(checked(&new).values(), [32., 18., 10., 3.25]);
    }
    #[test]
    fn ambiguous_and_invalid_data_are_not_written() {
        assert!(Pie::read("pie\n\"X\" : 1\n\"X\" : 4\n").is_err());
        for value in ["-1", "NaN", "inf", "33d", ""] {
            assert!(amount(value).is_none())
        }
        let mut pair = [1.25, 2.75];
        share(&mut pair, 0, -0.1);
        assert_eq!(pair, [0.85, 3.15]);
    }
}
