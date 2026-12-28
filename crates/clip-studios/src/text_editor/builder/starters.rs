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
    (Mermaid, "Order routing", example!("fulfillment.mermaid")),
    (Mermaid, "Mind map", example!("ideas.mermaid")),
    (Mermaid, "Field study", example!("field-study.mermaid")),
    (Mermaid, "XY chart", example!("reviews.mermaid")),
    (Mermaid, "Pie", example!("build-time.mermaid")),
    (Mermaid, "Quadrants", example!("priorities.mermaid")),
    (Mermaid, "Kanban", example!("sprint.mermaid")),
    (Mermaid, "Journey", example!("review.mermaid")),
    (Mermaid, "Timeline", example!("release.mermaid")),
    (Mermaid, "C4 model", example!("c4.mermaid")),
    (Mermaid, "Service topology", example!("services.mermaid")),
    (Mermaid, "Block diagram", example!("blocks.mermaid")),
    (Mermaid, "Energy flows", example!("energy.mermaid")),
    (
        Mermaid,
        "Product comparison",
        example!("comparison.mermaid"),
    ),
    (Mermaid, "Requirements", example!("requirements.mermaid")),
    (Mermaid, "Disk usage", example!("storage.mermaid")),
    (Mermaid, "Datagram", example!("datagram.mermaid")),
    (Mermaid, "Git history", example!("changes.mermaid")),
    (Mermaid, "Gantt", example!("build.mermaid")),
    (Mermaid, "Shift handoff", example!("shift-handoff.mermaid")),
    (
        Mermaid,
        "Spring release",
        example!("spring-release.mermaid"),
    ),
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
    (
        Mermaid,
        "Checkout classes",
        example!("checkout-classes.mermaid"),
    ),
    (
        Mermaid,
        "Checkout entities",
        example!("checkout-entities.mermaid"),
    ),
    (Plantuml, "Checkout model", example!("checkout-model.puml")),
    (Graphviz, "Pipeline", example!("pipeline.gv")),
    (Graphviz, "Decision", example!("decision.gv")),
    (Graphviz, "Network", example!("network.gv")),
    (Graphviz, "Delivery", example!("delivery.gv")),
    (D2, "Pipeline", example!("pipeline.d2")),
    (D2, "Groups", example!("portal.d2")),
    (D2, "Tables", example!("tables.d2")),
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
    (Tikz, "Radii", example!("gauges.tikz")),
    (Pikchr, "Flow", example!("pipeline.pikchr")),
    (Pikchr, "Batch", example!("batch.pikchr")),
    (Dbml, "Tables", example!("schema.dbml")),
    (Dbml, "Shared fields", example!("modern-schema.dbml")),
    (Erd, "People", example!("people.er")),
    (Nwdiag, "Service", example!("service.nwdiag")),
    (Packetdiag, "Header", example!("header.packetdiag")),
    (Packetdiag, "IPv4", example!("ipv4.packetdiag")),
    (Rackdiag, "Two racks", example!("lab.rackdiag")),
    (Rackdiag, "Server", example!("server.rackdiag")),
    (Bytefield, "Packet", example!("packet.bytefield")),
    (Symbolator, "Verilog", example!("module.symbolator.v")),
    (
        Symbolator,
        "Stream adapter",
        example!("stream.symbolator.v"),
    ),
    (Symbolator, "VHDL", example!("entity.symbolator.vhdl")),
    (
        Symbolator,
        "Audio interfaces",
        example!("codec.symbolator.vhdl"),
    ),
    (
        Symbolator,
        "VHDL component",
        example!("component.symbolator.vhdl"),
    ),
    (Vega, "Throughput", example!("native-vega.vega.json")),
    (Vega, "Area and line", example!("loads.vega.json")),
    (Vega, "Workshop hours", example!("workshop.vega.json")),
    (VegaLite, "Latency", example!("native-vega-lite.vl.json")),
    (VegaLite, "Scatter plot", example!("routes.vl.json")),
    (VegaLite, "Bars and targets", example!("orders.vl.json")),
    (VegaLite, "Forecast range", example!("weather-band.vl.json")),
    (Goat, "Pipeline", example!("pipeline.goat")),
    (Ditaa, "Pipeline", example!("pipeline.ditaa")),
    (Svgbob, "Pipeline", example!("pipeline.svgbob")),
    (Bpmn, "Order", example!("order.bpmn")),
    (Bpmn, "Dispatch", example!("dispatch.bpmn")),
    (Drawio, "Pipeline", example!("pipeline.drawio")),
    (Drawio, "Release and rollback", example!("release.drawio")),
    (Umlet, "Classes", example!("umlet/class-relations.uxf")),
    (
        Excalidraw,
        "Blank whiteboard",
        "{\"type\":\"excalidraw\",\"version\":2,\"elements\":[]}\n",
    ),
    (
        Excalidraw,
        "Connected shapes",
        example!("drawing.excalidraw"),
    ),
    (
        Excalidraw,
        "Publishing board",
        example!("publishing.excalidraw"),
    ),
    (Wavedrom, "Serial transfer", example!("spi.json5")),
    (
        Wavedrom,
        "Control register",
        example!("control-register.wavejson"),
    ),
    (Wavedrom, "Logic gates", example!("read-enable.wavejson")),
    (Wireviz, "Microphone", example!("mic.wireviz")),
    (Wireviz, "TRS insert", example!("insert.wireviz")),
    (Wireviz, "Sensor loom", example!("sensors.wireviz")),
    (Wireviz, "Peripheral power", example!("power.wireviz")),
];

mod formats;
pub use formats::diagram_format_popup;
mod gallery;
pub(in crate::text_editor) use gallery::Gallery;

pub(in crate::text_editor) fn available(format: Format) -> bool {
    STARTERS.iter().any(|&(f, _, _)| f == format)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn picker_previews_render_the_exact_starter_sources() {
        for &(f, name, s) in STARTERS {
            let preview = clip_diagrams::diagram::render_fixture(f, s, None)
                .unwrap_or_else(|err| panic!("{} {name}: {err}", f.name()));
            assert!(preview.width > 0 && preview.height > 0, "{name}");
        }
    }

    #[test]
    fn every_starter_has_a_matching_design_surface() {
        for &(f, name, s) in STARTERS {
            assert_eq!(
                STARTERS
                    .iter()
                    .filter(|(other, n, _)| *other == f && *n == name)
                    .count(),
                1,
                "ambiguous keyboard choice: {name}"
            );
            if title(f, s).is_some() {
                Design::parse(f, s).unwrap_or_else(|err| panic!("{}: {err}", f.name()));
            } else if f == Mermaid {
                little_clip_core::diagram::mermaid::Editable::parse(s)
                    .unwrap_or_else(|err| panic!("{name}: {err}"));
            } else {
                assert!(matches!(f, Wireviz | Excalidraw), "{name}");
            }
        }
    }
}
