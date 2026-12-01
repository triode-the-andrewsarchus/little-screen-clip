//! Shared primitives for guarded engineering capture readers.

use std::{
    collections::BTreeMap,
    ops::Range,
    sync::atomic::{AtomicBool, Ordering},
};

pub(super) fn check_cancelled<E>(cancel: &AtomicBool, error: impl FnOnce() -> E) -> Result<(), E> {
    if cancel.load(Ordering::Relaxed) {
        Err(error())
    } else {
        Ok(())
    }
}

// Callers validate the complete fixed header before reading its fields.
pub(super) fn le_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(bytes[offset..][..2].try_into().unwrap())
}

pub(super) fn le_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..][..4].try_into().unwrap())
}

pub(super) fn le_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..][..8].try_into().unwrap())
}

pub(super) fn le_f64(bytes: &[u8], offset: usize) -> f64 {
    f64::from_bits(le_u64(bytes, offset))
}

/// Keeps time-ordered summaries bounded, even for unordered timestamps.
#[derive(Default)]
pub(super) struct ActivityBuckets<T> {
    bounds: Option<[i128; 2]>,
    shift: u32,
    bins: BTreeMap<i128, T>,
}

impl<T: Default> ActivityBuckets<T> {
    pub(super) fn bounds(&self) -> Option<[i128; 2]> {
        self.bounds
    }

    pub(super) fn push(&mut self, time: i128, value: T, merge: impl Fn(&mut T, T)) {
        const MAX_BINS: i128 = 1024;

        let [first, last] = self.bounds.unwrap_or([time; 2]);
        let first = first.min(time);
        let last = last.max(time);
        self.bounds = Some([first, last]);

        let old_shift = self.shift;
        while (last >> self.shift).saturating_sub(first >> self.shift) >= MAX_BINS {
            self.shift += 1;
        }
        if self.shift != old_shift {
            let delta = self.shift - old_shift;
            for (index, prior) in std::mem::take(&mut self.bins) {
                merge(self.bins.entry(index >> delta).or_default(), prior);
            }
        }
        merge(self.bins.entry(time >> self.shift).or_default(), value);
    }

    pub(super) fn bins(self) -> impl Iterator<Item = (Range<i128>, T)> {
        let width = 1_i128 << self.shift;
        self.bins.into_iter().map(move |(index, count)| {
            let start = index << self.shift;
            (start..start.saturating_add(width), count)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adaptive_buckets_preserve_counts_and_order_across_extreme_expansion() {
        let mut buckets = ActivityBuckets::<u64>::default();
        for time in [4, 3, -80, 4, i128::MAX, i128::MIN] {
            buckets.push(time, 1, |total, value| *total += value);
        }
        assert_eq!(buckets.bounds(), Some([i128::MIN, i128::MAX]));
        let bins: Vec<_> = buckets.bins().collect();
        assert_eq!(bins.iter().map(|(_, count)| count).sum::<u64>(), 6);
        assert!(bins.windows(2).all(|pair| pair[0].0.end <= pair[1].0.start));
    }
}
