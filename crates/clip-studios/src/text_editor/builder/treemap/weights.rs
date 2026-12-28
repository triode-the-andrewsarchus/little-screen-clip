//! Keep a drag's total exact across all the affected leaves. Display
//! fractions are rounded only when fitting labels or snapping a pointer.
use super::*;

pub(super) const UNIT: u64 = 1_000_000;
pub(super) const MAX: u64 = 1_000_000_000_000 * UNIT;
const INVALID: &str =
    "Use a nonnegative value with up to six decimal places and a total up to 10¹².";

pub(super) fn read(text: &str) -> Result<u64, &'static str> {
    let text = text.trim();
    let (integer, fraction) = text.split_once('.').unwrap_or((text, ""));
    if fraction.len() > 6 || !fraction.bytes().all(|c| c.is_ascii_digit()) {
        return Err(INVALID);
    }
    let whole = if integer.is_empty() && !fraction.is_empty() {
        0
    } else {
        whole_part(integer)?
    };
    let tail: u64 = format!("{fraction:0<6}").parse().map_err(|_| INVALID)?;
    whole
        .checked_mul(UNIT)
        .and_then(|v| v.checked_add(tail))
        .filter(|v| *v <= MAX)
        .ok_or(INVALID)
}

fn whole_part(s: &str) -> Result<u64, &'static str> {
    let mut groups = s.split(',');
    let first = groups.next().ok_or(INVALID)?;
    if first.is_empty()
        || (s.contains(',') && first.len() > 3)
        || groups.any(|part| part.len() != 3)
        || !s.bytes().all(|c| c.is_ascii_digit() || c == b',')
    {
        return Err(INVALID);
    }
    s.replace(',', "").parse().map_err(|_| INVALID)
}

pub(super) fn show(value: u64) -> String {
    format!("{}.{:06}", value / UNIT, value % UNIT)
        .trim_end_matches('0')
        .trim_end_matches('.')
        .into()
}

pub(super) fn step(total: u64, fine: bool) -> u64 {
    let mut tick = 1;
    let steps = if fine { 3_000 } else { 300 };
    while total / tick > steps {
        tick *= 10;
    }
    tick
}

impl Document {
    pub(super) fn total(&self, weights: &mut [u64]) -> Result<(), &'static str> {
        for (i, node) in self.nodes.iter().enumerate().rev() {
            if node.group() {
                let sum = node
                    .children
                    .iter()
                    .map(|&j| u128::from(weights[j]))
                    .sum::<u128>();
                if sum > u128::from(MAX) {
                    return Err(INVALID);
                }
                weights[i] = sum as u64;
            }
        }
        Ok(())
    }

    /// Split in proportion to the original values. Prefer whole units for
    /// integral data, carrying the rounding remainder across each boundary.
    /// Start an all-zero group with equal shares.
    pub(super) fn distribute(&self, output: &mut [u64], ids: Range<usize>, target: u64) {
        let leaves = ids.filter(|&i| !self.nodes[i].group()).collect::<Vec<_>>();
        let total: u64 = leaves.iter().map(|&i| self.weights[i]).sum();
        if total == target {
            return;
        }
        // Refine the precision when coarse rounding would erase a small,
        // positive sibling during a proportional resize.
        let smallest = leaves
            .iter()
            .map(|&i| self.weights[i])
            .filter(|v| *v > 0)
            .min()
            .unwrap_or(0);
        let minimum = u128::from(smallest) * u128::from(target);
        let mut unit = UNIT;
        while unit > 1
            && (!target.is_multiple_of(unit)
                || minimum < u128::from(total) * u128::from(unit)
                || target / unit < leaves.len() as u64
                || leaves
                    .iter()
                    .any(|&i| !self.weights[i].is_multiple_of(unit)))
        {
            unit /= 10;
        }
        let count = leaves.len() as u64;
        let scale = u128::from(if total == 0 { count } else { total });
        let mut cumulative = 0u128;
        let mut assigned = 0;
        for i in leaves {
            let source = if total == 0 { 1 } else { self.weights[i] };
            cumulative += u128::from(source);
            let share = (cumulative * u128::from(target / unit) + scale / 2) / scale;
            let through = share as u64 * unit;
            output[i] = through - assigned;
            assigned = through;
        }
    }
}
