use super::*;

const DB: &str = "Table public.users as U {\n  id int [pk]\n  first_name varchar(64) [unique, not null, note: 'member']\n}\nTable posts {\n  id int [pk]\n  owner_id int [not null, ref: > U.id]\n  editor_id int\n}\nRef owner: posts.editor_id > U.id [delete: set null]\n";

fn table(s: &str, port: Port) -> Schema {
    let mut m = Schema::parse(Format::Dbml, s).unwrap();
    m.select(s, Some(Pick::Port(port)));
    m
}

#[test]
fn dbml_retyping_stays_consistent_through_inline_and_named_references() {
    let s = &format!("\u{feff}{}", DB.replace('\n', "\r\n"));
    let mut m = table(s, row(1, 1));
    assert_eq!(m.column_family(row(1, 1)).len(), 3);
    m.draft.kind = "bigint".into();
    let next = m.revise_member(s, row(1, 1)).unwrap();
    assert_eq!(
        next,
        s.replacen("id int", "id bigint", 1)
            .replace("_id int", "_id bigint")
    );
    render(Format::Dbml, &next);
}
#[test]
fn dbml_renames_update_quoted_settings_indexes_and_endpoints_without_touching_prose() {
    let s = "Table teams {\n  id int [pk, note: 'Keep id']\n  indexes {\n    id [unique]\n  }\n}\nTable people {\n  id int [pk]\n  team_id int [ref: > teams.id]\n}\n";
    let mut m = table(s, row(0, 0));
    m.draft.member = "code".into();
    let next = m.revise_member(s, row(0, 0)).unwrap();
    assert_eq!(
        next,
        s.replacen("id int", "code int", 1)
            .replace("id [unique]", "code [unique]")
            .replace("teams.id", "teams.code")
    );
    render(Format::Dbml, &next);
}
#[test]
fn changing_settings_preserves_a_reference_and_an_unrelated_note() {
    let mut m = table(DB, row(1, 1));
    m.draft.flags.required = false;
    m.draft.flags.unique = true;
    let next = m.revise_member(DB, row(1, 1)).unwrap();
    assert_eq!(
        next,
        DB.replace("not null, ref: > U.id", "ref: > U.id, unique")
    );
    let mut m = table(&next, row(0, 1));
    m.draft.flags.unique = false;
    let done = m.revise_member(&next, row(0, 1)).unwrap();
    assert_eq!(done, next.replace("unique, not null", "not null"));
    render(Format::Dbml, &done);
}

#[test]
fn renaming_a_host_keeps_its_per_network_addresses() {
    let s = include_str!("../../../../../../../docs/examples/diagrams/service.nwdiag");
    let mut m = Schema::parse(Format::Nwdiag, s).unwrap();
    m.select(s, Some(Pick::Port(row(0, 1))));
    m.draft.host_address = "192.0.2.88".into();
    m.draft.member = "frontend".into();
    let next = m.revise_member(s, row(0, 1)).unwrap();
    assert_eq!(
        next,
        s.replace("web [", "frontend [")
            .replace("192.0.2.20", "192.0.2.88")
    );
    render(Format::Nwdiag, &next);
}
#[test]
fn a_new_inline_address_preserves_neighboring_attributes() {
    let s = "nwdiag {\n network dev { client [color = \"#eee\"]; db; }\n}\n";
    let mut m = Schema::parse(Format::Nwdiag, s).unwrap();
    m.select(s, Some(Pick::Port(row(0, 0))));
    m.draft.host_address = "10.0.1.5".into();
    let next = m.revise_member(s, row(0, 0)).unwrap();
    assert_eq!(next, s.replace("];", ", address = \"10.0.1.5\"];"));
    render(Format::Nwdiag, &next);
}
#[test]
fn column_to_header_prepares_a_real_foreign_key_in_one_revision() {
    let mut m = table(DB, row(0, 0));
    m.reference_field(row(0, 0), 1);
    assert_eq!(m.draft.member, "users_id");
    assert_eq!(m.draft.kind, "int");
    m.draft.member = "reviewer_id".into();
    m.draft.flags.required = true;
    let next = m.new_member(DB, 1).unwrap();
    assert_eq!(
        next,
        DB.replace(
            "  editor_id int\n",
            "  editor_id int\n  reviewer_id int [not null, ref: > U.id]\n"
        )
    );
    let check = table(&next, row(1, 3));
    assert_eq!(check.column_family(row(1, 3)).len(), 4);
    render(Format::Dbml, &next);
}

