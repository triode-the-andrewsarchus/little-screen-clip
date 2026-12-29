//! Object alignment and equal spacing, adapted from excalidraw-rs snapping.rs
//! (Venom-a, MIT). See little-clip-render/third_party/excalidraw-rs-LICENSE.txt.
//! Compute neighbors once for the captured gesture. Only the final corrected
//! pointer enters the existing preview and edit path.
use super::{Camera, Color32, Gesture, Item, Kind, Rect, Scene, distance, resize};
use std::collections::{HashMap, HashSet};

mod paint;
#[cfg(test)]
mod tests;

type Point = [f64; 2];
type Span = [f64; 2];
type Frame = [Span; 2]; // [left, right], [top, bottom]

const REACH: f64 = 8.;
const NEIGHBORS: usize = 32;

fn middle([lo, hi]: Span) -> f64 {
    (lo + hi) * 0.5
}

fn intersection(a: Span, b: Span) -> Option<Span> {
    let lo = a[0].max(b[0]);
    let hi = a[1].min(b[1]);
    (lo < hi).then_some([lo, hi])
}

fn union(a: Frame, b: Frame) -> Frame {
    [0, 1].map(|k| [a[k][0].min(b[k][0]), a[k][1].max(b[k][1])])
}

/// Project the actual outline onto each axis, including rotated ellipses
/// and diamonds whose tips lie inside the corners of their unrotated box.
fn outline(item: &Item) -> Option<Frame> {
    if item.container.is_some()
        || !matches!(
            item.kind,
            Kind::Rectangle | Kind::Ellipse | Kind::Diamond | Kind::Text | Kind::Image
        )
    {
        return None;
    }
    let b = item.bounds;
    let center = b.center();
    let (sin, cos) = b.angle.sin_cos();
    Some([0, 1].map(|k| {
        let x = [cos, sin][k].abs() * b.width * 0.5;
        let y = [sin, cos][k].abs() * b.height * 0.5;
        let radius = match item.kind {
            Kind::Ellipse => x.hypot(y),
            Kind::Diamond => x.max(y),
            _ => x + y,
        };
        [center[k] - radius, center[k] + radius]
    }))
}

struct Around {
    start: Point,
    // Offsets from the press to the moving selection or the grabbed corner.
    offsets: Frame,
    references: Vec<Frame>,
    gaps: [Vec<Gap>; 2],
}

impl Around {
    fn capture(gesture: &Gesture, model: &Scene, view: Frame) -> Option<Self> {
        let (start, ids, grab) = match gesture {
            Gesture::Move { start, ids, .. } => (*start, ids.as_slice(), None),
            Gesture::Resize {
                id,
                original,
                grip:
                    resize::Grip::Corner {
                        index: corner,
                        proportional: false,
                    },
                grab,
                ..
            } => {
                let anchor = super::resize::corners(*original)[*corner];
                let start = [0, 1].map(|k| anchor[k] - grab[k]);
                (start, std::slice::from_ref(id), Some(*grab))
            }
            Gesture::Draw {
                start,
                kind: Kind::Rectangle | Kind::Ellipse | Kind::Diamond | Kind::Line,
                ..
            } => (*start, &[][..], Some([0.; 2])),
            _ => return None,
        };
        let moving: HashSet<_> = ids.iter().collect();
        let mut own = None;
        let mut references: Vec<Frame> = Vec::new();
        let mut groups = HashMap::new();
        for item in &model.items {
            let Some(frame) = outline(item) else { continue };
            if moving.contains(&item.id) {
                own = Some(own.map_or(frame, |bounds| union(bounds, frame)));
            } else if let Some(group) = &item.group {
                let index = *groups.entry(group).or_insert_with(|| {
                    references.push(frame);
                    references.len() - 1
                });
                references[index] = union(references[index], frame);
            } else {
                references.push(frame);
            }
        }
        references.retain(|r| (0..2).all(|k| intersection(r[k], view[k]).is_some()));
        let (offsets, gaps) = if let Some(grab) = grab {
            (grab.map(|v| [v, v]), Default::default())
        } else {
            let bounds = own?;
            let offsets = [0, 1].map(|k| bounds[k].map(|v| v - start[k]));
            let gaps = [0, 1].map(|k| Gap::between(&references, k));
            (offsets, gaps)
        };
        Some(Self {
            start,
            offsets,
            references,
            gaps,
        })
    }

