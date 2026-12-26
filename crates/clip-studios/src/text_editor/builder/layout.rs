//! XML layout editing by exact text spans. No reserialization of namespaces,
//! extension attributes, embedded markup or other pages.
use super::*;
mod process;
use roxmltree::Node;
use std::collections::HashMap;
type Span = Range<usize>;
#[derive(PartialEq)]
enum Symbol {
    Start,
    Event,
    End,
    Gateway,
    Box,
}

struct Shape {
    symbol: Symbol,
    rect: Rect,
    xy: [Span; 2],
    size: [Span; 2],
    name: String,
    label: Option<Span>,
    id: String,
    endpoints: Vec<([Span; 2], egui::Pos2)>,
}
pub(super) struct Layout {
    format: Format,
    shapes: Vec<Shape>,
    links: Vec<(usize, usize)>,
    selected: Option<usize>,
    name: String,
    resize: bool,
    snap: bool,
    add: Option<usize>,
    process: Option<process::Process>,
    connect: bool,
    drag: Option<(usize, egui::Pos2)>,
}

fn escape(id: &str) -> String {
    id.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
}
fn attr(n: Node, key: &str) -> Option<Span> {
    n.attribute_node(key).map(|a| a.range_value())
}
fn child<'a>(n: Node<'a, 'a>, tag: &str) -> Option<Node<'a, 'a>> {
    n.children().find(|v| v.has_tag_name(tag))
}
fn point(s: &str, xy: &[Span; 2]) -> Option<egui::Pos2> {
    let num = |r: Span| {
        s.get(r)?
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|n| n.abs() <= 100_000.)
    };
    Some(pos2(num(xy[0].clone())?, num(xy[1].clone())?))
}

fn uml_label(s: &str, n: Node, class: &str) -> Option<Span> {
    let text = child(n, "panel_attributes")?.first_child()?;
    if class == "Relation" || !text.is_text() {
        return None;
    }
    let span = text.range();
    let first = s[span.clone()].lines().next()?;
    (!first.contains(['=', '<'])).then_some(span.start..span.start + first.len())
}

