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
