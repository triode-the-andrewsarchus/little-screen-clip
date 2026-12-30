use super::*;
use std::collections::HashMap;

struct Event {
    name: Arc<str>,
    track: Arc<str>,
    start: f64,
    end: f64,
    detail: String,
    timed: bool,
}

#[derive(Default)]
pub(super) struct Trace {
    events: Vec<Event>,
    open: HashMap<Arc<str>, Vec<(Arc<str>, f64)>>,
    pending: usize,
    pub partial: bool,
}
impl Trace {
    pub fn full(&self) -> bool {
        self.events.len() >= EVENTS
    }
    pub fn begin(&mut self, track: Arc<str>, name: Arc<str>, start: f64) {
        if self.pending >= EVENTS || self.open.len() >= NAMES {
            self.partial = true;
            return;
        }
        self.open.entry(track).or_default().push((name, start));
        self.pending += 1;
    }
    pub fn end(&mut self, track: Arc<str>, end: f64) {
        if let Some((name, start)) = self.open.get_mut(&track).and_then(Vec::pop) {
            self.pending -= 1;
            self.push(track, name, start, Some(end - start), String::new());
        } else {
            self.partial = true;
        }
    }
    pub fn push(
        &mut self,
        track: Arc<str>,
        name: Arc<str>,
        start: f64,
        duration: Option<f64>,
        detail: String,
    ) {
        let end = start + duration.unwrap_or(0.);
        if self.full() || !start.is_finite() || !end.is_finite() || end < start || end.abs() > 1e22
        {
            self.partial = true;
            return;
        }
        self.events.push(Event {
            name,
            track,
            start,
            end,
            detail,
            timed: duration.is_some(),
        });
    }
    pub fn finish(mut self, title: &str, unit: &'static str, token: &AtomicBool) -> Result<Report> {
        if self.events.is_empty() {
            return Err(format!("No supported events in {title}"));
        }
        self.events
            .sort_by(|a, b| a.start.total_cmp(&b.start).then(b.end.total_cmp(&a.end)));
        let first = self.events[0].start;
        let last = self.events.iter().map(|e| e.end).fold(first, f64::max);
        let mut doc = Report::new(title);
        doc.visual = Visual::Timeline { unit };
        doc.limited = self.partial || self.pending != 0;
        let mut duration = Metric::new(&format!("{title} duration"), unit, false);
        let mut counts = Metric::new(&format!("{title} events"), "count", false);
        let mut tracks = BTreeMap::new();
        let mut lanes = Vec::new();
        for (i, event) in self.events.iter().enumerate() {
            if i % 1024 == 0 {
                check(token)?;
            }
            let lane = tracks.entry(event.track.clone()).or_insert_with(Vec::new);
            if counts.entries.len() < NAMES || counts.entries.contains_key(&event.name) {
                event.accumulate(&mut counts, &mut duration);
            } else {
                doc.limited = true;
            }
            if lanes.len() < super::super::MAX_ROWS {
                let depth = event.add(&mut doc, lane, first, unit);
                lanes.push((event.track.clone(), depth));
            } else {
                doc.limited = true;
            }
        }
        // Keep simultaneous nested spans alongside their own thread.
        let mut base = 0;
        let mut offsets = BTreeMap::new();
        for (name, ends) in &tracks {
            offsets.insert(name, base);
            base += ends.len();
        }
        for (r, (name, depth)) in doc.rows.iter_mut().zip(lanes) {
            if let Some(span) = r.span.as_mut() {
                span.lane = offsets[&name] + depth;
            }
        }
        doc.summary = format!(
            "{} events · {} tracks · {:.3} {unit}",
            self.events.len(),
            tracks.len(),
            last - first
        );
        let mut metrics = vec![];
        if !duration.entries.is_empty() {
            metrics.push(duration);
        }
        metrics.push(counts);
        doc.profile = Some(Box::new(Profile { metrics }));
        Ok(doc)
    }
}
impl Event {
    fn accumulate(&self, counts: &mut Metric, duration: &mut Metric) {
        let count = counts.entries.entry(self.name.clone()).or_default();
        count.count += 1;
        count.value += 1.;
        if self.timed {
            let total = duration.entries.entry(self.name.clone()).or_default();
            total.count += 1;
            total.value += self.end - self.start;
        }
    }
    fn add(&self, doc: &mut Report, ends: &mut Vec<f64>, first: f64, unit: &str) -> usize {
        let depth = ends
            .iter()
            .position(|&end| end <= self.start)
            .unwrap_or(ends.len())
            .min(63);
        if depth == ends.len() {
            ends.push(self.end);
        } else {
            ends[depth] = self.end;
        }
        let length = self.end - self.start;
        let value = if self.timed {
            format!("{length:.3} {unit}")
        } else {
            format!("+{:.3} {unit}", self.start - first)
        };
        let detail = format!(
            "{} · start +{:.3} {unit}\n{}",
            self.track,
            self.start - first,
            self.detail
        );
        if doc.row(&*self.name, value, detail) {
            doc.span(depth, self.start - first, self.end - first);
        }
        depth
    }
}
