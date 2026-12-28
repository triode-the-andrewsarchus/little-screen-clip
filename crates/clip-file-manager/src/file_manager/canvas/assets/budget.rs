//! RAM is a hint for retention, never a measure of available video memory.
//! Budget base-level RGBA texels. Mipmaps and uploads need additional space.
use super::*;
use little_clip_core::memory;
use std::time::Instant;

const SAMPLE: Duration = Duration::from_secs(2);
const MIB: usize = 1024 * 1024;

#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(in super::super) enum Capacity {
    Pressured,
    #[default]
    Small,
    Normal,
    Spacious,
}

impl Capacity {
    fn sample() -> Self {
        let pressure = std::fs::read_to_string("/proc/pressure/memory").unwrap_or_default();
        Self::from_sample(memory::cache_headroom(), &pressure)
    }

    fn from_sample(bytes: Option<u64>, pressure: &str) -> Self {
        // PSI full is the fraction of time all non-idle tasks were stalled
        // on memory, expressed as a percentage over the last ten seconds.
        let stalls = pressure.lines().find_map(|line| {
            line.strip_prefix("full avg10=")?
                .split_whitespace()
                .next()?
                .parse::<f32>()
                .ok()
        });
        if stalls.is_some_and(|pct| pct >= 2.) {
            return Self::Pressured;
        }
        match bytes.map(|n| n >> 30) {
            Some(0) => Self::Pressured,
            None | Some(1..=2) => Self::Small,
            Some(3..=7) => Self::Normal,
            Some(_) => Self::Spacious,
        }
    }

    pub(super) fn edge(self, count: usize) -> u32 {
        let mib = match self {
            Self::Pressured => 16,
            Self::Small => 64,
            Self::Normal | Self::Spacious => 192,
        };
        let pixels = mib * MIB / 4 / count.max(1);
        [512, 384, 256, 192, 128, 96, 64, 48]
            .into_iter()
            .find(|&edge| edge * edge <= pixels)
            .unwrap_or(32) as u32
    }

    pub(super) fn in_flight(self) -> usize {
        match self {
            Self::Pressured => 1,
            Self::Small => 3,
            Self::Normal | Self::Spacious => IN_FLIGHT,
        }
    }

    pub(super) fn detail_bytes(self) -> usize {
        match self {
            Self::Pressured => 0,
            Self::Small => 48 * MIB,
            Self::Normal => 128 * MIB,
            Self::Spacious => 384 * MIB,
        }
    }
}

#[derive(Default)]
pub(super) struct Budget {
    pub(super) capacity: Capacity,
    epoch: usize,
    next: Option<Instant>,
    probe: Option<Task<Capacity>>,
    healthy: u8,
}

impl Budget {
    pub(super) fn new() -> Self {
        Self {
            epoch: memory::pressure_epoch(),
            capacity: Capacity::sample(),
            next: Some(Instant::now() + SAMPLE),
            ..Default::default()
        }
    }

    pub(super) fn refresh(&mut self, ctx: &egui::Context) {
        let Some(next) = self.next else { return };
        let epoch = memory::pressure_epoch();
        if epoch != self.epoch {
            self.epoch = epoch;
            self.probe = None;
            self.next = Some(Instant::now() + SAMPLE);
            self.observe(Capacity::Pressured);
            ctx.request_repaint_after(SAMPLE);
            return;
        }
        if let Some(result) = self.probe.as_ref().and_then(Task::poll) {
            self.probe = None;
            self.observe(result.unwrap_or_default());
        }
        if Instant::now() >= next && self.probe.is_none() {
            self.next = Some(Instant::now() + SAMPLE);
            self.probe = Some(Task::start(&RASTERS, SAMPLE, |_| Capacity::sample()));
        }
        ctx.request_repaint_after(if self.probe.is_some() {
            Duration::from_millis(100)
        } else {
            next.saturating_duration_since(Instant::now())
        });
    }

    fn observe(&mut self, sample: Capacity) {
        // Shrink immediately. Require three consecutive healthier samples
        // before growing again so a release cannot induce a reload loop.
        if sample > self.capacity {
            self.healthy += 1;
            if self.healthy < 3 {
                return;
            }
        }
        self.healthy = 0;
        self.capacity = sample;
    }
}

#[cfg(test)]
mod tests {
    use super::{Budget, Capacity::*};

    #[test]
    fn pressure_beats_free_ram_and_recovery_is_delayed() {
        let free = Some(24 << 30);
        assert_eq!(
            super::Capacity::from_sample(free, "some avg10=3.4\nfull avg10=2.1 avg60=1"),
            Pressured
        );
        assert_eq!(super::Capacity::from_sample(Some(256 << 20), ""), Pressured);
        assert_eq!(super::Capacity::from_sample(None, ""), Small);
        assert_eq!(super::Capacity::from_sample(free, ""), Spacious);
        assert_eq!(Spacious.edge(312), 384);
        assert!(Pressured.edge(312) < Spacious.edge(312));
        assert_eq!(Pressured.detail_bytes(), 0);
        let mut budget = Budget {
            capacity: Spacious,
            ..Budget::default()
        };
        budget.observe(Pressured);
        for _ in 0..2 {
            budget.observe(Spacious);
            assert_eq!(budget.capacity, Pressured);
        }
        budget.observe(Spacious);
        assert_eq!(budget.capacity, Spacious);
    }
}
