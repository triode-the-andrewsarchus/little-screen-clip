//! Source changes always address the same indexed revision. No edit
//! serializes an entire statement or replaces a coincident numeric string.
use super::*;
use source::Caption;

type Changes = Vec<(Range<usize>, String)>;

pub(super) fn score(text: &str) -> Option<f64> {
    text.trim()
        .parse()
        .ok()
        .filter(|v| (0.0..=MAX_VALUE).contains(v))
}

fn number(v: f64) -> Result<String, String> {
    if !(0.0..=MAX_VALUE).contains(&v) {
        return Err("Enter a score between 0 and 10¹².".into());
    }
    Ok(if v == 0. { "0".into() } else { v.to_string() })
}

fn escaped(label: &str, quote: char) -> Result<String, String> {
    let text = label.trim();
    if text.is_empty()
        || text.chars().count() > 120
        || text.contains(['<', '>'])
        || text.chars().any(char::is_control)
    {
        return Err("Use 1–120 characters without line breaks or angle brackets.".into());
    }
    Ok(text
        .replace('\\', "\\\\")
        .replace(quote, &format!("\\{quote}")))
}

impl Caption {
    fn rename(&self, s: &str, label: &str) -> Result<String, String> {
        if let Some(value) = &self.payload {
            let quote = char::from(s.as_bytes()[value.end]);
            return Ok(replace(s, value.clone(), &escaped(label, quote)?));
        }
        let at = self.span.end;
        Ok(replace(
            s,
            at..at,
            &format!("[\"{}\"]", escaped(label, '"')?),
        ))
    }
}

impl Document {
    pub(super) fn score(&self, point: Point) -> f64 {
        self.data.curves[point.series].entries[point.axis]
    }

    pub(super) fn change(&self, mut point: Point, edit: Edit) -> Result<(String, Point), String> {
        let s = &self.source;
        let next = match edit {
            Edit::Score(value) => {
                if value == self.score(point) {
                    return Ok((s.clone(), point));
                }
                let token = self.curves[point.series].entries[point.axis].value.clone();
                replace(s, token, &number(value)?)
            }
            Edit::Rename(part, text) => {
                let caption = match part {
                    Part::Axis => &self.axes[point.axis],
                    Part::Series => &self.curves[point.series].name,
                };
                caption.rename(s, &text)?
            }
            Edit::Swap(axis) => {
                let before = std::mem::replace(&mut point.axis, axis);
                self.swap_axes(before, axis)
            }
            Edit::Add(part, label, base) => self.add(&mut point, part, &label, base)?,
            Edit::Remove(part) => self.remove(&mut point, part)?,
            Edit::Grid(options) => self.grid(&options)?,
            Edit::Heading(next) => next,
        };
        Ok((next, point))
    }

    fn swap_axes(&self, a: usize, b: usize) -> String {
        let s = &self.source;
        let mut changes = vec![];
        let mut exchange = |i: Range<usize>, j: Range<usize>| {
            changes.push((i.clone(), s[j.clone()].to_owned()));
            changes.push((j, s[i].to_owned()));
        };
        exchange(self.axes[a].span.clone(), self.axes[b].span.clone());
        // Reference-keyed scores stay at their original declarations.
        for row in self.curves.iter().filter(|row| !row.named) {
            exchange(row.entries[a].value.clone(), row.entries[b].value.clone());
        }
        patches(s, changes)
    }

    fn next_id(&self, part: Part) -> String {
        let prefix = if part == Part::Axis { "axis" } else { "series" };
        for i in 1.. {
            let name = format!("{prefix}{i}");
            if self.data.axes.iter().all(|a| a.name != name)
                && self.data.curves.iter().all(|c| c.name != name)
            {
                return name;
            }
        }
        unreachable!()
    }

