//! Choose a modest bend that clears the other visible objects. Sample the
//! same cubic used by TikZ's default topaths looseness and show it while dragging.
use super::*;
use egui::epaint::CubicBezierShape;

const HANDLE: f32 = 0.3915;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::text_editor::builder::graph::tikz) enum Route {
    #[default]
    Auto,
    Straight,
    Left,
    Right,
}
impl Route {
    fn title(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Straight => "Straight",
            Self::Left => "Bend left",
            Self::Right => "Bend right",
        }
    }
    pub fn choose(&mut self, ui: &mut Ui) {
        egui::ComboBox::from_id_salt("tikz_new_route")
            .width(100.)
            .selected_text(self.title())
            .show_ui(ui, |ui| {
                for choice in [Self::Auto, Self::Straight, Self::Left, Self::Right] {
                    ui.selectable_value(self, choice, choice.title());
                }
            });
    }
}
pub(super) fn curve(a: Pos2, b: Pos2, angle: f32, stroke: Stroke) -> CubicBezierShape {
    let d = b - a;
    let (sin, cos) = angle.to_radians().sin_cos();
    let side = vec2(d.y, -d.x) * sin;
    let points = [
        a,
        a + (d * cos + side) * HANDLE,
        b + (side - d * cos) * HANDLE,
        b,
    ];
    CubicBezierShape::from_points_stroke(points, false, Color32::TRANSPARENT, stroke)
}
fn auto(a: Pos2, b: Pos2, obstacles: &[Rect], existing: &[f32]) -> f32 {
    let mut best = (u32::MAX, 0.);
    for angle in [0_f32, 22., -22., 35., -35., 48., -48., 62., -62.] {
        let curve = curve(a, b, angle, Stroke::NONE);
        let overlap = existing
            .iter()
            .filter(|&&n| (n - angle).abs() < 14.)
            .count();
        // Cover the short intervals between samples too. An isolated
        // sample can miss a corner or jump clear over a narrow obstacle.
        let blocked = (1..=48)
            .map(|t| curve.sample(t as f32 / 48.))
            .scan(a, |previous, pt| {
                let segment = Rect::from_two_pos(*previous, pt);
                *previous = pt;
                Some(segment)
            })
            .filter(|segment| obstacles.iter().any(|r| r.intersects(*segment)))
            .count();
        let cost = (blocked * 3 + overlap * 4) as u32;
        if cost == 0 {
            return angle;
        }
        if cost < best.0 {
            best = (cost, angle);
        }
    }
    best.1
}
impl Picture {
    pub(super) fn angle(&self, s: &str, plane: &Plane<'_>, from: usize, to: usize) -> Option<f32> {
        let a = self.items[from].name()?;
        let b = self.items[to].name()?;
        if a == b {
            return None;
        }
        match self.new_route {
            Route::Straight => return Some(0.),
            Route::Left => return Some(30.),
            Route::Right => return Some(-30.),
            Route::Auto => {}
        }
        let start = plane.item_rect(from)?.center();
        let end = plane.item_rect(to)?.center();
        let obstacles: Vec<_> = plane
            .parts
            .iter()
            .filter(|p| p.index != from && p.index != to)
            .filter(|p| {
                matches!(
                    self.items[p.index].kind,
                    Command::Node | Command::Circle | Command::Rectangle
                )
            })
            .map(|part| plane.map.transform_rect(part.rect).expand(9.))
            .collect();
        let used: Vec<_> = self
            .items
            .iter()
            .filter(|n| n.kind == Command::Connect)
            .filter_map(|n| {
                let (src, dst) = (&n.refs[0].name, &n.refs[1].name);
                if src == a && dst == b {
                    Some(n.options.bend(s))
                } else if src == b && dst == a {
                    Some(-n.options.bend(s))
                } else {
                    None
                }
            })
            .collect();
        Some(auto(start, end, &obstacles, &used))
    }

    pub(super) fn bow(
        &self,
        s: &str,
        plane: &Plane<'_>,
        i: usize,
        pt: Pos2,
    ) -> Option<(Pos2, Pos2, f32)> {
        let anchor = |index: usize| {
            let r = self.items[i].refs.get(index)?;
            let which = self
                .items
                .iter()
                .position(|n| n.name() == Some(r.name.as_str()))?;
            let rect = plane.item_rect(which)?;
            Some(
                match s[r.span.clone()]
                    .split_once('.')
                    .map(|(_, suffix)| suffix.trim())
                {
                    Some("south") => rect.center_bottom(),
                    Some("north") => rect.center_top(),
                    Some("east") => rect.right_center(),
                    Some("west") => rect.left_center(),
                    _ => rect.center(),
                },
            )
        };
        let (a, b) = (anchor(0)?, anchor(1)?);
        let d = b - a;
        if d.length() < 1. {
            return None;
        }
        let height = (pt - a).dot(vec2(d.y, -d.x).normalized());
        let angle = (height / (0.75 * HANDLE * d.length()))
            .clamp(-1., 1.)
            .asin()
            .to_degrees()
            .round()
            .clamp(-85., 85.);
        Some((a, b, angle))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn direct_line_changes_only_when_in_the_way_or_already_in_use() {
        let (a, b) = (Pos2::ZERO, pos2(350., 0.));
        let mid = Rect::from_center_size(pos2(175., 0.), vec2(112., 70.));
        assert_eq!(auto(a, b, &[], &[]), 0.);
        let choice = auto(a, b, &[mid], &[-25.]);
        assert!(choice > 0.);
        let candidate = curve(a, b, choice, Stroke::NONE);
        assert!((0..100).all(|step| !mid.contains(candidate.sample(step as f32 / 100.))));
        assert_ne!(auto(a, b, &[], &[0.]), 0.);
        let pole = Rect::from_center_size(pos2(95., 0.), vec2(1., 20.));
        assert_ne!(auto(a, b, &[pole], &[]), 0.);
        let layout = Rect::from_center_size(pos2(249., 0.), vec2(182., 82.));
        assert_eq!(auto(a, pos2(498., 0.), &[layout], &[-28.]), 22.);
    }
}
