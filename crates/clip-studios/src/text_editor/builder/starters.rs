//! The same native sources shown in the guides, offered only on empty drafts.
use super::*;
use Format::*;
macro_rules! example {
    ($file:literal) => {
        include_str!(concat!("../../../../../docs/examples/diagrams/", $file))
    };
}
const STARTERS: &[(Format, &str, &str)] = &[
    (Mermaid, "Flowchart", example!("mermaid-editor.mermaid")),
    (Mermaid, "Mind map", example!("ideas.mermaid")),
    (Mermaid, "XY chart", example!("reviews.mermaid")),
    (Mermaid, "Pie", example!("build-time.mermaid")),
    (Mermaid, "Quadrants", example!("priorities.mermaid")),
    (Mermaid, "Kanban", example!("sprint.mermaid")),
    (Mermaid, "Journey", example!("review.mermaid")),
    (Mermaid, "Timeline", example!("release.mermaid")),
    (Mermaid, "Git history", example!("changes.mermaid")),
    (Mermaid, "Gantt", example!("build.mermaid")),
    (Mermaid, "States", example!("recorder.mermaid")),
    (Plantuml, "Activity", example!("activity.puml")),
    (Plantuml, "States", example!("recorder.puml")),
    (Mermaid, "Sequence", example!("dispatch.mermaid")),
    (
        Mermaid,
        "Classes",
        "classDiagram\n    class Customer {\n        +String name\n        +placeOrder() Order\n    }\n    class Order {\n        +int total\n    }\n    Customer --> Order : places\n",
    ),
    (
        Mermaid,
        "Entities",
        "erDiagram\n    CUSTOMER {\n        string id PK\n        string name\n    }\n    ORDER {\n        string id PK\n        string customer_id FK\n    }\n    CUSTOMER ||--o{ ORDER : places\n",
    ),
    (
        Plantuml,
        "Classes",
        "@startuml\nclass Person {\n  +name: String\n}\nclass Address\nPerson --> Address : lives at\n@enduml\n",
    ),
    (Graphviz, "Pipeline", example!("pipeline.gv")),
    (D2, "Pipeline", example!("pipeline.d2")),
    (Lini, "Pipeline", example!("pipeline.lini")),
    (Lini, "Groups", example!("workbench.lini")),
    (Nomnoml, "Pipeline", example!("pipeline.nomnoml")),
    (Blockdiag, "Pipeline", example!("pipeline.blockdiag")),
    (Actdiag, "Review", example!("review.actdiag")),
    (Plantuml, "Sequence", example!("sequence.puml")),
    (Plantuml, "C4", example!("architecture.puml")),
    (Plantuml, "Components", example!("components.puml")),
    (Plantuml, "Use cases", example!("use-cases.puml")),
    (Plantuml, "Containers", example!("containers.puml")),
    (Structurizr, "System", example!("architecture.structurizr")),
    (Seqdiag, "Request", example!("request.seqdiag")),
    (Seqdiag, "Nested calls", example!("orders.seqdiag")),
    (Structurizr, "Work stages", example!("stages.structurizr")),
    (Tikz, "Pipeline", example!("native-tikz.tikz")),
    (Pikchr, "Flow", example!("pipeline.pikchr")),
    (Pikchr, "Batch", example!("batch.pikchr")),
    (Dbml, "Tables", example!("schema.dbml")),
    (Erd, "People", example!("people.er")),
    (Nwdiag, "Service", example!("service.nwdiag")),
    (Packetdiag, "Header", example!("header.packetdiag")),
    (Packetdiag, "IPv4", example!("ipv4.packetdiag")),
    (Rackdiag, "Two racks", example!("lab.rackdiag")),
    (Rackdiag, "Server", example!("server.rackdiag")),
    (Bytefield, "Packet", example!("packet.bytefield")),
    (Symbolator, "Verilog", example!("module.symbolator.v")),
    (Symbolator, "VHDL", example!("entity.symbolator.vhdl")),
    (
        Symbolator,
        "VHDL component",
        example!("component.symbolator.vhdl"),
    ),
    (Vega, "Throughput", example!("native-vega.vega.json")),
    (VegaLite, "Latency", example!("native-vega-lite.vl.json")),
    (Goat, "Pipeline", example!("pipeline.goat")),
    (Ditaa, "Pipeline", example!("pipeline.ditaa")),
    (Svgbob, "Pipeline", example!("pipeline.svgbob")),
    (Bpmn, "Order", example!("order.bpmn")),
    (Drawio, "Pipeline", example!("pipeline.drawio")),
    (Umlet, "Classes", example!("umlet/class-relations.uxf")),
    (Excalidraw, "Whiteboard", example!("drawing.excalidraw")),
    (Wavedrom, "Serial transfer", example!("spi.json5")),
    (
        Wavedrom,
        "Control register",
        example!("control-register.wavejson"),
    ),
    (Wavedrom, "Logic gates", example!("read-enable.wavejson")),
    (Wireviz, "Microphone", example!("mic.wireviz")),
];

pub(in crate::text_editor) fn choose(ui: &mut Ui, f: Format, p: &AppPalette) -> Option<String> {
    let mut draft = None;
    ui.horizontal_wrapped(|ui| {
        ui.label("Start from an example");
        for &(_, name, s) in STARTERS.iter().filter(|&&(format, _, _)| format == f) {
            if action(ui, p, name, true) {
                draft = Some(s.to_owned());
            }
        }
    });
    draft
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_starter_has_a_matching_design_surface() {
        for &(f, _, s) in STARTERS {
            if title(f, s).is_some() {
                Design::parse(f, s).unwrap_or_else(|err| panic!("{}: {err}", f.name()));
            } else {
                assert!(matches!(f, Mermaid | Wireviz | Excalidraw));
            }
        }
    }
}
