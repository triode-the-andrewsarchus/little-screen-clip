//! The display, render and device clocks are independent. Only the consumer
//! moves the playhead. A late worker yields silence, never a blocking wait.
mod listen;
mod midi;
use super::ports::OutputLease;
use super::signal::{Mode, Runtime};
use clip_timeline::{
    Id, Session,
    mix::{Adjustment, BLOCK, Frame, Racks, Renderer},
};
use little_clip_core::{BackgroundJobs, jobs::task::Task};
use rtrb::{Consumer, Producer, RingBuffer};
use std::{
    collections::HashMap,
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

static MIX: LazyLock<BackgroundJobs> =
    LazyLock::new(|| BackgroundJobs::new_named(4, 8, "timeline-mix"));

pub(super) struct Plan {
    pub session: Arc<Session>,
    pub runtime: Runtime,
    pub range: (f64, f64),
    pub repeat: bool,
    pub recording: bool,
    pub include_tails: bool,
}
impl Plan {
    fn frames(&self, rate: u32, natural_end: i64) -> Result<(i64, i64), String> {
        let start = (self.range.0 * rate as f64).round() as i64;
        let end = (self.range.1 * rate as f64).round() as i64;
        let end = if self.include_tails {
            end.max(natural_end)
        } else {
            end
        };
        if start >= end {
            return Err("Empty playback range".into());
        }
        Ok((start, end))
    }
    fn renderer(
        &self,
        rate: u32,
        start: i64,
        running: Racks,
        cancel: &AtomicBool,
    ) -> Result<Renderer, String> {
        if cancel.load(Ordering::Relaxed) {
            return Err("Playback stopped".into());
        }
        self.runtime.prepare(
            (*self.session).clone(),
            rate,
            start as f64 / rate as f64,
            if self.recording {
                Mode::Record
            } else {
                Mode::Monitor(self.repeat.then_some(self.range))
            },
            running,
            cancel,
        )
    }
}

/// A preview can replace an older preview. A committed plan can never
/// be lost to another gesture, even when the producer is still starting.
struct Revision {
    plan: Option<Plan>,
    change: Option<Adjustment>,
}

struct Meter {
    frame: AtomicI64,
    epoch: Instant,
    start_ns: AtomicU64,
    active: AtomicBool,
    underflows: AtomicU32,
    master: AtomicU32,
    rows: HashMap<Id, AtomicU32>,
    update: Mutex<Option<Revision>>,
}
impl Meter {
    fn new(session: &Session, first: i64) -> Self {
        Self {
            frame: AtomicI64::new(first),
            epoch: Instant::now(),
            start_ns: AtomicU64::default(),
            active: AtomicBool::new(true),
            underflows: AtomicU32::default(),
            master: AtomicU32::default(),
            rows: session
                .project
                .tracks
                .iter()
                .map(|t| (t.id, AtomicU32::default()))
                .collect(),
            update: Mutex::new(None),
        }
    }
    fn started(&self) -> Option<Instant> {
        self.start_ns
            .load(Ordering::Acquire)
            .checked_sub(1)
            .map(|ns| self.epoch + Duration::from_nanos(ns))
    }
    fn publish(&self, plan: Option<Plan>, mut change: Option<Adjustment>) {
        if let Ok(mut pending) = self.update.lock() {
            if pending.as_ref().is_some_and(|r| r.plan.is_some()) {
                if plan.is_none() {
                    return;
                }
                // The latest document includes both gestures. A single
                // incremental command would skip the earlier one.
                change = None;
            }
            let old = pending.replace(Revision { plan, change });
            drop(pending);
            drop(old);
        }
    }

    fn revision(&self) -> Option<Revision> {
        self.update.try_lock().ok()?.take()
    }
    fn measure(&self, renderer: &Renderer) {
        for (id, [a, b]) in renderer.peaks() {
            if let Some(row) = self.rows.get(&id) {
                row.fetch_max(a.max(b).to_bits(), Ordering::Relaxed);
            }
        }
    }
}

struct Block {
    data: [Frame; BLOCK],
    start: i64,
    wall: i64,
    /// Number of project frames traversed. A zero here is legitimate for
    /// a very short block at low speed.
    advance: i64,
    count: usize,
}
impl Default for Block {
    fn default() -> Self {
        Self {
            data: [[0.; 2]; BLOCK],
            start: 0,
            wall: 0,
            advance: 0,
            count: 0,
        }
    }
}

struct Reader {
    clock: Arc<Meter>,
    stream: Consumer<Block>,
    stamps: Option<Producer<Instant>>,
    next_time: Option<Instant>,
    rate: rodio::SampleRate,
    block: Block,
    at: usize,
    starved: bool,
}

impl Reader {
    fn next_block(&mut self) -> bool {
        if let Ok(block) = self.stream.pop() {
            let now = Instant::now();
            if self.next_time.is_none() {
                self.clock.start_ns.store(
                    now.duration_since(self.clock.epoch).as_nanos() as u64 + 1,
                    Ordering::Release,
                );
            }
            // A single driver callback may request several consecutive blocks.
            let at = self.next_time.unwrap_or(now).max(now);
            if let Some(stamps) = &mut self.stamps {
                // Each stamp has a reserved slot via its matching packet list.
                let _ = stamps.push(at);
            }
            self.next_time =
                Some(at + Duration::from_secs_f64(block.count as f64 / self.rate.get() as f64));
            self.block = block;
            self.at = 0;
            self.starved = false;
        } else if self.stream.is_abandoned() {
            self.clock.active.store(false, Ordering::Release);
            return false;
        } else {
            if !self.starved {
                self.clock.underflows.fetch_add(1, Ordering::Relaxed);
            }
            self.starved = true;
            self.at = 0;
            self.block.count = 1;
            self.block.data[0] = [0.; 2];
        }
        true
    }
}

impl Iterator for Reader {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if !self.clock.active.load(Ordering::Relaxed) {
            return None;
        }
        if self.at == self.block.count * 2 && !self.next_block() {
            return None;
        }
        let i = self.at / 2;
        let channel = self.at % 2;
        let value = self.block.data[i][channel];
        self.at += 1;
        if channel == 1 && !self.starved {
            let mut offset = i as i64 + 1;
            if self.block.advance != self.block.count as i64 {
                offset = offset * self.block.advance / self.block.count as i64;
            }
            self.clock
                .frame
                .store(self.block.start + offset, Ordering::Relaxed);
        }
        Some(value.clamp(-1., 1.))
    }
}

