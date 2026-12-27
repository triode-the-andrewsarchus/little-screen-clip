//! Keep the native SVG and the editable calendar on the same timeline.
//!
//! In merman 0.10 an omitted dateFormat accepts ISO starts but interprets an
//! ISO end as a duration of zero. It also stops resolving a list of dependencies
//! once its first ID has a date, even if a later ID is still awaiting its row.
//! Supply the default format and put the last prerequisite to become available
//! first. Both adjustments apply to the parser input only.
use super::source::{
    Model,
    families::gantt::{
        GanttTask, GanttTaskEndConstraint as End, GanttTaskStartConstraint as Start,
    },
};
use std::{borrow::Cow, collections::HashMap};

pub(super) fn defaults(s: &str) -> Cow<'_, str> {
    let mut header = None;
    let mut front = false;
    let mut offset = 0;
    for line in s.split_inclusive('\n') {
        let t = line.trim().trim_start_matches('\u{feff}');
        offset += line.len();
        if header.is_some() {
            if t.split_whitespace().next() == Some("dateFormat") {
                return Cow::Borrowed(s);
            }
        } else if t == "---" {
            front = !front
        } else if !front && !t.is_empty() && !t.starts_with("%%") {
            if t != "gantt" {
                return Cow::Borrowed(s);
            }
            header = Some(offset);
        }
    }
    let Some(at) = header.filter(|&at| at < s.len()) else {
        return Cow::Borrowed(s);
    };
    let mut copy = s.to_string();
    copy.insert_str(at, "    dateFormat YYYY-MM-DD\n");
    Cow::Owned(copy)
}

fn times(tasks: &[GanttTask]) -> Option<HashMap<&str, usize>> {
    // One pass of the native scheduler visits tasks in source order. Resolve
    // readiness in the same order without duplicating its date arithmetic.
    let mut ready = HashMap::new();
    for pass in 0..=tasks.len().min(64) {
        let before = ready.len();
        for (i, t) in tasks.iter().enumerate() {
            if ready.contains_key(t.id.as_str()) {
                continue;
            }
            let start: &[String] = match &t.start_constraint {
                Start::After { dependency_ids } => dependency_ids,
                Start::PreviousTaskEnd { dependency_id } => dependency_id.as_slice(),
                _ => &[],
            };
            let end: &[String] = match &t.end_constraint {
                End::Until { dependency_ids } => dependency_ids,
                _ => &[],
            };
            if start
                .iter()
                .chain(end)
                .all(|id| ready.contains_key(id.as_str()))
            {
                ready.insert(t.id.as_str(), pass * tasks.len() + i);
            }
        }
        if ready.len() == tasks.len() {
            return Some(ready);
        }
        if before == ready.len() {
            break;
        }
    }
    None
}

fn prioritize(field: &str, pass: &HashMap<&str, usize>, round: usize) -> Option<String> {
    let mut words = field.split_whitespace();
    let keyword = words.next()?;
    if !matches!(keyword, "after" | "until") {
        return None;
    }
    let mut ids: Vec<_> = words.collect();
    if ids.len() < 2 {
        return None;
    }
    if round == 0 {
        return None;
    }
    let (index, _) = ids
        .iter()
        .enumerate()
        .max_by_key(|(_, id)| pass.get(**id).copied())?;
    if index == 0 {
        return None;
    }
    ids.swap(0, index);
    let pad = &field[..field.len() - field.trim_start().len()];
    Some(format!("{pad}{keyword} {}", ids.join(" ")))
}

pub(super) fn ordered(s: &str, model: &Model) -> Option<String> {
    let Model::Gantt(data) = model else {
        return None;
    };
    if data.tasks.len() > 1024 || data.tasks.iter().any(|t| t.vert) {
        return None;
    }
    let pass = times(&data.tasks)?;
    let mut changes = Vec::new();
    let mut lines = s.split_inclusive('\n');
    let mut offset = 0;
    for task in &data.tasks {
        let raw = task.raw.data.trim();
        let end = lines.find_map(|line| {
            let text = line.trim_end();
            let end = offset + text.len();
            offset += line.len();
            text.strip_suffix(raw)
                .filter(|name| name.trim() == task.task.trim())
                .map(|_| end)
        })?;
        let stage = pass[task.id.as_str()] / data.tasks.len();
        let mut at = end - raw.len() + 1;
        for field in raw.strip_prefix(':')?.split(',') {
            if let Some(value) = prioritize(field, &pass, stage) {
                changes.push((at..at + field.len(), value));
            }
            at += field.len() + 1;
        }
    }
    if changes.is_empty() {
        return None;
    }
    let mut adjusted = s.to_string();
    for (span, value) in changes.into_iter().rev() {
        adjusted.replace_range(span, &value);
    }
    Some(adjusted)
}

pub(super) fn render_source(s: &str) -> Cow<'_, str> {
    let input = defaults(s);
    if (input.contains("after ") || input.contains("until "))
        && input
            .lines()
            .take(80)
            .any(|line| line.trim().trim_start_matches('\u{feff}') == "gantt")
        && let Ok(model) = super::source::read(&input)
        && let Some(ordered) = ordered(&input, &model)
    {
        return Cow::Owned(ordered);
    }
    input
}

#[cfg(test)]
mod tests {
    use super::super::source;
    use super::*;
    #[test]
    fn default_dates_and_forward_references_keep_the_original_source_model() {
        let s = "gantt\n  A :a, 2026-01-01, 1d\n  B :b, after a c, 2d\n  C :c, 2026-01-03, 2026-01-07\n";
        let prepared = render_source(s);
        assert!(prepared.contains("dateFormat YYYY-MM-DD"));
        assert!(prepared.contains("after c a"));
        let Model::Gantt(model) = source::parse(s).unwrap() else {
            panic!()
        };
        let tasks = &model.tasks;
        assert_eq!(tasks[1].raw.data, ":b, after a c, 2d");
        assert_eq!(tasks[1].start_ms, tasks[2].end_ms);
        assert_eq!(tasks[2].end_ms - tasks[2].start_ms, 4 * 86_400_000);
        let Model::Gantt(rendered) = source::read(&prepared).unwrap() else {
            panic!()
        };
        assert_eq!(rendered.tasks[1].start_ms, tasks[1].start_ms);
    }
    #[test]
    fn ordinary_sources_pass_through() {
        for s in [
            "graph TD\n  gantt --> task",
            "gantt\n  dateFormat DD-MM-YYYY\n  T :15-02-2026, 2d\n",
            "---\ntitle: gantt\n---\npie\n \"time\" : 12\n",
        ] {
            assert_eq!(render_source(s), s);
        }
    }
}
