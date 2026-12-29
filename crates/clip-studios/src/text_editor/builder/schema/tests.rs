use super::*;
#[test]
fn nested_table_never_steals_the_parent_insertion_point() {
    assert!(Schema::parse(Format::Dbml, "Table one {\n  Table two {\n  }\n}").is_err());
}
#[test]
fn cards_insert_inside_the_right_scope() {
    for (f, s) in [
        (
            Format::Dbml,
            include_str!("../../../../../../docs/examples/diagrams/schema.dbml"),
        ),
        (
            Format::Erd,
            include_str!("../../../../../../docs/examples/diagrams/people.er"),
        ),
        (
            Format::Nwdiag,
            include_str!("../../../../../../docs/examples/diagrams/service.nwdiag"),
        ),
    ] {
        let mut cards = Schema::parse(f, s).unwrap();
        assert_eq!(cards.document.groups.len(), 2);
        cards.draft.name = "Extra".into();
        let added = cards.add(s);
        let cards = Schema::parse(f, &added).unwrap();
        let added = cards.add_member(&added, 2, "owner").unwrap();
        let cards = Schema::parse(f, &added).unwrap();
        assert_eq!(cards.document.groups[2].fields[1].name, "owner");
        super::super::tests::render(f, &cards.join(&added, row(2, 1), row(0, 0)).unwrap());
    }
}

use super::super::tests::render;

#[test]
fn existing_database_connections_retain_their_real_endpoints() {
    let s = include_str!("../../../../../../docs/examples/diagrams/schema.dbml");
    let mut schema = Schema::parse(Format::Dbml, s).unwrap();
    let edge = &schema.document.links[0];
    assert_eq!(edge.from, row(1, 1));
    assert_eq!(edge.to, row(0, 0));
    assert_eq!(edge.style, ">");
    let erased = replace(s, edge.remove.clone().unwrap(), "");
    assert_eq!(erased, s.replace("[ref: > users.id]", ""));
    schema.select(s, Some(Pick::Port(row(1, 2))));
    schema.draft.kind = "text".into();
    let changed = schema.revise_member(s, row(1, 2)).unwrap();
    assert_eq!(changed, s.replace("title varchar", "title text"));
    render(Format::Dbml, &changed);
    let draft = Schema::parse(Format::Dbml, &erased).unwrap();
    let next = draft.join(&erased, row(1, 1), row(0, 0)).unwrap();
    let draft = Schema::parse(Format::Dbml, &next).unwrap();
    let line = draft.document.links[0].remove.clone().unwrap();
    assert_eq!(replace(&next, line, ""), erased);
    render(Format::Dbml, &next);
}

