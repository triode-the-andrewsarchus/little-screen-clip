//! Keep the simulation on its own thread. Prefer a native low-latency
//! stereo stream when session policy can actually route it to an output.
use super::super::super::stereo;
use super::{Arc, AtomicU32, CHUNK, LOOP_RESERVE, Relaxed};
#[cfg(live_pipewire)]
use crate::tools::live_audio::backend::Playback;
#[cfg(live_pipewire)]
use std::time::{Duration, Instant};

pub(super) enum Output {
    #[cfg(live_pipewire)]
    Direct(Playback),
    Desktop(rtrb::Producer<[f32; 2]>, usize),
}

impl Output {
    #[cfg(live_pipewire)]
    fn direct() -> Option<Self> {
        let mut stream = Playback::open()?;
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(250) {
            if stream.status()?.0 > 0 {
                return Some(Self::Direct(stream));
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        None
    }

    pub(super) fn open(gaps: Arc<AtomicU32>) -> Option<Self> {
        #[cfg(live_pipewire)]
        if let Some(output) = Self::direct() {
            return Some(output);
        }
        let reserve = stereo::reserve(clip_studios::shared_output_period()?);
        let (tx, rx) = rtrb::RingBuffer::new(reserve.max(LOOP_RESERVE) + CHUNK);
        let player = stereo::buffered(rx, reserve, move || {
            gaps.fetch_add(1, Relaxed);
        });
        clip_studios::connect_shared_audio_source(player)?;
        Some(Self::Desktop(tx, reserve))
    }

    pub(super) fn ready(&mut self, extra: usize, _gaps: &AtomicU32) -> Option<bool> {
        match self {
            #[cfg(live_pipewire)]
            Self::Direct(stream) => {
                let (reserve, queued, count) = stream.status()?;
                _gaps.store(count, Relaxed);
                Some(queued <= reserve + extra)
            }
            Self::Desktop(tx, reserve) => {
                let capacity = tx.buffer().capacity();
                let target = (*reserve + extra + CHUNK).min(capacity);
                (!tx.is_abandoned()).then(|| tx.slots() >= capacity - target + CHUNK)
            }
        }
    }

    pub(super) fn write(&mut self, frames: &[[f32; 2]]) -> bool {
        match self {
            #[cfg(live_pipewire)]
            Self::Direct(stream) => stream.write(frames),
            Self::Desktop(tx, _) => frames.iter().all(|frame| tx.push(*frame).is_ok()),
        }
    }

    pub(super) fn drain(&mut self) {
        #[cfg(live_pipewire)]
        if let Self::Direct(stream) = self {
            // Give the stop fade time to reach the sink. A suspended server
            // must not keep this session alive.
            let start = Instant::now();
            while start.elapsed() < Duration::from_millis(100)
                && stream.status().is_some_and(|(_, queued, _)| queued > 0)
            {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_preserves_the_last_partial_stereo_chunk_and_rejects_a_dead_sink() {
        let (tx, mut rx) = rtrb::RingBuffer::new(CHUNK * 3);
        let mut out = Output::Desktop(tx, CHUNK);
        let gaps = AtomicU32::default();
        for level in [0.1, 0.2] {
            assert_eq!(out.ready(0, &gaps), Some(true));
            assert!(out.write(&[[level, -level]; CHUNK]));
        }
        assert_eq!(out.ready(0, &gaps), Some(false));
        assert_eq!(out.ready(LOOP_RESERVE, &gaps), Some(true));
        assert!(out.write(&[[0.01, -0.02]; 17]));
        for level in [0.1, 0.2] {
            for _ in 0..CHUNK {
                assert_eq!(rx.pop().unwrap(), [level, -level]);
            }
        }
        assert_eq!(rx.slots(), 17);
        assert_eq!(rx.pop().unwrap(), [0.01, -0.02]);
        drop(rx);
        assert_eq!(out.ready(0, &gaps), None);
    }
}
