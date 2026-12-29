//! Label cutouts in routed diagrams are binary luminance masks. Compile
//! their visible strips once, preserving windows even if two labels overlap.
use super::ClipPaths;
use usvg::{Color, Rect, tiny_skia_path::PathBuilder};

fn rectangle(node: &usvg::Node, color: Color) -> Option<Rect> {
    let usvg::Node::Path(path) = node else {
        return None;
    };
    let fill = path.fill()?;
    let usvg::Paint::Color(ink) = fill.paint() else {
        return None;
    };
    let rect = path.data().bounds();
    (path.is_visible()
        && *ink == color
        && fill.opacity().get() == 1.
        && path.stroke().is_none()
        && path.abs_transform().is_identity()
        && path.data().verbs().len() == 5
        && *path.data() == PathBuilder::from_rect(rect))
    .then_some(rect)
}

fn subtract(r: Rect, cut: Rect, output: &mut Vec<Rect>) {
    let Some(hit) = r.intersect(&cut).filter(|r| !r.is_empty()) else {
        output.push(r);
        return;
    };
    let (l, t, h, b) = (r.left(), r.top(), r.right(), r.bottom());
    for (x, y, right, bottom) in [
        (l, t, h, hit.top()),
        (l, hit.bottom(), h, b),
        (l, hit.top(), hit.left(), hit.bottom()),
        (hit.right(), hit.top(), h, hit.bottom()),
    ] {
        output.extend(Rect::from_ltrb(x, y, right, bottom).filter(|r| !r.is_empty()));
    }
}

pub(super) fn compile(mask: &usvg::Mask) -> Option<ClipPaths> {
    if mask.kind() != usvg::MaskType::Luminance || mask.mask().is_some() {
        return None;
    }
    let (background, holes) = mask.root().children().split_first()?;
    if !(1..=64).contains(&holes.len()) {
        return None;
    }
    let base = rectangle(background, Color::white())?.intersect(&mask.rect().to_rect())?;
    let mut parts = vec![base];
    for hole in holes {
        let cut = rectangle(hole, Color::black())?;
        let mut next = vec![];
        for r in parts {
            subtract(r, cut, &mut next);
        }
        if next.len() > 256 {
            return None;
        }
        parts = next;
    }
    painted(parts)
}

/// A replacement path can move past its original viewport. Its clip uses
/// the entire worker-derived stroke area and the new local label position.
pub(super) fn window(scene: &usvg::Tree, hole: egui::Rect) -> Option<ClipPaths> {
    let bounds = scene.root().abs_stroke_bounding_box()?;
    let cut = Rect::from_ltrb(hole.left(), hole.top(), hole.right(), hole.bottom())?;
    let full = bounds.join(&cut)?.outset(3., 3.)?;
    let mut parts = Vec::with_capacity(4);
    subtract(full, cut, &mut parts);
    painted(parts)
}

fn painted(parts: Vec<Rect>) -> Option<ClipPaths> {
    let mut path = PathBuilder::new();
    for r in parts {
        path.push_rect(r);
    }
    Some(vec![(path.finish()?, usvg::FillRule::NonZero)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacement_window_tracks_the_path_beyond_its_original_viewport() {
        use resvg::tiny_skia::{FillRule, Mask, Transform};
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1" overflow="visible"><path d="M0 10H85" stroke="black" stroke-width="2"/></svg>"#;
        let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).unwrap();
        let hole = egui::Rect::from_min_max(egui::pos2(14., 7.), egui::pos2(44., 13.));
        let paths = window(&tree, hole).unwrap();
        let mut mask = Mask::new(90, 20).unwrap();
        mask.fill_path(&paths[0].0, FillRule::Winding, false, Transform::identity());
        for x in 1..85 {
            assert_eq!(mask.data()[10 * 90 + x] > 0, !(14..44).contains(&x));
        }
    }

    #[test]
    fn overlapping_holes_do_not_punch_the_wire_back_in() {
        let a = Rect::from_xywh(0., 0., 10., 8.).unwrap();
        let mut parts = vec![];
        subtract(a, Rect::from_xywh(-2., 2., 6., 3.).unwrap(), &mut parts);
        let mut next = vec![];
        for part in parts {
            subtract(part, Rect::from_xywh(2., 3., 4., 4.).unwrap(), &mut next);
        }
        assert_eq!(
            next.iter().map(|r| r.width() * r.height()).sum::<f32>(),
            80. - 12. - 16. + 4.
        );
    }

    #[test]
    fn keep_unrepresentable_masks_on_the_canonical_raster_path() {
        for (color, opacity, expected) in [
            ("black", 1., true),
            ("gray", 1., false),
            ("black", 0.5, false),
        ] {
            let svg = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="90" height="50"><mask id="cuts" maskUnits="userSpaceOnUse" x="0" y="0" width="90" height="50"><rect width="90" height="50" fill="white"/><rect x="10" y="5" width="40" height="12" fill="{color}" fill-opacity="{opacity}"/></mask><path mask="url(#cuts)" d="M0 10H85" stroke="black"/></svg>"##
            );
            let tree = usvg::Tree::from_str(&svg, &usvg::Options::default()).unwrap();
            let mask = &tree.masks()[0];
            assert_eq!(compile(mask).is_some(), expected, "{mask:?}");
        }
    }
}
