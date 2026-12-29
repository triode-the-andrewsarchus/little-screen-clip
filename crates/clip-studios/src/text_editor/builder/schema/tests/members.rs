use super::*;

const CLASS: &str =
    include_str!("../../../../../../../docs/examples/diagrams/checkout-classes.mermaid");
const ER: &str =
    include_str!("../../../../../../../docs/examples/diagrams/checkout-entities.mermaid");
const PLANT: &str = include_str!("../../../../../../../docs/examples/diagrams/checkout-model.puml");

fn selected(format: Format, s: &str, key: &str, index: usize) -> (Schema, Port) {
    let mut schema = Schema::parse(format, s).unwrap();
    let p = row(schema.document.index(key).unwrap(), index);
    schema.select(s, Some(Pick::Port(p)));
    (schema, p)
}

#[test]
fn annotations_are_not_members_and_a_signature_edit_keeps_the_classifier() {
    let s = &CLASS.replace('\n', "\r\n");
    let (mut m, p) = selected(Format::Mermaid, s, "Customer", 3);
    assert_eq!(m.document.groups.len(), 4);
    assert!(m.document.index("title").is_none());
    let product = &m.document.groups[m.document.index("Product").unwrap()];
    assert_eq!(product.fields.len(), 1);
    assert_eq!(m.draft.parameters, "int qty, Product product");
    assert_eq!(m.draft.visibility, "#");
    assert_eq!(m.draft.member, "addLine");
    assert_eq!(m.draft.kind, "bool");
    m.draft.member = "append".into();
    m.draft.parameters = "int count".into();
    m.draft.visibility = "+";
    m.draft.kind = "Receipt".into();
    let next = m.revise_member(s, p).unwrap();
    assert_eq!(
        next,
        s.replace(
            "#addLine(int qty, Product product) bool$",
            "+append(int count) Receipt$"
        )
    );
    render(Format::Mermaid, &next);
}

#[test]
fn same_offset_additions_keep_visibility_then_type_then_identifier() {
    let s = "classDiagram\nclass Order {\n  id\n}\n";
    let (mut m, p) = selected(Format::Mermaid, s, "Order", 0);
    m.draft.member = "serial".into();
    m.draft.visibility = "-";
    m.draft.kind = "int".into();
    let next = m.revise_member(s, p).unwrap();
    assert_eq!(next, s.replace("  id", "  -int serial"));
    render(Format::Mermaid, &next);
}

