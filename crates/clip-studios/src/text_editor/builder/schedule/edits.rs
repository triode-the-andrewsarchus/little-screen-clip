use super::*;

impl Job {
    pub(super) fn status(&self, s: &str, flag: &str) -> String {
        if let Some((_, span)) = self.flags.iter().find(|(tag, _)| tag == flag) {
            return replace(s, span.clone(), "");
        }
        if matches!(flag, "done" | "active")
            && let Some((old, r)) = self
                .flags
                .iter()
                .find(|(t, _)| matches!(t.as_str(), "done" | "active"))
        {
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
    pub(super) fn start_at(&self, s: &str, day: Date) -> String {
        let (span, value) = self.start_token(&day.to_string());
        replace(s, span, &value)
    }
    fn finish(&self) -> Range<usize> {
        self.fields.last().unwrap().clone()
    }
    pub(super) fn days(&self, s: &str, value: u32) -> String {
        replace(s, self.finish(), &format!("{value}d"))
    }
    pub(super) fn fixed(&self) -> bool {
        matches!(&self.task.start_constraint,Start::Fixed{value} if iso_date(value).is_some())
    }
    pub(super) fn movable(&self) -> bool {
        self.fixed()
            && matches!(
                &self.task.end_constraint,
                End::Duration { .. } | End::Fixed { .. }
            )
    }
    pub(super) fn resizeable(&self, calendar: bool) -> bool {
        !self.task.milestone
            && (self.duration().is_some() && !calendar
                || matches!(&self.task.end_constraint,End::Fixed{value} if iso_date(value).is_some()))
    }
    pub(super) fn shift_by(&self, s: &str, delta: i64) -> Option<String> {
        if !self.movable() {
            return None;
        }
        let start = shift(self.start, delta)?;
        let mut changes = vec![self.start_token(&start.to_string())];
        if let End::Fixed { value } = &self.task.end_constraint {
            let day = shift(iso_date(value)?, delta)?;
            changes.push((self.finish(), day.to_string()));
        }
        Some(patches(s, changes))
    }
    pub(super) fn resize(&self, s: &str, delta: i64) -> Option<String> {
        if let End::Fixed { value } = &self.task.end_constraint {
            let next = shift(iso_date(value)?, delta)?;
            return Some(replace(s, self.finish(), &next.to_string()));
        }
        let duration = u32::try_from(i64::from(self.duration()?) + delta).ok()?;
        Some(self.days(s, duration))
    }
}

impl Schedule {
    fn depends_on(&self, task: usize, blocked: usize) -> bool {
        let mut todo = vec![task];
        let mut seen = vec![false; self.jobs.len()];
        while let Some(current) = todo.pop() {
            if current == blocked {
                return true;
            }
            if !seen[current] {
                seen[current] = true;
                todo.extend_from_slice(&self.jobs[current].depends)
            }
        }
        false
    }
    pub(super) fn attach(&self, s: &str, from: usize, to: usize) -> Result<String, String> {
        let prior = &self.jobs[from];
        let job = &self.jobs[to];
        if self.depends_on(from, to) {
            return Err("That dependency would form a cycle.".into());
        }
        if job.incoming().contains(&prior.task.id) {
            return Err("These tasks are already linked.".into());
        }
        if !job.until().is_empty() {
            return Err("This task uses an until constraint. Edit the dates in Source.".into());
        }
        if !simple_identifier(&prior.task.id)
            && !prior
                .task
                .id
                .chars()
                .all(|ch| ch.is_alphanumeric() || "_-".contains(ch))
        {
            return Err("Use Source to link this identifier.".into());
        }
        let mut ids = job.incoming().to_vec();
        ids.push(prior.task.id.clone());
        let start = job.start_token(&format!("after {}", ids.join(" ")));
        Ok(patches(s, vec![start]))
    }
    pub(super) fn detach(&self, s: &str, index: usize, id: &str) -> Option<String> {
        let job = &self.jobs[index];
        let keep: Vec<_> = job
            .incoming()
            .iter()
            .filter(|i| *i != id)
            .cloned()
            .collect();
        if keep.is_empty() {
            return self.iso.then(|| job.start_at(s, job.start));
        }
        Some(patches(
            s,
            vec![job.start_token(&format!("after {}", keep.join(" ")))],
        ))
    }
    pub(super) fn can_remove(&self, index: usize) -> bool {
        let job = &self.jobs[index];
        job.removable && (job.explicit() || self.jobs[index + 1..].iter().all(Job::explicit))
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
    pub(super) fn create(&self, s: &str, view: &mut View, day: Date, length: u32) -> String {
        let id = self.fresh_id();
        let name = if self.new_name.trim().is_empty() {
            "New task"
        } else {
            self.new_name.trim()
        };
        let mut text = String::new();
        if !self.section.trim().is_empty() {
            text.push_str(&format!(
                "{}section {}{}",
                self.indent,
                self.section.trim(),
                newline(s)
            ));
        }
        text.push_str(&format!("{}{name} :{id}, {day}, {length}d", self.indent));
        view.focus = Some(id);
        insert(s, s.len(), &text)
    }
}
