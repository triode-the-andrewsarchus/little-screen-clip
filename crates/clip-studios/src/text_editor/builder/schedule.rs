//! Source-backed Mermaid planning. Each immutable index uses the native
//! schedule in source order, including implied starts and excluded dates.
use super::*;
use calendar::{
    Calendar, DAY, HOUR, MINUTE, SECOND, Window, duration_ms, duration_parts, elapsed, interval,
    shift,
};
use canvas::{Pick, View};
use chrono::{DateTime, Datelike, NaiveDate as Date, NaiveDateTime as Stamp};
use clip_diagrams::diagram::mermaid_source::{
    self, Model,
    families::gantt::{
        GanttDiagramModel, GanttTask, GanttTaskEndConstraint as End,
        GanttTaskStartConstraint as Start,
    },
};
use drawing::Surface;
use edits::{Edge, Link, link_id};

mod calendar;
mod edits;
mod panel;
#[cfg(test)]
mod tests;
mod timeline;
mod work;

pub(super) fn parse(_: Format, s: &str) -> Result<Box<dyn Surface>, String> {
    Ok(Box::new(Schedule::read(s)?))
}

struct Job {
    task: GanttTask,
    badge: String,
    line: Range<usize>,
    name: Range<usize>,
    flags: Vec<(String, Range<usize>)>,
    fields: Vec<Range<usize>>,
    times: Window,
    depends: Vec<usize>,
    successors: Vec<usize>,
    external: bool,
}

const FLAGS: [(&str, &str); 5] = [
    ("Active", "active"),
    ("Done", "done"),
    ("Critical", "crit"),
    ("Milestone", "milestone"),
    ("Marker", "vert"),
];

struct Schedule {
    jobs: Vec<Job>,
    title: drawing::Title,
    sections: Vec<Section>,
    indent: String,
    calendar: Calendar,
    rules: work::Rules,
    first: Stamp,
    last: Stamp,
    selected: Option<usize>,
    draft: Draft,
    new_name: String,
    section: String,
    destination: Option<usize>,
    make_section: bool,
    duration: u32,
    unit: &'static str,
    note: Option<String>,
    drag: Option<timeline::Gesture>,
    scroll_to: Option<usize>,
    query: String,
    focus_search: bool,
    tab: Tab,
}

#[derive(Default, Debug, PartialEq, Clone, Copy)]
enum Tab {
    #[default]
    Timing,
    Links,
    Details,
}

#[derive(Default, PartialEq)]
struct Draft {
    name: String,
    start: String,
    end: String,
    id: String,
    section: String,
    focus: bool,
}

struct Section {
    name: String,
    token: Option<Range<usize>>,
    insert_at: usize,
}

impl Section {
    fn read(s: &str, names: Vec<String>, jobs: &[Job]) -> Vec<Self> {
        let mut lines = mermaid_source::gantt_lines(s);
        names
            .into_iter()
            .enumerate()
            .map(|(i, name)| {
                let heading = lines.find(|(text, ..)| {
                    text.strip_prefix("section").is_some_and(|v| {
                        v.starts_with(char::is_whitespace) && v.trim() == name.trim()
                    })
                });
                let token = heading
                    .as_ref()
                    .map(|(text, at, _)| trimmed(s, at + "section".len()..at + text.len()));
                let insert_at = jobs
                    .iter()
                    .rev()
                    .find(|j| j.task.section_index == Some(i))
                    .map(|j| j.line.end)
                    .or_else(|| heading.map(|(_, _, line)| line.end))
                    .unwrap_or(s.len());
                Self {
                    name,
                    token,
                    insert_at,
                }
            })
            .collect()
    }
}
fn fields(s: &str, body: Range<usize>) -> Vec<Range<usize>> {
    let mut start = body.start;
    s[body]
        .split(',')
        .map(|raw| {
            let offset = start + raw.len() - raw.trim_start().len();
            start += raw.len() + 1;
            offset..offset + raw.trim().len()
        })
        .collect()
}

