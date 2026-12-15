//! Derived geometry is clipped to the sketch, never the current viewport.
//! Export and preview share the exact same segment list.
use super::{
    Point,
    construction::{Item, Shape},
};
use spade::{DelaunayTriangulation, Point2, Triangulation};
use std::fmt::Write;

pub(super) type Segment = [Point; 2];
pub(super) fn point_bounds(mut points: impl Iterator<Item = Point>) -> Segment {
    let Some(p) = points.next() else {
        return [Point::new(-5., -4.), Point::new(5., 4.)];
    };
    points.fold([p, p], |[min, max], p| {
        [
            Point::new(min.re.min(p.re), min.im.min(p.im)),
            Point::new(max.re.max(p.re), max.im.max(p.im)),
        ]
    })
}
pub(super) fn bounds(items: &[Item]) -> Segment {
    let [min, max] = point_bounds(items.iter().flat_map(|item| {
        let [a, b] = item.coords();
        match item.kind {
            Shape::Point => [a, a],
            Shape::Line => [a, b],
            Shape::Circle => {
                let d = Point::new(1., 1.) * item.length();
                [a - d, a + d]
            }
        }
    }));
    if items.is_empty() {
        return [min, max];
    }
    let pad = if min == max {
        1.
    } else {
        (max - min).norm() * 0.14
    };
    let margin = Point::new(pad, pad);
    [min - margin, max + margin]
}

