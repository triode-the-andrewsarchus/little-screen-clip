//! Assemble unordered straight and curved edges at the artwork grid scale.
//! A branch, open path or unsupported edge makes area unknown. Interior paths
//! are cutouts regardless of the direction in which they were drawn.
use super::*;
use std::collections::HashMap;

#[derive(Default)]
pub(in crate::eda) struct Outline {
    neighbours: HashMap<IntPoint, Vec<IntPoint>>,
    segments: usize,
}

impl Outline {
    pub(in crate::eda) fn line(&mut self, from: Point, to: Point) -> Option<()> {
        let a = snap(from).ok()?;
        let b = snap(to).ok()?;
        if a == b {
            return Some(());
        }
        if self.segments >= 32768 {
            return None;
        }
        self.segments += 1;
        self.neighbours.entry(a).or_default().push(b);
        self.neighbours.entry(b).or_default().push(a);
        Some(())
    }
    pub(in crate::eda) fn arc(
        &mut self,
        center: Point,
        r: f64,
        start: f64,
        end: f64,
    ) -> Option<()> {
        let sweep = end - start;
        if !sweep.is_finite() || sweep.abs() > TAU || r <= 0. {
            return None;
        }
        let n = ((circle_vertices(r).ok()? as f64 * sweep.abs() / TAU).ceil() as usize).max(2);
        let point = |angle: f64| [center[0] + r * angle.cos(), center[1] + r * angle.sin()];
        let mut prev = point(start);
        for step in 1..=n {
            let next = point(start + sweep * step as f64 / n as f64);
            self.line(prev, next)?;
            prev = next;
        }
        Some(())
    }

    fn ring(&mut self, start: IntPoint) -> Option<Contour> {
        let mut points = Vec::new();
        let mut current = start;
        loop {
            let adjacent = self.neighbours.remove(&current)?;
            let &[a, b] = adjacent.as_slice() else {
                return None;
            };
            let next = if points.last() == Some(&a) { b } else { a };
            points.push(current);
            if next == start {
                break;
            }
            current = next;
        }
        (points.len() >= 3).then_some(points)
    }

    pub(in crate::eda) fn area_mm2(mut self, cancel: &AtomicBool) -> Option<f64> {
        let mut shapes = Coverage::new();
        for start in self.neighbours.keys().copied().collect::<Vec<_>>() {
            if self.neighbours.contains_key(&start) {
                shapes.push(vec![self.ring(start)?])
            }
        }
        if shapes.is_empty() {
            return None;
        }
        let filled = Budget::new(cancel)
            .with_fill(
                &shapes,
                &Coverage::new(),
                OverlayRule::Subject,
                FillRule::EvenOdd,
            )
            .ok()?;
        let area = area_mm2(&filled);
        (area > 0.).then_some(area)
    }
}
