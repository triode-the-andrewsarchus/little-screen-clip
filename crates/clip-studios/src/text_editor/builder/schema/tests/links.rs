use super::*;

fn relationship(format: Format, s: &str) -> Schema {
    let mut m = Schema::parse(format, s).unwrap();
    m.select(s, Some(Pick::Link(0)));
    m
}

#[test]
fn uml_ends_labels_and_multiplicities_have_separate_ranges() {
    for (format, start, end) in [
        (Format::Mermaid, "classDiagram\n", ""),
        (Format::Plantuml, "@startuml\n", "@enduml\n"),
    ] {
        let s =
            format!("{start}class A\nclass B\nclass C\nA \"1\" --> \"0..*\" B : contains\n{end}");
        let mut m = relationship(format, &s);
        assert_eq!(m.draft.values, ["1", "0..*"]);
        assert_eq!(m.draft.label, "contains");
        m.draft.targets[1] = Some(m.document.index("C").unwrap().into());
        m.draft.label = "owns".into();
        m.draft.style = "o--".into();
        m.draft.values = ["0..1".into(), String::new()];
        let next = m.revise_link(&s, 0).unwrap();
        assert_eq!(
            next,
            s.replace(r#""1" --> "0..*" B : contains"#, r#""0..1" o-- C : owns"#)
        );
        let mut m = relationship(format, &next);
        m.draft.label.clear();
        m.draft.values[1] = "1..*".into();
        let edited = m.revise_link(&next, 0).unwrap();
        assert_eq!(edited, next.replace("C : owns", r#""1..*" C"#));
        render(format, &edited);
    }
}

#[test]
fn a_label_and_a_new_operator_do_not_replace_inline_erd_options() {
    let s = "[A]\n*id\n[B]\n*id\nA *--1 B {color: \"red\"}\n";
    let mut m = relationship(Format::Erd, s);
    m.draft.style = "?--1".into();
    m.draft.label = "belongs to".into();
    let next = m.revise_link(s, 0).unwrap();
    assert_eq!(
        next,
        s.replace("*--1 B {", "?--1 B {label: \"belongs to\", ")
    );
    render(Format::Erd, &next);
}

#[test]
fn quoted_implicit_entities_keep_their_identity() {
    let s = "erDiagram\n    \"ORDER ITEM\" ||--o{ SKU : \"is for\"\n";
    let mut m = relationship(Format::Mermaid, s);
    m.draft.targets.swap(0, 1);
    m.draft.style = "|o..|{".into();
    m.draft.label = "includes".into();
    let next = m.revise_link(s, 0).unwrap();
    assert_eq!(
        next,
        "erDiagram\n    SKU |o..|{ \"ORDER ITEM\" : \"includes\"\n"
    );
    render(Format::Mermaid, &next);
}

#[test]
fn removing_an_edge_preserves_the_implicit_classes() {
    let s = "classDiagram\n    A --> B : sends\n";
    let m = relationship(Format::Mermaid, s);
    let next = m.remove_link(s, 0).unwrap();
    assert_eq!(next, "classDiagram\n    class A\n    class B\n");
    render(Format::Mermaid, &next);
}
#[test]
fn new_nomnoml_roles_are_inside_the_connection_not_the_class_body() {
    let s = "[Buyer|+buy()] -> [Account]\n";
    let mut m = relationship(Format::Nomnoml, s);
    m.draft.values = ["owner".into(), "wallet".into()];
    let next = m.revise_link(s, 0).unwrap();
    assert_eq!(next, s.replace("->", "owner -> wallet"));
    let parsed = relationship(Format::Nomnoml, &next);
    assert_eq!(parsed.draft.values, ["owner", "wallet"]);
    assert!(parsed.document.links[0].targets[0].is_none());
    render(Format::Nomnoml, &next);
}
#[test]
fn detaching_a_nomnoml_link_never_discards_inline_class_members() {
    let s = "[Author|+write()] -> [Draft|title] -> [Proof]\n";
    let m = relationship(Format::Nomnoml, s);
    let next = m.remove_link(s, 0).unwrap();
    assert_eq!(next, "[Author|+write()]\n[Draft|title] -> [Proof]\n");
    render(Format::Nomnoml, &next);
}
#[test]
fn inverse_associations_are_distinct_but_default_er_roles_match() {
    let s = "classDiagram\n    class A\n    class B\n    A --> B\n";
    let model = Schema::parse(Format::Mermaid, s).unwrap();
    assert!(model.join(s, 0.into(), 1.into()).is_err());
    let both = model.join(s, 1.into(), 0.into()).unwrap();
    assert_eq!(both, format!("{s}    B --> A\n"));
    render(Format::Mermaid, &both);
    let s = "erDiagram\n    A ||--o{ B : \"has\"\n";
    let model = Schema::parse(Format::Mermaid, s).unwrap();
    assert!(model.join(s, 0.into(), 1.into()).is_err());
}

#[test]
fn reconnecting_retains_the_unreferenced_card_and_its_quoted_name() {
    for (f, source, old, new, declaration) in [
        (
            Format::Mermaid,
            "classDiagram\n    class C\n    A --> B : sends\n",
            "B",
            "C",
            "    class B\n",
        ),
        (
            Format::Plantuml,
            "@startuml\nclass C\nA --> B : sends\n@enduml\n",
            "B",
            "C",
            "class B\n",
        ),
        (
            Format::Mermaid,
            "erDiagram\r\n    CUSTOMER\r\n    ORDER ||--o{ \"ORDER ITEM\" : owns\r\n",
            "\"ORDER ITEM\"",
            "CUSTOMER",
            "    \"ORDER ITEM\"\r\n",
        ),
    ] {
        let mut m = relationship(f, source);
        let dest = m.document.index(new).unwrap();
        m.draft.targets[1] = Some(dest.into());
        let result = m.revise_link(source, 0).unwrap();
        assert!(result.contains(declaration), "{result}");
        let again = relationship(f, &result);
        assert_eq!(again.document.groups.len(), 3, "{result}");
        assert_eq!(
            again.document.groups[again.document.links[0].to.node].key,
            new
        );
        assert!(result.contains(old));
        render(f, &result);
    }
}
