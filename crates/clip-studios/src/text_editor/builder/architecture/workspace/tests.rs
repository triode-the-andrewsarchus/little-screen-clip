use super::*;
use crate::text_editor::builder::tests::render;
use Format::Structurizr;

const STORE: &str =
    include_str!("../../../../../../../docs/examples/diagrams/architecture.structurizr");
const PROD: &str =
    include_str!("../../../../../../../docs/examples/diagrams/deployment.structurizr");
const STAGES: &str = include_str!("../../../../../../../docs/examples/diagrams/stages.structurizr");

fn read(s: &str) -> Book {
    let book = Diagram::read(Workspace, s).unwrap().book.unwrap();
    assert!(book.problem.is_none(), "{:?}", book.problem);
    book
}

fn map(page: &Page) -> &map::Map {
    let Scene::Map(view) = &page.scene else {
        panic!("Expected a resolved view")
    };
    view
}

#[test]
fn same_line_clauses_and_header_titles_preserve_other_views_styles_and_line_endings() {
    let source = STAGES
        .replace("\n", "\r\n")
        .replace("autoLayout lr", "autoLayout lr 142 88");
    let mut book = read(&source);
    let page = &mut book.pages[0];
    assert_eq!(page.key, "Stages");
    assert_eq!(page.draft, "Work stages");
    assert_eq!(page.orientation(&source), "lr");
    page.draft = "Reviewed stages".into();
    let titled = page.rename(&source);
    assert_eq!(
        titled,
        source.replace("\"Work stages\" { include", "\"Reviewed stages\" { include")
    );
    let changed = page.layout(&source, "bt");
    assert_eq!(changed, source.replace("lr 142", "bt 142"));
    render(Structurizr, &changed);
    render(Structurizr, &titled);
}

#[test]
fn focused_membership_uses_resolved_ids_and_keeps_existing_wildcards() {
    let book = read(STORE);
    let page = &book.pages[0];
    let included = &map(page).members;
    assert_eq!(included.len(), 3);
    assert!(included.contains(&2));
    assert!(!included.contains(&1));
    let proposal = Site::block(STORE, &page.body).insert(STORE, "exclude browser");
    assert!(
        proposal.contains("include *\n            autoLayout lr\n            exclude browser\n")
    );
    let book = read(&proposal);
    assert!(!map(&book.pages[0]).members.contains(&2));
    render(Structurizr, &proposal);
}

#[test]
fn titles_layout_and_deployment_placements_have_distinct_source_targets() {
    let mut model = Diagram::read(Workspace, PROD).unwrap();
    let book = model.book.as_mut().unwrap();
    assert_eq!(book.active, Some(0));
    let page = &mut book.pages[0];
    assert_eq!(page.key, "Production");
    page.draft = "Placement".into();
    let titled = page.rename(PROD);
    assert!(titled.contains("title \"Placement\""));
    render(Structurizr, &titled);
    assert_eq!(map(page).members.len(), 7);
    let target = alias(&model.elements, "apiA").unwrap();
    let element = &model.elements[target];
    assert_eq!(element.name, "API");
    assert_eq!(&PROD[element.fields.reference.clone().unwrap()], "api");
    assert!(element.label.is_none());
    model.kind = "containerInstance";
    model.target(Some(alias(&model.elements, "hostB").unwrap()));
    model.name = "db".into();
    assert!(model.can_create());
    let (id, edit) = model.add(PROD, None);
    assert!(edit.contains(&format!("{id} = containerInstance db\n")));
    render(Structurizr, &edit);
    model.name = "shop".into();
    assert!(!model.can_create());
}

#[test]
fn adding_views_to_model_only_workspace_keeps_existing_comments_and_creates_valid_keys() {
    let source = "workspace {\r\n    model {\r\n        reader = person \"Δ\"\r\n        app = softwareSystem \"Application\"\r\n        reader -> app \"Uses\"\r\n    }\r\n    // keep\r\n}";
    let book = read(source);
    assert!(book.pages.is_empty());
    for header in ["dynamic *", "systemLandscape", "systemContext app"] {
        let t = book.templates.iter().find(|t| t.header == header).unwrap();
        let added = book.add(source, t);
        assert!(added.contains("// keep\r\n    views {\r\n"));
        let current = read(&added);
        assert_eq!(current.pages[0].key, "View1");
        let another = current.add(&added, t);
        assert_eq!(read(&another).pages[1].key, "View2");
        render(Structurizr, &another);
    }
}