impl Shape {
    fn parts<'a>(
        format: Format,
        s: &str,
        n: Node<'a, 'a>,
        records: &HashMap<&str, Node>,
    ) -> Option<(String, Node<'a, 'a>, Option<Span>)> {
        Some(match format {
            Format::Umlet => {
                let class = child(n, "id")?.text()?;
                (
                    class.to_owned(),
                    child(n, "coordinates")?,
                    uml_label(s, n, class),
                )
            }
            Format::Drawio => (
                n.attribute("id")?.into(),
                child(n, "mxGeometry")?,
                attr(n, "value"),
            ),
            _ => {
                let id = n.attribute("bpmnElement")?;
                (
                    id.into(),
                    child(n, "Bounds")?,
                    attr(*records.get(id)?, "name"),
                )
            }
        })
    }
    fn read(format: Format, s: &str, n: Node, records: &HashMap<&str, Node>) -> Option<Self> {
        let (id, geometry, label) = Self::parts(format, s, n, records)?;
        let (xy, size) = Self::coordinate_spans(format, geometry)?;
        let bounds = point(s, &size)?.to_vec2();
        if bounds.x <= 0. || bounds.y <= 0. {
            return None;
        }
        let rect = Rect::from_min_size(point(s, &xy)?, bounds);
        let name = label
            .as_ref()
            .map_or_else(|| id.clone(), |r| s[r.clone()].to_owned());
        let symbol = match records
            .get(id.as_str())
            .map(|v| v.tag_name().name())
            .unwrap_or_default()
        {
            "startEvent" => Symbol::Start,
            "endEvent" => Symbol::End,
            k if k.ends_with("Event") => Symbol::Event,
            k if k.ends_with("Gateway") => Symbol::Gateway,
            _ => Symbol::Box,
        };
        Some(Self {
            symbol,
            rect,
            xy,
            size,
            name,
            label,
            id,
            endpoints: vec![],
        })
    }
    fn coordinate_spans(format: Format, geometry: Node) -> Option<([Span; 2], [Span; 2])> {
        let pair = |[a, b]: [&str; 2]| {
            let span = |key: &str| {
                if format == Format::Umlet {
                    Some(child(geometry, key)?.first_child()?.range())
                } else {
                    attr(geometry, key)
                }
            };
            Some([span(a)?, span(b)?])
        };
        let dimensions = if format == Format::Umlet {
            ["w", "h"]
        } else {
            ["width", "height"]
        };
        Some((pair(["x", "y"])?, pair(dimensions)?))
    }

    fn geometry(&self, s: &str, next: Rect, resize: bool) -> String {
        let mut changes = vec![];
        let mut put = |xy: &[Span; 2], value: egui::Pos2| {
            changes.push((xy[0].clone(), value.x.to_string()));
            changes.push((xy[1].clone(), value.y.to_string()));
        };
        if resize {
            put(&self.size, next.size().to_pos2());
        } else {
            put(&self.xy, next.min);
        }
        for (span, at) in &self.endpoints {
            let d = *at - self.rect.min;
            put(
                span,
                next.min
                    + vec2(
                        d.x * next.width() / self.rect.width(),
                        d.y * next.height() / self.rect.height(),
                    ),
            );
        }
        changes.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
        let mut out = s.to_owned();
        for (r, value) in changes {
            out.replace_range(r, &value);
        }
        out
    }
}
impl Layout {
    pub fn parse(format: Format, s: &str) -> Result<Self, String> {
        let doc = roxmltree::Document::parse(s).map_err(|e| e.to_string())?;
        let root = doc.root_element();
        let records: HashMap<_, _> = root
            .descendants()
            .filter_map(|n| Some((n.attribute("id")?, n)))
            .collect();
        let (tag, container) = match format {
            Format::Umlet => ("element", "diagram"),
            Format::Drawio => ("mxCell", "root"),
            _ => ("BPMNShape", "BPMNPlane"),
        };
        let mut pages = root.descendants().filter(|n| n.has_tag_name(container));
        let page = pages
            .next()
            .ok_or("Open one uncompressed diagram with explicit layout.")?;
        if pages.next().is_some() {
            return Err("Use Source for multi-page documents.".into());
        }
        let mut shapes: Vec<_> = page
            .children()
            .filter(|n| n.has_tag_name(tag))
            // Nested or relative draw.io geometry needs its parent transform.
            .filter(|n| {
                format != Format::Drawio
                    || (n.attribute("vertex") == Some("1")
                        && n.attribute("parent") == Some("1")
                        && child(*n, "mxGeometry")
                            .is_some_and(|g| g.attribute("relative") != Some("1")))
            })
            .filter_map(|n| Shape::read(format, s, n, &records))
            .collect();
        if shapes.len() > 128 || shapes.is_empty() {
            return Err("Canvas needs 1 to 128 shapes with explicit coordinates.".into());
        }
        let add = if format == Format::Bpmn {
            None
        } else {
            s[..page.range().end].rfind("</")
        };
        let links = Self::read_links(s, page, &records, &mut shapes);
        Ok(Self {
            format,
            shapes,
            links,
            selected: None,
            name: String::new(),
            resize: false,
            snap: true,
            add,
            process: process::Process::read(s, page, &records),
            connect: false,
            drag: None,
        })
    }
    fn read_links(
        s: &str,
        page: Node,
        records: &HashMap<&str, Node>,
        shapes: &mut [Shape],
    ) -> Vec<(usize, usize)> {
        let mut links = vec![];
        for edge in page
            .children()
            .filter(|n| n.attribute("edge") == Some("1") || n.has_tag_name("BPMNEdge"))
        {
            let (record, a, b) = if let Some(id) = edge.attribute("bpmnElement") {
                let Some(&v) = records.get(id) else { continue };
                (v, "sourceRef", "targetRef")
            } else {
                (edge, "source", "target")
            };
            let find = |key| {
                shapes
                    .iter()
                    .position(|shape| record.attribute(key) == Some(&shape.id))
            };
            let (Some(i), Some(j)) = (find(a), find(b)) else {
                continue;
            };
            links.push((i, j));
            let points: Vec<_> = edge
                .children()
                .filter(|n| n.has_tag_name("waypoint"))
                .collect();
            if points.len() >= 2 {
                for (index, n) in [(i, points[0]), (j, points[points.len() - 1])] {
                    if let (Some(x), Some(y)) = (attr(n, "x"), attr(n, "y")) {
                        let spans = [x, y];
                        if let Some(at) = point(s, &spans) {
                            shapes[index].endpoints.push((spans, at));
                        }
                    }
                }
            }
        }
        links
    }
    fn append(&self, s: &str, link: Option<(usize, usize)>) -> Option<String> {
        let id = (1..)
            .map(|v| format!("clip{v}"))
            .find(|id| !s.contains(id))?;
        let y = self
            .shapes
            .iter()
            .map(|shape| shape.rect.bottom())
            .fold(0., f32::max)
            + 32.;
        if let Some(process) = &self.process {
            let pair = link.map(|(i, j)| (&self.shapes[i], &self.shapes[j]));
            return Some(process.append(s, &id, y, pair));
        }
        let text = if let Some((i, j)) = link {
            format!(
                r#"<mxCell id="{id}" edge="1" source="{}" target="{}" parent="1"><mxGeometry relative="1" as="geometry"/></mxCell>"#,
                escape(&self.shapes[i].id),
                escape(&self.shapes[j].id)
            )
        } else if self.format == Format::Drawio {
            format!(
                r#"<mxCell id="{id}" value="New step" vertex="1" parent="1"><mxGeometry x="40" y="{y}" width="140" height="60" as="geometry"/></mxCell>"#
            )
        } else {
            format!(
                "<element><id>UMLClass</id><coordinates><x>40</x><y>{y}</y><w>160</w><h>80</h></coordinates><panel_attributes>New class</panel_attributes><additional_attributes/></element>"
            )
        };
        Some(insert(s, self.add?, &text))
    }
    pub fn show(&mut self, ui: &mut Ui, s: &str, p: &AppPalette) -> Option<String> {
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.resize, false, "Move");
            ui.selectable_value(&mut self.resize, true, "Resize");
            ui.checkbox(&mut self.snap, "Snap to 10");
            if let Some(process) = &mut self.process {
                ui.selectable_value(&mut process.task, true, "Task");
                ui.selectable_value(&mut process.task, false, "Gateway");
            }
            if (self.add.is_some() || self.process.is_some())
                && action(ui, p, "Add shape", self.shapes.len() < 128)
            {
                edit = self.append(s, None);
            }
            if (self.format == Format::Drawio || self.process.is_some()) && self.selected.is_some()
            {
                ui.toggle_value(&mut self.connect, "Connect to…");
            }
        });
        if let Some(i) = self.selected {
            let shape = &self.shapes[i];
            ui.horizontal_wrapped(|ui| {
                if let Some(label) = &shape.label {
                    field(ui, &mut self.name, "Label", 176.);
                    if action(ui, p, "Apply", plain(&self.name)) {
                        edit = Some(replace(s, label.clone(), &self.name));
                    }
                }
                ui.small(format!(
                    "{} × {}    at {}, {}",
                    shape.rect.width(),
                    shape.rect.height(),
                    shape.rect.left(),
                    shape.rect.top()
                ));
            });
        } else {
            ui.small("Drag shapes on the plan. Select one to edit its label.");
        }
        self.canvas(ui, s, p).or(edit)
    }
    fn pick(&mut self, s: &str, i: usize) -> Option<String> {
        let mut edit = None;
        if self.connect
            && let Some(a) = self.selected
            && a != i
            && !self.links.contains(&(a, i))
            && self.shapes[a].symbol != Symbol::End
            && self.shapes[i].symbol != Symbol::Start
        {
            edit = self.append(s, Some((a, i)));
        }
        self.connect = false;
        self.selected = Some(i);
        self.name = self.shapes[i].name.clone();
        edit
    }
    fn canvas(&mut self, ui: &mut Ui, s: &str, p: &AppPalette) -> Option<String> {
        let mut edit = None;
        let extent = self
            .shapes
            .iter()
            .fold(Rect::NOTHING, |r, v| r.union(v.rect))
            .expand(32.);
        let scale = (ui.available_width().max(1.) / extent.width()).min(1.5);
        let size = vec2(ui.available_width(), (extent.height() * scale).max(320.));
        let (r, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let screen =
            |q: Rect| Rect::from_min_size(r.min + (q.min - extent.min) * scale, q.size() * scale);
        let hit = |pt| {
            self.shapes
                .iter()
                .rposition(|v| screen(v.rect).contains(pt))
        };
        if response.drag_started_by(egui::PointerButton::Primary) {
            self.drag = ui
                .input(|i| i.pointer.press_origin())
                .and_then(|pt| Some((hit(pt)?, pt)));
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.drag = None;
            self.connect = false;
        }
        if response.clicked()
            && let Some(i) = response.interact_pointer_pos().and_then(hit)
        {
            edit = self.pick(s, i);
        }
        let paint = ui.painter_at(r);
        let accent = crate::hex_to_c32(&p.harmonies.base);
        paint.rect_filled(r, 6., ui.visuals().extreme_bg_color);
        let mut rects: Vec<_> = self.shapes.iter().map(|v| v.rect).collect();
        if let Some((i, start)) = self.drag
            && let Some(end) = ui.input(|i| i.pointer.interact_pos())
        {
            let step = if self.snap { 10. } else { 1. };
            let delta = ((end - start) / scale / step).round() * step;
            let q = &mut rects[i];
            if self.resize {
                q.max = (q.max + delta).max(q.min + vec2(20., 20.));
            } else {
                *q = q.translate(delta);
            }
            if response.drag_stopped() && *q != self.shapes[i].rect {
                edit = Some(self.shapes[i].geometry(s, *q, self.resize));
            }
        }
        if !response.dragged() {
            self.drag = None;
        }
        self.paint(&paint, &response, &rects, screen, accent, ui.visuals());
        edit
    }
    fn paint(
        &self,
        paint: &egui::Painter,
        response: &egui::Response,
        rects: &[Rect],
        screen: impl Fn(Rect) -> Rect,
        accent: egui::Color32,
        visuals: &egui::Visuals,
    ) {
        let fg = visuals.text_color();
        for &(a, b) in &self.links {
            paint.line_segment(
                [screen(rects[a]).center(), screen(rects[b]).center()],
                Stroke::new(2., fg),
            );
        }
        for (i, shape) in self.shapes.iter().enumerate() {
            let q = screen(rects[i]);
            let active = self.selected == Some(i)
                || self.drag.is_some_and(|(index, _)| index == i)
                || response.hover_pos().is_some_and(|pt| q.contains(pt));
            shape.draw(paint, q, active, accent, visuals);
        }
    }
}

