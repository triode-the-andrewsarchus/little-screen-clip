use super::*;

impl Layout {
    pub(super) fn can_create(&self) -> bool {
        self.shapes.len() < 128
            && match self.format {
                Format::Bpmn => self.process.as_ref().is_some_and(|p| !p.lanes),
                Format::Drawio => self.layer.is_some(),
                _ => true,
            }
    }

    pub(super) fn create(&self, s: &str, kind: Kind, at: Pos2) -> Option<String> {
        if !self.can_create() || !kind::palette(self.format).contains(&kind) {
            return None;
        }
        let at = at.round();
        let id = &self.next_id;
        let (x, y) = (at.x, at.y);
        let size = kind.size();
        let (w, h) = (size.x, size.y);
        let label = kind.initial().replace('\n', newline(s));
        let text = match self.format {
            Format::Bpmn => return self.process.as_ref()?.shape(s, id, kind, at),
            Format::Drawio => {
                let parent = escape(self.layer.as_ref()?);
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
        Some(insert(s, self.add?, &text))
    }

    pub(super) fn can_start(&self, i: usize) -> bool {
        let a = &self.shapes[i];
        !a.container
            && self.links.len() < 256
            && match self.format {
                Format::Bpmn => a.anchors.is_some() && a.kind != Kind::End,
                Format::Drawio => self.layer.is_some(),
                _ => true,
            }
    }

    pub(super) fn can_link(&self, i: usize, j: usize) -> bool {
        if !self.can_start(i) || i == j || self.shapes[j].container {
            return false;
        }
        if self.format == Format::Bpmn
            && (self.shapes[j].kind == Kind::Start || self.shapes[j].anchors.is_none())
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
        let path = self.connection_path(i, j);
        let text = match self.format {
            Format::Bpmn => return self.process.as_ref()?.flow(s, id, a, b, &path),
            Format::Drawio => {
                let (src, dest) = (escape(&a.id), escape(&b.id));
                let (anchors, via) = route::mx_anchors(&path, a.rect(), b.rect());
                let parent = escape(self.layer.as_ref()?);
                format!(
                    r#"<mxCell id="{id}" value="" style="edgeStyle=orthogonalEdgeStyle;endArrow=block;{anchors}" edge="1" source="{src}" target="{dest}" parent="{parent}"><mxGeometry relative="1" as="geometry">{via}</mxGeometry></mxCell>"#
                )
            }
            _ => {
                let bounds = link::path_bounds(&path);
                let points = link::relative(&path, bounds);
                format!(
                    "<element><id>Relation</id><coordinates><x>{}</x><y>{}</y><w>{}</w><h>{}</h></coordinates><panel_attributes>lt=-&gt;</panel_attributes><additional_attributes>{points}</additional_attributes></element>",
                    bounds.left(),
                    bounds.top(),
                    bounds.width(),
                    bounds.height()
                )
            }
        };
        Some(insert(s, self.add?, &text))
    }

    pub(super) fn move_shape(&self, s: &str, i: usize, rect: Rect) -> Option<String> {
        let shape = &self.shapes[i];
        if shape.container || shape.rect() == rect || !rect.is_finite() || !rect.is_positive() {
            return None;
        }
        let mut edits = vec![];
        shape.geo.change(&mut edits, rect);
        if let Some(label) = &shape.label_box {
            let offset = rect.center() - shape.rect().center();
            label.change(&mut edits, label.rect.translate(offset));
        }
        for line in self
            .links
            .iter()
            .filter(|l| l.from == Some(i) || l.to == Some(i))
        {
            let path = line.project(&self.shapes, Some((i, rect)), line.base.clone());
            if let Some(label) = &line.label_box {
                let delta = rect.center() - shape.rect().center();
                label.change(&mut edits, label.rect.translate(delta * 0.5));
            }
            if self.format != Format::Drawio {
                line.changed_points(&mut edits, &path);
            }
        }
        Some(patches(s, edits))
    }

    pub(super) fn removable(&self, pick: Pick) -> &[Span] {
        match pick {
            Pick::Link(i) => &self.links[i].remove,
            Pick::Port(p) => {
                let i = p.node;
                if self.shapes.len() <= 1
                    || self.shapes[i].container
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
