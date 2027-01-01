//! Index authored structure only. No layout, macro expansion, rendering,
//! resource loading or native renderer subprocesses on the metadata queue.
mod packages;
mod source;

use super::{Field, Input, Summary, snapshot};
use little_clip_core::diagram::{self, Format};

pub(super) fn read(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    match input.ext {
        "xmind" | "vdx" | "vsdx" | "vsd" | "png" | "svg" => return packages::inspect(input, out),
        _ => {}
    }
    let path = &input.entry.path;
    let explicit = Format::from_path(path);
    let limit = if matches!(explicit, Some(Format::Excalidraw | Format::Drawio)) {
        diagram::MAX_DRAWING_SOURCE_BYTES
    } else {
        256 << 10
    };
    let bytes = snapshot(input.file, limit).ok();
    let raw = bytes
        .as_deref()
        .and_then(|b| std::str::from_utf8(b).ok())
        .map(|s| s.trim_start_matches('\u{feff}'));
    let Some(format) = raw
        .and_then(|s| Format::from_source_path(path, s))
        .or(explicit)
    else {
        return Ok(());
    };
    out.text(Field::Renderer, format.name());
    out.text(Field::DiagramFamily, family(format));
    if let Some(source) = raw {
        inspect(format, source, out);
    }
    Ok(())
}
fn inspect(format: Format, source: &str, out: &mut Summary) {
    match format {
        Format::Mermaid => mermaid(source, out),
        Format::Dbml => dbml(source, out),
        Format::Erd => {
            if let Ok(doc) = diagram::erd::parse(source) {
                out.number(Field::Entities, doc.entities.len());
                graph(out, doc.entities.len(), doc.relations.len());
            }
        }
        Format::Wavedrom => {
            if let Ok(value) = diagram::wavejson::parse(source)
                && value.get("signal").is_some()
            {
                out.number(
                    Field::Signals,
                    diagram::wavejson::signal_lanes(&value)
                        .filter(|lane| lane.get("wave").is_some())
                        .count(),
                );
            }
        }
        Format::Wireviz => {
            if let Ok(h) = diagram::wireviz::preview(source) {
                out.number(Field::Cables, h.cables.len());
                out.number(Field::Connectors, h.connectors.len());
                out.number(Field::Links, h.links.len());
            }
        }
        Format::Excalidraw => drawing(source, out),
        Format::Drawio | Format::Bpmn | Format::Umlet => packages::xml_diagram(format, source, out),
        _ => source::inspect(format, source, out),
    }
}

fn family(format: Format) -> &'static str {
    use Format::*;
    match format {
        Dbml | Erd => "Entity relationship",
        Wavedrom => "Timing",
        Wireviz => "Wiring",
        Excalidraw => "Whiteboard",
        Seqdiag => "Sequence",
        Graphviz | D2 => "Graph",
        Nomnoml | Umlet => "UML",
        Bpmn => "Business process",
        Nwdiag | Actdiag | Blockdiag | Rackdiag | Packetdiag | Bytefield => {
            source::block_family(format)
        }
        Vega | VegaLite => "Chart",
        Structurizr => "Architecture",
        Symbolator => "HDL symbol",
        _ => "",
    }
}
fn graph(out: &mut Summary, nodes: usize, links: usize) {
    out.number(Field::Nodes, nodes);
    out.number(Field::Links, links);
}

fn dbml(source: &str, out: &mut Summary) {
    use clip_diagrams::diagram::dbml_source;
    if let Ok(model) = dbml_source::parse(source) {
        out.number(Field::Tables, model.tables().len());
        out.number(Field::Subgraphs, model.table_groups().len());
        if let Ok(pairs) = dbml_source::references(&model) {
            out.number(Field::Links, pairs.len());
        }
    }
}

fn drawing(source: &str, out: &mut Summary) {
    use diagram::drawing::{Kind, Scene};
    let Ok(scene) = Scene::parse(source) else {
        return;
    };
    out.number(Field::Elements, scene.items.len());
    let count = |kind| scene.items.iter().filter(|e| e.kind == kind).count();
    out.number(Field::Strokes, count(Kind::Freedraw));
    out.number(Field::Links, count(Kind::Arrow));
    out.number(
        Field::Subgraphs,
        scene
            .items
            .iter()
            .filter_map(|e| e.group.as_deref())
            .collect::<std::collections::HashSet<_>>()
            .len(),
    );
}

fn mermaid(source: &str, out: &mut Summary) {
    use clip_diagrams::diagram::mermaid_source::{self, Model};
    if let Some(header) = diagram::mermaid::header(source, 256) {
        out.text(Field::DiagramFamily, header.family);
    }
    match mermaid_source::parse(source) {
        Ok(Model::Flowchart(flow)) => {
            graph(out, flow.nodes.len(), flow.edges.len());
            out.number(Field::Subgraphs, flow.subgraphs.len());
            if let Some(dir) = flow.direction {
                out.text(Field::LayoutDirection, dir);
            }
        }
        Ok(Model::Sequence(seq)) => {
            out.number(Field::Participants, seq.actors.len());
            out.number(
                Field::Links,
                seq.messages
                    .iter()
                    .filter(|m| m.from.is_some() && m.to.is_some())
                    .count(),
            );
            out.number(Field::Subgraphs, seq.boxes.len());
        }
        Ok(Model::Er(er)) => {
            out.number(Field::Entities, er.entities.len());
            out.number(Field::Links, er.relationships.len());
            out.number(Field::Subgraphs, er.subgraphs.len());
            out.text(Field::LayoutDirection, er.direction);
        }
        Ok(Model::Class(model)) => {
            graph(out, model.classes.len(), model.relations.len());
            out.text(Field::LayoutDirection, model.direction);
        }
        _ => {}
    }
}
