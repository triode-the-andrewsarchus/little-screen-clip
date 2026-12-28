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

const C4_MERMAID: &str = example!("c4.mermaid");

fn mermaid_model(s: &str) -> Diagram {
    assert_eq!(language(Format::Mermaid, s), Some(C4));
    Diagram::read(C4, s).unwrap_or_else(|e| panic!("{e}\n{s}"))
}

#[test]
fn mermaid_c4_levels_share_addressable_shapes_and_typed_links() {
    for level in mermaid::LEVELS {
        let source = C4_MERMAID.replacen("C4Container", level, 1);
        let model = mermaid_model(&source);
        assert_eq!(model.elements.len(), 5);
        assert_eq!(model.links.len(), 3);
        assert_eq!(model.elements[1].parent, Some(4));
        assert!(model.elements[3].card(&source).shape == Shape::Storage);
        assert_eq!(model.links[0].to, 1);
        assert_eq!(model.native.as_ref().unwrap().level, level);
    }
    render(Format::Mermaid, C4_MERMAID);
}

#[test]
fn deployment_nodes_are_nested_scopes_and_blank_diagrams_can_gain_a_first_member() {
    let s = "C4Deployment\r\n";
    let mut diagram = mermaid_model(s);
    diagram.name = "Cluster".into();
    let (_, group) = diagram.add(s, None);
    let mut diagram = mermaid_model(&group);
    assert_eq!(diagram.elements[0].parent, Some(1));
    assert!(diagram.last_member(0));
    diagram.select(&group, Some(Pick::from(1)));
    diagram.draft.technology = "Pod".into();
    let typed = diagram.change_element(&group, 1);
    assert!(typed.contains(r#"$type="Pod""#));
    let mut diagram = mermaid_model(&typed);
    diagram.kind = "ContainerDb";
    diagram.name = "Metrics".into();
    diagram.target(Some(1));
    let (_, second) = diagram.add(&typed, Some(0));
    let model = mermaid_model(&second);
    assert!(!model.last_member(0));
    assert_eq!(model.elements[1].parent, Some(2));
    let flat = model.dissolve(&second, 2).unwrap();
    assert!(!flat.contains("Deployment_Node"));
    assert!(
        mermaid_model(&flat)
            .elements
            .iter()
            .all(|e| e.parent.is_none())
    );
    render(Format::Mermaid, &second);
}

#[test]
fn named_technology_and_alias_edits_preserve_styles_spacing_and_comment_text() {
    let s = r#"---
title: api
---
C4Component
  %% api
  Component(api, "API", $descr="Sales", $tags="public")
  ComponentDb(db, "Storage", "", "Records")
  Rel_D(api, db, "Reads", $techn="HTTP") %% api
  UpdateElementStyle(api, $bgColor="red")
  UpdateRelStyle(api, db, $textColor="blue")
"#
    .replace('\n', "\r\n");
    let mut diagram = mermaid_model(&s);
    diagram.select(&s, Some(0.into()));
    assert_eq!(diagram.draft.description, "Sales");
    diagram.draft.technology = "Rust".into();
    let named = diagram.change_element(&s, 0);
    assert_eq!(
        named,
        s.replace(r#"$tags="public""#, r#"$tags="public", $techn="Rust""#)
    );
    let mut diagram = mermaid_model(&named);
    diagram.select(&named, Some(0.into()));
    assert_eq!(diagram.draft.technology, "Rust");
    let native = diagram.native.as_mut().unwrap();
    native.alias = "sales".into();
    let renamed = native.rename(&named, "api").unwrap();
    assert_eq!(renamed, named.replace("(api,", "(sales,"));
    let mut diagram = mermaid_model(&renamed);
    diagram.select(&renamed, Some(1.into()));
    diagram.draft.technology = "Disk".into();
    let next = diagram.change_element(&renamed, 1);
    assert_eq!(
        next,
        renamed.replace(r#""", "Records""#, r#""Disk", "Records""#)
    );
    render(Format::Mermaid, &next);
}

#[test]
fn mermaid_c4_rejects_collapsed_relationships_and_missing_targets() {
    let mut diagram = mermaid_model(C4_MERMAID);
    diagram.relation = "Other".into();
    assert!(
        diagram
            .join(C4_MERMAID, 0, 1, &mut View::default())
            .is_none()
    );
    for statement in [
        r#"Rel(shopper, web, "Also")"#,
        r#"Rel(shopper, no_such_alias, "Missing")"#,
        r#"Person(shopper, "Duplicate")"#,
    ] {
        let source = format!("{C4_MERMAID}    {statement}\n");
        assert!(Diagram::read(C4, &source).is_err());
    }
}

#[test]
fn mermaid_dynamic_steps_move_with_comments_and_preserve_group_membership() {
    let source = C4_MERMAID
        .replace("C4Container", "C4Dynamic")
        .replace("\"Orders\")\n", "\"Orders\") %% step 1\n")
        .replace('\n', "\r\n");
    let diagram = mermaid_model(&source);
    assert!(diagram.native.as_ref().unwrap().dynamic());
    let edit = swap(&source, diagram.step_lines(&source, 0, 1).unwrap());
    assert!(edit.contains("    Rel(web, api, \"Submits\", \"HTTPS\")\r\n    Rel(shopper, web, \"Orders\") %% step 1\r\n"));
    let model = mermaid_model(&edit);
    assert_eq!(model.links[0].name, "Submits");
    assert_eq!(swap(&edit, model.step_lines(&edit, 1, 0).unwrap()), source);
    render(Format::Mermaid, &edit);
}

#[test]
fn retargeting_and_reversing_relationships_move_only_their_style_references() {
    let source = r#"C4Context
  Person(a, "Agent")
  System(b, "Billing")
  SystemQueue(c, "Jobs")
  Rel_Back(b, a, "Invoice", $techn="PDF")
  UpdateRelStyle(b, a, $lineColor="blue")
  BiRel(c, b, "Charges")
  UpdateRelStyle(c, b, $lineColor="black")
"#;
    let diagram = mermaid_model(source);
    assert!(diagram.links[0].wire(source).tips == [Tip::Arrow, Tip::Line]);
    assert!(diagram.links[1].wire(source).tips == [Tip::Arrow, Tip::Arrow]);
    assert!(diagram.redirect(source, 0, [2, 1]).is_none());
    assert!(diagram.redirect(source, 0, [1, 1]).is_none());
    let edit = diagram.redirect(source, 0, [0, 1]).unwrap();
    assert_eq!(edit, source.replace("(b, a,", "(a, b,"));
    let model = mermaid_model(&edit);
    assert_eq!(model.links[0].from, 0);
    let edit = model.redirect(&edit, 0, [0, 2]).unwrap();
    assert_eq!(edit, source.replace("(b, a,", "(a, c,"));
    render(Format::Mermaid, &edit);
}

#[test]
fn mermaid_boundaries_have_stable_aliases_and_block_dissolve_when_referenced() {
    let source = r#"C4Context
    Person(user, "Buyer")
    System_Boundary(team, "Orders")
    {
        System(api, "API")
    }
    Rel(user, team, "Calls")
"#;
    let mut diagram = mermaid_model(source);
    assert_eq!(diagram.links[0].to, 2);
    assert_eq!(diagram.elements[1].parent, Some(2));
    assert!(diagram.dissolve(source, 2).is_none());
    let data = diagram.native.as_mut().unwrap();
    data.alias = "group_two".into();
    let edit = data.rename(source, "team").unwrap();
    assert_eq!(edit, source.replace("team", "group_two"));
    assert_eq!(mermaid_model(&edit).links[0].to, 2);
    render(Format::Mermaid, &edit);
}

#[test]
fn mermaid_moves_honor_nesting_and_keep_all_edge_statements() {
    let s = C4_MERMAID;
    let mut diagram = mermaid_model(s);
    diagram.select(s, Some(0.into()));
    diagram.draft.parent = Some(4);
    let inside = diagram.move_to(s, 0).unwrap();
    let mut moved = mermaid_model(&inside);
    let id = moved
        .elements
        .iter()
        .position(|n| n.key() == "shopper")
        .unwrap();
    assert_eq!(moved.elements[id].parent, Some(4));
    moved.select(&inside, Some(id.into()));
    moved.draft.parent = None;
    let outside = moved.move_to(&inside, id).unwrap();
    assert!(
        outside.contains(
            "    Person(shopper, \"Shopper\", \"Places an order\")\n    Rel(shopper, web,"
        )
    );
    let graph = mermaid_model(&outside);
    assert_eq!(graph.links.len(), 3);
    assert!(graph.elements[graph.links[0].from].parent.is_none());
}

#[test]
fn indexed_dynamic_calls_keep_their_user_authored_index_during_reorders() {
    let s = r#"C4Dynamic
    Person(shopper, "Buyer")
    System(api, "Orders")
    SystemDb(db, "Files")
    RelIndex(10, shopper, api, "Creates", "HTTPS")
    RelIndex(20, api, db, "Stores", "SQL")
"#;
    let mut graph = mermaid_model(s);
    graph.select(s, Some(Pick::Link(0)));
    assert_eq!(graph.draft.technology, "HTTPS");
    graph.draft.name = "Places".into();
    let edited = graph.change_link(s, 0);
    assert_eq!(edited, s.replace("Creates", "Places"));
    let steps = swap(
        &edited,
        mermaid_model(&edited).step_lines(&edited, 0, 1).unwrap(),
    );
    assert!(steps.find("RelIndex(20, api").unwrap() < steps.find("RelIndex(10, shopper").unwrap());
    assert_eq!(mermaid_model(&steps).links[0].name, "Stores");
    render(Format::Mermaid, &steps);
}

#[test]
fn output_controls_preserve_directives_and_follow_native_c4_assignment_order() {
    let s = r##"C4Container
    Container(web, "Browser")
    ContainerDb(db, "Storage")
    Rel(web, db, "Loads", "SQL")
    UpdateLayoutConfig(2, 1) %% compact
    UpdateElementStyle(db, $fontColor="white", $bgColor="#1971c2")
    UpdateRelStyle(web, db, $lineColor="#123456", $offsetY="-20")
"##
    .replace('\n', "\r\n");
    let layout = mermaid_model(&s).native.unwrap().output;
    assert_eq!(layout.rows, [2, 1]);
    let rows = layout.set(
        &s,
        &Target::Layout,
        &[
            ("c4ShapeInRow", "1".into()),
            ("c4BoundaryInRow", "2".into()),
        ],
    );
    assert_eq!(rows, s.replace("Config(2, 1)", "Config(1, 2)"));
    let styles = mermaid_model(&rows).native.unwrap().output;
    assert_eq!(styles.rows, [1, 2]);
    let fill = styles.set(
        &rows,
        &Target::Element("db".into()),
        &[("bgColor", "#112233".into())],
    );
    assert_eq!(fill, rows.replace("#1971c2", "#112233"));
    let link = Target::Link("web".into(), "db".into());
    let data = mermaid_model(&fill).native.unwrap().output;
    let moved = data.set(
        &fill,
        &link,
        &[("offsetX", "24".into()), ("offsetY", "-27".into())],
    );
    assert_eq!(
        moved,
        fill.replace("-20", "-27") + "    UpdateRelStyle(web, db, $offsetX=\"24\")\r\n"
    );
    let graph = mermaid_model(&moved);
    let redir = graph.redirect(&moved, 0, [1, 0]).unwrap();
    assert_eq!(redir, moved.replace("web, db", "db, web"));
    let model = clip_diagrams::diagram::mermaid_source::parse(&redir).unwrap();
    let clip_diagrams::diagram::mermaid_source::Model::C4(model) = model else {
        panic!()
    };
    assert_eq!(model.shapes[1].bg_color.as_deref(), Some("#112233"));
    assert_eq!(model.rels[0].line_color.as_deref(), Some("#123456"));
    assert_eq!(model.layout.c4_shape_in_row, 1.);
    render(Format::Mermaid, &redir);
}

#[test]
fn styles_follow_dynamic_steps_and_removing_a_step_preserves_comments() {
    let s = r#"C4Dynamic
    Person(user, "User")
    System(a, "Service")
    System(b, "Store")
    Rel(user, a, "Calls") %% keep call note
    UpdateRelStyle(user, a, $lineColor="red") %% keep style note
    Rel(a, b, "Writes")
    UpdateRelStyle(a, b, $lineColor="green")
"#
    .replace('\n', "\r\n");
    let diagram = mermaid_model(&s);
    let edited = swap(&s, diagram.step_lines(&s, 0, 1).unwrap());
    assert!(edited.contains("UpdateRelStyle(a, b, $lineColor=\"green\")\r\n    Rel(user, a,"));
    let model = mermaid_model(&edited);
    assert_eq!(swap(&edited, model.step_lines(&edited, 1, 0).unwrap()), s);
    let rows = model.removable(&edited, Pick::Link(1)).unwrap();
    let removed = patches(
        &edited,
        rows.into_iter().map(|r| (r, String::new())).collect(),
    );
    assert!(removed.ends_with("    %% keep call note\r\n    %% keep style note\r\n"));
    let result = mermaid_model(&removed);
    assert_eq!(result.links.len(), 1);
    assert_eq!(result.links[0].name, "Writes");
    render(Format::Mermaid, &removed);
}

#[test]
fn trailing_comments_travel_with_their_element_and_survive_removal() {
    let s = format!(
        "{C4_MERMAID}    System(aux, \"Extra\") %% note\n    UpdateElementStyle(aux, $bgColor=\"blue\") %% color\n"
    );
    let mut diagram = mermaid_model(&s);
    diagram.select(&s, Some(4.into()));
    diagram.draft.parent = Some(5);
    let placed = diagram.move_to(&s, 4).unwrap();
    assert!(placed.contains("        System(aux, \"Extra\") %% note\n    }"));
    let graph = mermaid_model(&placed);
    let rows = graph.removable(&placed, 4.into()).unwrap();
    let removed = patches(
        &placed,
        rows.into_iter().map(|r| (r, String::new())).collect(),
    );
    assert_eq!(
        removed,
        C4_MERMAID.replace("    }\n", "        %% note\n    }\n") + "    %% color\n"
    );
    assert_eq!(mermaid_model(&removed).elements.len(), 5);
}

#[test]
fn blocked_edits_never_silently_move_style_ownership_or_erase_boundary_members() {
    let s = r#"C4Dynamic
    Person(a,"Buyer")
    System_Boundary(layer,"Layer") {
        System(b,"Orders")
        Rel(a,b,"Queries")
    }
    System(c,"Storage")
    Rel(b,c,"Stores")
"#;
    let mut model = mermaid_model(s);
    assert!(model.step_lines(s, 0, 1).is_none());
    assert!(model.removable(s, 1.into()).is_none());
    model.select(s, Some(1.into()));
    model.draft.parent = None;
    assert!(model.move_to(s, 1).is_err());
    let overridden = format!("{s}    UpdateElementStyle(a, $label=\"Changed\")\n");
    assert!(Diagram::read(C4, &overridden).is_err());
}

#[test]
fn every_offered_element_can_be_created_from_each_relevant_family() {
    for kind in mermaid::palette("C4Container") {
        let source = if mermaid::scope(kind) {
            "C4Deployment\n"
        } else {
            "C4Component\n"
        };
        let mut model = mermaid_model(source);
        model.kind = kind;
        let (id, next) = model.add(source, None);
        let graph = mermaid_model(&next);
        assert_eq!(
            graph.elements.iter().find(|n| n.key() == id).unwrap().kind,
            kind
        );
    }
}

#[test]
fn editable_boundary_types_and_connections_share_the_header_identity() {
    let mut graph = mermaid_model(C4_MERMAID);
    graph.select(C4_MERMAID, Some(4.into()));
    graph.draft.technology = "Retail".into();
    let tagged = graph.change_element(C4_MERMAID, 4);
    assert!(tagged.contains(r#"System_Boundary(store, "Store", $type="Retail")"#));
    let mut graph = mermaid_model(&tagged);
    graph.select(&tagged, Some(4.into()));
    assert_eq!(graph.draft.technology, "Retail");
    let joined = graph.join(&tagged, 0, 4, &mut View::default()).unwrap();
    assert!(joined.ends_with("    Rel(shopper, store, \"Uses\")\n"));
    assert!(mermaid_model(&joined).dissolve(&joined, 4).is_none());
    render(Format::Mermaid, &joined);
}

#[test]
fn realistic_context_and_nested_deployment_cover_native_shapes_and_priorities() {
    let s = r#"C4Context
  Person(admin, "Admin")
  Person(user, "User")
  System(sys, "Inventory")
  SystemDb(db, "Main DB")
  Rel(admin, sys, "Manages")
  Rel(user, sys, "Uses")
  Rel(sys, db, "Reads/Writes")
  Boundary(b0, "Services") {
    Container(api, "API")
    Container(worker, "Worker")
    Rel(api, worker, "Queues")
  }
"#;
    let graph = mermaid_model(s);
    assert_eq!(graph.elements[4].parent, Some(6));
    assert_eq!(graph.links[3].name, "Queues");
    let s = r#"C4Deployment
    Person_Ext(person, "Buyer")
    Deployment_Node(main, "US West", "Kubernetes", "Cluster") {
        Node_L(front, "Frontend", "Pod") {
            Container(ui, "UI", "nginx")
        }
        Node_R(back, "Backend", "Pod") {
            ContainerDb(db, "Storage", "SQLite")
        }
    }
    Rel_Right(person, ui, "Orders", "HTTPS")
    BiRel(ui, db, "Records", "SQL")
"#;
    let mut graph = mermaid_model(s);
    assert_eq!(graph.elements[1].parent, Some(4));
    assert_eq!(graph.elements[2].parent, Some(5));
    assert_eq!(graph.elements[5].parent, Some(3));
    assert!(
        !graph
            .destinations("Deployment_Node", Some(3))
            .contains(&Some(4))
    );
    graph.select(s, Some(3.into()));
    assert_eq!(graph.draft.technology, "Kubernetes");
    graph.draft.technology = "VM".into();
    let edit = graph.change_element(s, 3);
    assert_eq!(edit, s.replace("Kubernetes", "VM"));
    render(Format::Mermaid, &edit);
}

#[test]
fn ignored_forward_style_directives_stay_in_source() {
    for statement in [
        r#"UpdateElementStyle(shopper, $bgColor="blue")"#,
        r#"UpdateRelStyle(shopper, web, $lineColor="blue")"#,
    ] {
        let bad = C4_MERMAID.replace("    Person", &format!("    {statement}\n    Person"));
        assert!(Diagram::read(C4, &bad).is_err());
        let valid = format!("{C4_MERMAID}    {statement}\n");
        assert_eq!(mermaid_model(&valid).links.len(), 3);
    }
}

#[test]
fn plant_component_roles_and_decoration_keep_the_alias_and_surrounding_source() {
    let s = UML
        .replace(
            "[Browse] as browser",
            "[Browse] as browser <<front>> #d0ebff",
        )
        .replace('\n', "\r\n");
    let d = Diagram::read(Components, &s).unwrap();
    let n = &d.elements[2];
    let style = n.fields.decoration.as_ref().unwrap();
    assert_eq!(style.color(&s), "#d0ebff");
    assert_eq!(style.stereotype(&s), "front");
    let edit = style.change_role(&s, n, "database").unwrap();
    assert_eq!(edit, s.replace("[Browse]", "database \"Browse\""));
    let next = Diagram::read(Components, &edit).unwrap();
    assert_eq!(next.elements[2].id.as_deref(), Some("browser"));
    assert_eq!(next.links[0].to, 2);
    render(Plantuml, &edit);
    let edited = style.apply_stereotype(&s, n, "gateway");
    assert_eq!(edited, s.replace("<<front>>", "<<gateway>>"));
    let edited = style.apply_color(&s, n, "");
    assert_eq!(edited, s.replace(" #d0ebff", ""));
    let original = Diagram::read(Components, UML).unwrap();
    let n = &original.elements[2];
    let style = n.fields.decoration.as_ref().unwrap();
    let edited = style.apply_color(UML, n, "#d0ebff");
    assert_eq!(
        edited,
        UML.replace("[Browse] as browser", "[Browse] as browser #d0ebff")
    );
    render(Plantuml, &edited);

    let source = r#"@startuml
[api] as "HTTP endpoint"
[api] --> [db]
@enduml"#;
    let model = Diagram::read(Components, source).unwrap();
    let endpoint = &model.elements[0];
    assert_eq!(endpoint.key(), "[api]");
    assert!(endpoint.fields.decoration.as_ref().unwrap().role.is_none());
}

#[test]
fn use_case_presets_are_reversible_and_preserve_free_text() {
    let mut model = Diagram::read(UseCases, CASES).unwrap();
    model.style = "<<include>>";
    assert_eq!(
        model.link_text("Read", "Info"),
        "Read ..> Info : <<include>>"
    );
    let e = &model.links[2];
    assert_eq!(e.style(CASES, UseCases), "<<include>>");
    let extended = e.restyle(CASES, "<<extend>>", UseCases);
    assert_eq!(extended, CASES.replace("<<include>>", "<<extend>>"));
    render(Plantuml, &extended);
    let edit = e.restyle(CASES, "--", UseCases);
    assert_eq!(
        edit,
        CASES.replace("Read ..> Info : <<include>>", "Read -- Info")
    );
    let s = CASES.replace("<<include>>", "Only once");
    let model = Diagram::read(UseCases, &s).unwrap();
    let edit = model.links[2].restyle(&s, "<<extend>>", UseCases);
    assert_eq!(edit, s.replace("Only once", "<<extend>> Only once"));
    let again = Diagram::read(UseCases, &edit).unwrap();
    assert_eq!(again.links[2].restyle(&edit, "..>", UseCases), s);
}

#[test]
fn changing_a_reverse_arrow_preserves_visual_direction_and_retargets_authored_endpoints() {
    let source = UML.replace("reader --> browser", "browser <-- reader");
    let d = Diagram::read(Components, &source).unwrap();
    let e = &d.links[0];
    assert_eq!([e.from, e.to], [0, 2]);
    assert_eq!(
        e.restyle(&source, "..>", Components),
        source.replace("browser <-- reader", "reader ..> browser")
    );
    let change = d.redirect(&source, 0, [0, 3]).unwrap();
    assert_eq!(
        change,
        source.replace("browser <-- reader", "preview <-- reader")
    );
    render(Plantuml, &change);
    assert!(d.redirect(&source, 0, [0, 1]).is_none());
    assert!(d.redirect(&source, 0, [2, 3]).is_none());
}

#[test]
fn deployment_macros_and_named_c4_arguments_use_their_actual_roles_and_slots() {
    let s = "@startuml\n!include <C4/C4_Deployment>\nDeployment_Node(host, \"Server\", \"Linux\", \"Primary\") {\n  Container_Ext(web, \"Website\", $descr=\"Serves pages\", $techn=\"Rust\")\n}\n@enduml";
    let mut d = Diagram::read(C4, s).unwrap();
    assert!(d.palette.contains(&"Deployment_Node"));
    assert!(!d.palette.contains(&"Component"));
    assert!(d.accepts(Some(0), "Container"));
    assert_eq!(d.elements[1].parent, Some(0));
    d.select(s, Some(0.into()));
    assert_eq!(d.draft.technology, "Linux");
    d.select(s, Some(1.into()));
    assert_eq!(d.draft.description, "Serves pages");
    assert_eq!(d.draft.technology, "Rust");
    d.draft.description = "Downloads".into();
    let edit = d.change_element(s, 1);
    assert_eq!(edit, s.replace("Serves pages", "Downloads"));
    render(Plantuml, &edit);
}

#[test]
fn grouped_move_gestures_refuse_recursion_and_keep_member_identities() {
    let original = UML.replace(
        "package \"Files\" {",
        "package \"Files\" as files {\n    package \"Services\" as services {\n    }",
    );
    let mut d = Diagram::read(Components, &original).unwrap();
    assert!(!d.destinations("package", Some(1)).contains(&Some(2)));
    d.draft.parent = Some(2);
    assert!(d.move_to(&original, 1).is_err());
    let edit = d.move_to(&original, 3).unwrap();
    let d = Diagram::read(Components, &edit).unwrap();
    assert_eq!(d.elements[3].parent, Some(2));
    assert_eq!(d.links[0].to, 3);
    render(Plantuml, &edit);
}