    fn add(
        &self,
        point: &mut Point,
        part: Part,
        label: &str,
        base: Option<f64>,
    ) -> Result<String, String> {
        let id = self.next_id(part);
        let tag = format!("{id}[\"{}\"]", escaped(label, '"')?);
        let s = &self.source;
        match part {
            Part::Axis => {
                if self.axes.len() >= MAX_AXES {
                    return Err(format!("Use up to {MAX_AXES} axes."));
                }
                let at = self.axes.last().unwrap().span.end;
                let mut changes = vec![(at..at, format!(", {tag}"))];
                for (series, row) in self.curves.iter().enumerate() {
                    let end = row.entries.iter().map(|e| e.value.end).max().unwrap();
                    let key = if row.named {
                        format!("{id}: ")
                    } else {
                        String::new()
                    };
                    let v = number(base.unwrap_or(self.data.curves[series].entries[point.axis]))?;
                    changes.push((end..end, format!(", {key}{v}")));
                }
                point.axis = self.axes.len();
                Ok(patches(s, changes))
            }
            Part::Series => {
                if self.curves.len() >= MAX_SERIES {
                    return Err(format!("Use up to {MAX_SERIES} series."));
                }
                let values = self.data.curves[point.series]
                    .entries
                    .iter()
                    .map(|&v| number(base.unwrap_or(v)))
                    .collect::<Result<Vec<_>, _>>()?;
                point.series = self.curves.len();
                let end = self.curves.last().unwrap().span.end;
                let at = s[end..].find('\n').map_or(s.len(), |i| end + i + 1);
                let newline = format!("    curve {tag} {{{}}}", values.join(", "));
                Ok(insert(s, at, &newline))
            }
        }
    }

    fn remove(&self, point: &mut Point, part: Part) -> Result<String, String> {
        let mut edits = vec![];
        match part {
            Part::Axis => {
                if self.axes.len() <= 3 {
                    return Err("Keep at least three axes.".into());
                }
                let i = point.axis;
                let range = self.axes[i].span.clone();
                erase(&self.source, range, "axis", &mut edits)?;
                for curve in &self.curves {
                    erase(&self.source, curve.entries[i].whole.clone(), "", &mut edits)?;
                }
                point.axis = i.min(self.axes.len() - 2);
            }
            Part::Series => {
                if self.curves.len() <= 1 {
                    return Err("Keep at least one series.".into());
                }
                let range = self.curves[point.series].span.clone();
                erase(&self.source, range, "curve", &mut edits)?;
                point.series = point.series.min(self.curves.len() - 2);
            }
        }
        Ok(patches(&self.source, edits))
    }

    fn grid(&self, target: &RadarOptions) -> Result<String, String> {
        let before = &self.data.options;
        let mut changes = Changes::new();
        let mut extra = vec![];
        let options = [
            ("min", target.min != before.min, Some(number(target.min)?)),
            (
                "max",
                target.max != before.max,
                target.max.map(number).transpose()?,
            ),
            (
                "ticks",
                target.ticks != before.ticks,
                Some(number(target.ticks)?),
            ),
            (
                "graticule",
                target.graticule != before.graticule,
                Some(target.graticule.clone()),
            ),
            (
                "showLegend",
                target.show_legend != before.show_legend,
                Some(target.show_legend.to_string()),
            ),
        ];
        for (key, _, value) in options.into_iter().filter(|(_, changed, _)| *changed) {
            match (self.settings.get(key), value) {
                (Some(slot), Some(text)) => changes.push((slot.value.clone(), text)),
                (None, Some(text)) => extra.push(format!("{key} {text}")),
                (Some(slot), None) if slot.repeated => {
                    return Err("Resolve repeated max declarations in Source first.".into());
                }
                (Some(slot), None) => erase(&self.source, slot.whole.clone(), "", &mut changes)?,
                (None, None) => (),
            }
        }
        let chart = patches(&self.source, changes);
        if extra.is_empty() {
            Ok(chart)
        } else {
            let row = format!("    {}", extra.join(", "));
            Ok(insert(&chart, chart.len(), &row))
        }
    }
}

// Prefer the comma to the right of an item. When it is a standalone
// declaration, retain any comment after it on its own line.
fn erase(s: &str, span: Range<usize>, keyword: &str, edits: &mut Changes) -> Result<(), String> {
    const MESSAGE: &str = "Use Source to remove this entry without losing comments.";
    if s[span.clone()].contains("%%") {
        return Err(MESSAGE.into());
    }
    let before = s[..span.start].trim_end();
    let after = s[span.end..].trim_start();
    let range = if let Some(tail) = after.strip_prefix(',') {
        span.start..s.len() - tail.trim_start_matches([' ', '\t']).len()
    } else if let Some(head) = before.strip_suffix(',') {
        head.len()..span.end
    } else {
        let start = if keyword.is_empty() {
            span.start
        } else {
            before.strip_suffix(keyword).ok_or(MESSAGE)?.len()
        };
        declaration(s, start..span.end).ok_or(MESSAGE)?
    };
    edits.push((range, String::new()));
    Ok(())
}

fn declaration(s: &str, span: Range<usize>) -> Option<Range<usize>> {
    let line = drawing::entry_line(s, span.clone())?;
    let rest = s[span.end..line.end].trim();
    if rest.is_empty() {
        Some(line)
    } else {
        rest.starts_with("%%").then_some(span)
    }
}
