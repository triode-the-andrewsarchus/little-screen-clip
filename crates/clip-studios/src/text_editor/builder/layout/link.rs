//! Bends are edited in world units. BPMN stores absolute waypoints, draw.io
//! omits attached endpoints, and UMLet uses offsets from a relation rectangle.
use super::*;
use clip_diagrams::diagram::drawio_source::Orthogonal;

struct Waypoint {
    xy: Coords,
    span: Span,
}

enum Route {
    Explicit {
        points: Vec<Waypoint>,
        tag: String,
    },
    Draw {
        bends: Vec<Waypoint>,
        target: Container,
        array: bool,
        elbow: Option<Orthogonal>,
    },
    Uml {
        geometry: Geometry,
        content: Span,
        trailing: bool,
    },
}

pub(super) struct Link {
    pub id: String,
    pub from: Option<usize>,
    pub to: Option<usize>,
    pub base: Vec<Pos2>,
    pub caption: Text,
    pub label_box: Option<Geometry>,
    pub source: Span,
    pub remove: Vec<Span>,
    pub style: Option<Style>,
    pub tips: [Tip; 2],
    pub dashed: bool,
    route: Route,
}

fn endpoint(shapes: &[Shape], id: &str) -> Option<usize> {
    shapes.iter().position(|v| v.id == id)
}
fn collect<'a, 'i: 'a>(
    s: &str,
    nodes: impl Iterator<Item = Node<'a, 'i>>,
) -> Option<(Vec<Waypoint>, Vec<Pos2>)> {
    let mut points = vec![];
    let mut locations = vec![];
    for n in nodes {
        if points.len() >= 256 {
            return None;
        }
        let xy = coords(n)?;
        locations.push(point(s, &xy)?);
        points.push(Waypoint {
            xy,
            span: n.range(),
        });
    }
    Some((points, locations))
}

fn tip(value: Option<&str>) -> Tip {
    match value {
        Some("none") => Tip::Line,
        Some("diamond") => Tip::Diamond(true),
        Some("open" | "openThin") => Tip::Inheritance,
        _ => Tip::Arrow,
    }
}

impl Link {
    pub fn bpmn(s: &str, n: Node, records: &HashMap<&str, Node>, shapes: &[Shape]) -> Option<Self> {
        let id = n.attribute("bpmnElement")?;
        let rec = *records.get(id)?;
        let (points, base) = collect(
            s,
            n.children()
                .filter(|p| p.has_tag_name((process::DI, "waypoint"))),
        )?;
        if points.len() < 2 {
            return None;
        }
        let from = endpoint(shapes, rec.attribute("sourceRef")?);
        let to = endpoint(shapes, rec.attribute("targetRef")?);
        let remove = process::flow_spans(id, n, rec, records);
        let prefix = process::prefix(n, process::DI)?;
        Some(Self {
            id: id.into(),
            from,
            to,
            base,
            caption: Text::attribute(s, rec, "name"),
            label_box: child(n, "BPMNLabel")
                .and_then(|l| child(l, "Bounds"))
                .and_then(|b| Geometry::read(s, b, false)),
            source: rec.range(),
            remove,
            style: None,
            dashed: !rec.has_tag_name("sequenceFlow"),
            tips: [Tip::Line, Tip::Arrow],
            route: Route::Explicit {
                points,
                tag: format!("{prefix}waypoint"),
            },
        })
    }

    pub fn mx(s: &str, n: Node, shapes: &[Shape]) -> Option<Self> {
        let from = endpoint(shapes, n.attribute("source")?)?;
        let to = endpoint(shapes, n.attribute("target")?)?;
        let geometry = child(n, "mxGeometry")?;
        let array = geometry
            .children()
            .find(|v| v.has_tag_name("Array") && v.attribute("as") == Some("points"));
        let target = Container::read(s, array.unwrap_or(geometry));
        let (bends, mut base) = collect(
            s,
            array
                .into_iter()
                .flat_map(|arr| arr.children())
                .filter(|n| n.has_tag_name("mxPoint")),
        )?;
        base.insert(0, shapes[from].rect().center());
        base.push(shapes[to].rect().center());
        let style = Text::attribute(s, n, "style");
        let prop = |key| style::mx(&style.value, key);
        let elbow = Orthogonal::from_style(&style.value);
        let start = prop("startArrow")
            .map(|v| tip(Some(v)))
            .unwrap_or(Tip::Line);
        let tips = [start, tip(prop("endArrow"))];
        let dashed = prop("dashed") == Some("1");
        Some(Self {
            id: n.attribute("id")?.into(),
            from: Some(from),
            to: Some(to),
            base,
            caption: Text::attribute(s, n, "value"),
            label_box: None,
            source: n.range(),
            remove: vec![n.range()],
            style: Some(Style::Mx(style)),
            tips,
            dashed,
            route: Route::Draw {
                bends,
                target,
                array: array.is_some(),
                elbow,
            },
        })
    }

