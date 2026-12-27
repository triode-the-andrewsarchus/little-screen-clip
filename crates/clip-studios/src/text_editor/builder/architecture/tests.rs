use super::super::tests::render;
use super::*;
use Format::{Plantuml, Structurizr};

macro_rules! example {
    ($f:literal) => {
        include_str!(concat!("../../../../../../docs/examples/diagrams/", $f))
    };
}
const UML: &str = example!("components.puml");
const CASES: &str = example!("use-cases.puml");
const C4_INPUT: &str = example!("containers.puml");
const WORKSPACE: &str = example!("architecture.structurizr");

#[test]
fn routes_plantuml_families_without_treating_components_as_messages() {
    for (s, expected) in [
        (UML, Some(Components)),
        (CASES, Some(UseCases)),
        (C4_INPUT, Some(C4)),
        (
            "@startuml\nactor Alice\nAlice --> (Review)\n@enduml",
            Some(UseCases),
        ),
        (example!("sequence.puml"), None),
        (example!("recorder.puml"), None),
        (
            "@startuml\npackage web {\ninterface Store\n}\n@enduml",
            None,
        ),
    ] {
        assert_eq!(language(Plantuml, s), expected, "{s}");
    }
}

#[test]
fn full_and_shorthand_endpoints_preserve_aliases_arrows_and_groups() {
    for (s, kind) in [(UML, Components), (CASES, UseCases)] {
        let mut model = Diagram::read(kind, s).unwrap();
        assert_eq!(model.elements.len(), 5);
        assert_eq!(model.links.len(), 3);
        assert_eq!(model.elements[2].parent, Some(1));
        assert_eq!(model.omitted, 0);
        assert_eq!(model.links[0].from, 0);
        assert_eq!(model.links[0].to, 2);
        assert!(model.links[2].wire(s).dashed);
        model.select(s, Some(Pick::from(2)));
        model.draft.name = "Read document".into();
        let edited = model.change_element(s, 2);
        assert_eq!(
            edited,
            s.replacen(&model.elements[2].name, "Read document", 1)
        );
        render(Plantuml, &edited);
    }
    let shorthand = "@startuml\n[A] --> [B]\n[B] <.. [C] : Reads\n@enduml";
    let model = Diagram::read(Components, shorthand).unwrap();
    assert_eq!(model.elements.len(), 3);
    assert_eq!((model.links[1].from, model.links[1].to), (2, 1));
    assert_eq!(model.elements[2].name, "C");
}

#[test]
fn c4_macro_arguments_survive_edits_and_new_connections() {
    let s = &C4_INPUT.replace('\n', "\r\n");
    let mut model = Diagram::read(C4, s).unwrap();
    assert_eq!(model.elements.len(), 5);
    assert_eq!(model.links.len(), 3);
    assert!(model.elements[4].card(s).shape == Shape::Storage);
    model.select(s, Some(Pick::Link(1)));
    assert_eq!(model.draft.technology, "IPC");
    model.draft.technology = "Unix socket".into();
    let edited = model.change_link(s, 1);
    assert_eq!(edited, s.replace("\"IPC\"", "\"Unix socket\""));
    model.select(s, Some(Pick::from(3)));
    assert_eq!(model.draft.technology, "Rust");
    assert_eq!(model.draft.description, "Renders bounded previews");
    model.draft.description = "Reads and renders".into();
    let edited = model.change_element(s, 3);
    assert_eq!(
        edited,
        s.replace("Renders bounded previews", "Reads and renders")
    );
    let mut model = Diagram::read(C4, &edited).unwrap();
    model.kind = "ContainerQueue";
    model.name = "Jobs".into();
    model.parent = Some(1);
    let (_, added) = model.add(&edited, Some(2));
    let result = Diagram::read(C4, &added).unwrap();
    assert_eq!(result.elements[5].parent, Some(1));
    assert_eq!(result.links[3].to, 5);
    assert!(added.contains("\r\n  ContainerQueue(item1, \"Jobs\")\r\n}\r\n"));
    render(Plantuml, &added);
}

