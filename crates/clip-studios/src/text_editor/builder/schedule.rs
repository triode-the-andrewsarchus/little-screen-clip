//! Day-based editing of a Mermaid schedule. The renderer's calendar remains
//! authoritative for resolved dependencies, exclusions and implicit starts.
use super::*;
use canvas::{Pick, View};
use chrono::{DateTime, Datelike, Days, NaiveDate as Date};
use clip_diagrams::diagram::mermaid_source::{
    self, Model,
    families::gantt::{
        GanttTask, GanttTaskEndConstraint as End, GanttTaskStartConstraint as Start,
    },
};
use drawing::Surface;

mod edits;
mod panel;
mod timeline;

pub(super) fn parse(_: Format, s: &str) -> Result<Box<dyn Surface>, String> {
    Ok(Box::new(Schedule::read(s)?))
}

struct Job {
    task: GanttTask,
    line: Range<usize>,
    name: Range<usize>,
    flags: Vec<(String, Range<usize>)>,
    fields: Vec<Range<usize>>,
    start: Date,
    finish: Date,
    visible_end: Date,
    depends: Vec<usize>,
    removable: bool,
}

struct Schedule {
    jobs: Vec<Job>,
    title: drawing::Title,
    sections: Vec<String>,
    indent: String,
    iso: bool,
    calendar: bool,
    inclusive: bool,
    first: Date,
    last: Date,
    selected: Option<usize>,
    draft: Draft,
    new_name: String,
    section: String,
    duration: u32,
    note: Option<String>,
    drag: Option<(timeline::Drag, f32)>,
    scroll_to: Option<usize>,
}

#[derive(Default)]
struct Draft {
    name: String,
    start: String,
    end: String,
}

fn date(ms: i64) -> Result<Date, String> {
    DateTime::from_timestamp_millis(ms)
        .map(|d| d.date_naive())
        .ok_or_else(|| "Date outside the calendar.".into())
}

fn shift(d: Date, count: i64) -> Option<Date> {
    let delta = Days::new(count.unsigned_abs());
    let next = if count < 0 {
        d.checked_sub_days(delta)
    } else {
        d.checked_add_days(delta)
    }?;
    (1..=9999).contains(&next.year()).then_some(next)
}

