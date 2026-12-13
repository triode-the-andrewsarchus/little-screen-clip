//! Keep the inner ring legible in motion. Distant matches dissolve in place.
use egui::Rect;

const DURATION: f64 = 0.080;
const INNER: usize = 9;

#[derive(Default)]
pub(super) struct Reflow {
    pub rects: Vec<Rect>,
    previous: Vec<Option<usize>>,
    origins: [Option<Rect>; INNER],
    started: f64,
}

impl Reflow {
    pub fn begin(&mut self, previous: Vec<usize>, next: &[usize], now: f64) {
        self.started = now;
        self.previous = previous.into_iter().map(Some).collect();
        self.origins = std::array::from_fn(|cell| {
            let source = self
                .previous
                .iter()
                .position(|&id| id == Some(next[cell]))?;
            // A moving glyph shouldn't also fade away at its starting point.
            self.previous[source] = None;
            self.rects.get(source).copied()
        });
    }

    pub fn progress(&mut self, now: f64) -> f32 {
        let t = ((now - self.started) / DURATION).clamp(0., 1.) as f32;
        if t >= 1. {
            self.previous.clear();
        }
        if self.previous.is_empty() {
            return 1.;
        }
        1. - (1. - t).powi(3)
    }

    pub fn tile(&mut self, cell: usize, target: Rect, t: f32) -> (Rect, Option<usize>, f32) {
        let origin = self.origins.get(cell).copied().flatten().filter(|_| t < 1.);
        let rect = origin.map_or(target, |from| {
            Rect::from_min_max(from.min.lerp(target.min, t), from.max.lerp(target.max, t))
        });
        self.rects[cell] = rect;
        let old = self.previous.get(cell).copied().flatten();
        (rect, old, if origin.is_some() { 1. } else { t })
    }
}

#[test]
fn reflow_starts_at_clicked_tile_and_retargets_from_current_frame() {
    use egui::{Pos2, Vec2};
    let center = Rect::from_center_size(Pos2::ZERO, Vec2::splat(80.));
    let clicked = Rect::from_center_size(Pos2::new(120., 20.), Vec2::splat(24.));
    let mut motion = Reflow::default();
    motion.rects.resize(12, clicked);
    motion.rects[0] = center;
    let mut order: Vec<_> = (0..12).collect();
    order.swap(0, 10);
    motion.begin((0..12).collect(), &order, 0.);
    assert_eq!(motion.tile(0, center, 0.).0, clicked);
    assert_eq!(motion.tile(10, clicked, 0.).1, None);
    let t = motion.progress(0.04);
    let halfway = motion.tile(0, center, t).0;
    assert!(halfway.width() > clicked.width() && halfway.width() < center.width());
    let mut next = order.clone();
    next.swap(0, 1);
    motion.begin(order, &next, 0.04);
    assert_eq!(motion.tile(1, clicked, 0.).0, halfway);
    assert_eq!(motion.progress(0.121), 1.);
    assert_eq!(motion.tile(1, clicked, 1.), (clicked, None, 1.));
}
