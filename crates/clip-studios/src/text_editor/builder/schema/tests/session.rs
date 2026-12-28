use super::*;

#[test]
fn only_the_complete_isolated_declaration_can_be_removed() {
    for (format, s) in [
        (Format::Dbml, "Table existing {\n  id int [pk]\n}\n"),
        (Format::Erd, "[Existing]\n*id\n"),
        (
            Format::Nwdiag,
            "nwdiag {\n  network existing {\n    laptop;\n  }\n}\n",
        ),
        (Format::Mermaid, "classDiagram\n    class Existing\n"),
        (
            Format::Mermaid,
            "erDiagram\n    Existing {\n        string id PK\n    }\n",
        ),
        (Format::Plantuml, "@startuml\nclass Existing\n@enduml\n"),
        (Format::Nomnoml, "[Existing|name]\n"),
    ] {
        let mut before = Schema::parse(format, s).unwrap();
        assert!(before.document.groups[0].declaration.is_none());
        before.draft.name = "Scratch".into();
        let added = before.new_group(s).unwrap();
        let after = Schema::parse(format, &added).unwrap();
        let id = after.document.index("Scratch").unwrap();
        let declared = &after.document.groups[id].declaration;
        let span = declared
            .clone()
            .unwrap_or_else(|| panic!("Missing span for {added}"));
        assert_eq!(replace(&added, span, ""), s, "{added}");
        render(format, s);
    }
}

#[test]
fn dependent_types_comments_and_partial_references_protect_declarations() {
    let s = "classDiagram\n    class A {\n        +create() B\n    }\n    class B\n    class C {\n        %% keep this note\n        +count\n    }\n    class D\n    D : +method()\n    class E\n    E --> A\n";
    let m = Schema::parse(Format::Mermaid, s).unwrap();
    for g in &m.document.groups {
        assert!(g.declaration.is_none(), "{}", g.key);
    }
    let db = include_str!("../../../../../../../docs/examples/diagrams/modern-schema.dbml");
    let m = Schema::parse(Format::Dbml, db).unwrap();
    assert!(m.document.groups.iter().all(|g| g.declaration.is_none()));
}

#[test]
fn arranging_uses_names_across_accepted_edits_and_resets_on_source_replacement() {
    let s = "classDiagram\nclass A\nclass B\nclass C\n";
    let mut before = Schema::parse(Format::Mermaid, s).unwrap();
    let id = before.document.index("B").unwrap();
    before.select(s, Some(id.into()));
    let pin = Pos2::new(1000., 777.);
    before.layout.positions.insert("B".into(), pin);
    before
        .layout
        .positions
        .insert("C".into(), Pos2::new(1100., 790.));
    before.draft.name = "Renamed".into();
    let next = before.revise_group(s, id).unwrap();
    let mut after = Schema::parse(Format::Mermaid, &next).unwrap();
    assert!(after.layout.positions.is_empty());
    after.after_edit(&before);
    assert_eq!(after.layout.positions.get("Renamed"), Some(&pin));
    assert!(!after.layout.positions.contains_key("B"));
    let bounds = |key: &str| {
        after
            .board
            .card_rect(after.document.index(key).unwrap())
            .unwrap()
    };
    assert!(!bounds("Renamed").intersects(bounds("C")));
    let mut replacement = Schema::parse(Format::Mermaid, "erDiagram\nB ||--o{ C : has\n").unwrap();
    replacement.after_edit(&before);
    assert!(replacement.layout.positions.is_empty());
}

#[test]
fn cancelling_a_pick_keeps_the_pending_connection_then_returns_to_the_original_row() {
    let s = include_str!("../../../../../../../docs/examples/diagrams/schema.dbml");
    let mut m = Schema::parse(Format::Dbml, s).unwrap();
    m.select(s, Some(Pick::Port(row(1, 2))));
    m.begin(Mode::AddLink);
    assert_eq!(m.draft.targets, [Some(row(1, 2)), None]);
    m.choosing = Some(1);
    m.cancel();
    assert_eq!(m.mode, Mode::AddLink);
    assert_eq!(m.choosing, None);
    assert!(m.owns_escape());
    m.cancel();
    assert_eq!(m.mode, Mode::Inspect);
    assert!(!m.owns_escape());
    assert_eq!(m.draft.member, "title");
    assert_eq!(m.draft.column.value, "draft");
}
#[test]
fn a_property_inserted_before_a_method_receives_focus_after_reindexing() {
    let s = "[Cart|+lines|+total()]\n";
    let mut m = Schema::parse(Format::Nomnoml, s).unwrap();
    m.begin(Mode::AddMember(0));
    m.draft.member = "customer".into();
    let next = m.new_member(s, 0).unwrap();
    let mut revised = Schema::parse(Format::Nomnoml, &next).unwrap();
    let mut view = View::default();
    view.focus = Some("#customer:Cart".into());
    revised.restore(&next, &mut view);
    assert_eq!(revised.board.selected, Some(Pick::Port(row(0, 1))));
    assert_eq!(revised.draft.member, "customer");
    assert!(!revised.draft.method);
}
