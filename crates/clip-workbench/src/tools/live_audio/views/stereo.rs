//! Interleave complete stereo frames for the shared instrument preview sink.
pub(super) const RATE: u32 = 48_000;
pub(super) struct Stereo<I> {
    frames: I,
    right: Option<f32>,
}
impl<I> Stereo<I> {
    pub(super) fn new(frames: I) -> Self {
        Self {
            frames,
            right: None,
        }
    }
}
impl<I: Iterator<Item = [f32; 2]>> Iterator for Stereo<I> {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if let Some(r) = self.right.take() {
            return Some(r);
        }
        let [l, r] = self.frames.next()?;
        self.right = Some(r);
        Some(l)
    }
}
impl<I: Iterator<Item = [f32; 2]>> rodio::Source for Stereo<I> {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> rodio::ChannelCount {
        rodio::ChannelCount::new(2).unwrap()
    }
    fn sample_rate(&self) -> rodio::SampleRate {
        rodio::SampleRate::new(RATE).unwrap()
    }
    fn total_duration(&self) -> Option<std::time::Duration> {
        None
    }
}

/// Cover two device periods after sample-rate conversion. ALSA may pull
/// both buffers back to back. Keep the reserve aligned to render blocks.
pub(super) fn reserve((period, rate): (u32, u32)) -> usize {
    let frames = (u64::from(period) * u64::from(RATE)).div_ceil(u64::from(rate.max(1)));
    (2 * frames.clamp(512, 8192) as usize).next_multiple_of(256)
}

/// Queue complete frames on a producer thread. The mixer must never wait
/// for the next chunk, including during startup and after a starvation.
pub(super) fn buffered(
    frames: rtrb::Consumer<[f32; 2]>,
    reserve: usize,
    on_gap: impl FnMut() + Send,
) -> impl rodio::Source + Send {
    debug_assert!(reserve <= frames.buffer().capacity());
    Stereo::new(Output {
        frames,
        primed: false,
        reserve,
        on_gap,
    })
}

struct Output<F> {
    frames: rtrb::Consumer<[f32; 2]>,
    primed: bool,
    reserve: usize,
    on_gap: F,
}
impl<F: FnMut()> Iterator for Output<F> {
    type Item = [f32; 2];
    fn next(&mut self) -> Option<Self::Item> {
        // A device callback can consume several blocks in a burst. Start
        // each phrase with a short reserve instead of racing its first pull.
        if !self.primed && !self.frames.is_abandoned() {
            if self.frames.slots() < self.reserve {
                return Some([0.; 2]);
            }
            self.primed = true;
        }
        Some(match self.frames.pop() {
            Ok(frame) => frame,
            // One last frame can arrive between the pop and disconnect.
            Err(_) if self.frames.is_abandoned() => return self.frames.pop().ok(),
            Err(_) => {
                (self.on_gap)();
                self.primed = false;
                [0.; 2]
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reserve_covers_resampled_device_period_and_whole_render_blocks() {
        assert_eq!(reserve((512, RATE)), 1024);
        assert_eq!(reserve((2048, 44100)), 4608);
        assert_eq!(reserve((2048, 96000)), 2048);
    }

    #[test]
    fn starvation_counts_once_and_restarts_with_intact_pairs() {
        let (mut tx, rx) = rtrb::RingBuffer::new(4);
        let mut gaps = 0;
        {
            let mut audio = buffered(rx, 2, || gaps += 1);
            tx.push([0.1, -0.1]).unwrap();
            assert_eq!(audio.by_ref().take(4).collect::<Vec<_>>(), [0.; 4]);
            tx.push([0.2, -0.2]).unwrap();
            assert_eq!(
                audio.by_ref().take(4).collect::<Vec<_>>(),
                [0.1, -0.1, 0.2, -0.2]
            );
            assert_eq!(audio.by_ref().take(8).collect::<Vec<_>>(), [0.; 8]);
            tx.push([0.3, -0.3]).unwrap();
            drop(tx);
            assert_eq!(audio.collect::<Vec<_>>(), [0.3, -0.3]);
        }
        assert_eq!(gaps, 1);
    }
}
