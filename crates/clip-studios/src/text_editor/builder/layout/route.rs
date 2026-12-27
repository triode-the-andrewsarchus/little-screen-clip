//! Compare direct and outside runs in the authored plane. This is used for
//! creation and its ghost. Manual points on existing connections stay intact.
use super::*;

impl Layout {
    pub(super) fn connection_path(&self, i: usize, j: usize) -> Vec<Pos2> {
        let a = self.shapes[i].rect();
        let b = self.shapes[j].rect();
        let direct = link::orthogonal(a, b);
        let boxes: Vec<_> = self
            .shapes
            .iter()
            .filter(|s| !s.container)
            .map(Shape::rect)
            .collect();
        let bounds = boxes.iter().copied().fold(Rect::NOTHING, Rect::union);
        let occupied: Vec<_> = self
            .links
            .iter()
            .filter(|e| {
                e.from == Some(i) || e.to == Some(j) || e.from == Some(j) || e.to == Some(i)
            })
            .map(|e| e.project(&self.shapes, None, e.base.clone()))
            .collect();
        let mut best = direct;
        let mut cost = score(&best, &boxes, &occupied);
        if cost.blocked == 0 && cost.shared == 0 {
            return best;
        }
        for lane in [38., 65., 92.] {
            let outer = bounds.expand(lane);
            let over =
                |start: Pos2, end: Pos2, y: f32| vec![start, pos2(start.x, y), pos2(end.x, y), end];
            let side =
                |start: Pos2, end: Pos2, x: f32| vec![start, pos2(x, start.y), pos2(x, end.y), end];
            for path in [
                over(a.center_top(), b.center_top(), outer.top()),
                over(a.center_bottom(), b.center_bottom(), outer.bottom()),
                side(a.left_center(), b.left_center(), outer.left()),
                side(a.right_center(), b.right_center(), outer.right()),
            ] {
                if path[1].distance(path[2]) < 8. {
                    continue;
                }
                let current = score(&path, &boxes, &occupied);
                if current < cost {
                    best = path;
                    cost = current;
                }
            }
            if cost.blocked == 0 && cost.shared == 0 {
                break;
            }
        }
        best
    }
}

#[derive(PartialOrd, PartialEq)]
struct Cost {
    blocked: usize,
    shared: usize,
    length: f32,
}

fn score(path: &[Pos2], boxes: &[Rect], routes: &[Vec<Pos2>]) -> Cost {
    let mut cost = Cost {
        blocked: 0,
        shared: 0,
        length: 0.,
    };
    for &[a, b] in path.array_windows::<2>() {
        cost.blocked += usize::from(!canvas::clear_segment(a, b, boxes));
        cost.shared += routes
            .iter()
            .filter(|line| line.array_windows::<2>().any(|&[u, v]| overlap(a, b, u, v)))
            .count();
        cost.length += a.distance(b);
    }
    cost
}

fn overlap(a: Pos2, b: Pos2, u: Pos2, v: Pos2) -> bool {
    let d = b - a;
    let normal = d.normalized().rot90();
    if (u - a).dot(normal).abs() > 4. || (v - a).dot(normal).abs() > 4. {
        return false;
    }
    let along = |p: Pos2| (p - a).dot(d.normalized());
    let (lo, hi) = (along(u), along(v));
    hi.max(lo).min(d.length()) - hi.min(lo).max(0.) > 5.
}

pub(super) fn mx_anchors(path: &[Pos2], a: Rect, b: Rect) -> (String, String) {
    let Some((head, tail)) = path.split_first() else {
        return Default::default();
    };
    let Some((end, middle)) = tail.split_last() else {
        return Default::default();
    };
    if middle.is_empty() {
        return Default::default();
    }
    let from = (*head - a.min) / a.size();
    let to = (*end - b.min) / b.size();
    let style = format!(
        "exitX={};exitY={};entryX={};entryY={};",
        from.x, from.y, to.x, to.y
    );
    let via: String = middle
        .iter()
        .map(|p| format!(r#"<mxPoint x="{}" y="{}"/>"#, p.x, p.y))
        .collect();
    (style, format!(r#"<Array as="points">{via}</Array>"#))
}
