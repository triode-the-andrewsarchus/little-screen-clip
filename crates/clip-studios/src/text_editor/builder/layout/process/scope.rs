//! A plane may show one process or a collaboration. Sequence flows stay in
//! one process. Message flows belong to the collaboration. Never infer that
//! crossing a pool boundary moves an activity into a different process.
use super::*;
use std::collections::HashSet;

pub(super) struct Scope {
    pub id: String,
    pub name: String,
    pub lane_prefix: String,
    pub pool: Option<String>,
    pub bounds: Span,
    pub content: Container,
    pub prefix: String,
    pub explicit: bool,
    pub lanes: Vec<Lane>,
    pub lane_slot: Container,
    pub has_set: bool,
    pub members: Vec<String>,
}

pub(super) struct Lane {
    pub id: String,
    members: HashMap<String, Span>,
    prefix: String,
    content: Container,
}

impl Lane {
    fn read(s: &str, node: Node, seen: &mut HashSet<String>) -> Option<Self> {
        if child(node, "childLaneSet").is_some() {
            return None;
        }
        let mut members = HashMap::new();
        for n in node
            .children()
            .filter(|n| n.has_tag_name((MODEL, "flowNodeRef")))
        {
            let id = n.text()?.trim().to_owned();
            if !seen.insert(id.clone()) || n.children().count() != 1 {
                return None;
            }
            members.insert(id, n.range());
        }
        Some(Self {
            id: node.attribute("id")?.into(),
            members,
            prefix: prefix(node, MODEL)?,
            content: Container::read(s, node),
        })
    }
    pub fn attach(&self, s: &str, id: &str) -> Patch {
        let tag = format!("{}flowNodeRef", self.prefix);
        self.content.append(&element(
            s,
            self.content.span.start,
            &format!("<{tag}>{}</{tag}>", escape(id)),
        ))
    }
}

impl Scope {
    pub fn read(s: &str, node: Node, pool: Option<String>) -> Option<Self> {
        if !node.has_tag_name((MODEL, "process")) {
            return None;
        }
        let mut seen = HashSet::new();
        let mut sets = node
            .children()
            .filter(|n| n.has_tag_name((MODEL, "laneSet")));
        let set = sets.next();
        if sets.next().is_some() {
            return None;
        }
        let lanes = set
            .into_iter()
            .flat_map(|set| set.children())
            .filter(|n| n.has_tag_name((MODEL, "lane")))
            .map(|n| Lane::read(s, n, &mut seen))
            .collect::<Option<_>>()?;
        let members = node
            .children()
            .filter(|n| n.is_element() && is_node(n.tag_name().name()))
            .map(|n| n.attribute("id").map(str::to_owned))
            .collect::<Option<_>>()?;
        let content = Container::before(s, node, |tag| {
            matches!(
                tag,
                "artifact"
                    | "textAnnotation"
                    | "association"
                    | "group"
                    | "resourceRole"
                    | "correlationSubscription"
                    | "supports"
            )
        });
        let lane_slot = match set {
            Some(lanes) => Container::read(s, lanes),
            None => Container::before(s, node, |tag| {
                !matches!(
                    tag,
                    "documentation" | "extensionElements" | "auditing" | "monitoring" | "property"
                )
            }),
        };
        Some(Self {
            id: node.attribute("id")?.into(),
            pool,
            name: node.attribute("name").unwrap_or("Process").to_owned(),
            lane_prefix: prefix(set.unwrap_or(node), MODEL)?,
            bounds: node.range(),
            content,
            prefix: prefix(node, MODEL)?,
            explicit: node
                .descendants()
                .any(|n| matches!(n.tag_name().name(), "incoming" | "outgoing")),
            lanes,
            lane_slot,
            has_set: set.is_some(),
            members,
        })
    }

    fn owns(&self, rec: Node) -> bool {
        if rec.parent().is_some_and(|p| p.range() == self.bounds) {
            return true;
        }
        let id = rec.attribute("id");
        self.pool.as_deref().is_some_and(|s| Some(s) == id)
            || self.lanes.iter().any(|l| Some(l.id.as_str()) == id)
    }