fn iso_date(s: &str) -> Option<Date> {
    let date = Date::parse_from_str(s, "%Y-%m-%d").ok()?;
    (date.to_string() == s).then_some(date)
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
            .take_while(|r| {
                matches!(
                    &s[(*r).clone()],
                    "active" | "crit" | "done" | "milestone" | "vert"
                )
            })
            .count();
        if !(1..=3).contains(&(fields.len() - count)) || fields.iter().any(Range::is_empty) {
            return Err("Use Source for an incomplete task.".into());
        }
        let flags = (0..count)
            .map(|i| {
                let r = fields[i].clone();
                (s[r.clone()].to_owned(), r.start..fields[i + 1].start)
            })
            .collect();
        fields.drain(..count);
        let start = date(task.start_ms)?;
        let finish = date(task.end_ms)?;
        let visible_end = date(task.render_end_ms.unwrap_or(task.end_ms))?;
        if !task.processed || task.start_ms > task.end_ms {
            return Err(format!(
                "Check dates and dependencies for {}.",
                task.task.trim()
            ));
        }
        Ok(Self {
            name: offset..offset + task.task.trim().len(),
            task,
            line,
            start,
            finish,
            visible_end,
            flags,
            fields,
            depends: Vec::new(),
            removable: true,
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
    fn duration(&self) -> Option<u32> {
        match &self.task.end_constraint {
            End::Duration { value } => value.strip_suffix('d')?.parse().ok(),
            _ => None,
        }
    }
    fn label(&self) -> &str {
        self.task.task.trim()
    }
    fn draft(&self) -> Draft {
        Draft {
            name: self.label().into(),
            start: self.start.to_string(),
            end: self.duration().unwrap_or(1).to_string(),
        }
    }
}

impl Schedule {
    fn read(s: &str) -> Result<Self, String> {
        let Model::Gantt(model) = mermaid_source::parse(s)? else {
            return Err("Expected a Gantt chart.".into());
        };
        if model.tasks.len() > 512 {
            return Err("Schedule supports up to 512 tasks.".into());
        }
        let mut jobs = Vec::new();
        let mut lines = statements(s)
            .skip_while(|(t, ..)| !t.trim_start_matches('\u{feff}').starts_with("gantt"));
        let mut indent = "    ".to_string();
        let mut tasks = model.tasks;
        tasks.sort_by_key(|t| t.order);
        for t in tasks {
            let Some((_, offset, line)) = lines.find(|(text, ..)| {
                text.strip_suffix(t.raw.data.trim())
                    .is_some_and(|name| name.trim() == t.task.trim())
            }) else {
                return Err("Use one complete task per source line.".into());
            };
            if !t.raw.data.trim().starts_with(':') {
                return Err("Expected a task declaration.".into());
            }
            indent = s[line.start..offset].to_owned();
            let mut job = Job::parse(t, s, offset, line)?;
            job.removable = !model.links.contains_key(&job.task.id)
                && !model.click_events.contains_key(&job.task.id);
            jobs.push(job);
        }
        let today = DateTime::<chrono::Utc>::from(std::time::SystemTime::now()).date_naive();
        let first = jobs.iter().map(|t| t.start).min().unwrap_or(today);
        let last = jobs.iter().map(|t| t.finish).max().unwrap_or(first);
        let mut schedule = Self {
            jobs,
            first,
            last,
            indent,
            sections: model.sections,
            title: drawing::Title::read(s, model.title),
            iso: model.date_format == "YYYY-MM-DD",
            calendar: !model.includes.is_empty() || !model.excludes.is_empty(),
            inclusive: model.inclusive_end_dates,
            selected: None,
            draft: Draft::default(),
            duration: 2,
            new_name: String::new(),
            section: String::new(),
            note: None,
            drag: None,
            scroll_to: None,
        };
        schedule.resolve()?;
        Ok(schedule)
    }
    fn resolve(&mut self) -> Result<(), String> {
        let mut ids = std::collections::HashMap::new();
        for (i, j) in self.jobs.iter().enumerate() {
            if ids.insert(j.task.id.clone(), i).is_some() {
                return Err(format!("Duplicate task ID {}.", j.task.id));
            }
        }
        let mut referenced = Vec::new();
        for job in &mut self.jobs {
            job.depends = job
                .incoming()
                .iter()
                .chain(job.until())
                .map(|id| {
                    ids.get(id)
                        .copied()
                        .ok_or_else(|| format!("Missing task {id}."))
                })
                .collect::<Result<_, _>>()?;
            referenced.extend_from_slice(&job.depends);
        }
        for i in referenced {
            self.jobs[i].removable = false
        }
        Ok(())
    }
    fn select(&mut self, selected: Option<usize>) {
        self.selected = selected;
        self.note = None;
        self.draft = selected.map(|i| self.jobs[i].draft()).unwrap_or_default();
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::render;
    use super::*;

    const BUILD: &str = include_str!("../../../../../docs/examples/diagrams/build.mermaid");
    fn checked(s: &str) -> Schedule {
        let schedule = Schedule::read(s).unwrap_or_else(|e| panic!("{e}\n{s}"));
        render(Format::Mermaid, s);
        schedule
    }

    #[test]
    fn shifting_a_task_propagates_dependencies_without_rewriting_them() {
        let s = BUILD.replace('\n', "\r\n");
        let chart = checked(&s);
        let moved = chart.jobs[0].shift_by(&s, 2).unwrap();
        assert_eq!(moved, s.replace("08-01", "08-03"));
        let after = checked(&moved);
        assert_eq!(after.jobs[1].start, shift(chart.jobs[1].start, 2).unwrap());
        assert_eq!(after.jobs[3].start, shift(chart.jobs[3].start, 2).unwrap());
        assert_eq!(after.jobs[2].start, chart.jobs[2].start);
        assert!(!chart.jobs[1].movable());
        let longer = chart.jobs[1].resize(&s, 3).unwrap();
        assert_eq!(longer, s.replace("pins, 5d", "pins, 8d"));
        checked(&longer);
    }
    #[test]
    fn dependencies_are_additive_and_cannot_create_cycles_or_dangling_links() {
        let chart = Schedule::read(BUILD).unwrap();
        assert!(chart.attach(BUILD, 3, 0).is_err());
        assert!(chart.attach(BUILD, 0, 1).is_err());
        assert!(!chart.can_remove(0) && chart.can_remove(3));
        let after = chart.attach(BUILD, 2, 1).unwrap();
        assert_eq!(after, BUILD.replace("after pins", "after pins case"));
        let next = checked(&after);
        assert_eq!(next.jobs[1].start, chart.jobs[2].finish);
        assert_eq!(next.detach(&after, 1, "case").unwrap(), BUILD);
        let split = chart.detach(BUILD, 1, "pins").unwrap();
        assert_eq!(split, BUILD.replace("after pins", "2026-08-04"));
        checked(&split);
    }
    #[test]
    fn implied_starts_flags_milestones_and_exclusions_survive_token_edits() {
        let s = "gantt\ndateFormat YYYY-MM-DD\nexcludes weekends\n    %% schedule\n    A : done, 2026-06-05, 2d\n    B :3d\n    C :milestone, c1, after task2, 0d\n";
        let chart = checked(s);
        assert_eq!(chart.jobs[0].finish.to_string(), "2026-06-09");
        assert!(!chart.jobs[0].resizeable(chart.calendar));
        assert!(!chart.jobs[2].resizeable(false));
        assert_eq!(
            chart.jobs[0].status(s, "active"),
            s.replace("done", "active")
        );
        let b = chart.detach(s, 1, "task1").unwrap();
        assert_eq!(b, s.replace(":3d", ":2026-06-09, 3d"));
        let c = checked(&b);
        let active = c.jobs[1].status(&b, "active");
        assert_eq!(checked(&active).jobs[1].status(&active, "active"), b);
    }
    #[test]
    fn fixed_end_shifts_and_new_sections_keep_authored_data() {
        let s = "gantt\n  title Release\n  Plan :p, 2026-10-29, 2026-11-04\n";
        let mut chart = Schedule::read(s).unwrap();
        let next = chart.jobs[0].shift_by(s, 3).unwrap();
        assert!(next.ends_with("2026-11-01, 2026-11-07\n"));
        checked(&next);
        let mut view = View::default();
        chart.section = "Résumé".into();
        chart.new_name = "New task".into();
        let new = chart.create(s, &mut view, chart.last, 7);
        assert_eq!(
            new,
            format!("{s}  section Résumé\n  New task :work2, 2026-11-04, 7d\n")
        );
        let data = checked(&new);
        assert_eq!(data.jobs[1].task.id, view.focus.unwrap());
        assert_eq!(data.jobs[1].task.section, "Résumé");
    }
}
