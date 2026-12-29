//! A cell's geometry is local to its parent. A diagram therefore presents a
//! tree of layers, groups and swimlanes over a flat, source-ordered cell list.
//! Keep each frame's authored coordinates so a drag need not rewrite children.
use super::*;
use std::sync::OnceLock;

pub(super) struct Layer {
    pub id: String,
    pub name: String,
    pub visible: bool,
    pub toggle: Attribute,
}

pub(super) struct Placement {
    pub style: CellStyle,
    pub artwork: Option<Artwork>,
    pub layer: String,
    pub ancestors: Vec<String>,
    pub origin: Vec2,
    pub fixed: bool,
    parent: Attribute,
    offset: Vec2,
}

pub(super) struct Artwork {
    pixels: egui::ColorImage,
    frame: [f32; 4],
    texture: OnceLock<egui::TextureHandle>,
}

impl Artwork {
    pub(super) fn prepare(style: &CellStyle, size: Vec2) -> Option<Self> {
        let (rgba, frame) = clip_diagrams::diagram::drawio_cell_artwork(
            style,
            [f64::from(size.x), f64::from(size.y)],
        )?;
        Some(Self {
            pixels: egui::ColorImage::from_rgba_premultiplied(
                [rgba.width() as usize, rgba.height() as usize],
                rgba.as_raw(),
            ),
            frame: frame.map(|value| value as f32),
            texture: OnceLock::new(),
        })
    }

    pub fn paint(&self, painter: &egui::Painter, cell: Rect) {
        let texture = self.texture.get_or_init(|| {
            painter.ctx().load_texture(
                "draw.io cell artwork",
                self.pixels.clone(),
                egui::TextureOptions::LINEAR,
            )
        });
        let [left, top, right, bottom] = self.frame;
        let frame = Rect::from_min_max(
            cell.min + cell.size() * vec2(left, top),
            cell.min + cell.size() * vec2(right, bottom),
        );
        painter.image(
            texture.id(),
            frame,
            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
            Color32::WHITE,
        );
    }
}

#[derive(Clone, Copy)]
pub(super) struct Cell<'a, 'i> {
    pub owner: Node<'a, 'i>,
    pub node: Node<'a, 'i>,
    pub id: &'a str,
}

impl<'a, 'i> Cell<'a, 'i> {
    pub fn read(owner: Node<'a, 'i>) -> Option<Self> {
        let node = match owner.tag_name().name() {
            "mxCell" => owner,
            "object" | "UserObject" => child(owner, "mxCell")?,
            _ => return None,
        };
        let id = owner.attribute("id").or_else(|| node.attribute("id"))?;
        Some(Self { owner, node, id })
    }

    pub fn caption(self, s: &str) -> Text {
        let wrapper = self.owner != self.node;
        let key = if wrapper { "label" } else { "value" };
        let mut text = Text::attribute(s, self.owner, key);
        let style = self.node.attribute("style").unwrap_or_default();
        if wrapper || style::mx(style, "html") == Some("1") {
            let visible = clip_diagrams::diagram::drawio_source::display_label(&text.value);
            if text.value.contains('<') {
                text.slot = single_run(s, self.owner, key, &visible);
            }
            text.value = visible;
            text.slot = text.slot.map(|a| Attribute::Html(Box::new(a)));
        }
        text
    }

    fn visible(self) -> bool {
        self.node.attribute("visible") != Some("0")
    }

    fn geometry(self) -> Option<Node<'a, 'i>> {
        child(self.node, "mxGeometry")
    }
}

/// Only edit a formatted run when its complete visible text can be
/// identified between two literal tag boundaries in the original XML.
/// Split formatting, line breaks and ambiguous escaping stay read-only.
fn single_run(s: &str, owner: Node, key: &str, visible: &str) -> Option<Attribute> {
    if visible.is_empty() || visible.contains(['\n', '\r']) {
        return None;
    }
    let span = attr(owner, key)?;
    let encoded = escape(visible);
    let needle = format!("&gt;{}&lt;", escape(&encoded));
    let at = span.start + s[span].find(&needle)? + 4;
    Some(Attribute::Value(at..at + needle.len() - 8))
}