#[test]
fn records_and_partials_are_visible_and_shared_definitions_are_not_mutated() {
    let s = include_str!("../../../../../../docs/examples/diagrams/modern-schema.dbml");
    let s = format!("\u{feff}{}", s.replace('\n', "\r\n"));
    let schema = Schema::parse(Format::Dbml, &s).unwrap();
    let edge = &schema.document.links[0];
    assert_eq!(edge.style, ">?");
    assert_eq!(edge.to, row(0, 0));
    let field = schema.member(edge.to).unwrap();
    assert!(field.inherited && field.typed.is_none() && field.remove.is_none());
    assert!(schema.add_member(&s, 0, "bad").is_none());
    assert_eq!(schema.member(row(0, 2)).unwrap().kind, "varchar(100)");
    let edited = replace(&s, edge.token.clone().unwrap(), ">");
    assert_eq!(edited, s.replace(">? users.id", "> users.id"));
    render(Format::Dbml, &edited);
}
#[test]
fn network_addresses_and_shared_hosts() {
    let s = include_str!("../../../../../../docs/examples/diagrams/service.nwdiag");
    let mut schema = Schema::parse(Format::Nwdiag, s).unwrap();
    assert_eq!(schema.document.links.len(), 1);
    schema.select(s, Some(Pick::Port(row(0, 1))));
    schema.draft.host_address = "192.0.2.42".into();
    let next = schema.revise_member(s, row(0, 1)).unwrap();
    assert_eq!(next, s.replace("192.0.2.20", "192.0.2.42"));
    assert!(schema.join(s, row(1, 0), 0.into()).is_err());
    let shared = schema.join(s, row(0, 0), 1.into()).unwrap();
    assert_eq!(
        Schema::parse(Format::Nwdiag, &shared)
            .unwrap()
            .document
            .links
            .len(),
        2
    );
    render(Format::Nwdiag, &shared);
}
#[test]
fn declarations_and_members_roundtrip_with_renderer() {
    for (format, s) in [
        (
            Format::Mermaid,
            "classDiagram\n    class Customer {\n        +String name\n    }\n    Customer --> Order : places\n",
        ),
        (
            Format::Mermaid,
            "erDiagram\n    CUSTOMER ||--o{ ORDER : places\n",
        ),
        (
            Format::Plantuml,
            "@startuml\nclass Person {\n  +name: String\n}\nclass Address\nPerson --> Address : lives at\n@enduml\n",
        ),
        (
            Format::Nomnoml,
            include_str!("../../../../../../docs/examples/diagrams/pipeline.nomnoml"),
        ),
    ] {
        let mut schema = Schema::parse(format, s).unwrap();
        assert!(schema.document.groups.len() >= 2);
        assert_eq!(
            schema.document.links.len(),
            schema.document.groups.len() - 1,
            "{s}"
        );
        schema.draft.method = schema.language.class();
        let next = schema.add_member(s, 1, "process").unwrap();
        let mut schema = Schema::parse(format, &next).unwrap();
        assert!(
            schema.document.groups[1]
                .fields
                .iter()
                .any(|f| f.name.contains("process")),
            "{next}"
        );
        schema.draft.name = "Review".into();
        let added = schema.add(&next);
        let draft = Schema::parse(format, &added).unwrap();
        let connected = draft
            .join(&added, 0.into(), (draft.document.groups.len() - 1).into())
            .unwrap();
        render(format, &connected);
    }
}

#[test]
fn simple_identifiers_exclude_types_parameters_and_method_visibility() {
    let s = "classDiagram\r\n    class Customer {\r\n        +String name\r\n        -order(int count) Order\r\n    }\r\n    Customer : +getName() String\r\n";
    let diagram = Schema::parse(Format::Mermaid, s).unwrap();
    for (index, token) in ["name", "order", "getName"].iter().enumerate() {
        let range = diagram
            .member(row(0, index))
            .unwrap()
            .identifier
            .clone()
            .unwrap();
        assert_eq!(&s[range.clone()], *token);
        let next = replace(s, range, "revised");
        assert_eq!(next, s.replacen(token, "revised", 1));
        render(Format::Mermaid, &next);
    }
}

#[test]
fn new_link_choices_produce_drawable_source() {
    for (format, s) in [
        (Format::Mermaid, "classDiagram\nclass A\nclass B\n"),
        (Format::Plantuml, "@startuml\nclass A\nclass B\n@enduml\n"),
        (
            Format::Mermaid,
            "erDiagram\nA {\n  string id PK\n}\nB {\n  string id PK\n}\n",
        ),
        (Format::Nomnoml, "[A]\n[B]\n"),
        (Format::Erd, "[A]\n*id\n[B]\n*id\n"),
        (
            Format::Dbml,
            "Table a {\n  id int [pk]\n}\nTable b {\n  id int [pk]\n}\n",
        ),
    ] {
        let mut schema = Schema::parse(format, s).unwrap();
        for &(_, op) in schema.language.relations() {
            schema.draft.style = op.into();
            let next = schema.join(s, row(0, 0), row(1, 0)).unwrap();
            let result = Schema::parse(format, &next).unwrap_or_else(|e| panic!("{next}\n{e}"));
            assert_eq!(result.document.links.len(), 1, "{format:?} {next}");
            assert_eq!(result.document.links[0].style, op);
            render(format, &next);
        }
    }
}
mod data;
mod links;
mod members;
mod session;