#[test]
fn column_settings_preserve_authored_keys_literal_escapes_and_spacing() {
    use columns::DefaultKind;
    let s = "Table users {\n  id int [pk, increment]\n  name text [default : 'don\\'t', note: 'manual', unique]\n  created timestamp [default: \x60now()\x60]\n}\n";
    let mut m = table(s, row(0, 1));
    assert_eq!(m.draft.column.kind, DefaultKind::Text);
    assert_eq!(m.draft.column.value, "don't");
    m.draft.column.value = "driver's name".into();
    m.draft.column.note.clear();
    m.draft.flags.required = true;
    let next = m.revise_member(s, row(0, 1)).unwrap();
    assert_eq!(
        next,
        s.replace(
            "'don\\'t', note: 'manual', unique",
            "'driver\\'s name', unique, not null"
        )
    );
    let mut m = table(&next, row(0, 2));
    assert_eq!(m.draft.column.kind, DefaultKind::Expression);
    m.draft.column.note = "UTC".into();
    let done = m.revise_member(&next, row(0, 2)).unwrap();
    assert_eq!(done, next.replace("now()\x60]", "now()\x60, note: 'UTC']"));
    render(Format::Dbml, &done);
}

#[test]
fn composite_pairs_share_a_guard_and_sampled_refs_do_not_create_phantom_tables() {
    let s = "Table rooms {\n  site int\n  room int\n  indexes {\n    (site,room) [pk]\n  }\n}\nTable tickets {\n  site int\n  room int\n}\nRef: tickets.(site,room) > rooms.(site,room)\n";
    let m = table(s, row(0, 0));
    assert_eq!(m.document.links.len(), 2);
    assert!(
        m.document
            .links
            .iter()
            .all(|e| e.token.is_none() && e.remove.is_none())
    );
    let sampled = include_str!("../../../../../../../docs/examples/diagrams/modern-schema.dbml");
    let m = table(sampled, row(1, 1));
    let next = m.remove_link(sampled, 0).unwrap();
    assert_eq!(next, sampled.replace("[ref: >? users.id]", ""));
    render(Format::Dbml, &next);
}
#[test]
fn removing_the_last_column_setting_preserves_the_literal_before_it() {
    let s = "Table teams {\n  id int /* externally assigned */ [unique]\n  name text\n}\n";
    let mut m = table(s, row(0, 0));
    let field = m.member(row(0, 0)).unwrap();
    assert!(field.remove.is_none());
    m.draft.flags.unique = false;
    let revised = m.revise_member(s, row(0, 0)).unwrap();
    assert_eq!(revised, s.replace("[unique]", ""));
    render(Format::Dbml, &revised);
}

#[test]
fn quoted_declarations_and_plain_references_rename_together() {
    let s =
        "Table \"teams\" {\n  \"id\" int [pk]\n}\nTable users {\n  team int [ref: > teams.id]\n}\n";
    let mut m = table(s, row(0, 0));
    m.draft.member = "code".into();
    let first = m.revise_member(s, row(0, 0)).unwrap();
    assert_eq!(
        first,
        s.replace("\"id\"", "\"code\"")
            .replace("teams.id", "teams.code")
    );
    m.select(s, Some(0.into()));
    m.draft.name = "groups".into();
    let next = m.revise_group(s, 0).unwrap();
    assert_eq!(next, s.replace("teams", "groups"));
    render(Format::Dbml, &next);
}
