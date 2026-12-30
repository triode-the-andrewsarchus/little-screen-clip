//! Retained occupancy for a single source bin. The worker reuses one wide
//! scratch row, then stores only the populated prefix in each finished bin.
use super::{BINS, COLORS, COLUMNS};
use std::mem::size_of_val;
use std::ops::Range;

pub(super) type Counts = [[u32; COLORS.len()]; COLUMNS];
pub(super) const COLOR_LINE_LIMIT: u64 = 250_000;

// Cells count source lines, at most one hit per column per line. For smaller
// documents we use one bin per line. Larger colored files use all BINS.
const _: () = assert!(COLOR_LINE_LIMIT.div_ceil(BINS as u64) <= u8::MAX as u64);

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Cells {
    Mono(Box<[u32]>),
    Color(Box<[[u8; COLORS.len()]]>),
}

impl Cells {
    pub(super) fn pack(row: &Counts, colored: bool) -> Self {
        let width = row
            .iter()
            .rposition(|cell| cell.iter().any(|&count| count > 0))
            .map_or(0, |last| last + 1);
        let visible = &row[..width];
        if colored {
            Self::Color(
                visible
                    .iter()
                    .map(|cell| cell.map(|count| count as u8))
                    .collect(),
            )
        } else {
            Self::Mono(visible.iter().map(|cell| cell[0]).collect())
        }
    }

    pub(super) fn columns(&self) -> usize {
        match self {
            Self::Mono(row) => row.len(),
            Self::Color(row) => row.len(),
        }
    }

    pub(super) fn heap_bytes(&self) -> usize {
        match self {
            Self::Mono(row) => size_of_val(&**row),
            Self::Color(row) => size_of_val(&**row),
        }
    }

    pub(super) fn accumulate(&self, columns: Range<usize>, totals: &mut [u64; COLORS.len()]) {
        let end = columns.end.min(self.columns());
        if columns.start >= end {
            return;
        }
        let range = columns.start..end;
        match self {
            Self::Mono(row) => {
                totals[0] += row[range].iter().map(|&n| u64::from(n)).sum::<u64>();
            }
            Self::Color(row) => {
                for cell in &row[range] {
                    for (total, &value) in totals.iter_mut().zip(cell) {
                        *total += u64::from(value);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_counts_preserve_densest_colored_and_long_monochrome_bins() {
        let dense = COLOR_LINE_LIMIT.div_ceil(BINS as u64) as u32;
        let mut row = [[0; COLORS.len()]; COLUMNS];
        row[0][0] = dense;
        row[1][8] = dense;
        let tint = Cells::pack(&row, true);
        let mut totals = [0; COLORS.len()];
        tint.accumulate(0..COLUMNS, &mut totals);
        assert_eq!(tint.columns(), 2);
        assert_eq!(totals[0], u64::from(dense));
        assert_eq!(totals[8], u64::from(dense));
        row[0][0] = 262_144;
        row[1][8] = 0;
        let mono = Cells::pack(&row, false);
        assert_eq!(mono.columns(), 1);
        let mut totals = [0; COLORS.len()];
        mono.accumulate(0..COLUMNS, &mut totals);
        mono.accumulate(1..COLUMNS, &mut totals);
        assert_eq!(totals[0], 262_144);
    }
}