impl rodio::Source for Reader {
    fn channels(&self) -> rodio::ChannelCount {
        rodio::ChannelCount::new(2).unwrap()
    }
    fn sample_rate(&self) -> rodio::SampleRate {
        self.rate
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
    fn current_span_len(&self) -> Option<usize> {
        None
    }
}

pub(super) struct Playback {
    clock: Arc<Meter>,
    rate: u32,
    output: Option<OutputLease>,
    job: Option<Task<Result<(), String>>>,
}

impl Playback {
    pub fn play(plan: Plan, start: f64) -> Self {
        Self::play_wired(plan, start, None)
    }
    pub fn play_wired(plan: Plan, start: f64, external: Option<(Id, OutputLease)>) -> Self {
        let output = external.as_ref().map(|(_, lease)| lease.clone());
        let rate = plan.session.project.rate.clamp(8000, 192000);
        let frame = (start * rate as f64).round() as i64;
        let clock = Meter::new(&plan.session, frame);
        Self::start(clock, rate, output, move |status, cancel| {
            produce(plan, status, rate, frame, cancel, external)
        })
    }
    fn start(
        meter: Meter,
        rate: u32,
        output: Option<OutputLease>,
        render: impl FnOnce(Arc<Meter>, &AtomicBool) -> Result<(), String> + Send + 'static,
    ) -> Self {
        let clock = Arc::new(meter);
        let status = clock.clone();
        let job = Task::start_unbounded(&MIX, move |cancel| render(status, cancel));
        Self {
            clock,
            rate,
            job: Some(job),
            output,
        }
    }
    pub fn started(&self) -> Option<Instant> {
        self.clock.started()
    }
    pub fn cursor(&self) -> f64 {
        self.clock.frame.load(Ordering::Relaxed) as f64 / self.rate as f64
    }
    pub fn underflows(&self) -> u32 {
        self.clock.underflows.load(Ordering::Relaxed)
    }
    pub fn peak(&self, track: Option<Id>) -> f32 {
        let meter = match track {
            None => Some(&self.clock.master),
            Some(id) => self.clock.rows.get(&id),
        };
        meter.map_or(0., |m| f32::from_bits(m.swap(0, Ordering::Relaxed)))
    }
    pub fn refresh(&self, plan: Plan) {
        self.clock.publish(Some(plan), None);
    }
    pub fn adjust(&self, plan: Option<Plan>, change: Adjustment) {
        self.clock.publish(plan, Some(change));
    }
    pub fn playing(&mut self) -> Result<bool, String> {
        if let Some(result) = self.job.as_ref().and_then(Task::poll) {
            self.job = None;
            result.map_err(|e| e.to_string())??;
        }
        Ok(self.clock.active.load(Ordering::Acquire))
    }
}
impl Drop for Playback {
    fn drop(&mut self) {
        self.clock.active.store(false, Ordering::Release);
        if let Some(output) = &self.output {
            output.silence();
        }
    }
}

fn audio_queue(rate: u32, status: Arc<Meter>, capacity: usize) -> (Producer<Block>, Reader) {
    let (tx, stream) = RingBuffer::new(capacity);
    (
        tx,
        Reader {
            clock: status,
            stream,
            stamps: None,
            next_time: None,
            rate: rodio::SampleRate::new(rate).unwrap(),
            block: Default::default(),
            at: 0,
            starved: false,
        },
    )
}

fn render_block(
    renderer: &mut Renderer,
    pos: i64,
    end: i64,
    status: &Meter,
    cancel: &AtomicBool,
) -> Result<Block, String> {
    let count = BLOCK.min((end - pos) as usize);
    let mut block = Block {
        count,
        start: pos,
        wall: pos,
        advance: count as i64,
        ..Default::default()
    };
    renderer.read(&mut block.data[..count], cancel)?;
    block.measure(renderer, status);
    Ok(block)
}

impl Block {
    fn measure(&self, renderer: &Renderer, status: &Meter) {
        status.measure(renderer);
        let peak = self.data[..self.count]
            .iter()
            .flatten()
            .fold(0f32, |m, x| m.max(x.abs()));
        status.master.fetch_max(peak.to_bits(), Ordering::Relaxed);
    }
}

struct ClockedRender {
    plan: Plan,
    renderer: Renderer,
    transport: clip_timeline::mix::Transport,
    draft: Option<Adjustment>,
    rate: u32,
}

impl ClockedRender {
    fn new(plan: Plan, rate: u32, pos: i64, cancel: &AtomicBool) -> Result<Self, String> {
        let renderer = plan.renderer(rate, pos, Racks::new(), cancel)?;
        let (_, end) = plan.frames(rate, renderer.end_frame())?;
        let transport = renderer.transport(end.max(pos))?;
        Ok(Self {
            plan,
            renderer,
            transport,
            draft: None,
            rate,
        })
    }
    fn restart(&mut self, pos: i64, cancel: &AtomicBool) -> Result<(), String> {
        self.renderer = self
            .plan
            .renderer(self.rate, pos, self.renderer.take_racks(), cancel)?;
        let (_, end) = self.plan.frames(self.rate, self.renderer.end_frame())?;
        self.transport = self.renderer.transport(end.max(pos))?;
        if let Some(v) = &self.draft {
            self.renderer.adjust(v.clone());
        }
        Ok(())
    }
    fn apply(&mut self, update: Revision, cancel: &AtomicBool) -> Result<(), String> {
        if let Some(plan) = update.plan {
            self.draft = None;
            let same_span = self.plan.range == plan.range
                && self.plan.repeat == plan.repeat
                && self.plan.recording == plan.recording;
            self.plan = plan;
            if !same_span || !update.change.is_some_and(|v| self.renderer.adjust(v)) {
                self.restart(self.transport.frame(), cancel)?;
            }
        } else if let Some(change) = update.change
            && self.renderer.adjust(change.clone())
        {
            self.draft = Some(change);
        }
        Ok(())
    }
    fn next(
        &mut self,
        status: &Meter,
        cancel: &AtomicBool,
    ) -> Result<Option<(Block, bool)>, String> {
        if let Some(update) = status.revision() {
            self.apply(update, cancel)?;
        }
        if self.transport.remaining() == 0 {
            if !self.plan.repeat {
                return Ok(None);
            }
            let (start, _) = self.plan.frames(self.rate, self.renderer.end_frame())?;
            self.restart(start, cancel)?;
            if self.transport.remaining() == 0 {
                return Err("Loop is shorter than one output sample".into());
            }
        }
        let mut block = Block {
            start: self.transport.frame(),
            wall: self.transport.wall_frame(),
            ..Default::default()
        };
        block.count = self
            .transport
            .read(&mut self.renderer, &mut block.data, cancel)?;
        block.advance = self.transport.frame() - block.start;
        block.measure(&self.renderer, status);
        Ok(Some((block, self.transport.remaining() == 0)))
    }
}

fn produce(
    plan: Plan,
    status: Arc<Meter>,
    rate: u32,
    pos: i64,
    cancel: &AtomicBool,
    external: Option<(Id, OutputLease)>,
) -> Result<(), String> {
    let (tx, mut reader) = audio_queue(rate, status.clone(), 6);
    let mut midi = external
        .map(|(id, lease)| midi::Send::open(id, lease, rate, &mut reader))
        .transpose()?;
    let mut playback = ClockedRender::new(plan, rate, pos, cancel)?;
    pump(tx, reader, 3, cancel, || {
        let next = playback.next(&status, cancel)?;
        if let (Some(m), Some((block, _))) = (&mut midi, &next) {
            m.prepare(&playback, block)?;
        }
        Ok(next)
    })
}

// Prime the consumer before publishing to the shared mixer. A short range
// can complete before the normal threshold and still needs to be audible.
fn pump(
    mut tx: Producer<Block>,
    reader: Reader,
    free_at_start: usize,
    cancel: &AtomicBool,
    mut render: impl FnMut() -> Result<Option<(Block, bool)>, String>,
) -> Result<(), String> {
    let mut attach = Some(reader);
    while !cancel.load(Ordering::Relaxed) && !tx.is_abandoned() {
        if tx.slots() == 0 {
            std::thread::sleep(Duration::from_micros(500));
            continue;
        }
        let Some((block, boundary)) = render()? else {
            break;
        };
        tx.push(block).map_err(|_| "Playback buffer overflow")?;
        if (tx.slots() <= free_at_start || boundary)
            && let Some(source) = attach.take()
        {
            crate::ui_ext::connect_shared_audio_source(source)
                .ok_or("No audio output device available")?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn level_change(db: f32) -> Adjustment {
        use clip_timeline::effects::{Insert, Unit, Utility};
        Adjustment {
            track: 0,
            slot: 0,
            item: Insert::new(Unit::Utility(Utility {
                gain_db: db,
                ..Default::default()
            })),
            source: None,
        }
    }
    fn gain_plan(db: f32) -> Plan {
        let mut s = Session::new("Loop", 48_000);
        let mono = clip_timeline::Audio::planar(48_000, vec![vec![0.5; 4096]]).unwrap();
        s.append(mono, "Test", 0., None);
        s.project.master_effects.entries.push(level_change(db).item);
        Plan {
            session: s.into(),
            runtime: Default::default(),
            range: (0., 1024. / 48_000.),
            repeat: true,
            include_tails: false,
            recording: false,
        }
    }

    #[test]
    fn queued_control_previews_never_replace_committed_state() {
        let status = Meter::new(&Session::new("", 48000), 0);
        status.publish(None, Some(level_change(-6.)));
        status.publish(None, Some(level_change(-3.)));
        assert_eq!(
            status.revision().unwrap().change.unwrap().item,
            level_change(-3.).item
        );
        status.publish(Some(gain_plan(-9.)), Some(level_change(-9.)));
        status.publish(None, Some(level_change(-3.)));
        let saved = status.revision().unwrap();
        assert!(saved.plan.is_some());
        assert_eq!(saved.change.unwrap().item, level_change(-9.).item);
        status.publish(Some(gain_plan(0.)), None);
        status.publish(Some(gain_plan(-8.)), Some(level_change(-8.)));
        let update = status.revision().unwrap();
        assert!(update.plan.is_some() && update.change.is_none());
    }

    #[test]
    fn preview_follows_the_loop_and_cancellation_restores_the_saved_graph() {
        let plan = gain_plan(0.);
        let status = Meter::new(&plan.session, 0);
        let cancel = false.into();
        let mut clock = ClockedRender::new(plan, 48000, 0, &cancel).unwrap();
        let mut read = || {
            let (block, _) = clock.next(&status, &cancel).unwrap().unwrap();
            (block.start, block.data[450][0])
        };
        let (_, base) = read();
        assert!(base > 0.1);
        status.publish(None, Some(level_change(-12.)));
        for pos in [512, 0, 512] {
            let (frame, peak) = read();
            assert_eq!(frame, pos);
            assert!((peak / base - 10f32.powf(-0.6)).abs() < 1e-4);
        }
        status.publish(Some(gain_plan(0.)), None);
        assert_eq!(read(), (0, base));
        status.publish(Some(gain_plan(-6.)), Some(level_change(-6.)));
        for _ in 0..3 {
            assert!((read().1 / base - 10f32.powf(-0.3)).abs() < 1e-4);
        }
    }

    #[test]
    fn looping_warped_audio_restarts_the_filter_and_external_clock_together() {
        use clip_timeline::{
            Audio,
            timewarp::{Interpolation, RatePoint, TimeWarp},
        };
        let mut s = Session::new("Loop", 48000);
        s.append(
            Audio::planar(48000, vec![vec![0.1; 48000]]).unwrap(),
            "Tone",
            0.,
            None,
        );
        s.project.time_warp = Some(
            TimeWarp::new(Interpolation::Linear, &[RatePoint { time: 0., rate: 2. }]).unwrap(),
        );
        let status = Meter::new(&s, 4800);
        let plan = Plan {
            session: s.into(),
            runtime: Default::default(),
            range: (0.1, 0.125),
            repeat: true,
            include_tails: false,
            recording: false,
        };
        let cancel = false.into();
        let mut play = ClockedRender::new(plan, 48000, 4800, &cancel).unwrap();
        for _ in 0..2 {
            let (first, end) = play.next(&status, &cancel).unwrap().unwrap();
            assert!(!end);
            assert_eq!(
                (first.start, first.wall, first.advance, first.count),
                (4800, 2400, 1024, 512)
            );
            let (last, end) = play.next(&status, &cancel).unwrap().unwrap();
            assert!(end);
            assert_eq!(
                (last.start, last.wall, last.advance, last.count),
                (5824, 2912, 176, 88)
            );
        }
    }
    #[test]
    fn device_starvation_preserves_time_and_packet_channel_order() {
        let meter = Arc::new(Meter::new(&Session::new("", 48000), 7));
        let (mut tx, mut source) = audio_queue(48000, meter.clone(), 6);
        assert_eq!(source.by_ref().take(12).sum::<f32>(), 0.);
        assert!(meter.started().is_none());
        assert_eq!(meter.frame.load(Ordering::Relaxed), 7);
        assert_eq!(meter.underflows.load(Ordering::Relaxed), 1);
        let mut block = Block {
            count: 1,
            start: 7,
            advance: 1,
            ..Default::default()
        };
        block.data[0] = [-0.5, 0.25];
        assert!(tx.push(block).is_ok());
        drop(tx);
        assert_eq!(source.collect::<Vec<_>>(), [-0.5, 0.25]);
        assert!(meter.started().is_some());
        assert_eq!(meter.frame.load(Ordering::Relaxed), 8);
        assert!(!meter.active.load(Ordering::Acquire));
    }
}
