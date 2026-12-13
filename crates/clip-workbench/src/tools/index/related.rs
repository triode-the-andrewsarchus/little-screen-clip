//! Offline lexical features and diminishing returns for repeated scripts.
use super::Glyph;
use std::{cmp::Reverse, collections::HashMap};

#[derive(Default)]
pub(super) struct Features {
    words: Vec<(u32, u32)>,
    weight: u32,
    name_id: Option<u32>,
    group: usize,
}

pub(super) fn prepare(glyphs: &mut [Glyph]) {
    let mut ids = HashMap::<String, u32>::new();
    let mut counts = Vec::new();
    let mut groups = HashMap::new();
    for g in glyphs.iter_mut() {
        // Common covers unrelated symbols, from arrows to emoji. Treat its
        // blocks independently. All extensions of Han share one budget.
        let group = match g.script.as_str() {
            "Common" | "Inherited" => &g.block,
            _ => &g.script,
        };
        let next = groups.len();
        g.features.group = *groups.entry(group).or_insert(next);
        // Algorithmic names end in the code point, which conveys no meaning.
        let name = g
            .name
            .rsplit_once('-')
            .filter(|(_, tail)| tail.len() >= 4 && u32::from_str_radix(tail, 16) == Ok(g.ch as u32))
            .map_or(g.name.as_str(), |(prefix, _)| prefix);
        let words = &mut g.features.words;
        for word in name.split([' ', '-']).chain(g.keywords.split_whitespace()) {
            if word.is_empty() {
                continue;
            }
            let id = *ids.entry(word.to_owned()).or_insert_with(|| {
                counts.push(0u32);
                (counts.len() - 1) as u32
            });
            if g.name == word {
                g.features.name_id = Some(id);
            }
            words.push((id, 0));
        }
        words.sort_unstable();
        words.dedup();
        for &(id, _) in words.iter() {
            counts[id as usize] += 1;
        }
    }
    let n = glyphs.len() as u32;
    for g in glyphs {
        for (id, weight) in &mut g.features.words {
            *weight = (n / counts[*id as usize]).ilog2().clamp(1, 12);
            g.features.weight += *weight;
        }
    }
}

pub(super) fn language(a: &Glyph, b: &Glyph) -> u32 {
    let mut shared = 0;
    let mut rest = b.features.words.as_slice();
    for &(id, weight) in &a.features.words {
        while rest.first().is_some_and(|&(other, _)| other < id) {
            rest = &rest[1..];
        }
        if rest.first().is_some_and(|&(other, _)| other == id) {
            // A specific keyword naming the other character is a direct
            // relation even when a long list of other tags dilutes overlap.
            if weight >= 9
                && ((Some(id) == a.features.name_id && !b.keywords.is_empty())
                    || (Some(id) == b.features.name_id && !a.keywords.is_empty()))
            {
                return 32_768;
            }
            shared += weight;
        }
    }
    // Weighted Dice, smoothed so ubiquitous words alone (e.g. CJK
    // IDEOGRAPH) don't imply a perfect match. Metadata breaks sparse ties.
    let words = shared * 54_000 / (a.features.weight + b.features.weight + 10);
    words + 3_000 * u32::from(a.block == b.block) + 2_000 * u32::from(a.category == b.category)
}

pub(super) fn diversify(
    glyphs: &[Glyph],
    mut scores: Vec<(Reverse<u32>, usize)>,
    limit: usize,
) -> Vec<usize> {
    scores.sort_unstable();
    let mut seen = Vec::new();
    for (Reverse(score), i) in &mut scores {
        let group = glyphs[*i].features.group;
        if group >= seen.len() {
            seen.resize(group + 1, 0u32);
        }
        // The first match keeps its full score. The 25th gets half.
        *score = *score * 24 / (24 + seen[group]);
        seen[group] += 1;
    }
    if scores.len() > limit {
        scores.select_nth_unstable(limit);
        scores.truncate(limit);
    }
    scores.sort_unstable();
    scores.into_iter().map(|(_, i)| i).collect()
}

// Keep both adjacent atlas entries in the unfiltered map. Together they
// form a bidirectional cycle even for characters with no useful keywords.
pub(super) fn connect(indices: &mut [usize], center: usize, n: usize) {
    let adjacent = [(center + n - 1) % n, (center + 1) % n];
    let missing = adjacent.map(|i| !indices.contains(&i));
    let mut spare = indices.iter_mut().rev().filter(|i| !adjacent.contains(i));
    for (neighbor, needed) in adjacent.into_iter().zip(missing) {
        if needed && let Some(slot) = spare.next() {
            *slot = neighbor;
        }
    }
}

#[test]
fn atlas_cycle_preserves_existing_links_and_wraps_at_both_ends() {
    for center in 0..12 {
        let mut ids: Vec<_> = (0..12).filter(|&i| i != center).take(6).collect();
        connect(&mut ids, center, 12);
        assert!(ids.contains(&((center + 11) % 12)));
        assert!(ids.contains(&((center + 1) % 12)));
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 6);
    }
}