    pub fn umlet(s: &str, n: Node, shapes: &[Shape]) -> Option<Self> {
        let geometry = Geometry::read(s, child(n, "coordinates")?, true)?;
        let content = inner(s, child(n, "additional_attributes")?)?;
        let raw = s[content.clone()].trim();
        let vals: Vec<f32> = raw
            .trim_end_matches(';')
            .split(';')
            .map(|v| v.trim().parse().ok())
            .collect::<Option<_>>()?;
        if !(4..=512).contains(&vals.len())
            || !vals.len().is_multiple_of(2)
            || vals.iter().any(|v| !v.is_finite() || v.abs() > 100_000.)
        {
            return None;
        }
        let base: Vec<_> = vals
            .as_chunks::<2>()
            .0
            .iter()
            .map(|v| geometry.rect.min + vec2(v[0], v[1]))
            .collect();
        let attach = |pt: Pos2| {
            shapes.iter().rposition(|shape| {
                let rect = shape.rect();
                rect.expand(1.).contains(pt) && !rect.shrink(1.).contains(pt)
            })
        };
        let panel = Panel::read(s, n);
        let line = panel.value("lt").unwrap_or_default();
        Some(Self {
            id: String::new(),
            from: attach(base[0]),
            to: attach(*base.last()?),
            base,
            caption: panel.label(s, true),
            label_box: None,
            source: n.range(),
            remove: vec![n.range()],
            style: Some(Style::Ux(panel)),
            tips: uml_tips(&line),
            dashed: line.contains('.'),
            route: Route::Uml {
                geometry,
                content,
                trailing: raw.ends_with(';'),
            },
        })
    }

    pub fn project(
        &self,
        shapes: &[Shape],
        moving: Option<(usize, Rect)>,
        mut path: Vec<Pos2>,
    ) -> Vec<Pos2> {
        let last = path.len() - 1;
        if let Route::Draw { elbow, .. } = &self.route
            && let (Some(a), Some(b)) = (self.from, self.to)
        {
            let rect = |i: usize| {
                moving
                    .filter(|(j, _)| *j == i)
                    .map_or(shapes[i].rect(), |(_, r)| r)
            };
            let (left, right) = (rect(a), rect(b));
            path[0] = left.center();
            path[last] = right.center();
            if let Some(router) = elbow {
                let rect = |r: Rect| [r.left(), r.top(), r.width(), r.height()].map(f64::from);
                let via: Vec<_> = path[1..last]
                    .iter()
                    .map(|pt| (f64::from(pt.x), f64::from(pt.y)))
                    .collect();
                return router
                    .route(rect(left), rect(right), &via)
                    .into_iter()
                    .map(|(x, y)| pos2(x as f32, y as f32))
                    .collect();
            }
            path[0] = border(left, path[1], shapes[a].kind);
            path[last] = border(right, path[last - 1], shapes[b].kind);
        } else if let Some((index, next)) = moving {
            let old = shapes[index].rect();
            for (end, node) in [(0, self.from), (last, self.to)] {
                if node == Some(index) {
                    let ratio = (path[end] - old.min) / old.size();
                    path[end] = next.min + ratio * next.size();
                }
            }
        }
        path
    }

    pub fn bend_count(&self) -> usize {
        self.base.len() - 2
    }

    pub fn changed_points(&self, edits: &mut Vec<Patch>, next: &[Pos2]) {
        match &self.route {
            Route::Explicit { points, .. } => update_points(edits, points, &self.base, next),
            Route::Draw { bends, .. } => update_points(edits, bends, &self.base[1..], &next[1..]),
            Route::Uml {
                geometry,
                content,
                trailing,
            } => {
                let mut bounds = geometry.rect;
                if next.iter().any(|p| !bounds.contains(*p)) {
                    bounds = path_bounds(next);
                    geometry.change(edits, bounds);
                }
                let mut value = relative(next, bounds);
                if *trailing {
                    value.push(';')
                }
                edits.push((content.clone(), value));
            }
        }
    }

