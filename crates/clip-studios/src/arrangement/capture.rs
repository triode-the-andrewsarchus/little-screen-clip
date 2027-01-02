//! Explicit, session-scoped recording. A bounded worker owns the device and the
//! final audio. The device callback only publishes samples into fixed queues.
mod device;
mod pcm;

use clip_timeline::{Audio, MAX_CHANNELS};
use little_clip_core::{BackgroundJobs, jobs::task::Task};
use rodio::cpal::DeviceId;
use std::{
    sync::{
        Arc, LazyLock, OnceLock,
        atomic::{
            AtomicBool, AtomicU8, AtomicU32, AtomicU64,
            Ordering::{Acquire, Relaxed, Release},
        },
    },
    time::Instant,
};

static INPUT: LazyLock<BackgroundJobs> =
    LazyLock::new(|| BackgroundJobs::new_named(1, 1, "timeline-input"));
static DEVICES: LazyLock<BackgroundJobs> =
    LazyLock::new(|| BackgroundJobs::new_named(1, 1, "timeline-input-devices"));

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Options {
    /// `None` resolves to the system default device when the take starts.
    pub device: Option<DeviceId>,
    pub channels: Channels,
}

/// Zero-based physical input channels, in the order to store them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Channels {
    Mono(usize),
    Stereo(usize, usize),
    Range { first: usize, count: usize },
}

impl Default for Channels {
    fn default() -> Self {
        Self::Mono(0)
    }
}

impl Channels {
    fn indices(self) -> Result<Vec<usize>, String> {
        let channels = match self {
            Self::Mono(index) => vec![index],
            Self::Stereo(left, right) if left != right => vec![left, right],
            Self::Range { first, count } if (1..=MAX_CHANNELS).contains(&count) => {
                let end = first
                    .checked_add(count)
                    .ok_or("Invalid input channel range")?;
                (first..end).collect()
            }
            _ => return Err("Invalid input channel selection".into()),
        };
        if channels.iter().any(|&index| index >= usize::from(u16::MAX)) {
            return Err("Invalid input channel number".into());
        }
        Ok(channels)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Device {
    pub id: DeviceId,
    pub name: String,
    pub channels: usize,
    pub is_default: bool,
}

pub(super) struct Discovery(Option<Task<Result<Vec<Device>, String>>>);

pub(super) fn discover() -> Discovery {
    Discovery(Some(Task::start_unbounded(&DEVICES, |_| device::list())))
}

impl Discovery {
    pub fn poll(&mut self) -> Option<Result<Vec<Device>, String>> {
        completed(&mut self.0)
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Status {
    /// Peak magnitude since the previous status read, for each selected channel.
    pub peak: [f32; MAX_CHANNELS],
    pub frames: u64,
    /// Zero while the stream is starting.
    pub rate: u32,
    pub channels: usize,
    pub first_sample: Option<Instant>,
}

pub(super) struct Take {
    pub audio: Audio,
    /// Estimated first sample time on the transport's monotonic clock.
    pub first_sample: Instant,
    pub warning: Option<String>,
}

pub(super) struct Recording {
    state: Arc<State>,
    job: Option<Task<Result<Take, String>>>,
}

impl Recording {
    pub fn start(options: Options) -> Result<Self, String> {
        let channels = options.channels.indices()?;
        let state = Arc::new(State::new(channels.len()));
        let worker_state = Arc::clone(&state);
        let job = Task::start_unbounded(&INPUT, move |cancel| {
            pcm::record(options.device, channels, worker_state, cancel)
        });
        Ok(Self {
            state,
            job: Some(job),
        })
    }

    pub fn status(&self) -> Status {
        self.state.status()
    }

    /// Requests stream shutdown. Keep polling to receive the captured audio.
    pub fn stop(&self) {
        self.state.stop.store(true, Release);
    }

    pub fn poll(&mut self) -> Option<Result<Take, String>> {
        completed(&mut self.job)
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        self.job = None;
        self.stop();
    }
}

fn completed<T: Send + 'static>(
    slot: &mut Option<Task<Result<T, String>>>,
) -> Option<Result<T, String>> {
    let result = slot.as_ref()?.poll()?;
    *slot = None;
    Some(
        result
            .map_err(|error| error.to_string())
            .and_then(|value| value),
    )
}

struct State {
    stop: AtomicBool,
    fault: AtomicU8,
    peak: [AtomicU32; MAX_CHANNELS],
    frames: AtomicU64,
    rate: AtomicU32,
    channels: usize,
    first_sample: OnceLock<Instant>,
}

impl State {
    fn new(channels: usize) -> Self {
        Self {
            stop: AtomicBool::new(false),
            fault: AtomicU8::new(0),
            peak: std::array::from_fn(|_| AtomicU32::new(0)),
            frames: AtomicU64::new(0),
            rate: AtomicU32::new(0),
            channels,
            first_sample: OnceLock::new(),
        }
    }

    fn status(&self) -> Status {
        Status {
            peak: std::array::from_fn(|index| f32::from_bits(self.peak[index].swap(0, Relaxed))),
            frames: self.frames.load(Acquire),
            rate: self.rate.load(Relaxed),
            channels: self.channels,
            first_sample: self.first_sample.get().copied(),
        }
    }

    fn stopped(&self) -> bool {
        self.stop.load(Acquire) || self.fault.load(Relaxed) != 0
    }

    fn fail(&self, fault: Fault) {
        let _ = self
            .fault
            .compare_exchange(0, fault as u8, Relaxed, Relaxed);
    }

    fn warning(&self) -> Option<String> {
        let reason = match self.fault.load(Relaxed) {
            0 => return None,
            1 => "the recording worker could not keep up with the audio input",
            2 => "the input device reported an audio dropout",
            3 => "the input device stopped working",
            4 => "the input device stopped delivering audio",
            5 => "the recording reached its memory limit",
            6 => "there was not enough memory for more audio",
            _ => "the input device returned malformed audio",
        };
        Some(format!("Recording stopped because {reason}."))
    }
}

#[repr(u8)]
enum Fault {
    Overrun = 1,
    Dropout,
    Device,
    NoData,
    Limit,
    Memory,
    Format,
}