impl Job {
    fn parse(task: GanttTask, s: &str, offset: usize, line: Range<usize>) -> Result<Self, String> {
        let raw = task.raw.data.trim();
        let body = offset + s[offset..line.end].trim_end().len() - raw.len() + 1;
        let mut fields = fields(s, body..body + raw.len() - 1);
        let count = fields
            .iter()
            .take_while(|r| FLAGS.iter().any(|&(_, key)| key == &s[(*r).clone()]))
            .count();
        if !(1..=3).contains(&(fields.len() - count)) || fields.iter().any(Range::is_empty) {
            return Err("Use Source for an incomplete task.".into());
        }
        let flags: Vec<_> = (0..count)
            .map(|i| {
                let r = fields[i].clone();
                (s[r.clone()].to_owned(), r.start..fields[i + 1].start)
            })
            .collect();
        let badge = if flags.is_empty() {
            "Planned".to_owned()
        } else {
            FLAGS
                .iter()
                .filter_map(|&(title, key)| {
                    flags.iter().any(|(name, _)| name == key).then_some(title)
                })
                .collect::<Vec<_>>()
                .join(" · ")
        };
        fields.drain(..count);
        let times = Window::read(&task)?;
        if !task.processed || task.start_ms > task.end_ms {
            return Err(format!(
                "Check dates and dependencies for {}.",
                task.task.trim()
            ));
        }
        Ok(Self {
            name: offset..offset + task.task.trim().len(),
            task,
            badge,
            line,
            times,
            flags,
            fields,
            depends: Vec::new(),
            successors: Vec::new(),
            external: false,
        })
    }
    fn incoming(&self) -> &[String] {
        match &self.task.start_constraint {
            Start::After { dependency_ids } => dependency_ids,
            Start::PreviousTaskEnd { dependency_id } => dependency_id.as_slice(),
            _ => &[],
        }
    }
    fn until(&self) -> &[String] {
        match &self.task.end_constraint {
            End::Until { dependency_ids } => dependency_ids,
            _ => &[],
        }
    }
    fn explicit(&self) -> bool {
        self.fields.len() == 3
    }
    fn duration(&self) -> Option<&str> {
        match &self.task.end_constraint {
            End::Duration { value } => Some(value),
            _ => None,
        }
    }
    fn label(&self) -> &str {
        self.task.task.trim()
    }
    fn draft(&self, calendar: &Calendar) -> Draft {
        let start = match &self.task.start_constraint {
            Start::Fixed { value } => value.clone(),
            _ => calendar.write(self.times.start).unwrap_or_default(),
        };
        Draft {
            name: self.label().into(),
            start,
            end: self.task.raw.end_time.data.trim().into(),
            section: self.task.section.trim().into(),
            id: self.task.id.clone(),
            focus: false,
        }
    }
}

impl Schedule {
    fn read(s: &str) -> Result<Self, String> {
        let Model::Gantt(mut model) = mermaid_source::parse(s)? else {
            return Err("Expected a Gantt chart.".into());
        };
        if model.tasks.len() > 512 {
            return Err("Schedule supports up to 512 tasks.".into());
        }
        let header = mermaid_header(s).ok_or("Missing Gantt header.")?.1;
        let calendar = Calendar::new(&model);
        let jobs = Self::index(s, &mut model)?;
        let indent = jobs
            .first()
            .map_or("    ", |j| &s[j.line.start..j.name.start])
            .to_owned();
        let sections = Section::read(s, model.sections, &jobs);
        let today = DateTime::<chrono::Utc>::from(std::time::SystemTime::now()).date_naive();
        let first = jobs
            .iter()
            .map(|t| t.times.start)
            .min()
            .unwrap_or_else(|| today.and_hms_opt(0, 0, 0).unwrap());
        let last = jobs.iter().map(|t| t.times.finish).max().unwrap_or(first);
        let unit = if calendar.clock && elapsed(first, last) < 2 * DAY {
            "h"
        } else {
            "d"
        };
        let mut schedule = Self {
            jobs,
            first,
            last,
            indent,
            sections,
            title: drawing::Title::read(s, model.title),
            calendar,
            rules: work::Rules::read(s, header.end),
            selected: None,
            draft: Draft::default(),
            duration: 2,
            unit,
            new_name: String::new(),
            section: String::new(),
            destination: None,
            make_section: false,
            note: None,
            drag: None,
            scroll_to: None,
            query: String::new(),
            focus_search: false,
            tab: Tab::Timing,
        };
        schedule.resolve()?;
        Ok(schedule)
    }
    fn index(s: &str, model: &mut GanttDiagramModel) -> Result<Vec<Job>, String> {
        let mut lines = mermaid_source::gantt_lines(s);
        // Native tasks are in source order. Sorting by render order would lift
        // a late "vert" marker above the first source line.
        std::mem::take(&mut model.tasks)
            .into_iter()
            .map(|t| {
                let Some((_, offset, line)) = lines.find(|(text, ..)| {
                    text.strip_suffix(t.raw.data.trim())
                        .is_some_and(|name| name.trim() == t.task.trim())
                }) else {
                    return Err("Use one complete task per source line.".into());
                };
                if !t.raw.data.trim().starts_with(':') {
                    return Err("Expected a task declaration.".into());
                }
                let mut job = Job::parse(t, s, offset, line)?;
                job.external = model.links.contains_key(&job.task.id)
                    || model.click_events.contains_key(&job.task.id)
                    || !job.task.classes.is_empty();
                Ok(job)
            })
            .collect()
    }
    fn resolve(&mut self) -> Result<(), String> {
        let mut ids = std::collections::HashMap::new();
        for (i, j) in self.jobs.iter().enumerate() {
            if ids.insert(j.task.id.clone(), i).is_some() {
                return Err(format!("Duplicate task ID {}.", j.task.id));
            }
        }
        for i in 0..self.jobs.len() {
            let job = &self.jobs[i];
            let depends = job
                .incoming()
                .iter()
                .chain(job.until())
                .map(|id| {
                    ids.get(id)
                        .copied()
                        .ok_or_else(|| format!("Missing task {id}."))
                })
                .collect::<Result<Vec<_>, _>>()?;
            for &k in &depends {
                self.jobs[k].successors.push(i);
            }
            self.jobs[i].depends = depends;
        }
        Ok(())
    }
    fn select(&mut self, selected: Option<usize>) {
        self.selected = selected;
        self.note = None;
        self.tab = Tab::Timing;
        self.draft = selected
            .map(|i| self.jobs[i].draft(&self.calendar))
            .unwrap_or_default();
    }
    fn reveal(&mut self, index: usize) {
        self.select(Some(index));
        self.scroll_to = Some(index);
    }
}