// Clip the perpendicular bisector of a pair of Delaunay neighbors to
// the bounds and the half-planes closer to a than to every other site.
// Handles two-site and collinear diagrams without special cases for rays.
fn bisector([a, b]: Segment, [min, max]: Segment, sites: &[Point]) -> Option<Segment> {
    let d = b - a;
    let origin = a + d * 0.5;
    let unit = Point::I * d / d.norm();
    let mut lo = f64::NEG_INFINITY;
    let mut hi = f64::INFINITY;
    let mut clip = |slope: f64, offset: f64| {
        if slope > 0. {
            hi = hi.min(offset / slope);
        } else if slope < 0. {
            lo = lo.max(offset / slope);
        } else if offset < 0. {
            return false;
        }
        lo < hi
    };
    if !clip(unit.re, max.re - origin.re)
        || !clip(-unit.re, origin.re - min.re)
        || !clip(unit.im, max.im - origin.im)
        || !clip(-unit.im, origin.im - min.im)
    {
        return None;
    }
    for &q in sites {
        if q == a || q == b {
            continue;
        }
        let n = (q - a).conj();
        if !clip((unit * n).re, ((q - b) * n).re * 0.5) {
            return None;
        }
    }
    (hi - lo > (max - min).norm() * 1e-12).then_some([origin + unit * lo, origin + unit * hi])
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Mesh {
    #[default]
    None,
    Hull,
    Triangles,
    Voronoi,
}
pub(super) fn edges(items: &[Item], mesh: Mesh) -> Vec<Segment> {
    if mesh == Mesh::None {
        return vec![];
    }
    let sites: Vec<_> = items
        .iter()
        .flat_map(|item| {
            let count = if item.kind == Shape::Line { 2 } else { 1 };
            item.coords().into_iter().take(count)
        })
        .collect();
    let Ok(tri) = DelaunayTriangulation::<Point2<f64>>::bulk_load(
        sites.iter().map(|p| Point2::new(p.re, p.im)).collect(),
    ) else {
        return vec![];
    };
    let to_point = |p: Point2<f64>| Point::new(p.x, p.y);
    if mesh == Mesh::Hull && tri.num_inner_faces() > 0 {
        return tri
            .convex_hull()
            .map(|e| e.positions().map(to_point))
            .collect();
    }
    let bounds = bounds(items);
    tri.undirected_edges()
        .filter_map(|e| {
            let points = e.positions().map(to_point);
            if mesh == Mesh::Voronoi {
                bisector(points, bounds, &sites)
            } else {
                Some(points)
            }
        })
        .collect()
}
pub(super) fn svg(items: &[Item], extra: &[Segment]) -> String {
    let [min, max] = bounds(items);
    let span = max - min;
    let pen = span.norm() / 550.;
    let mut s = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{}mm" height="{}mm" viewBox="{} {} {} {}">
<g transform="scale(1 -1)" fill="none" stroke="black" stroke-width="{pen}">"#,
        span.re, span.im, min.re, -max.im, span.re, span.im
    );
    for item in items {
        let [a, b] = item.coords();
        match item.kind {
            Shape::Line => svg_line(&mut s, [a, b]),
            Shape::Circle | Shape::Point => {
                let r = if item.kind == Shape::Point {
                    pen * 2.
                } else {
                    item.length()
                };
                let _ = writeln!(s, r#"<circle cx="{}" cy="{}" r="{r}"/>"#, a.re, a.im);
            }
        }
    }
    s.push_str(r##"<g stroke="#167c88">"##);
    for &e in extra {
        svg_line(&mut s, e);
    }
    s.push_str("</g></g></svg>");
    s
}
fn svg_line(s: &mut String, [a, b]: Segment) {
    let _ = writeln!(
        s,
        r#"<line x1="{}" y1="{}" x2="{}" y2="{}"/>"#,
        a.re, a.im, b.re, b.im
    );
}
pub(super) fn dxf(items: &[Item], extra: &[Segment]) -> String {
    let mut s = String::from(
        "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n",
    );
    for item in items {
        let [a, b] = item.coords();
        match item.kind {
            Shape::Line => dxf_line(&mut s, [a, b], "SKETCH"),
            Shape::Point => {
                let _ = writeln!(s, "0\nPOINT\n8\nSKETCH\n10\n{}\n20\n{}", a.re, a.im);
            }
            Shape::Circle => {
                let _ = writeln!(
                    s,
                    "0\nCIRCLE\n8\nSKETCH\n10\n{}\n20\n{}\n40\n{}",
                    a.re,
                    a.im,
                    item.length()
                );
            }
        }
    }
    for &e in extra {
        dxf_line(&mut s, e, "MESH");
    }
    s.push_str("0\nENDSEC\n0\nEOF\n");
    s
}
fn dxf_line(s: &mut String, [a, b]: Segment, layer: &str) {
    let _ = writeln!(
        s,
        "0\nLINE\n8\n{layer}\n10\n{}\n20\n{}\n11\n{}\n21\n{}",
        a.re, a.im, b.re, b.im
    );
}

#[cfg(test)]
mod tests {
    use super::{super::construction::Node, *};
    fn point(x: f64, y: f64) -> Item {
        let n = Node::free(Point::new(x, y));
        Item::new(Shape::Point, n, n)
    }
    #[test]
    fn cocircular_neighbors_drop_the_zero_length_dual() {
        let items = [
            point(0., 0.),
            point(1., 0.),
            point(1., 1.),
            point(0., 1.),
            point(1., 1.),
        ];
        assert_eq!(edges(&items, Mesh::Hull).len(), 4);
        assert_eq!(edges(&items, Mesh::Triangles).len(), 5);
        let dual = edges(&items, Mesh::Voronoi);
        assert_eq!(dual.len(), 4);
        assert!(dual.iter().all(|e| e.contains(&Point::new(0.5, 0.5))));
    }
    #[test]
    fn collinear_sites_have_parallel_bisectors() {
        let e = edges(
            &[point(0., 0.), point(2., 0.), point(4., 0.)],
            Mesh::Voronoi,
        );
        assert_eq!(e.len(), 2);
        for [a, b] in e {
            assert_eq!(a.re, b.re);
            assert!(a.im * b.im < 0.);
        }
    }
    #[test]
    fn exports_preserve_world_units_and_true_circles() {
        let items = [Item::new(
            Shape::Circle,
            Node::free(Point::ZERO),
            Node::free(Point::new(3., 4.)),
        )];
        assert!(dxf(&items, &[]).contains("CIRCLE\n8\nSKETCH\n10\n0\n20\n0\n40\n5\n"));
        assert!(svg(&items, &[]).contains("r=\"5\""));
        assert!(svg(&items, &[]).contains("scale(1 -1)"));
    }
}