#[test]
fn a_new_environment_can_grow_a_host_and_deploy_a_container() {
    let mut current = STORE.to_owned();
    let mut target = None;
    for (kind, name) in [
        ("deploymentEnvironment", "Staging"),
        ("deploymentNode", "Worker host"),
        ("containerInstance", "previews"),
    ] {
        let mut model = Diagram::read(Workspace, &current).unwrap();
        model.kind = kind;
        model.name = name.into();
        model.target(target);
        assert!(model.can_create());
        let (id, edited) = model.add(&current, None);
        let updated = Diagram::read(Workspace, &edited).unwrap();
        target = alias(&updated.elements, &id);
        assert!(target.is_some());
        current = edited;
    }
    let book = read(&current);
    let template = book
        .templates
        .iter()
        .find(|t| t.header.starts_with("deployment "))
        .unwrap();
    let proposed = book.add(&current, template);
    let result = read(&proposed);
    assert_eq!(map(&result.pages[1]).members.len(), 2);
    render(Structurizr, &proposed);
}

#[test]
fn a_bodyless_page_cannot_redirect_membership_edits_to_the_next_page() {
    let source = "workspace {
        model {
            user = person \"User\"
            app = softwareSystem \"App\"
        }
        views {
            systemLandscape \"One\"
            systemLandscape \"Two\" { include user }
        }
    }";
    let book = read(source);
    assert_eq!(book.pages.len(), 2);
    assert!(matches!(book.pages[0].scene, Scene::Protected(_)));
    assert_eq!(book.pages[1].key, "Two");
    assert_eq!(map(&book.pages[1]).members, vec![0]);

    let compact = source.replace(
        "\n            systemLandscape \"Two\"",
        " systemLandscape \"Two\"",
    );
    let book = Diagram::read(Workspace, &compact).unwrap().book.unwrap();
    assert!(book.problem.is_some());
    assert!(
        book.pages
            .iter()
            .all(|p| matches!(p.scene, Scene::Protected(_)))
    );
}

#[test]
fn a_move_or_removal_cannot_take_two_model_declarations() {
    for row in [
        "a = person \"One\" b = person \"Two\"",
        "a = person \"One\"\nb = softwareSystem \"Two\"\na -> b \"Uses\" b -> a \"Replies\"",
    ] {
        let source = format!("workspace {{ model {{\n{row}\n}} }}");
        assert!(clip_diagrams::diagram::structurizr_source::document(&source).is_ok());
        assert!(Diagram::read(Workspace, &source).is_err());
    }
}

#[test]
fn compact_repeated_messages_are_protected_and_indexed_once() {
    let source = "workspace {
        model {
            user = person \"User\"
            app = softwareSystem \"App\"
            user -> app \"Uses\"
        }
        views {
            dynamic * \"Steps\" { user -> app \"Open\" user -> app \"Save\" }
        }
    }";
    let book = read(source);
    assert_eq!(book.pages[0].steps.len(), 1);
    assert!(matches!(book.pages[0].scene, Scene::Protected(_)));
}

#[test]
fn undo_restores_the_same_model_or_view_and_refits_a_missing_page() {
    let mut view = View::default();
    let mut book = read(PROD);
    book.restore(&mut view);
    assert_eq!(book.active, Some(0));
    view.focus = Some("apiA".into());
    book.restore(&mut view);
    assert_eq!(book.active, None);
    view.focus = None;
    view.manual = true;
    let mut history = read(PROD);
    history.restore(&mut view);
    assert_eq!(history.active, None, "retain the model's camera");
    assert!(view.manual);

    view.focus = Some("@workspace/0".into());
    history.restore(&mut view);
    assert_eq!(history.active, Some(0));
    assert!(!view.manual);
    let reordered = PROD.replace(
        "views {",
        "views {\n        systemLandscape \"One\" { include * }",
    );
    let mut history = read(&reordered);
    view.manual = true;
    history.restore(&mut view);
    assert_eq!(history.active, Some(1));
    assert!(view.manual);
    let mut history = read(STORE);
    history.restore(&mut view);
    assert_eq!(history.active, None);
    assert!(!view.manual, "never inherit another view's camera");
}
