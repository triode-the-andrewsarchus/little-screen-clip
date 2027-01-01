//! Package, XML and wrapped diagram sources. Read page data, never the
//! linked content of a shape or a rendered background.
use super::{Field, Format, Input, Summary, graph, snapshot};
use clip_file_formats::inspection;
use roxmltree::{Document, Node};

pub(super) fn inspect(mut input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    match input.ext {
        "xmind" => {
            out.text(Field::Renderer, "XMind");
            out.text(Field::DiagramFamily, "Mind map");
            let report = inspection::read_strip(input.file, input.ext, input.cancel)?.report;
            if !report.limited
                && let inspection::Visual::Graph(g) = report.visual
            {
                out.number(Field::Pages, g.sheets.len());
                graph(out, g.nodes.len(), g.edges.len());
            }
        }
        "vdx" | "vsdx" | "vsd" => {
            out.text(Field::Renderer, "Visio");
            if let Some(doc) =
                little_clip_core::document::visio_inventory(input.file, input.ext, input.cancel)
            {
                out.number(Field::Pages, doc.pages);
                if let Some(n) = doc.shapes {
                    out.number(Field::Nodes, n);
                }
                if let Some(n) = doc.links {
                    out.number(Field::Links, n);
                }
                out.text(Field::Masters, doc.masters.join(", "));
            }
        }
        "png" | "svg" => {
            out.text(Field::Renderer, Format::Drawio.name());
            if let Some(bytes) = embedded(&mut input) {
                if let Ok(text) = std::str::from_utf8(&bytes)
                    && text.trim_start().starts_with('<')
                {
                    xml_diagram(Format::Drawio, text, out);
                } else if let Ok(text) = percent_encoding::percent_decode(&bytes).decode_utf8() {
                    xml_diagram(Format::Drawio, &text, out);
                }
            }
        }
        _ => {}
    }
    Ok(())
}
fn embedded(input: &mut Input<'_>) -> Option<Vec<u8>> {
    if input.ext == "png" {
        clip_file_formats::png_text_field(input.file, b"mxfile", input.cancel)
    } else {
        let data = snapshot(input.file, 4 << 20).ok()?;
        let doc = xml(std::str::from_utf8(&data).ok()?)?;
        Some(doc.root_element().attribute("content")?.as_bytes().to_vec())
    }
}

fn xml(text: &str) -> Option<Document<'_>> {
    little_clip_core::xml_content::validate(text.as_bytes(), 100_000, 96).ok()?;
    Document::parse_with_options(
        text,
        roxmltree::ParsingOptions {
            nodes_limit: 100_000,
            allow_dtd: true,
            ..Default::default()
        },
    )
    .ok()
}
pub(super) fn xml_diagram(format: Format, text: &str, out: &mut Summary) {
    let Some(doc) = xml(text) else { return };
    match format {
        Format::Drawio => drawio(doc.root_element(), out),
        Format::Bpmn => bpmn(&doc, out),
        Format::Umlet => {
            let nodes = doc.descendants().filter(|n| n.has_tag_name("element"));
            let edges = nodes
                .clone()
                .filter(|n| {
                    n.children()
                        .any(|id| id.has_tag_name("id") && id.text() == Some("Relation"))
                })
                .count();
            graph(out, nodes.count() - edges, edges);
        }
        _ => {}
    }
}

fn bpmn(doc: &Document<'_>, out: &mut Summary) {
    let (mut nodes, mut edges, mut pools, mut pages) = (0, 0, 0, 0);
    for n in doc.descendants().filter(Node::is_element) {
        match n.tag_name().name() {
            "sequenceFlow" | "messageFlow" | "association" => edges += 1,
            "participant" => pools += 1,
            "BPMNDiagram" => pages += 1,
            "task" | "subProcess" | "callActivity" => nodes += 1,
            tag if ["Event", "Task", "Gateway"]
                .iter()
                .any(|suffix| tag.ends_with(suffix)) =>
            {
                nodes += 1
            }
            _ => {}
        }
    }
    if pages > 0 {
        out.number(Field::Pages, pages);
    }
    out.number(Field::Participants, pools);
    graph(out, nodes, edges);
}

#[derive(Default)]
struct Cells {
    nodes: usize,
    edges: usize,
    groups: usize,
}
impl Cells {
    fn count(&mut self, model: Node<'_, '_>) -> Option<()> {
        if !model.has_tag_name("mxGraphModel") {
            return None;
        }
        for cell in model.descendants().filter(|n| n.has_tag_name("mxCell")) {
            if cell.attribute("edge") == Some("1") {
                self.edges += 1;
            } else if cell.attribute("vertex") == Some("1") {
                self.nodes += 1;
                if cell.attribute("style").is_some_and(|s| {
                    s.split(';')
                        .any(|k| matches!(k, "group" | "swimlane" | "container=1"))
                }) {
                    self.groups += 1;
                }
            }
        }
        Some(())
    }
    fn page(&mut self, page: Node<'_, '_>, remaining: &mut usize) -> Option<()> {
        if let Some(model) = page.first_element_child() {
            return self.count(model);
        }
        let raw = clip_diagrams::diagram::drawio_source::decode_page(
            page.text()?.as_bytes(),
            *remaining as u64,
        )
        .ok()?;
        *remaining = remaining.checked_sub(raw.len())?;
        let doc = xml(std::str::from_utf8(&raw).ok()?)?;
        self.count(doc.root_element())
    }
}
fn drawio(root: Node<'_, '_>, out: &mut Summary) {
    let mut cells = Cells::default();
    let mut budget = 4 << 20;
    let mut pages = root.children().filter(|n| n.has_tag_name("diagram"));
    if root.has_tag_name("mxGraphModel") {
        out.number(Field::Pages, 1);
        cells.count(root);
    } else if root.has_tag_name("mxfile") {
        let n = pages.clone().count();
        out.number(Field::Pages, n);
        if n > 64 || pages.try_for_each(|p| cells.page(p, &mut budget)).is_none() {
            return;
        }
    } else {
        return;
    }
    graph(out, cells.nodes, cells.edges);
    out.number(Field::Subgraphs, cells.groups);
}
