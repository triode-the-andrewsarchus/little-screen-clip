//! The display, render and device clocks are independent. Only the consumer
//! moves the playhead. A late worker yields silence, never a blocking wait.
mod listen;
mod midi;
use super::ports::OutputLease;
use super::signal::{Mode, Runtime};
use clip_timeline::{
    Id, Session,
    mix::{BLOCK, Frame, Racks, Renderer},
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

struct Meter {
    frame: AtomicI64,
    epoch: Instant,
    start_ns: AtomicU64,
    active: AtomicBool,
    underflows: AtomicU32,
    master: AtomicU32,
    rows: HashMap<Id, AtomicU32>,
    update: Mutex<Option<Plan>>,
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
    fn revision(&self) -> Result<Option<Plan>, String> {
        self.update
            .lock()
            .map_err(|_| "Playback command failed".to_string())
            .map(|mut update| update.take())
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
    count: usize,
}
impl Default for Block {
    fn default() -> Self {
        Self {
            data: [[0.; 2]; BLOCK],
            start: 0,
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
            self.clock
                .frame
                .store(self.block.start + i as i64 + 1, Ordering::Relaxed);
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
        if let Ok(mut slot) = self.clock.update.lock() {
            *slot = Some(plan);
        }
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
    let mut block = Block {
        count: BLOCK.min((end - pos) as usize),
        start: pos,
        ..Default::default()
    };
    let data = &mut block.data[..block.count];
    renderer.read(data, cancel)?;
    status.measure(renderer);
    let peak = data.iter().flatten().fold(0f32, |m, x| m.max(x.abs()));
    status.master.fetch_max(peak.to_bits(), Ordering::Relaxed);
    Ok(block)
}

struct ClockedRender {
    plan: Plan,
    renderer: Renderer,
    pos: i64,
    rate: u32,
}

impl ClockedRender {
    fn next(
        &mut self,
        status: &Meter,
        cancel: &AtomicBool,
    ) -> Result<Option<(Block, bool)>, String> {
        if let Some(revised) = status.revision()? {
            self.renderer =
                revised.renderer(self.rate, self.pos, self.renderer.take_racks(), cancel)?;
            self.plan = revised;
        }
        let (start, end) = self.plan.frames(self.rate, self.renderer.end_frame())?;
        if self.pos >= end {
            if !self.plan.repeat {
                return Ok(None);
            }
            self.pos = start;
            self.renderer =
                self.plan
                    .renderer(self.rate, self.pos, self.renderer.take_racks(), cancel)?;
        }
        let block = render_block(&mut self.renderer, self.pos, end, status, cancel)?;
        self.pos += block.count as i64;
        Ok(Some((block, self.pos == end)))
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
    let mut playback = ClockedRender {
        renderer: plan.renderer(rate, pos, Racks::new(), cancel)?,
        plan,
        rate,
        pos,
    };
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
