//! Online sizing for sequential downloads that can combine adjacent items.
//! The caller owns transport, retries and limits on the response itself.
use std::time::Duration;

pub(super) struct AdaptiveBatch {
    max: usize,
    size: usize,
    rate: f64,
    grow: bool,
    probe: Option<usize>,
    hold: usize,
}

impl AdaptiveBatch {
    pub(super) fn new(initial: usize, max: usize) -> Self {
        let max = max.max(1);
        Self {
            max,
            size: initial.clamp(1, max),
            rate: 0.,
            grow: true,
            probe: None,
            hold: 0,
        }
    }

    pub(super) fn next(&self) -> usize {
        self.probe.unwrap_or(self.size)
    }

    // Retry the same starting item, even if the failed request was a
    // shortened tail. Don't immediately probe the rejected size again.
    pub(super) fn back_off(&mut self, attempted: usize) {
        *self = Self::new(attempted / 2, self.max);
        self.hold = 4;
    }

    // Compare useful items per second, not latency or response bytes.
    // A gap in the queue may force a smaller request. It says nothing
    // about the throughput of the size we intended to test.
    pub(super) fn completed(&mut self, count: usize, elapsed: Duration) {
        if count != self.next() || elapsed.is_zero() {
            return;
        }
        let sample = count as f64 / elapsed.as_secs_f64();
        if let Some(candidate) = self.probe.take() {
            // Require a meaningful gain to grow. Prefer the smaller
            // request on a near tie for latency and cancellation.
            let threshold = if candidate > self.size { 1.10 } else { 0.97 };
            if sample < self.rate * threshold {
                self.grow = !self.grow;
                // An expensive failed experiment should be infrequent.
                // Wait longer to probe again after a severe slowdown.
                self.hold = (4. * self.rate / sample).clamp(4., 24.) as usize;
                return;
            }
            self.size = candidate;
            self.rate = sample;
        } else if self.rate == 0. {
            self.rate = sample;
        } else {
            // Keep adapting as network conditions and item densities change.
            self.rate += 0.35 * (sample - self.rate);
        }
        if self.hold > 0 {
            self.hold -= 1;
            return;
        }
        if self.size == self.max || self.size == 1 {
            self.grow = self.size == 1;
        }
        self.probe = Some(if self.grow {
            self.size.saturating_mul(2).min(self.max)
        } else {
            (self.size / 2).max(1)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_throughput_peak_and_adapts_when_it_moves() {
        let mut batch = AdaptiveBatch::new(4, 64);
        for peak in [16, 4, 64, 1] {
            let mut settled = 0;
            for step in 0..80 {
                let n = batch.next();
                assert!((1..=64).contains(&n));
                if step >= 50 && n == peak {
                    settled += 1;
                }
                let delay = if n > peak { 100 * n } else { 10 + n };
                batch.completed(n, Duration::from_millis(delay as u64));
            }
            assert!(settled >= 22, "peak {peak}, used {settled}/30 times");
        }
    }

    #[test]
    fn a_large_request_with_lower_throughput_is_rejected_and_cooled_down() {
        let mut batch = AdaptiveBatch::new(10, 1000);
        batch.completed(10, Duration::from_millis(100));
        assert_eq!(batch.next(), 20);
        batch.completed(20, Duration::from_secs(20));
        for _ in 0..20 {
            assert_eq!(batch.next(), 10);
            batch.completed(10, Duration::from_millis(100));
        }
    }

    #[test]
    fn short_tails_do_not_bias_the_comparison_and_failed_probes_shrink() {
        let mut batch = AdaptiveBatch::new(8, 32);
        batch.completed(8, Duration::from_secs(2));
        assert_eq!(batch.next(), 16);
        batch.completed(2, Duration::from_secs(6));
        assert_eq!(batch.next(), 16);
        batch.back_off(6);
        assert_eq!(batch.next(), 3);
        batch.back_off(1);
        assert_eq!(batch.next(), 1);
    }
}
