//! Pool and lane insertion always pairs semantic ownership with matching DI.
//! A lane can extend a horizontal participant when there is free room below.
//! The first lane takes the participant's existing activities.
use super::*;

impl Process {
    pub fn has_pools(&self) -> bool {
        self.collaboration.is_some()
    }

    pub fn pool(&self, s: &str, id: &str, shapes: &[Shape]) -> Option<String> {
        if shapes.len() >= 128 {
            return None;
        }
        let mut changes = Vec::new();
        let m = &self.root_prefix;
        let nl = newline(s);
        let all = shapes
            .iter()
            .map(Shape::rect)
            .fold(Rect::NOTHING, Rect::union);
        let all = if all.is_positive() {
            all
        } else {
            Rect::from_min_size(pos2(100., 100.), vec2(480., 140.))
        };
        let bounds = if let Some(collab) = &self.collaboration {
            let pos = self.insert_process;
            let c = &collab.prefix;
            changes.push((
                pos..pos,
                format!(r#"<{m}process id="{id}_process" isExecutable="false"></{m}process>{nl}"#),
            ));
            changes.push(collab.participants.append(&format!(
                r#"<{c}participant id="{id}" name="New pool" processRef="{id}_process"/>{nl}"#
            )));
            Rect::from_min_size(
                pos2(all.left(), all.bottom() + 48.),
                vec2(all.width().max(520.), 166.),
            )
        } else {
            let scope = self.scopes.first()?;
            let process = escape(&scope.id);
            let at = scope.bounds.start;
            let name = escape(&scope.name);
            let collaboration = format!(
                r#"<{m}collaboration id="{id}_container"><{m}participant id="{id}" name="{name}" processRef="{process}"/></{m}collaboration>{nl}"#
            );
            changes.push((at..at, collaboration));
            changes.push(self.plane_ref.put(&format!("{id}_container")));
            self.enclose(shapes, all)?
        };
        let drawing = self.diagram_shape(id, bounds, true);
        if let Some(pos) = self.first_shape {
            changes.push((pos..pos, element(s, pos, &drawing)));
        } else {
            changes.push(
                self.plane
                    .append(&element(s, self.plane.span.start, &drawing)),
            );
        }
        Some(patches(s, changes))
    }

    fn enclose(&self, shapes: &[Shape], all: Rect) -> Option<Rect> {
        if self.scopes.first()?.lanes.is_empty() {
            return Some(Rect::from_min_size(
                all.min - vec2(88., 52.),
                (all.size() + vec2(138., 120.)).max(vec2(500., 180.)),
            ));
        }
        let mut lanes = shapes.iter().filter(|v| v.kind == Kind::Lane);
        if !lanes.all(|lane| matches!(lane.frame, Some(frame::Frame::Left(_)))) {
            return None;
        }
        let area = shapes
            .iter()
            .filter(|v| v.kind == Kind::Lane)
            .map(Shape::rect)
            .fold(Rect::NOTHING, Rect::union);
        area.contains_rect(all)
            .then(|| Rect::from_min_max(area.left_top() - vec2(30., 0.), area.max))
    }

    pub fn can_add_lane(&self, shapes: &[Shape], pool: usize) -> bool {
        self.lane_bounds(shapes, pool).is_some()
    }

    fn lane_bounds(&self, shapes: &[Shape], pool: usize) -> Option<Rect> {
        let frame = &shapes[pool];
        if shapes.len() >= 128
            || frame.kind != Kind::Pool
            || !matches!(frame.frame, Some(frame::Frame::Left(_)))
        {
            return None;
        }
        let scope = &self.scopes[frame.owner?];
        let r = frame.rect();
        let left = r.left() + 30.;
        if scope.lanes.is_empty() {
            let area = Rect::from_min_max(pos2(left + 30., r.top()), r.max);
            let safe = scope.members.iter().all(|id| {
                shapes
                    .iter()
                    .any(|v| v.id == *id && area.contains_rect(v.rect()))
            });
            return safe.then_some(Rect::from_min_max(pos2(left, r.top()), r.max));
        }
        scope.next_row(shapes, frame)
    }

    pub fn lane(&self, s: &str, id: &str, shapes: &[Shape], pool: usize) -> Option<String> {
        let bounds = self.lane_bounds(shapes, pool)?;
        let frame = &shapes[pool];
        let scope = &self.scopes[frame.owner?];
        let p = &scope.lane_prefix;
        let mut changes = Vec::new();
        let mut refs = String::new();
        if scope.lanes.is_empty() {
            for member in &scope.members {
                refs.push_str(&format!(
                    "<{p}flowNodeRef>{}</{p}flowNodeRef>",
                    escape(member)
                ));
            }
        } else {
            let larger = Rect::from_min_max(frame.rect().min, bounds.max);
            frame.geo.change(&mut changes, larger);
        }
        let mut tag = format!(
            r#"<{p}lane id="{id}" name="Lane {}">{refs}</{p}lane>"#,
            scope.lanes.len() + 1
        );
        if !scope.has_set {
            tag = format!(r#"<{p}laneSet id="{id}_lanes">{tag}</{p}laneSet>"#);
        }
        changes.push(
            scope
                .lane_slot
                .append(&element(s, scope.lane_slot.span.start, &tag)),
        );
        changes.push(self.plane.append(&element(
            s,
            self.plane.span.start,
            &self.diagram_shape(id, bounds, true),
        )));
        Some(patches(s, changes))
    }
}

impl Scope {
    /// Extend only a complete stack of horizontal rows. A partial plane,
    /// offset bands or a neighboring participant need manual layout first.
    fn next_row(&self, shapes: &[Shape], frame: &Shape) -> Option<Rect> {
        let r = frame.rect();
        let left = r.left() + 30.;
        let lane = Rect::from_min_size(pos2(left, r.bottom()), vec2(r.width() - 30., 150.));
        if shapes.iter().any(|v| {
            v.kind == Kind::Pool && v.id != frame.id && v.rect().intersects(lane.expand(10.))
        }) {
            return None;
        }
        self.horizontal(shapes, frame).then_some(lane)
    }

    pub(super) fn horizontal(&self, shapes: &[Shape], frame: &Shape) -> bool {
        let r = frame.rect();
        let left = r.left() + 30.;
        let mut rows: Vec<_> = shapes
            .iter()
            .filter(|v| v.owner == frame.owner && v.kind == Kind::Lane)
            .collect();
        if rows.len() != self.lanes.len() {
            return false;
        }
        rows.sort_by(|a, b| a.rect().top().total_cmp(&b.rect().top()));
        let mut top = r.top();
        for row in rows {
            let bounds = row.rect();
            if !matches!(row.frame, Some(frame::Frame::Left(_)))
                || (bounds.left() - left).abs() >= 1.
                || (bounds.right() - r.right()).abs() >= 1.
                || (bounds.top() - top).abs() >= 1.
            {
                return false;
            }
            top = bounds.bottom();
        }
        (top - r.bottom()).abs() < 1.
    }
}
