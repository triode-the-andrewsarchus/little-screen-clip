//! Pan both maps around one continuously growing selection. Each axis uses
//! a monotone transform, so adjacent tiles always agree on their shared edge.
use super::map::{CENTER, SIZE, TILES};
use egui::{Pos2, Rect, pos2};

const DURATION: f64 = 0.160;

#[derive(Default)]
pub(super) struct Reflow {
    pub displayed: Vec<(usize, Rect)>,
    previous: Vec<(usize, Rect)>,
    source: usize,
    started: f64,
}

impl Reflow {
    pub fn begin(&mut self, selected: usize, now: f64) {
        self.previous.clear();
        if let Some(source) = self.displayed.iter().position(|&(id, _)| id == selected) {
            self.source = source;
            self.started = now;
            std::mem::swap(&mut self.previous, &mut self.displayed);
        }
    }

    pub fn frame(&mut self, now: f64, next: &[usize], center: Pos2, scale: f32) -> usize {
        let elapsed = ((now - self.started) / DURATION).clamp(0., 1.) as f32;
        let t = elapsed * elapsed * (3. - 2. * elapsed);
        self.displayed.clear();
        let target = Rect::from_center_size(center, TILES[CENTER].size() * scale);
        let Some(&(_, from)) = self.previous.get(self.source) else {
            self.layout(next, target);
            return CENTER;
        };
        let focus = Rect::from_min_max(from.min.lerp(target.min, t), from.max.lerp(target.max, t));
        let bounds = Rect::from_center_size(center, SIZE * scale);
        let old = self.previous[CENTER].1;
        let extent = self
            .previous
            .iter()
            .fold(Rect::NOTHING, |r, tile| r.union(tile.1));
        // At the very edge there are no outer neighbors to stretch into view.
        // Start the incoming grid immediately in that case.
        let margin = (from.min - extent.min)
            .min(extent.max - from.max)
            .min_elem();
        if t < (margin / 180.).clamp(0., 0.5) {
            self.displayed.extend(
                self.previous
                    .iter()
                    .map(|&(id, rect)| (id, warp(rect, from, focus, extent, bounds, old, t))),
            );
            return self.source;
        }
        // Change neighborhoods near peak pan velocity. The two partitions have
        // different neighbors but exactly the same focus rectangle.
        self.layout(next, target);
        for (_, rect) in &mut self.displayed {
            *rect = warp(*rect, target, focus, bounds, bounds, target, 1. - t);
        }
        if elapsed >= 1. {
            self.previous.clear();
        }
        CENTER
    }

    pub fn active(&self) -> bool {
        !self.previous.is_empty()
    }

    fn layout(&mut self, next: &[usize], focus: Rect) {
        let scale = focus.size() / TILES[CENTER].size();
        self.displayed
            .extend(next.iter().zip(TILES.iter()).map(|(&id, slot)| {
                let rect = Rect::from_center_size(
                    focus.center() + slot.center().to_vec2() * scale,
                    slot.size() * scale,
                );
                (id, rect)
            }));
    }
}

fn warp(
    rect: Rect,
    from: Rect,
    focus: Rect,
    extent: Rect,
    bounds: Rect,
    old: Rect,
    t: f32,
) -> Rect {
    let project = |p: Pos2| {
        let axis = |i: usize| {
            let edge = p[i].clamp(from.min[i], from.max[i]);
            let u = (edge - from.min[i]) / from.size()[i];
            let dest = focus.min[i] + u * focus.size()[i];
            let distance = p[i] - edge;
            if distance == 0. {
                return dest;
            }
            let (end, limit) = if distance < 0. {
                (extent.min[i], bounds.min[i])
            } else {
                (extent.max[i], bounds.max[i])
            };
            // Local stretch around the selected tile, with compression around
            // the previous center. Normalize to keep the outside edge pinned.
            let radius = old.size()[i] * 1.25;
            let central = |x: f32| (x - old.center()[i]).clamp(-radius, radius);
            let growth = (old.size()[i] / from.size()[i] - 1.).clamp(0., 1.6);
            let weighted = |x: f32| {
                let d = x - edge;
                let near = d.clamp(-from.size()[i] * 1.6, from.size()[i] * 1.6);
                d + t * (near * growth - (central(x) - central(edge)) * 0.85)
            };
            // Let the incoming map extend offscreen on an edge click so
            // its outside columns never collapse to zero width.
            let sign = distance.signum();
            let span = ((limit - dest) * sign).max((end - edge).abs() * 0.65);
            dest + weighted(p[i]) / weighted(end) * span * sign
        };
        pos2(axis(0), axis(1))
    };
    Rect::from_min_max(project(rect.min), project(rect.max))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_pans_and_grows_without_tile_overlap() {
        let initial: Vec<_> = (0..TILES.len()).collect();
        for source in [1, 8, 31, 97, 235, 320, TILES.len() - 1] {
            let mut motion = Reflow::default();
            motion.frame(0., &initial, Pos2::ZERO, 1.);
            let mut next = initial.clone();
            next.swap(CENTER, source);
            motion.begin(source, 0.);
            let mut last = TILES[source];
            for time in [0., 0.040, 0.075, 0.080, 0.120, 0.160] {
                let focus = motion.frame(time, &next, Pos2::ZERO, 1.);
                let (id, rect) = motion.displayed[focus];
                assert_eq!(id, source);
                assert!(rect.area() >= last.area() - 0.01);
                assert!(
                    rect.center().to_vec2().length() <= last.center().to_vec2().length() + 0.01
                );
                for (i, &(_, slot)) in motion.displayed.iter().enumerate() {
                    assert!(slot.is_positive());
                    assert!(
                        motion.displayed[..i]
                            .iter()
                            .all(|(_, other)| !slot.shrink(0.01).intersects(*other))
                    );
                }
                last = rect;
            }
            assert_eq!(last, TILES[CENTER]);
            assert!(!motion.active());
        }
    }

    #[test]
    fn old_center_shrinks_and_a_second_click_starts_from_the_visible_tile() {
        let mut order: Vec<_> = (0..TILES.len()).collect();
        let mut motion = Reflow::default();
        motion.frame(0., &order, Pos2::ZERO, 1.);
        motion.begin(1, 0.);
        order.swap(0, 1);
        motion.frame(0.060, &order, Pos2::ZERO, 1.);
        assert!(motion.displayed[0].1.area() < TILES[0].area());
        let clicked = motion.displayed[4].1;
        motion.begin(4, 0.060);
        order.swap(0, 4);
        let focus = motion.frame(0.060, &order, Pos2::ZERO, 1.);
        assert!(
            motion.displayed[focus]
                .1
                .center()
                .distance(clicked.center())
                < 0.01
        );
        motion.frame(0.221, &order, Pos2::ZERO, 1.);
        assert_eq!(motion.displayed[0], (4, TILES[0]));
    }
}
