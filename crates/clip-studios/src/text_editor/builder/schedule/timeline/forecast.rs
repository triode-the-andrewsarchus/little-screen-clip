//! One replaceable semantic read per held gesture. Use the same native
//! scheduler as a real edit, including workdays, until and implicit starts.
//! Previews never send an SVG request or write into the current document.
use super::*;
use little_clip_core::jobs::task::AsyncSlot;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Proposal {
    Time(usize, Edge, i64),
    Link(usize, usize),
    Move(usize, usize),
}
impl Proposal {
    pub fn target(self) -> usize {
        match self {
            Self::Time(i, ..) | Self::Move(i, _) | Self::Link(_, i) => i,
        }
    }
    fn draft(self, s: &str, chart: &Schedule) -> Result<String, String> {
        match self {
            Self::Link(from, to) => chart.attach(s, from, to, Link::After),
            Self::Move(i, at) => chart.move_task(s, i, at),
            Self::Time(i, edge, delta) => chart.jobs[i]
                .retime(s, &chart.calendar, edge, delta)
                .ok_or_else(|| "Keep a positive duration and representable dates.".into()),
        }
    }
}

type Dates = Result<Vec<(Window, Option<String>)>, String>;
#[derive(Default)]
pub(super) struct Forecast {
    requested: Option<Proposal>,
    draft: Option<String>,
    pending: Option<AsyncSlot<Proposal, Dates>>,
    ready: Option<Dates>,
}

impl Forecast {
    pub fn update(
        &mut self,
        ctx: &egui::Context,
        s: &str,
        chart: &Schedule,
        next: Option<Proposal>,
        held: bool,
    ) {
        let Some(next) = next else {
            *self = Self::default();
            return;
        };
        if self.requested != Some(next) {
            self.requested = Some(next);
            self.ready = None;
            self.draft = match next.draft(s, chart) {
                Ok(draft) => Some(draft),
                Err(e) => {
                    self.ready = Some(Err(e));
                    None
                }
            };
        }
        if let Some((key, result)) = AsyncSlot::take_ready(&mut self.pending)
            && Some(key) == self.requested
        {
            // Queue pressure must not prevent a final render-validated edit.
            self.ready = Some(result.unwrap_or_else(|_| Ok(Vec::new())));
        }
        // Coalesce fast movements. Let a pending parse finish in its own
        // bounded job and skip intermediate positions that are already stale.
        if held
            && self.pending.is_none()
            && self.ready.is_none()
            && !matches!(next, Proposal::Move(..))
            && let Some(draft) = &self.draft
        {
            self.pending = Some(AsyncSlot::new(next, Self::read(draft.clone())));
        }
        if self.pending.is_some() {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }
    fn read(source: String) -> Task<Dates> {
        Task::start(
            BackgroundJobs::global(),
            Duration::from_secs(2),
            move |cancelled| {
                if cancelled.load(std::sync::atomic::Ordering::Relaxed) {
                    return Ok(Vec::new());
                }
                let preview = Schedule::read(&source)?;
                Ok(preview
                    .jobs
                    .iter()
                    .map(|job| (job.times, job.duration().map(str::to_owned)))
                    .collect())
            },
        )
    }
    pub fn place(&self, sheet: &mut Sheet, chart: &Schedule) {
        let Some(Ok(times)) = &self.ready else { return };
        if times.len() != sheet.rows.len() {
            return;
        }
        for ((row, job), (time, duration)) in sheet.rows.iter_mut().zip(&chart.jobs).zip(times) {
            row.place(sheet.axis, sheet.first, *time, &job.task);
            row.duration.clone_from(duration);
        }
    }
    pub fn error(&self) -> Option<&str> {
        self.ready.as_ref()?.as_ref().err().map(String::as_str)
    }
    pub fn target(&self) -> Option<usize> {
        self.requested.map(Proposal::target)
    }
    pub fn commit(self, chart: &mut Schedule, view: &mut View) -> Option<String> {
        if let Some(e) = self.error() {
            chart.note = Some(e.to_owned());
            return None;
        }
        let i = self.target()?;
        view.focus = Some(chart.jobs[i].task.id.clone());
        self.draft
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replace_pending_forecast_and_commit_only_the_last_date() {
        let src = "gantt\nA :a, 2026-08-01, 2d\nB :b, after a, 3d\n";
        let mut chart = Schedule::read(src).unwrap();
        let ctx = egui::Context::default();
        let mut forecast = Forecast::default();
        let next = |n: i64| Some(Proposal::Time(0, Edge::Move, n * DAY));
        forecast.update(&ctx, src, &chart, next(1), true);
        forecast.update(&ctx, src, &chart, next(2), true);
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while forecast.ready.is_none() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
            forecast.update(&ctx, src, &chart, next(2), true);
        }
        let projected = forecast.ready.as_ref().unwrap().as_ref().unwrap();
        assert_eq!(projected.len(), 2);
        assert_eq!(
            elapsed(chart.jobs[1].times.start, projected[1].0.start),
            2 * DAY
        );
        assert_eq!(chart.jobs[0].times.start.date().to_string(), "2026-08-01");
        let mut view = View::default();
        let changed = forecast.commit(&mut chart, &mut view).unwrap();
        assert_eq!(changed, src.replace("08-01", "08-03"));
        assert_eq!(view.focus.as_deref(), Some("a"));
    }
}