    fn region<'a>(&'a self, shapes: &[Shape], target: Rect) -> Option<Option<&'a Lane>> {
        let fits = |id: &str| {
            let Some(frame) = shapes.iter().find(|v| v.id == id) else {
                return false;
            };
            let area = frame.rect();
            area.contains_rect(target)
                && frame
                    .frame
                    .is_some_and(|band| !band.band(area).intersects(target))
        };
        if self.pool.as_deref().is_some_and(|id| !fits(id)) {
            return None;
        }
        if self.lanes.is_empty() {
            return Some(None);
        }
        let mut lanes = self.lanes.iter().filter(|l| fits(&l.id));
        let selected = lanes.next()?;
        lanes.next().is_none().then_some(Some(selected))
    }
}

fn is_node(tag: &str) -> bool {
    tag == "task"
        || tag.ends_with("Task")
        || tag.ends_with("Gateway")
        || tag.ends_with("Event")
        || matches!(tag, "callActivity" | "subProcess" | "transaction")
}

impl Process {
    pub fn owner(&self, n: Node) -> Option<usize> {
        self.scopes.iter().position(|scope| scope.owns(n))
    }

    pub(super) fn destination(
        &self,
        shapes: &[Shape],
        target: Rect,
    ) -> Option<(usize, Option<&Lane>)> {
        let mut found = self
            .scopes
            .iter()
            .enumerate()
            .filter_map(|(i, scope)| Some((i, scope.region(shapes, target)?)));
        let result = found.next()?;
        found.next().is_none().then_some(result)
    }

    pub fn parent(&self, shape: &Shape) -> Option<&str> {
        let scope = &self.scopes[shape.owner?];
        if shape.kind == Kind::Pool {
            return None;
        }
        if let Some(lane) = scope
            .lanes
            .iter()
            .find(|l| l.members.contains_key(&shape.id))
        {
            return Some(&lane.id);
        }
        scope.pool.as_deref()
    }

    pub fn drop_allowed(&self, shapes: &[Shape], shape: Option<&Shape>, rect: Rect) -> bool {
        if let Some(pool) = shape.filter(|v| v.kind == Kind::Pool) {
            return self.check_pool(shapes, pool, rect).is_some();
        }
        self.destination(shapes, rect)
            .is_some_and(|(i, _)| shape.is_none_or(|v| v.owner == Some(i)))
    }

    pub fn lane_ref(&self, owner: usize, id: &str) -> Option<Span> {
        self.scopes[owner]
            .lanes
            .iter()
            .find_map(|l| l.members.get(id))
            .cloned()
    }

    pub fn reassign(
        &self,
        s: &str,
        shapes: &[Shape],
        shape: &Shape,
        target: Rect,
        edits: &mut Vec<Patch>,
    ) -> Option<()> {
        if shape.kind == Kind::Pool {
            return self.check_pool(shapes, shape, target);
        }
        let (owner, lane) = self.destination(shapes, target)?;
        if shape.owner != Some(owner) {
            return None;
        }
        if let Some(lane) = lane
            && shape.anchors.is_some()
            && !lane.members.contains_key(&shape.id)
        {
            if let Some(old) = self.lane_ref(owner, &shape.id) {
                edits.push((old, String::new()));
            }
            edits.push(lane.attach(s, &shape.id));
        }
        Some(())
    }

    fn check_pool(&self, shapes: &[Shape], shape: &Shape, rect: Rect) -> Option<()> {
        let owner = shape.owner?;
        if shapes
            .iter()
            .any(|v| v.kind == Kind::Pool && v.id != shape.id && rect.intersects(v.rect()))
        {
            return None;
        }
        let scope = &self.scopes[owner];
        if shape.rect().size() != rect.size()
            && !scope.lanes.is_empty()
            && !scope.horizontal(shapes, shape)
        {
            return None;
        }
        let i = shapes.iter().position(|v| v.id == shape.id)?;
        for (j, item) in shapes
            .iter()
            .enumerate()
            .filter(|(_, v)| v.nested_in(shape))
        {
            let live = item.live(shapes, j, Some((i, rect)));
            if !rect.contains_rect(live) || item.kind == Kind::Lane && live.height() < 50. {
                return None;
            }
        }
        Some(())
    }
}

impl Container {
    pub(super) fn before(s: &str, node: Node, condition: impl Fn(&str) -> bool) -> Self {
        match node
            .children()
            .find(|n| n.is_element() && condition(n.tag_name().name()))
        {
            Some(n) => {
                let at = n.range().start;
                Self {
                    span: at..at,
                    suffix: String::new(),
                }
            }
            None => Self::read(s, node),
        }
    }
}