#[test]
fn missing_fields_use_the_argument_order_for_their_dialect() {
    let plant = "@startuml\n!include <C4/C4_Container>\nContainer(web, \"Web\")\n@enduml";
    let mut c4 = Diagram::read(C4, plant).unwrap();
    c4.select(plant, Some(Pick::from(0)));
    c4.draft.description = "Public".into();
    let edited = c4.change_element(plant, 0);
    assert!(edited.contains(r#"Container(web, "Web", "", "Public")"#));
    let s = &WORKSPACE.replace("\"Selects and inspects files\" \"Rust\"", "");
    let mut workspace = Diagram::read(Workspace, s).unwrap();
    workspace.select(s, Some(Pick::from(2)));
    workspace.draft.technology = "JS".into();
    let edited = workspace.change_element(s, 2);
    assert!(edited.contains(r#"container "Browser" "" "JS""#));
    render(Structurizr, &edited);
}

#[test]
fn workspace_creation_nests_the_first_container_and_links_at_model_level() {
    let s = example!("requests.structurizr");
    let mut model = Diagram::read(Workspace, s).unwrap();
    assert_eq!(model.links.len(), 1, "dynamic views are not model links");
    model.kind = "container";
    model.target(Some(1));
    model.name = "Browser".into();
    assert_eq!(model.parent, Some(1));
    let (id, added) = model.add(s, Some(0));
    let result = Diagram::read(Workspace, &added).unwrap();
    assert_eq!(result.elements[2].parent, Some(1));
    assert_eq!(result.links.len(), 2);
    assert!(added.contains(&format!(
        "\n        user -> {id} \"Uses\"\n    }}\n    views"
    )));
    assert!(added.ends_with(s.split_once("    views").unwrap().1));
    render(Structurizr, &added);
}

#[test]
fn workspace_properties_moves_and_deployment_references_are_not_flattened() {
    let s = &WORKSPACE.replace(
        "        reader -> browser",
        "        tools = softwareSystem \"Tools\"\n        reader -> browser",
    );
    let mut m = Diagram::read(Workspace, s).unwrap();
    assert_eq!(m.elements.len(), 5);
    m.select(s, Some(Pick::from(2)));
    assert_eq!(m.draft.technology, "Rust");
    assert_eq!(m.draft.description, "Selects and inspects files");
    m.draft.parent = Some(4);
    let edited = m.move_to(s, 2).unwrap();
    let m = Diagram::read(Workspace, &edited).unwrap();
    assert_eq!(m.elements[4].parent, Some(3));
    assert_eq!(m.links[0].to, 4);
    assert!(edited.ends_with(s.split_once("    views").unwrap().1));
    render(Structurizr, &edited);
    let deployment = Diagram::read(Workspace, example!("deployment.structurizr")).unwrap();
    assert_eq!(deployment.links.len(), 3);
    assert_eq!(
        deployment
            .elements
            .iter()
            .filter(|n| n.kind == "containerInstance")
            .count(),
        3
    );
}

#[test]
fn aliases_and_unlabeled_associations_do_not_change_the_endpoint_identity() {
    let s = "@startuml\nactor Alice\nusecase \"First\" as first\nAlice --> first\n@enduml";
    let mut m = Diagram::read(UseCases, s).unwrap();
    m.select(s, Some(Pick::from(0)));
    m.draft.name = "Alice Example".into();
    let edited = m.change_element(s, 0);
    assert_eq!(
        edited,
        s.replace("actor Alice", "actor \"Alice Example\" as Alice")
    );
    m.select(s, Some(Pick::Link(0)));
    m.draft.name = "Launch".into();
    let edited = m.change_link(s, 0);
    assert_eq!(edited, s.replace(" --> first", " --> first : Launch"));
    render(Plantuml, &edited);
}

#[test]
fn existing_simple_starters_still_add_and_link() {
    for (dialect, f, s) in [
        (Workspace, Structurizr, example!("stages.structurizr")),
        (C4, Plantuml, example!("architecture.puml")),
    ] {
        let mut model = Diagram::read(dialect, s).unwrap();
        assert_eq!(model.elements.len(), 2);
        model.name = "Review".into();
        let (_, added) = model.add(s, Some(0));
        let result = Diagram::read(dialect, &added).unwrap();
        assert_eq!(result.elements.len(), 3);
        assert_eq!(result.links.len(), 2);
        render(f, &added);
    }
}

#[test]
fn moving_a_c4_element_keeps_the_declaration_ahead_of_macro_uses() {
    let mut model = Diagram::read(C4, C4_INPUT).unwrap();
    model.select(C4_INPUT, Some(Pick::from(3)));
    model.draft.parent = None;
    let moved = model.move_to(C4_INPUT, 3).unwrap();
    assert!(moved.find("Container(worker").unwrap() < moved.find("Rel(reader").unwrap());
    render(Plantuml, &moved);
    let mut top = Diagram::read(C4, &moved).unwrap();
    let i = top
        .elements
        .iter()
        .position(|e| e.id.as_deref() == Some("worker"))
        .unwrap();
    assert_eq!(top.elements[i].parent, None);
    top.draft.parent = Some(1);
    let back = top.move_to(&moved, i).unwrap();
    render(Plantuml, &back);
}