impl Shape {
    fn draw(
        &self,
        paint: &egui::Painter,
        q: Rect,
        active: bool,
        accent: egui::Color32,
        visuals: &egui::Visuals,
    ) {
        let fill = visuals.widgets.inactive.bg_fill;
        let fg = visuals.text_color();
        let stroke = Stroke::new(
            if active || self.symbol == Symbol::End {
                3.
            } else {
                1.5
            },
            accent,
        );
        match self.symbol {
            Symbol::Start | Symbol::Event | Symbol::End => {
                paint.circle(q.center(), q.width().min(q.height()) * 0.5, fill, stroke);
            }
            Symbol::Gateway => {
                paint.add(egui::Shape::convex_polygon(
                    vec![
                        q.center_top(),
                        q.right_center(),
                        q.center_bottom(),
                        q.left_center(),
                    ],
                    fill,
                    stroke,
                ));
            }
            Symbol::Box => {
                paint.rect(q, 5., fill, stroke, StrokeKind::Inside);
            }
        }
        let font = FontId::proportional(13.);
        let galley = paint.layout_no_wrap(self.name.clone(), font, fg);
        let below = self.symbol != Symbol::Box || galley.rect.width() + 8. > q.width();
        let mut origin = if below {
            q.center_bottom() + vec2(0., 5.)
        } else {
            q.center() - vec2(0., galley.rect.height() * 0.5)
        };
        let bounds = paint.clip_rect();
        origin.x = (origin.x - galley.rect.width() * 0.5)
            .min(bounds.right() - galley.rect.width())
            .max(bounds.left());
        paint.galley(origin, galley, fg);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unlabeled_umlet_shapes_keep_their_geometry() {
        let s = "<diagram><element><id>UMLClass</id><coordinates><x>20</x><y>10</y><w>80</w><h>40</h></coordinates><panel_attributes/></element></diagram>";
        let layout = Layout::parse(Format::Umlet, s).unwrap();
        let shape = &layout.shapes[0];
        assert!(shape.label.is_none());
        assert_eq!(
            shape.geometry(s, shape.rect.translate(vec2(10., 0.)), false),
            s.replace("<x>20", "<x>30")
        );
    }

    #[test]
    fn new_bpmn_task_and_flow_pair_process_records_with_di_geometry() {
        let s = include_str!("../../../../../docs/examples/diagrams/order.bpmn");
        let layout = Layout::parse(Format::Bpmn, s).unwrap();
        let next = layout.append(s, None).unwrap();
        let added = Layout::parse(Format::Bpmn, &next).unwrap();
        let connected = added.append(&next, Some((2, 4))).unwrap();
        let final_plan = Layout::parse(Format::Bpmn, &connected).unwrap();
        assert!(final_plan.links.contains(&(2, 4)));
        assert_eq!(final_plan.shapes[4].endpoints.len(), 1);
        super::super::tests::render(Format::Bpmn, &connected);
    }

    #[test]
    fn move_preserves_xml_and_moves_bpmn_waypoints() {
        for (f, s) in [
            (
                Format::Bpmn,
                include_str!("../../../../../docs/examples/diagrams/order.bpmn"),
            ),
            (
                Format::Umlet,
                include_str!("../../../../../docs/examples/diagrams/umlet/class-relations.uxf"),
            ),
            (
                Format::Drawio,
                include_str!("../../../../../docs/examples/diagrams/pipeline.drawio"),
            ),
        ] {
            let layout = Layout::parse(f, s).unwrap();
            let item = &layout.shapes[0];
            let next = item.geometry(s, item.rect.translate(vec2(11., 10.)), false);
            if f == Format::Bpmn {
                assert!(next.contains("waypoint x=\"87\" y=\"140\""));
            }
            let moved = Layout::parse(f, &next).unwrap();
            assert_eq!(moved.shapes[0].geometry(&next, item.rect, false), s);
            let next = moved.append(&next, None).unwrap_or(next);
            super::super::tests::render(f, &next);
        }
    }
}
