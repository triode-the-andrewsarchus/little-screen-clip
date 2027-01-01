//! Both LightBurn encodings can share vertex and primitive lists independently.
use super::{Node, child, num};
use std::collections::HashMap;
use tiny_skia::{Path, PathBuilder, Point};

struct Vertex {
    point: Point,
    out: Point,
    incoming: Point,
}

struct Segment {
    curve: bool,
    from: usize,
    to: usize,
}

enum Links {
    Lines { closed: bool },
    Segments(Vec<Segment>),
}

#[derive(Default)]
pub(super) struct Library {
    vertices: HashMap<u32, Vec<Vertex>>,
    links: HashMap<u32, Links>,
    commands: usize,
}

impl Library {
    pub(super) fn path(&mut self, node: Node<'_, '_>) -> Option<Path> {
        let mut vertices = None;
        if let Some(text) = child(node, "VertList") {
            vertices = Some(collect(
                text.trim().strip_prefix('V')?.split('V').map(vertex),
            )?);
        } else if node.children().any(|c| c.has_tag_name("V")) {
            vertices = Some(collect(
                node.children()
                    .filter(|c| c.has_tag_name("V"))
                    .map(legacy_vertex),
            )?);
        }
        let mut links = None;
        if let Some(text) = child(node, "PrimList") {
            links = Some(parse_links(text.trim())?);
        } else if node.children().any(|c| c.has_tag_name("P")) {
            links = Some(Links::Segments(collect(
                node.children()
                    .filter(|c| c.has_tag_name("P"))
                    .map(legacy_link),
            )?));
        }
        let pts = resolve(&mut self.vertices, node.attribute("VertID"), &mut vertices)?;
        let links = resolve(&mut self.links, node.attribute("PrimID"), &mut links)?;
        self.commands += match links {
            Links::Lines { .. } => pts.len(),
            Links::Segments(parts) => parts.len(),
        };
        if self.commands > 600_000 {
            return None;
        }
        build(pts, links)
    }
}

fn resolve<'a, T>(
    map: &'a mut HashMap<u32, T>,
    id: Option<&str>,
    local: &'a mut Option<T>,
) -> Option<&'a T> {
    let Some(id) = id.and_then(|v| v.parse().ok()) else {
        return local.as_ref();
    };
    if let Some(data) = local.take() {
        map.insert(id, data);
    }
    map.get(&id)
}

fn collect<T>(items: impl Iterator<Item = Option<T>>) -> Option<Vec<T>> {
    let parts = items.take(300_001).collect::<Option<Vec<_>>>()?;
    (parts.len() <= 300_000).then_some(parts)
}

fn legacy_vertex(v: Node<'_, '_>) -> Option<Vertex> {
    let point = Point::from_xy(num(v, "vx")?, num(v, "vy")?);
    let handle = |x, y| Point::from_xy(num(v, x).unwrap_or(point.x), num(v, y).unwrap_or(point.y));
    Some(Vertex {
        point,
        out: handle("c0x", "c0y"),
        incoming: handle("c1x", "c1y"),
    })
}

fn legacy_link(v: Node<'_, '_>) -> Option<Segment> {
    let curve = match v.attribute("T")? {
        "B" => true,
        "L" => false,
        _ => return None,
    };
    Some(Segment {
        curve,
        from: v.attribute("p0")?.parse().ok()?,
        to: v.attribute("p1")?.parse().ok()?,
    })
}

fn vertex(text: &str) -> Option<Vertex> {
    let mut tokens = text.split('c');
    let mut coords = tokens.next()?.split_whitespace();
    let x = coords.next()?.parse().ok()?;
    let y = coords.next()?.trim_end_matches('S').parse().ok()?;
    let point = Point::from_xy(x, y);
    let mut handles = [point; 2];
    let mut markers = [false; 2];
    let mut has_y = [false; 2];
    for token in tokens {
        let token = token.trim().trim_end_matches('S');
        if matches!(token, "0x1" | "1x1") {
            markers[usize::from(token.starts_with('1'))] = true;
        }
        let value = token.get(2..)?.parse().ok()?;
        match token.get(..2)? {
            "0x" => handles[0].x = value,
            "1x" => handles[1].x = value,
            "0y" => {
                handles[0].y = value;
                has_y[0] = true
            }
            "1y" => {
                handles[1].y = value;
                has_y[1] = true
            }
            _ => return None,
        }
    }
    for i in 0..2 {
        if markers[i] && !has_y[i] {
            handles[i] = point;
        }
    }
    Some(Vertex {
        point,
        out: handles[0],
        incoming: handles[1],
    })
}

fn parse_links(text: &str) -> Option<Links> {
    if matches!(text, "LineClosed" | "LineOpen") {
        return Some(Links::Lines {
            closed: text == "LineClosed",
        });
    }
    let mut segments = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        if segments.len() >= 300_000 {
            return None;
        }
        let (kind, tail) = rest.split_at_checked(1)?;
        let curve = match kind {
            "L" => false,
            "B" => true,
            _ => return None,
        };
        let (indices, next) = tail.split_at(tail.find(['L', 'B']).unwrap_or(tail.len()));
        let (a, b) = indices.trim().split_once(char::is_whitespace)?;
        segments.push(Segment {
            curve,
            from: a.parse().ok()?,
            to: b.trim().parse().ok()?,
        });
        rest = next;
    }
    Some(Links::Segments(segments))
}

fn build(pts: &[Vertex], links: &Links) -> Option<Path> {
    let mut path = PathBuilder::new();
    match links {
        Links::Lines { closed } => {
            let (first, rest) = pts.split_first()?;
            path.move_to(first.point.x, first.point.y);
            for p in rest {
                path.line_to(p.point.x, p.point.y);
            }
            if *closed {
                path.close()
            }
        }
        Links::Segments(parts) => {
            let mut last = None;
            for seg in parts {
                let a = pts.get(seg.from)?;
                let b = pts.get(seg.to)?;
                if last != Some(seg.from) {
                    path.move_to(a.point.x, a.point.y);
                }
                if seg.curve {
                    path.cubic_to(
                        a.out.x,
                        a.out.y,
                        b.incoming.x,
                        b.incoming.y,
                        b.point.x,
                        b.point.y,
                    );
                } else {
                    path.line_to(b.point.x, b.point.y);
                }
                last = Some(seg.to);
            }
        }
    }
    path.finish()
}
