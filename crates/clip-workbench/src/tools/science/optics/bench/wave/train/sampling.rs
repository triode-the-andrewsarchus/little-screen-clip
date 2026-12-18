//! Detect phase steps before wrapping, using one rolling row for both axes.
pub(super) struct PhaseCheck {
    row: Vec<Option<[f64; 2]>>,
    next: usize,
    pub alias: bool,
}

impl PhaseCheck {
    pub fn new(side: usize) -> Self {
        Self {
            row: vec![None; side],
            next: 0,
            alias: false,
        }
    }

    pub fn track(&mut self, cycles: Option<[f64; 2]>) {
        if self.alias {
            return;
        }
        let j = self.next % self.row.len();
        if let Some([a, b]) = cycles {
            let jump = |[x, y]: [f64; 2]| (a - x).abs() > 0.5 || (b - y).abs() > 0.5;
            self.alias =
                self.row[j].is_some_and(jump) || j > 0 && self.row[j - 1].is_some_and(jump);
        }
        self.row[j] = cycles;
        self.next += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn horizontal_and_vertical_phase_overruns_are_detected_without_crossing_rims() {
        for i in [1, 3] {
            let mut check = PhaseCheck::new(3);
            for j in 0..=i {
                check.track(if j == 0 {
                    Some([0.; 2])
                } else if j == i {
                    Some([0.51, 0.])
                } else {
                    None
                });
            }
            assert!(check.alias);
        }
        let mut check = PhaseCheck::new(3);
        for p in [Some([0.; 2]), None, Some([1.; 2]), Some([0.; 2])] {
            check.track(p);
        }
        assert!(!check.alias);
    }
}