pub(super) fn xy(n: Node) -> Option<Vec2> {
    let coord = |k| {
        n.attribute(k)
            .unwrap_or("0")
            .parse::<f32>()
            .ok()
            .filter(|v| v.abs() <= 100_000.)
    };
    Some(vec2(coord("x")?, coord("y")?))
}

fn offset(n: Node) -> Option<Vec2> {
    n.children()
        .find(|pt| pt.has_tag_name("mxPoint") && pt.attribute("as") == Some("offset"))
        .map_or(Some(Vec2::ZERO), xy)
}

fn position(s: &str, g: Node, parent: Rect) -> Option<Rect> {
    let mut box_local = Geometry::read(s, g, false)?.rect;
    if g.attribute("relative") == Some("1") {
        box_local = Rect::from_min_size((xy(g)? * parent.size()).to_pos2(), box_local.size());
    }
    Some(box_local.translate(parent.min.to_vec2() + offset(g)?))
}

impl<'a, 'i> Index<'a, 'i> {
    /// Follow only visible, bounded parent chains. Cycles, unknown parent
    /// scopes and children of unsupported edge labels are never editable.
    fn ancestors(&self, cell: Cell<'a, 'i>) -> Option<(Vec<Cell<'a, 'i>>, &'a str)> {
        if !cell.visible() {
            return None;
        }
        let mut path = Vec::new();
        let mut parent = cell.node.attribute("parent")?;
        for _ in 0..64 {
            if let Some(layer) = self.layers.iter().find(|l| l.id == parent) {
                return layer.visible.then_some((path, parent));
            }
            let ancestor = Cell::read(*self.records.get(parent)?)?;
            if !ancestor.visible() || ancestor.node.attribute("vertex") != Some("1") {
                return None;
            }
            path.push(ancestor);
            parent = ancestor.node.attribute("parent")?;
        }
        None
    }

    pub(super) fn draw_node(&self, s: &str, n: Node<'a, 'i>) -> Option<Shape> {
        let cell = Cell::read(n)?;
        if cell.node.attribute("vertex") != Some("1") {
            return None;
        }
        let (parents, layer) = self.ancestors(cell)?;
        let mut parent = Rect::ZERO;
        for ancestor in parents.iter().rev() {
            parent = position(s, ancestor.geometry()?, parent)?;
        }
        let geometry = cell.geometry()?;
        let geo = Geometry::read(s, geometry, false)?;
        let rect = position(s, geometry, parent)?;
        let style = cell.node.attribute("style").unwrap_or_default();
        let kind = Kind::from_mx(style);
        let fixed = geometry.attribute("relative") == Some("1")
            || style::mx(style, "movable") == Some("0")
            || style::mx(style, "locked") == Some("1");
        let local_style = CellStyle::parse(style);
        let place = Placement {
            artwork: None,
            style: local_style,
            origin: rect.min - geo.rect.min,
            offset: offset(geometry)?,
            ancestors: parents.iter().map(|v| v.id.to_owned()).collect(),
            parent: Attribute::read(s, cell.node, "parent"),
            layer: layer.to_owned(),
            fixed,
        };
        Some(Shape {
            id: cell.id.to_owned(),
            kind,
            geo,
            caption: cell.caption(s),
            paint: Paint::drawio(s, cell.node),
            source: n.range(),
            label_box: None,
            anchors: None,
            remove: vec![n.range()],
            frame: if kind == Kind::Lifeline {
                Some(frame::Frame::Top(
                    place.style.lifeline_height(f64::from(rect.height())) as f32,
                ))
            } else {
                frame::Frame::drawio(kind, style)
            },
            placement: Some(place),
            owner: None,
        })
    }

    pub(super) fn draw_link(&self, s: &str, n: Node<'a, 'i>, shapes: &[Shape]) -> Option<Link> {
        let cell = Cell::read(n)?;
        if cell.node.attribute("edge") != Some("1") {
            return None;
        }
        let (parents, _) = self.ancestors(cell)?;
        let parent = parents
            .first()
            .and_then(|p| shapes.iter().position(|v| v.id == p.id));
        if !parents.is_empty() && parent.is_none() {
            return None;
        }
        Link::mx(s, cell, shapes, parent)
    }
}

