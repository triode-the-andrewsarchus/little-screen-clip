use super::*;

impl Job {
    pub(super) fn status(&self, s: &str, flag: &str) -> String {
        if let Some((_, span)) = self.flags.iter().find(|(tag, _)| tag == flag) {
            return replace(s, span.clone(), "");
        }
        let exclusive = match flag {
            "done" => "active",
            "active" => "done",
            "milestone" => "vert",
            "vert" => "milestone",
            _ => "",
        };
        if let Some((old, r)) = self.flags.iter().find(|(tag, _)| tag == exclusive) {
            return replace(s, r.start..r.start + old.len(), flag);
        }
        let at = self
            .flags
            .first()
            .map_or(self.fields[0].start, |f| f.1.start);
        replace(s, at..at, &format!("{flag}, "))
    }
    fn start_token(&self, value: &str) -> (Range<usize>, String) {
        let len = self.fields.len();
        if len == 1 {
            let pos = self.fields[0].start;
            (pos..pos, format!("{value}, "))
        } else {
            (self.fields[len - 2].clone(), value.to_string())
        }
    }
    pub(super) fn finish(&self) -> Range<usize> {
        self.fields.last().unwrap().clone()
    }
    pub(super) fn from(&self, s: &str, token: &str) -> String {
        let (span, value) = self.start_token(token);
        replace(s, span, &value)
    }
    pub(super) fn fixed(&self, cal: &Calendar) -> bool {
        matches!(&self.task.start_constraint,Start::Fixed{value} if cal.parse(value)==Some(self.times.start))
    }
    fn fixed_end(&self, cal: &Calendar) -> Option<Stamp> {
        let End::Fixed { value } = &self.task.end_constraint else {
            return None;
        };
        cal.parse_end(value)
    }
    pub(super) fn movable(&self, cal: &Calendar) -> bool {
        self.fixed(cal) && (self.duration().is_some() || self.fixed_end(cal).is_some())
    }
    pub(super) fn resizeable(&self, cal: &Calendar) -> bool {
        !self.task.milestone
            && !self.task.vert
            && (self.duration().and_then(duration_ms).is_some() || self.fixed_end(cal).is_some())
    }
    pub(super) fn valid_length(&self, token: &str) -> bool {
        let Some((count, _)) = duration_parts(token) else {
            return false;
        };
        self.task.milestone || self.task.vert || count.parse::<f64>().is_ok_and(|n| n > 0.)
    }
    pub(super) fn trim_start(&self, cal: &Calendar) -> bool {
        self.fixed(cal)
            && !self.task.milestone
            && !self.task.vert
            && (self.duration().is_none()
                || cal.excludes.is_empty() && self.duration().and_then(duration_ms).is_some())
    }
    fn resize_duration(&self, delta: i64) -> Option<String> {
        let raw = self.duration()?;
        let (old, unit) = duration_ms(raw)?;
        let next = old.checked_add(delta)?;
        if next <= 0 || next > DAY * 36500 {
            return None;
        }
        if next % unit == 0 {
            return Some(format!("{}{}", next / unit, duration_parts(raw)?.1));
        }
        Some(interval(next))
    }
    pub(super) fn allows(&self, cal: &Calendar, edge: Edge) -> bool {
        match edge {
            Edge::Move => self.movable(cal),
            Edge::Start => self.trim_start(cal),
            Edge::Finish => self.resizeable(cal),
        }
    }
    pub(super) fn retime(&self, s: &str, cal: &Calendar, edge: Edge, delta: i64) -> Option<String> {
        if delta == 0 || !self.allows(cal, edge) {
            return None;
        }
        let mut changes = Vec::new();
        if edge != Edge::Finish {
            let date = shift(self.times.start, delta)?;
            changes.push(self.start_token(&cal.write(date)?));
        }
        let end = match (edge, self.duration()) {
            (Edge::Move, Some(_)) | (Edge::Start, None) => None,
            (Edge::Start, Some(_)) => Some(self.resize_duration(delta.checked_neg()?)?),
            (Edge::Finish, Some(_)) => Some(self.resize_duration(delta)?),
            (_, None) => Some(cal.write_end(shift(self.fixed_end(cal)?, delta)?)?),
        };
        if let Some(end) = end {
            changes.push((self.finish(), end));
        }
        Some(patches(s, changes))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Edge {
    Move,
    Start,
    Finish,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Link {
    After,
    Until,
}

impl Link {
    pub fn ids(self, job: &Job) -> &[String] {
        match self {
            Self::After => job.incoming(),
            Self::Until => job.until(),
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::After => "After",
            Self::Until => "Until",
        }
    }
    fn token(self, job: &Job, text: &str) -> (Range<usize>, String) {
        match self {
            Self::After => job.start_token(text),
            Self::Until => (job.finish(), text.into()),
        }
    }
    fn freeze(self, job: &Job, calendar: &Calendar) -> Option<String> {
        match self {
            Self::After => calendar.write(job.times.start),
            Self::Until => {
                let end = if calendar.inclusive {
                    shift(job.times.finish, -DAY)?
                } else {
                    job.times.finish
                };
                calendar.write_end(end)
            }
        }
    }
}

pub(super) fn link_id(id: &str) -> bool {
    !id.is_empty()
        && id != "__proto__"
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

impl Schedule {
    pub(super) fn reachable(&self, i: usize) -> Vec<bool> {
        let mut todo = vec![i];
        let mut seen = vec![false; self.jobs.len()];
        while let Some(current) = todo.pop() {
            if !seen[current] {
                seen[current] = true;
                todo.extend_from_slice(&self.jobs[current].successors);
            }
        }
        seen
    }
    pub(super) fn attach(
        &self,
        s: &str,
        from: usize,
        to: usize,
        link: Link,
    ) -> Result<String, String> {
        let prior = &self.jobs[from];
        let job = &self.jobs[to];
        if self.reachable(to)[from] {
            return Err("That dependency would form a cycle.".into());
        }
        let ids = link.ids(job);
        if ids.contains(&prior.task.id) {
            return Err("These tasks are already linked.".into());
        }
        if !link_id(&prior.task.id) {
            return Err("Use Source to link this identifier.".into());
        }
        let (span, _) = link.token(job, "");
        let id = &prior.task.id;
        if !ids.is_empty() && !span.is_empty() {
            return Ok(replace(s, span.end..span.end, &format!(" {id}")));
        }
        let mut ids = ids.to_vec();
        ids.push(id.clone());
        let value = format!("{} {}", link.title().to_lowercase(), ids.join(" "));
        Ok(patches(s, vec![link.token(job, &value)]))
    }
    pub(super) fn detach(&self, s: &str, index: usize, id: &str, link: Link) -> Option<String> {
        let job = &self.jobs[index];
        let ids = link.ids(job);
        if !ids.iter().any(|i| i == id) {
            return None;
        }
        let keep: Vec<_> = ids.iter().filter(|i| *i != id).cloned().collect();
        let value = if keep.is_empty() {
            link.freeze(job, &self.calendar)?
        } else {
            format!("{} {}", link.title().to_lowercase(), keep.join(" "))
        };
        Some(patches(s, vec![link.token(job, &value)]))
    }
}
impl Schedule {
    pub(super) fn rename_id(&self, s: &str, index: usize, id: &str) -> Option<String> {
        let job = &self.jobs[index];
        if !job.explicit()
            || job.external
            || !link_id(id)
            || matches!(id, "active" | "done" | "crit" | "vert" | "milestone")
            || self.jobs.iter().any(|j| j.task.id == id)
        {
            return None;
        }
        let mut changes = vec![(job.fields[0].clone(), id.into())];
        for other in &self.jobs {
            for link in [Link::After, Link::Until] {
                if !link.ids(other).contains(&job.task.id) {
                    continue;
                }
                let (span, _) = link.token(other, "");
                if span.is_empty() {
                    continue;
                }
                let mut start = span.start;
                for word in s[span.clone()].split_inclusive(char::is_whitespace) {
                    if start > span.start && word.trim_end() == job.task.id {
                        changes.push((start..start + job.task.id.len(), id.into()));
                    }
                    start += word.len();
                }
            }
        }
        Some(patches(s, changes))
    }
    pub(super) fn can_remove(&self, index: usize) -> bool {
        let job = &self.jobs[index];
        !job.external
            && job.successors.is_empty()
            && (job.explicit() || self.jobs[index + 1..].iter().all(Job::explicit))
    }
    fn fresh_id(&self) -> String {
        let mut count = self.jobs.len() + 1;
        loop {
            let id = format!("work{count}");
            if self.jobs.iter().all(|job| job.task.id != id) {
                return id;
            }
            count += 1;
        }
    }
    /// Inserting immediately before an implicit start would silently change
    /// its predecessor. Keep that pair together, including across sections.
    pub(super) fn can_insert(&self, at: usize) -> bool {
        self.jobs
            .iter()
            .find(|j| j.line.start >= at)
            .is_none_or(|j| !matches!(j.task.start_constraint, Start::PreviousTaskEnd { .. }))
    }
    pub(super) fn move_task(&self, s: &str, i: usize, at: usize) -> Result<String, String> {
        let job = &self.jobs[i];
        if !job.explicit()
            || self.jobs.iter().any(|j| {
                !j.explicit()
                    && matches!(j.task.start_constraint, Start::PreviousTaskEnd { .. })
                    && j.depends.contains(&i)
            })
        {
            return Err("Keep implicit IDs and adjacent implicit starts together.".into());
        }
        if !self.can_insert(at) {
            return Err("This would change an implied start.".into());
        }
        let prefix = &s[job.line.start..job.name.start];
        drawing::move_lines(s, job.line.clone(), at, prefix, prefix).map_err(str::to_owned)
    }
    pub(super) fn destination(&self, s: &str) -> usize {
        self.destination
            .map_or(s.len(), |k| self.sections[k].insert_at)
    }
    pub(super) fn new_duration(&self) -> String {
        format!("{}{}", self.duration, self.unit)
    }
    pub(super) fn create(
        &self,
        s: &str,
        view: &mut View,
        start: &str,
        duration: &str,
    ) -> Option<String> {
        let at = self.destination(s);
        let (count, _) = duration_parts(duration)?;
        if !self.valid_new() || !self.can_insert(at) {
            return None;
        }
        let id = self.fresh_id();
        let name = match self.new_name.trim() {
            "" => "New task",
            v => v,
        };
        let mut text = String::new();
        if self.make_section && !self.section.trim().is_empty() {
            text.push_str(&format!(
                "{}section {}{}",
                self.indent,
                self.section.trim(),
                newline(s)
            ));
        }
        let flag = if count.parse::<f64>().ok()? == 0. {
            "milestone, "
        } else {
            ""
        };
        text.push_str(&format!(
            "{}{name} :{flag}{id}, {start}, {duration}",
            self.indent
        ));
        view.focus = Some(id);
        Some(insert(s, at, &text))
    }
    pub(super) fn duplicate(&self, s: &str, i: usize, view: &mut View) -> Option<String> {
        let job = &self.jobs[i];
        if !self.can_insert(job.line.end) {
            return None;
        }
        let id = self.fresh_id();
        let span = job.fields[0].clone();
        let suffix = &s[span.start..job.line.end].trim_end_matches(['\r', '\n']);
        let body = match job.fields.len() {
            1 => format!("{id}, after {}, {suffix}", job.incoming().first()?),
            2 => format!("{id}, {suffix}"),
            _ => format!("{id}{}", &suffix[span.len()..]),
        };
        let prefix = &s[job.line.start..job.name.end];
        let middle = &s[job.name.end..span.start];
        let copy = format!("{prefix} copy{middle}{body}");
        view.focus = Some(id);
        Some(insert(s, job.line.end, &copy))
    }
}
impl Schedule {
    pub(super) fn successor(&self, s: &str, view: &mut View, i: usize) -> Option<String> {
        let job = &self.jobs[i];
        if !link_id(&job.task.id)
            || !self.can_insert(job.line.end)
            || duration_parts(&self.new_duration()).is_none()
        {
            return None;
        }
        let name = if !task_name(&self.new_name) {
            "Next task"
        } else {
            self.new_name.trim()
        };
        let id = self.fresh_id();
        let indent = &s[job.line.start..job.name.start];
        let body = format!(
            "{indent}{name} :{id}, after {}, {}",
            job.task.id,
            self.new_duration()
        );
        view.focus = Some(id);
        Some(insert(s, job.line.end, &body))
    }
    pub(super) fn valid_new(&self) -> bool {
        (!self.make_section || plain(&self.section))
            && (self.new_name.trim().is_empty() || task_name(&self.new_name))
    }
}
pub(super) fn task_name(text: &str) -> bool {
    let Some(keyword) = text.split_whitespace().next() else {
        return false;
    };
    !text.contains([':', ';', '\r', '\n'])
        && !text.contains("%%")
        && !matches!(
            keyword.to_ascii_lowercase().as_str(),
            "gantt"
                | "dateformat"
                | "axisformat"
                | "tickinterval"
                | "todaymarker"
                | "includes"
                | "excludes"
                | "weekday"
                | "weekend"
                | "title"
                | "section"
                | "acctitle"
                | "accdescr"
                | "click"
                | "inclusiveenddates"
                | "topaxis"
        )
}