#[test]
fn new_er_markers_and_comments_are_ordered_and_existing_keys_are_not_duplicated() {
    let (mut m, p) = selected(Format::Mermaid, ER, "CUSTOMER", 1);
    m.draft.flags.foreign = true;
    m.draft.flags.unique = true;
    m.draft.note = "Linked alias".into();
    m.draft.member = "alias".into();
    let next = m.revise_member(ER, p).unwrap();
    assert_eq!(
        next,
        ER.replace("string name", r#"string alias FK, UK "Linked alias""#)
    );
    let (mut m, p) = selected(Format::Mermaid, &next, "CUSTOMER", 1);
    m.draft.flags.foreign = false;
    m.draft.note = "Customer alias".into();
    let done = m.revise_member(&next, p).unwrap();
    assert_eq!(
        done,
        ER.replace("string name", r#"string alias UK "Customer alias""#)
    );
    render(Format::Mermaid, &done);
}

#[test]
fn renamed_uml_target_updates_real_type_positions_and_not_user_strings() {
    let s = &format!("{CLASS}    note for Order \"Order as prose\"\n    style Order fill:#fff\n");
    let mut m = Schema::parse(Format::Mermaid, s).unwrap();
    let i = m.document.index("Order").unwrap();
    m.select(s, Some(i.into()));
    m.draft.name = "Purchase".into();
    let next = m.revise_group(s, i).unwrap();
    assert_eq!(
        next,
        s.replace("Order", "Purchase")
            .replace("placePurchase", "placeOrder")
            .replace("Purchase as prose", "Order as prose")
    );
    render(Format::Mermaid, &next);
}

#[test]
fn plant_aliases_are_separate_from_identifiers_and_method_bodies() {
    let (mut m, p) = selected(Format::Plantuml, PLANT, "Cart", 2);
    assert_eq!(m.draft.alias, "Shopping cart");
    assert_eq!(m.draft.name, "Cart");
    assert_eq!(m.draft.parameters, "payment: Payment");
    m.draft.kind = "Invoice".into();
    let next = m.revise_member(PLANT, p).unwrap();
    assert_eq!(next, PLANT.replace("): Receipt", "): Invoice"));
    m.select(PLANT, Some(p.node.into()));
    m.draft.alias = "Basket contents".into();
    m.draft.name = "Basket".into();
    let next = m.revise_group(PLANT, p.node).unwrap();
    assert_eq!(
        next,
        PLANT
            .replace("Shopping cart", "Basket contents")
            .replace("Cart", "Basket")
    );
    render(Format::Plantuml, &next);
}

#[test]
fn nomnoml_compartments_and_repeated_references_are_edited_independently() {
    let s = "#direction: right\n[User|+id: int;-name: String|+load(): bool] -> [Repo]\n[User] -> [Order]\n";
    let (mut m, p) = selected(Format::Nomnoml, s, "User", 2);
    assert_eq!(m.draft.member, "load");
    m.draft.parameters = "id: int".into();
    let next = m.revise_member(s, p).unwrap();
    assert_eq!(next, s.replace("load()", "load(id: int)"));
    m.start_member(p.node, false);
    m.draft.member = "phone".into();
    let next = m.new_member(s, p.node).unwrap();
    assert_eq!(next, s.replace("|+load", ";+phone: String|+load"));
    render(Format::Nomnoml, &next);
}

#[test]
fn editable_rows_reject_a_second_statement() {
    let (mut m, p) = selected(Format::Mermaid, CLASS, "Customer", 2);
    m.draft.parameters = "item) void\nclass Other {".into();
    assert!(m.revise_member(CLASS, p).is_err());
    let (mut m, p) = selected(Format::Nomnoml, "[A|+go()]", "A", 0);
    m.draft.kind = "int] -> [B".into();
    assert!(m.revise_member("[A|+go()]", p).is_err());
}
#[test]
fn simultaneous_type_and_modifier_changes_keep_mermaid_suffixes_and_plant_prefixes() {
    use signature::Modifier;
    let s = "classDiagram\nclass A {\n  +build()\n}\n";
    let (mut m, p) = selected(Format::Mermaid, s, "A", 0);
    m.draft.modifier = Modifier::Static;
    m.draft.kind = "Receipt".into();
    let next = m.revise_member(s, p).unwrap();
    assert_eq!(next, s.replace("+build()", "+build() Receipt$"));
    render(Format::Mermaid, &next);
    let s = "@startuml\nabstract class A {\n  {abstract} +build(): Invoice\n}\n@enduml\n";
    let (mut m, p) = selected(Format::Plantuml, s, "A", 0);
    assert_eq!(m.draft.modifier, Modifier::Abstract);
    m.draft.modifier = Modifier::Static;
    m.draft.visibility = "-";
    let next = m.revise_member(s, p).unwrap();
    assert_eq!(next, s.replace("{abstract} +", "{static} -"));
    render(Format::Plantuml, &next);
}

#[test]
fn moving_three_rows_preserves_the_unmoved_order_and_line_endings() {
    let s = "classDiagram\r\n    class Catalog {\r\n        +int id\r\n        +String title\r\n        +list() bool\r\n    }";
    let (m, p) = selected(Format::Mermaid, s, "Catalog", 0);
    let next = m.move_member(s, p, 2).unwrap();
    assert_eq!(
        next,
        "classDiagram\r\n    class Catalog {\r\n        +String title\r\n        +list() bool\r\n        +int id\r\n    }"
    );
    let (m, p) = selected(Format::Mermaid, &next, "Catalog", 2);
    assert_eq!(m.move_member(&next, p, -2).as_deref(), Some(s));
    render(Format::Mermaid, &next);
}
#[test]
fn plant_attached_notes_follow_the_target_and_leave_their_body_unchanged() {
    let s = "@startuml\nclass Account {\n  +balance: Decimal\n}\nclass Ledger\nnote left of Account::balance\n  Account --> Ledger\nend note\nhide Account\n@enduml\n";
    let (mut model, p) = selected(Format::Plantuml, s, "Account", 0);
    assert_eq!(model.document.groups.len(), 2);
    assert!(model.document.links.is_empty());
    model.draft.member = "total".into();
    let next = model.revise_member(s, p).unwrap();
    assert_eq!(next, s.replace("balance", "total"));
    model.select(s, Some(p.node.into()));
    model.draft.name = "Wallet".into();
    let next = model.revise_group(s, p.node).unwrap();
    assert_eq!(
        next,
        s.replace("Account", "Wallet")
            .replace("Wallet --> Ledger", "Account --> Ledger")
    );
    render(Format::Plantuml, &next);
}

#[test]
fn inline_plant_notes_are_excluded_from_text_and_removal_ranges() {
    let s = "@startuml\nclass Buyer {\n  +name: String ' preserve\n}\nclass Order\nBuyer --> Order : sends ' test\n@enduml\n";
    let (mut m, p) = selected(Format::Plantuml, s, "Buyer", 0);
    assert!(m.member(p).unwrap().remove.is_none());
    assert_eq!(m.draft.kind, "String");
    m.select(s, Some(Pick::Link(0)));
    assert_eq!(m.draft.label, "sends");
    assert!(m.remove_link(s, 0).is_none());
    m.draft.label.clear();
    let changed = m.revise_link(s, 0).unwrap();
    assert_eq!(changed, s.replace(" : sends", ""));
}
#[test]
fn property_creation_and_renaming_both_guard_existing_names() {
    let (mut m, p) = selected(Format::Mermaid, CLASS, "Customer", 0);
    m.draft.member = "age".into();
    assert!(m.revise_member(CLASS, p).is_err());
    assert!(m.new_member(CLASS, p.node).is_err());
}