    pub fn bend(&self, s: &str, i: usize, command: Bend) -> Option<String> {
        let mut edits = vec![];
        let mut path = self.base.clone();
        let index = i.clamp(1, path.len() - 1);
        match command {
            Bend::Add(at) => {
                if path.len() >= 256 {
                    return None;
                }
                path.insert(index, at);
                if let Some(patch) = self.add(index, at) {
                    edits.push(patch)
                }
            }
            Bend::Move(at) if index < path.len() - 1 => path[index] = at,
            Bend::Remove if index < path.len() - 1 => {
                path.remove(index);
                let point = match &self.route {
                    Route::Draw { bends, .. } => bends.get(index - 1),
                    Route::Explicit { points, .. } => points.get(index),
                    _ => None,
                };
                if let Some(node) = point {
                    edits.push((node.span.clone(), String::new()))
                }
            }
            _ => return None,
        }
        if edits.is_empty() {
            self.changed_points(&mut edits, &path)
        }
        Some(patches(s, edits))
    }

    fn add(&self, i: usize, at: Pos2) -> Option<Patch> {
        let loc = format!(r#"x="{}" y="{}""#, at.x, at.y);
        match &self.route {
            Route::Explicit { points, tag } => {
                let start = points[i].span.start;
                Some((start..start, format!("<{tag} {loc}/>")))
            }
            Route::Draw {
                bends,
                target,
                array,
                ..
            } => {
                let xml = format!("<mxPoint {loc}/>");
                if let Some(p) = bends.get(i - 1) {
                    let at = p.span.start;
                    return Some((at..at, xml));
                }
                let child = if *array {
                    xml
                } else {
                    format!(r#"<Array as="points">{xml}</Array>"#)
                };
                Some(target.append(&child))
            }
            Route::Uml { .. } => None,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Bend {
    Add(Pos2),
    Move(Pos2),
    Remove,
}

fn update_points(edits: &mut Vec<Patch>, points: &[Waypoint], old: &[Pos2], new: &[Pos2]) {
    for ((pt, &a), &b) in points.iter().zip(old).zip(new) {
        put_pair(edits, &pt.xy, a, b);
    }
}

pub(super) fn path_bounds(path: &[Pos2]) -> Rect {
    let rect = Rect::from_points(path).expand(10.);
    Rect::from_min_max(rect.min.floor(), rect.max.ceil())
}

pub(super) fn relative(path: &[Pos2], bounds: Rect) -> String {
    path.iter()
        .map(|pt| {
            let v = (*pt - bounds.min).round();
            format!("{};{}", v.x, v.y)
        })
        .collect::<Vec<_>>()
        .join(";")
}

pub(super) fn border(rect: Rect, toward: Pos2, kind: Kind) -> Pos2 {
    let d = toward - rect.center();
    if d.length_sq() < 0.001 {
        return rect.right_center();
    }
    let scaled = (d * 2.) / rect.size();
    let t = match kind.symbol() {
        canvas::Shape::Ellipse => scaled.length(),
        canvas::Shape::Diamond => scaled.x.abs() + scaled.y.abs(),
        _ => scaled.x.abs().max(scaled.y.abs()),
    };
    rect.center() + d / t
}

pub(super) fn orthogonal(a: Rect, b: Rect) -> Vec<Pos2> {
    let delta = b.center() - a.center();
    let v = if delta.x.abs() >= delta.y.abs() {
        let (from, to) = if delta.x >= 0. {
            (a.right_center(), b.left_center())
        } else {
            (a.left_center(), b.right_center())
        };
        let mid = (from.x + to.x) * 0.5;
        [from, pos2(mid, from.y), pos2(mid, to.y), to]
    } else {
        let (from, to) = if delta.y >= 0. {
            (a.center_bottom(), b.center_top())
        } else {
            (a.center_top(), b.center_bottom())
        };
        let mid = (from.y + to.y) * 0.5;
        [from, pos2(from.x, mid), pos2(to.x, mid), to]
    };
    if delta.x.abs() < 0.1 || delta.y.abs() < 0.1 {
        vec![v[0], v[3]]
    } else {
        v.into()
    }
}

fn uml_tips(line: &str) -> [Tip; 2] {
    let start = if line.starts_with("<<<<") {
        Tip::Diamond(line.starts_with("<<<<<"))
    } else if line.starts_with("<<") {
        Tip::Inheritance
    } else if line.starts_with('<') {
        Tip::Arrow
    } else {
        Tip::Line
    };
    let end = if line.ends_with(">>>>") {
        Tip::Diamond(line.ends_with(">>>>>"))
    } else if line.ends_with(">>") {
        Tip::Inheritance
    } else if line.ends_with('>') {
        Tip::Arrow
    } else {
        Tip::Line
    };
    [start, end]
}
