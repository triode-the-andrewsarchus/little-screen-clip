//! Bends are edited in world units. BPMN stores absolute waypoints, draw.io
//! omits attached endpoints, and UMLet uses offsets from a relation rectangle.
use super::*;
mod reroute;
use clip_diagrams::diagram::drawio_source::Terminal;

struct Waypoint {
    xy: Coords,
    span: Span,
    plain: bool,
}

enum Route {
    Explicit {
        points: Vec<Waypoint>,
        tag: String,
    },
    Draw {
        bends: Vec<Waypoint>,
        parent: Option<usize>,
        origin: Vec2,
        target: Container,
        array: bool,
        router: CellStyle,
    },
    Uml {
        geometry: Geometry,
        content: Span,
        trailing: bool,
        scale: f32,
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
    bindings: Option<[Span; 2]>,
}

fn endpoint(shapes: &[Shape], id: &str) -> Option<usize> {
    shapes.iter().position(|v| v.id == id)
}

/// Missing bindings are legal only with an authored free point. Never map
/// an unknown cell ID to the nearest visible shape.
fn mx_terminal(
    shapes: &[Shape],
    cell: Node,
    geometry: Node,
    origin: Vec2,
    attr: &str,
) -> Option<(Option<usize>, Pos2)> {
    if let Some(id) = cell.attribute(attr) {
        let index = endpoint(shapes, id)?;
        return Some((Some(index), shapes[index].rect().center()));
    }
    let name = if attr == "source" {
        "sourcePoint"
    } else {
        "targetPoint"
    };
    let free = geometry
        .children()
        .find(|point| point.has_tag_name("mxPoint") && point.attribute("as") == Some(name))?;
    Some((None, (mx::xy(free)? + origin).to_pos2()))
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
            plain: !n.has_children()
                && n.attributes()
                    .all(|v| matches!(v.name(), "x" | "y" | "type")),
        });
    }
    Some((points, locations))
}

