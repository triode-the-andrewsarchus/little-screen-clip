//! Assign shape matches directly to a regular lattice. The center and its eight
//! closest matches are reserved, while the remaining rings can trade positions.
use super::index::{Glyph, similarity};
use std::sync::atomic::{AtomicBool, Ordering};

pub const COLS: usize = 21;
pub const ROWS: usize = 13;
pub const CELLS: usize = COLS * ROWS;
pub const CENTER: usize = CELLS / 2;

fn position(cell: usize) -> (usize, usize) {
    (cell % COLS, cell / COLS)
}

struct Site {
    // Position in the order from the middle outwards.
    radial_rank: usize,
    neighbors: Vec<(usize, i32)>,
}

fn sites(order: &[usize]) -> Vec<Site> {
    let mut sites: Vec<_> = (0..CELLS)
        .map(|cell| {
            let (x, y) = position(cell);
            let mut neighbors = Vec::with_capacity(8);
            for row in y.saturating_sub(1)..=(y + 1).min(ROWS - 1) {
                for col in x.saturating_sub(1)..=(x + 1).min(COLS - 1) {
                    let other = row * COLS + col;
                    if other != cell {
                        neighbors.push((other, if x == col || y == row { 2 } else { 1 }));
                    }
                }
            }
            Site {
                radial_rank: 0,
                neighbors,
            }
        })
        .collect();
    for (rank, &cell) in order.iter().enumerate() {
        sites[cell].radial_rank = rank;
    }
    sites
}

struct Layout {
    sites: Vec<Site>,
    ranks: Vec<usize>,
    similarity: Vec<Vec<i32>>,
}

impl Layout {
    // Score the change in edges incident to this site. The edge joining the
    // swapped pair remains identical and must not be counted as a self-match.
    fn gain(&self, here: usize, there: usize) -> i32 {
        let site = &self.sites[here];
        let old = self.ranks[here];
        let new = self.ranks[there];
        // Charge about 1% of a perfect Dice score per rank displaced.
        // A strong local cluster can offset this, but distant swaps cost more.
        let cost = |rank: usize| site.radial_rank.abs_diff(rank) as i32 * 650;
        let mut gain = cost(old) - cost(new);
        for &(neighbor, weight) in &site.neighbors {
            if neighbor != there {
                let n = self.ranks[neighbor];
                gain += weight * (self.similarity[new][n] - self.similarity[old][n]);
            }
        }
        gain
    }

    fn improve(&mut self, cells: &[usize]) -> bool {
        let mut changed = false;
        for (i, &a) in cells.iter().enumerate() {
            let mut best = (0, a);
            for &b in &cells[i + 1..] {
                let change = self.gain(a, b) + self.gain(b, a);
                if change > best.0 {
                    best = (change, b);
                }
            }
            if best.0 > 0 {
                self.ranks.swap(a, best.1);
                changed = true;
            }
        }
        changed
    }
}

/// Input is ranked by similarity to the query, with the anchor at rank zero.
pub fn arrange(glyphs: &[Glyph], ranked: &mut [usize], cancel: &AtomicBool) {
    if ranked.len() != CELLS {
        return;
    }
    let mut order: Vec<_> = (0..CELLS).collect();
    order.sort_by_key(|&cell| {
        let (x, y) = position(cell);
        x.abs_diff(COLS / 2).pow(2) + y.abs_diff(ROWS / 2).pow(2)
    });
    let sites = sites(&order);
    let ranks = sites.iter().map(|s| s.radial_rank).collect();
    let similarity = ranked
        .iter()
        .map(|&a| {
            ranked
                .iter()
                .map(|&b| similarity(&glyphs[a], &glyphs[b]) as i32)
                .collect()
        })
        .collect();
    let mut layout = Layout {
        sites,
        ranks,
        similarity,
    };
    for _ in 0..6 {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        let inner = layout.improve(&order[1..9]);
        let outer = layout.improve(&order[9..]);
        if !inner && !outer {
            break;
        }
    }
    let original = ranked.to_vec();
    for (cell, rank) in ranked.iter_mut().zip(layout.ranks) {
        *cell = original[rank];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::index::{Query, START, load, search};

    fn axis_score(glyphs: &[Glyph], indices: &[usize], stride: usize) -> u32 {
        (stride..indices.len())
            .filter(|i| stride == COLS || i % COLS != 0)
            .map(|i| similarity(&glyphs[indices[i - stride]], &glyphs[indices[i]]))
            .sum()
    }

    #[test]
    fn map_preserves_center_and_neighbors_and_improves_both_axes() {
        let glyphs = load();
        for ch in [START, '⬅', '☆'] {
            let mut ranked = search(&glyphs, &Query::Similar(ch), "All");
            ranked.insert(0, glyphs.binary_search_by_key(&ch, |g| g.ch).unwrap());
            let mut mapped = ranked.clone();
            arrange(&glyphs, &mut mapped, &AtomicBool::new(false));
            assert_eq!(mapped[CENTER], ranked[0]);
            let mut inner: Vec<_> = mapped
                .iter()
                .enumerate()
                .filter_map(|(i, &item)| {
                    let (x, y) = position(i);
                    (x.abs_diff(COLS / 2) <= 1 && y.abs_diff(ROWS / 2) <= 1).then_some(item)
                })
                .collect();
            inner.sort_unstable();
            let mut expected = ranked[..9].to_vec();
            expected.sort_unstable();
            assert_eq!(inner, expected);
            for stride in [1, COLS] {
                let old = axis_score(&glyphs, &ranked, stride);
                let new = axis_score(&glyphs, &mapped, stride);
                assert!(new > old, "{ch} stride {stride}: {new} vs {old}");
            }
            mapped.sort_unstable();
            ranked.sort_unstable();
            assert_eq!(mapped, ranked);
        }
    }
}
