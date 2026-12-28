use super::*;

impl Layout {
    pub(super) fn can_create(&self) -> bool {
        self.shapes.len() < 128
            && match self.format {
                Format::Bpmn => self.process.as_ref().is_some_and(Process::can_create),
                Format::Drawio => self.layer.is_some(),
                _ => true,
            }
    }

    pub(super) fn create(&self, s: &str, kind: Kind, at: Pos2) -> Option<String> {
        if !self.can_create() || !kind::palette(self.format).any(|k| k == kind) {
            return None;
        }
        let at = at.round();
        let id = &self.next_id;
        let (x, y) = (at.x, at.y);
        let size = self.tools.initial_size(kind);
        let (w, h) = (size.x, size.y);
        let label = kind.initial().replace('\n', newline(s));
        let text = match self.format {
            Format::Bpmn => return self.process.as_ref()?.shape(s, id, kind, at, &self.shapes),
            Format::Drawio => {
                let (parent, origin) = self.mx_parent(Rect::from_min_size(at, size), None)?;
                let parent = escape(parent);
                let local = at - origin;
                let (x, y) = (local.x, local.y);
                let token = kind.mx_token();
                format!(
                    r#"<mxCell id="{id}" value="{label}" style="{token};whiteSpace=wrap;html=1;" vertex="1" parent="{parent}"><mxGeometry x="{x}" y="{y}" width="{w}" height="{h}" as="geometry"/></mxCell>"#
                )
            }
            _ => {
                let tag = kind.tag();
                format!(
                    "<element><id>{tag}</id><coordinates><x>{x}</x><y>{y}</y><w>{w}</w><h>{h}</h></coordinates><panel_attributes>{label}</panel_attributes><additional_attributes/></element>"
                )
            }
        };
        let at = self.add?;
        Some(replace(s, at..at, &element(s, at, &text)))
    }

    pub(super) fn can_start(&self, i: usize) -> bool {
        let a = &self.shapes[i];
        a.frame.is_none()
            && self.links.len() < 256
            && match self.format {
                Format::Bpmn => {
                    a.anchors.is_some() && (!a.kind.ends() || a.kind == Kind::MessageEnd)
                }
                Format::Drawio => self.layer.is_some(),
                _ => true,
            }
    }

    pub(super) fn can_link(&self, i: usize, j: usize) -> bool {
        self.can_start(i) && self.allowed(i, j)
    }

    pub(super) fn allowed(&self, i: usize, j: usize) -> bool {
        if i == j || self.shapes[i].frame.is_some() || self.shapes[j].frame.is_some() {
            return false;
        }
        if self.format == Format::Bpmn
            && (self.shapes[i].anchors.is_none()
                || self.shapes[j].anchors.is_none()
                || !self
                    .process
                    .as_ref()
                    .is_some_and(|p| p.valid_flow(&self.shapes[i], &self.shapes[j])))
        {
            return false;
        }
        !self
            .links
            .iter()
            .any(|l| l.from == Some(i) && l.to == Some(j))
    }

    pub(super) fn connect(&self, s: &str, i: usize, j: usize) -> Option<String> {
        if !self.can_link(i, j) {
            return None;
        }
        let id = &self.next_id;
        let a = &self.shapes[i];
        let b = &self.shapes[j];
        let path = self.connection_path(i, j, None);
        let text = match self.format {
            Format::Bpmn => return self.process.as_ref()?.flow(s, id, a, b, &path),
            Format::Drawio => {
                let (src, dest) = (escape(&a.id), escape(&b.id));
                let (parent, origin) = self.wire_parent(i, j)?;
                let (anchors, via) = route::mx_anchors(&path, a.rect(), b.rect(), origin);
                let parent = escape(parent);
                format!(
                    r#"<mxCell id="{id}" value="" style="edgeStyle=orthogonalEdgeStyle;endArrow=block;{anchors}" edge="1" source="{src}" target="{dest}" parent="{parent}"><mxGeometry relative="1" as="geometry">{via}</mxGeometry></mxCell>"#
                )
            }
            _ => {
                let bounds = link::path_bounds(&path);
                let points = link::relative(&path, bounds, self.tools.step / 10.);
                format!(
                    "<element><id>Relation</id><coordinates><x>{}</x><y>{}</y><w>{}</w><h>{}</h></coordinates><panel_attributes>lt=-&gt;</panel_attributes><additional_attributes>{points}</additional_attributes></element>",
                    bounds.left(),
                    bounds.top(),
                    bounds.width(),
                    bounds.height()
                )
            }
        };
        let at = self.add?;
        Some(replace(s, at..at, &element(s, at, &text)))
    }

    pub(super) fn move_shape(&self, s: &str, i: usize, rect: Rect) -> Option<String> {
        let shape = &self.shapes[i];
        if !shape.movable() || shape.rect() == rect || !rect.is_finite() || !rect.is_positive() {
            return None;
        }
        let mut edits = vec![];
        if self.format == Format::Drawio {
            self.place_in_parent(&mut edits, shape, rect)?;
            return Some(patches(s, edits));
        }
        if let Some(process) = &self.process {
            process.reassign(s, &self.shapes, shape, rect, &mut edits)?;
        }
        let moving = Some((i, rect));
        for (j, v) in self.shapes.iter().enumerate() {
            let next = v.live(&self.shapes, j, moving);
            if next == v.rect() {
                continue;
            }
            v.geo.change(&mut edits, next);
            if let Some(label) = &v.label_box {
                label.change(
                    &mut edits,
                    label.rect.translate(next.center() - v.rect().center()),
                );
            }
        }
        for line in &self.links {
            let path = line.project(&self.shapes, moving, line.base.clone());
            if path == line.base {
                continue;
            }
            if let Some(label) = &line.label_box {
                let last = path.len() - 1;
                let shift = ((path[0] - line.base[0]) + (path[last] - line.base[last])) * 0.5;
                label.change(&mut edits, label.rect.translate(shift));
            }
            line.changed_points(&mut edits, &path);
        }
        Some(patches(s, edits))
    }

    pub(super) fn removable(&self, pick: Pick) -> &[Span] {
        match pick {
            Pick::Link(i) => &self.links[i].remove,
            Pick::Port(p) => {
                let i = p.node;
                if self.shapes.len() <= 1
                    || self.shapes[i].frame.is_some()
                    || self
                        .links
                        .iter()
                        .any(|l| l.from == Some(i) || l.to == Some(i))
                {
                    &[]
                } else {
                    &self.shapes[i].remove
                }
            }
        }
    }

    pub(super) fn remove(&mut self, s: &str, pick: Pick) -> Option<String> {
        let spans = self.removable(pick);
        if spans.is_empty() {
            return None;
        }
        let text = patches(
            s,
            spans.iter().cloned().map(|r| (r, String::new())).collect(),
        );
        self.select(None);
        Some(text)
    }

    pub(super) fn label(&self, pick: Pick) -> &Text {
        match pick {
            Pick::Port(p) => &self.shapes[p.node].caption,
            Pick::Link(i) => &self.links[i].caption,
        }
    }

    pub(super) fn rename(&self, s: &str, pick: Pick, value: &str) -> Option<String> {
        let caption = self.label(pick);
        if caption.value == value || value.contains(['\r', '\n']) {
            return None;
        }
        if self.format == Format::Umlet && (value.contains('=') || value.trim() == "--") {
            return None;
        }
        let patch = caption.slot.as_ref()?.put(value);
        Some(patches(s, vec![patch]))
    }
}