/// Read UXF offsets in pairs. Bound the output as we decode so malformed
/// paths cannot allocate a float for every separator in the document.
fn uml_points(raw: &str, origin: Pos2, scale: f32) -> Option<Vec<Pos2>> {
    let mut values = raw.trim_end_matches(';').split(';');
    let offset = |v: &str| v.trim().parse::<f32>().ok().filter(|n| n.abs() <= 100_000.);
    let mut path = Vec::new();
    while let Some(x) = values.next() {
        if path.len() == 256 {
            return None;
        }
        path.push(origin + vec2(offset(x)?, offset(values.next()?)?) * scale);
    }
    (path.len() >= 2).then_some(path)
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
            bindings: Some([attr(rec, "sourceRef")?, attr(rec, "targetRef")?]),
            style: Some(Paint::bpmn(s, n).source),
            dashed: !rec.has_tag_name("sequenceFlow"),
            tips: [Tip::Line, Tip::Arrow],
            route: Route::Explicit {
                points,
                tag: format!("{prefix}waypoint"),
            },
        })
    }

    pub fn mx(s: &str, cell: mx::Cell, shapes: &[Shape], parent: Option<usize>) -> Option<Self> {
        let n = cell.node;
        let origin = parent.map_or(Vec2::ZERO, |i| shapes[i].rect().min.to_vec2());
        let geometry = child(n, "mxGeometry")?;
        let (from, first) = mx_terminal(shapes, n, geometry, origin, "source")?;
        let (to, last) = mx_terminal(shapes, n, geometry, origin, "target")?;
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
        for pt in &mut base {
            *pt += origin;
        }
        base.insert(0, first);
        base.push(last);
        let style = Text::attribute(s, n, "style");
        let prop = |key| style::mx(&style.value, key);
        let router = CellStyle::parse(&style.value);
        let start = prop("startArrow")
            .map(|v| tip(Some(v)))
            .unwrap_or(Tip::Line);
        let tips = [start, tip(prop("endArrow"))];
        let dashed = prop("dashed") == Some("1");
        Some(Self {
            id: cell.id.into(),
            from,
            to,
            base,
            caption: cell.caption(s),
            label_box: None,
            source: cell.owner.range(),
            remove: vec![cell.owner.range()],
            style: Some(Style::Mx(style)),
            bindings: attr(n, "source")
                .zip(attr(n, "target"))
                .map(|(a, b)| [a, b]),
            tips,
            dashed,
            route: Route::Draw {
                bends,
                parent,
                origin,
                target,
                array: array.is_some(),
                router,
            },
        })
    }

    pub fn umlet(s: &str, n: Node, shapes: &[Shape], scale: f32) -> Option<Self> {
        let geometry = Geometry::read(s, child(n, "coordinates")?, true)?;
        let content = inner(s, child(n, "additional_attributes")?)?;
        let raw = s[content.clone()].trim();
        let base = uml_points(raw, geometry.rect.min, scale)?;
        let attach = |pt: Pos2| {
            shapes.iter().rposition(|shape| {
                let rect = shape.rect();
                let e = (scale * 0.5).max(1.);
                rect.expand(e).contains(pt)
                    && (!rect.shrink(e).contains(pt)
                        || border(rect, pt, shape.kind).distance(pt) <= e)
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
            bindings: None,
            tips: uml_tips(&line),
            dashed: line.contains('.'),
            route: Route::Uml {
                geometry,
                content,
                trailing: raw.ends_with(';'),
                scale,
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
        if let Route::Draw {
            router,
            parent,
            origin,
            ..
        } = &self.route
        {
            let rect = |i: usize| shapes[i].live(shapes, i, moving);
            let shift = parent.map_or(Vec2::ZERO, |i| rect(i).min.to_vec2() - *origin);
            let point = |p: Pos2| (f64::from(p.x + shift.x), f64::from(p.y + shift.y));
            let terminal = |index: Option<usize>, fallback| {
                if let Some(i) = index
                    && let Some(place) = &shapes[i].placement
                {
                    let r = rect(i);
                    return place
                        .style
                        .terminal([r.left(), r.top(), r.width(), r.height()].map(f64::from));
                }
                let (x, y) = point(fallback);
                Terminal::free(x, y)
            };
            let via: Vec<_> = path[1..last].iter().copied().map(point).collect();
            let route = router.route(
                terminal(self.from, path[0]),
                terminal(self.to, path[last]),
                &via,
            );
            if route.len() >= 2 {
                return route
                    .into_iter()
                    .map(|(x, y)| pos2(x as f32, y as f32))
                    .collect();
            }
        } else if let Some((index, next)) = moving {
            let parent = &shapes[index];
            let shift = next.min - parent.rect().min;
            if self.from.is_some_and(|i| shapes[i].nested_in(parent))
                && self.to.is_some_and(|i| shapes[i].nested_in(parent))
            {
                for pt in &mut path[1..last] {
                    *pt += shift;
                }
            }
            for (end, node) in [(0, self.from), (last, self.to)] {
                let Some(i) = node else {
                    continue;
                };
                let old = shapes[i].rect();
                let current = shapes[i].live(shapes, i, moving);
                if current != old {
                    let ratio = (path[end] - old.min) / old.size();
                    path[end] = current.min + ratio * current.size();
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
            Route::Draw { bends, origin, .. } => {
                for ((pt, &a), &b) in bends.iter().zip(&self.base[1..]).zip(&next[1..]) {
                    put_pair(edits, &pt.xy, a - *origin, b - *origin);
                }
            }
            Route::Uml {
                geometry,
                content,
                trailing,
                scale,
            } => {
                let mut bounds = geometry.rect;
                if next.iter().any(|p| !bounds.contains(*p)) {
                    bounds = path_bounds(next);
                    geometry.change(edits, bounds);
                }
                let mut value = relative(next, bounds, *scale);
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
                if let Some(patch) = self.add(index, &[at]) {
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
                    edits.push(node.delete()?)
                }
            }
            _ => return None,
        }
        if edits.is_empty() {
            self.changed_points(&mut edits, &path)
        }
        Some(patches(s, edits))
    }

    fn add(&self, i: usize, path: &[Pos2]) -> Option<Patch> {
        let xml = |tag: &str, origin: Vec2| {
            path.iter()
                .map(|pt| {
                    let at = *pt - origin;
                    format!(r#"<{tag} x="{}" y="{}"/>"#, at.x, at.y)
                })
                .collect::<String>()
        };
        match &self.route {
            Route::Explicit { points, tag } => {
                let start = points[i].span.start;
                Some((start..start, xml(tag, Vec2::ZERO)))
            }
            Route::Draw {
                bends,
                target,
                array,
                origin,
                ..
            } => {
                let xml = xml("mxPoint", *origin);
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

pub(super) fn relative(path: &[Pos2], bounds: Rect, scale: f32) -> String {
    path.iter()
        .map(|pt| {
            let v = ((*pt - bounds.min) / scale).round();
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

pub(super) fn uml_tips(line: &str) -> [Tip; 2] {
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