pub(super) fn layers(s: &str, root: Node) -> Vec<Layer> {
    let cells = || root.children().filter_map(Cell::read);
    let origin = cells()
        .find(|c| c.node.attribute("parent").is_none())
        .map_or("0", |c| c.id);
    cells()
        .filter(|c| c.node.attribute("parent") == Some(origin))
        .map(|c| {
            let label = c.caption(s).value;
            Layer {
                id: c.id.into(),
                name: if label.is_empty() {
                    format!("Layer {}", c.id)
                } else {
                    label
                },
                visible: c.visible(),
                toggle: Attribute::read(s, c.node, "visible"),
            }
        })
        .collect()
}

impl Shape {
    pub(super) fn nested_in(&self, group: &Self) -> bool {
        if group.kind == Kind::Pool {
            return group.owner.is_some() && self.owner == group.owner && self.id != group.id;
        }
        self.placement
            .as_ref()
            .is_some_and(|p| p.ancestors.contains(&group.id))
    }

    pub(super) fn movable(&self) -> bool {
        match &self.placement {
            Some(p) => !p.fixed,
            None if self.kind == Kind::Pool => self.owner.is_some(),
            None => self.frame.is_none(),
        }
    }

    pub(super) fn live(&self, shapes: &[Shape], i: usize, moving: Option<(usize, Rect)>) -> Rect {
        match moving {
            Some((j, next)) if i == j => next,
            Some((j, next)) if self.nested_in(&shapes[j]) => {
                let old = shapes[j].rect();
                let mut bounds = self.rect().translate(next.min - old.min);
                if self.kind == Kind::Lane {
                    let grow = next.size() - old.size();
                    bounds.max.x += grow.x;
                    if (self.rect().bottom() - old.bottom()).abs() < 1. {
                        bounds.max.y += grow.y;
                    }
                }
                bounds
            }
            _ => self.rect(),
        }
    }
}

impl Layout {
    pub(super) fn container_at(&self, pt: Pos2, exclude: Option<&Shape>) -> Option<&Shape> {
        self.shapes
            .iter()
            .filter(|v| v.frame.is_some() && v.rect().contains(pt))
            .filter(|v| exclude.is_none_or(|own| own.id != v.id && !v.nested_in(own)))
            .max_by_key(|v| v.placement.as_ref().map(|p| p.ancestors.len()))
    }

    pub(super) fn mx_parent<'a>(
        &'a self,
        rect: Rect,
        own: Option<&'a Shape>,
    ) -> Option<(&'a str, Vec2)> {
        if let Some(frame) = self.container_at(rect.center(), own)
            && frame.rect().contains_rect(rect)
            && !frame.frame?.band(frame.rect()).intersects(rect)
        {
            return Some((&frame.id, frame.rect().min.to_vec2()));
        }
        let layer = own
            .and_then(|s| s.placement.as_ref())
            .map(|p| p.layer.as_str())
            .or(self.layer.as_deref())?;
        Some((layer, Vec2::ZERO))
    }

    /// Store a new connection in the innermost common parent. This makes
    /// its authored bends travel with the two objects on later group drags.
    pub(super) fn wire_parent(&self, from: usize, to: usize) -> Option<(&str, Vec2)> {
        let a = self.shapes[from].placement.as_ref()?;
        let b = self.shapes[to].placement.as_ref()?;
        if let Some(id) = a.ancestors.iter().find(|id| b.ancestors.contains(id)) {
            let owner = self.shapes.iter().find(|v| &v.id == id)?;
            return Some((id, owner.rect().min.to_vec2()));
        }
        let layer = if a.layer == b.layer {
            a.layer.as_str()
        } else {
            self.layer.as_deref()?
        };
        Some((layer, Vec2::ZERO))
    }

    pub(super) fn place_in_parent(
        &self,
        edits: &mut Vec<Patch>,
        shape: &Shape,
        next: Rect,
    ) -> Option<()> {
        let placement = shape.placement.as_ref()?;
        if placement.fixed {
            return None;
        }
        let origin = if shape.frame.is_some() || shape.rect().min == next.min {
            placement.origin
        } else {
            let (parent, origin) = self.mx_parent(next, Some(shape))?;
            let old = placement.ancestors.first().unwrap_or(&placement.layer);
            if old != parent {
                edits.push(placement.parent.put(parent));
            }
            origin + placement.offset
        };
        shape.geo.change(edits, next.translate(-origin));
        Some(())
    }
}