    fn nearest(&self, axis: usize, frame: Frame, reach: f64) -> Option<Match> {
        let mut nearest: Option<Match> = None;
        let mut best = reach;
        let mut consider = |delta: f64, guide: Guide| {
            if let (
                Some(Match {
                    delta: old,
                    guide: Guide::Aligned { at, reference },
                }),
                Guide::Aligned {
                    at: target,
                    reference: other,
                },
            ) = (nearest.as_mut(), &guide)
                && *old == delta
                && at == target
            {
                *reference = [reference[0].min(other[0]), reference[1].max(other[1])];
            } else if delta.abs() < best || (nearest.is_none() && delta.abs() <= best) {
                best = delta.abs();
                nearest = Some(Match { delta, guide });
            }
        };
        for gap in &self.gaps[axis] {
            gap.candidates(frame[axis], frame[1 - axis], &mut consider);
        }
        let anchors = |s: Span| [s[0], s[1], middle(s)];
        for reference in &self.references {
            for at in anchors(reference[axis]) {
                for pos in anchors(frame[axis]) {
                    consider(
                        at - pos,
                        Guide::Aligned {
                            at,
                            reference: reference[1 - axis],
                        },
                    );
                }
            }
        }
        nearest
    }
}

/// Adjacent, non-overlapping neighbors sharing a band on the other axis.
/// Dense columns must not cause a quadratic number of comparisons or guides.
struct Gap {
    first: Span,
    second: Span,
    overlap: Span,
}

impl Gap {
    fn between(frames: &[Frame], axis: usize) -> Vec<Self> {
        let mut sorted = frames.to_vec();
        sorted.sort_by(|a, b| a[axis][0].total_cmp(&b[axis][0]));
        let mut gaps = Vec::new();
        for (i, a) in sorted.iter().enumerate() {
            for b in sorted[i + 1..].iter().take(NEIGHBORS) {
                let Some(overlap) = intersection(a[1 - axis], b[1 - axis]) else {
                    continue;
                };
                if b[axis][0] > a[axis][1] {
                    gaps.push(Self {
                        first: a[axis],
                        second: b[axis],
                        overlap,
                    });
                }
                break;
            }
        }
        gaps
    }

    fn candidates(&self, own: Span, cross: Span, consider: &mut impl FnMut(f64, Guide)) {
        if intersection(self.overlap, cross).is_none() {
            return;
        }
        let [start, end] = [self.first[1], self.second[0]];
        let gap = end - start;
        let mut offer = |delta: f64, segments: [Span; 2]| {
            consider(
                delta,
                Guide::Spaced {
                    segments,
                    overlap: self.overlap,
                },
            );
        };
        if gap > own[1] - own[0] {
            let delta = middle([start, end]) - middle(own);
            offer(delta, [[start, own[0] + delta], [own[1] + delta, end]]);
        }
        let after = self.second[1];
        offer(after + gap - own[0], [[start, end], [after, after + gap]]);
        let before = self.first[0];
        offer(
            before - gap - own[1],
            [[before - gap, before], [start, end]],
        );
    }
}

struct Match {
    delta: f64,
    guide: Guide,
}
enum Guide {
    Aligned { at: f64, reference: Span },
    Spaced { segments: [Span; 2], overlap: Span },
}

#[derive(Default)]
pub(super) struct Snapping {
    pub(super) disabled: bool,
    around: Option<Around>,
    guides: [Option<Match>; 2],
    frame: Frame,
}

impl Snapping {
    pub(super) fn begin(
        &mut self,
        gesture: Option<&Gesture>,
        model: &Scene,
        camera: &Camera,
        rect: Rect,
    ) {
        self.guides = [None, None];
        let min = camera.world(rect.min, rect);
        let max = camera.world(rect.max, rect);
        let view = [0, 1].map(|k| [min[k], max[k]]);
        self.around = gesture
            .filter(|_| !self.disabled)
            .and_then(|g| Around::capture(g, model, view));
    }

    pub(super) fn align(&mut self, point: Point, scale: f64, bypass: bool) -> Point {
        self.guides = [None, None];
        let Some(around) = &self.around else {
            return point;
        };
        if bypass || self.disabled || distance(point, around.start) * scale < 2. {
            return point;
        }
        let raw = [0, 1].map(|k| around.offsets[k].map(|v| v + point[k]));
        self.guides = [0, 1].map(|k| around.nearest(k, raw, REACH / scale));
        let result = [0, 1].map(|k| {
            let Some(correction) = &self.guides[k] else {
                return point[k];
            };
            let v = point[k] + correction.delta;
            // Cancel subpixel arithmetic noise in exact whole-unit moves.
            // Free drags and intentionally fractional distances retain precision.
            let offset = v - around.start[k];
            if (offset - offset.round()).abs() < 1e-10 {
                around.start[k] + offset.round()
            } else {
                v
            }
        });
        self.frame = [0, 1].map(|k| around.offsets[k].map(|v| v + result[k]));
        result
    }
}
