use super::*;
use crate::text_editor::builder::tests::render;
const STARTER: &str = include_str!("../../../../../../docs/examples/diagrams/services.mermaid");

fn read(s: &str) -> Topology {
    Topology::read(s).unwrap_or_else(|err| panic!("{err}\n{s}"))
}

fn pin(net: &Network, id: &str, side: Side) -> Socket {
    Socket {
        node: net.find(id).unwrap(),
        side,
    }
}

#[test]
fn starter_lines_are_readable_and_routes_are_orthogonal() {
    let graph = read(STARTER);
    assert_eq!(graph.net.nodes.len(), 5);
    assert_eq!(graph.net.links.len(), 3);
    let api = graph.net.find("api").unwrap();
    assert_eq!(graph.selected(), Some(api.into()));
    let frames = &graph.layout.frames;
    let zone = frames[0];
    assert!(zone.contains_rect(frames[api]));
    assert!(!zone.intersects(frames[graph.net.find("web").unwrap()]));
    for (link, route) in graph.net.links.iter().zip(&graph.layout.routes) {
        assert_eq!(link.connection.title.is_empty(), route.label.is_none());
        if let Some(label) = route.label {
            assert!(!frames[1..].iter().any(|r| label.intersects(*r)));
        }
        for seg in route.points.windows(2) {
            assert!(canvas::clear_segment(seg[0], seg[1], &frames[1..]));
        }
    }
    assert_eq!(graph.layout.routes[1].points.len(), 3);
    render(Format::Mermaid, STARTER);
}

#[test]
fn blank_page_can_be_built_entirely_from_requested_parts_and_sockets() {
    let mut source = "architecture-beta".to_owned();
    assert!(read(&source).net.nodes.is_empty());
    for (kind, icon, parent) in [
        (Kind::Group, "cloud", None),
        (Kind::Group, "cloud", Some(0)),
        (Kind::Service, "database", Some(1)),
        (Kind::Junction, "", Some(1)),
        (Kind::Service, "server", None),
    ] {
        let net = read(&source).net;
        source = net.add(&source, &net.fresh(kind, icon, parent), None);
    }
    assert!(source.contains("group zone2(cloud)[Group 2] in zone"));
    let t = read(&source);
    assert!(t.layout.frames[0].contains_rect(t.layout.frames[1]));
    let from = pin(&t.net, "server", Side::Right);
    let next = t.net.join(&source, from, "hub", Side::Left);
    let net = read(&next).net;
    let out = net.join(&next, pin(&net, "hub", Side::Right), "database", Side::Left);
    let graph = read(&out);
    assert_eq!(graph.net.links.len(), 2);
    assert_eq!(
        graph.net.nodes[graph.net.find("hub").unwrap()].part.parent,
        Some(1)
    );
    render(Format::Mermaid, &out);
}

#[test]
fn renames_follow_references_and_alignments_without_touching_prose() {
    let source="---\ntitle: api\n---\narchitecture-beta\n  accDescr {\n  service api\n  }\n  %% api\n  api : R - [api] - > L : hub\n  align row api hub\n  junction hub in core\n  service api 'λ' [api] in core %% api\n  group core(cloud)[api]\n".replace('\n',"\r\n");
    let net = read(&source).net;
    let i = net.find("api").unwrap();
    assert!(net.nodes[i].part.badge.text);
    let mut changed = net.nodes[i].part.clone();
    changed.id = "new-api".into();
    assert!(net.part_problem(i, &changed).is_none());
    let out = net.change_part(&source, i, &changed);
    let expected = source
        .replace("api : R", "new-api : R")
        .replace("api hub", "new-api hub")
        .replace("api 'λ'", "new-api 'λ'");
    assert_eq!(out, expected);
    let net = read(&out).net;
    let mut group = net.nodes[0].part.clone();
    group.id = "network".into();
    let next = net.change_part(&out, 0, &group);
    assert_eq!(
        next,
        out.replace("in core", "in network")
            .replace("group core", "group network")
    );
    assert_eq!(read(&next).net.align.len(), 1);
    render(Format::Mermaid, &next);
}

#[test]
fn optional_fields_can_be_inserted_at_the_same_byte_and_removed_together() {
    let s = "architecture-beta\r\n\tgroup root\r\n\tservice item  %% note\r\n";
    let net = read(s).net;
    let before = &net.nodes[1].part;
    let mut after = before.clone();
    after.badge.name = "cloud".into();
    after.title = "Équipe".into();
    after.parent = Some(0);
    let next = net.change_part(s, 1, &after);
    assert_eq!(next, s.replace("item", "item(cloud)[Équipe] in root"));
    let net = read(&next).net;
    assert_eq!(net.change_part(&next, 1, before), s);
    assert_eq!(
        net.remove(&next, 1.into()).unwrap(),
        "architecture-beta\r\n\tgroup root\r\n\t  %% note\r\n"
    );
}

#[test]
fn group_ports_arrows_and_retargeting_preserve_unedited_tokens() {
    let s = "architecture-beta\n  group g\n  service a in g\n  service b\n  service c\n  a {group} : R <-[ping-pong]-> L : b %% both\n";
    let net = read(s).net;
    let mut c = net.links[0].connection.clone();
    assert!(c.boundary[0]);
    c.ends[1] = pin(&net, "c", Side::Top);
    let next = net.change_link(s, 0, &c);
    assert_eq!(next, s.replace("L : b", "T : c"));
    c.boundary = [false, false];
    c.arrows = [false, true];
    c.title = "Ping".into();
    let changed = net.change_link(s, 0, &c);
    let net = read(&changed).net;
    assert_eq!(net.links[0].connection, c);
    assert!(changed.contains("R -[Ping]-> T : c %% both"));
    c.title.clear();
    assert!(net.change_link(&changed, 0, &c).contains("R --> T : c"));
    render(Format::Mermaid, &changed);
}

#[test]
fn split_preserves_label_outside_arrows_and_boundary_with_a_forward_reference() {
    let s = "architecture-beta\r\n  a:R <-[TLS]-> L:b{group} %% keep\r\n  group vpc(cloud)[Private]\r\n  service a\r\n  service b in vpc\r\n";
    let net = read(s).net;
    let hub = net.fresh(Kind::Junction, "", None);
    let out = net.split(s, 0, &hub);
    assert!(out.contains("junction hub\r\n  a:R <-[TLS]- L:hub\r\n  hub:R --> L:b{group} %% keep"));
    let graph = read(&out);
    assert_eq!(graph.net.links.len(), 2);
    assert_eq!(graph.net.links[1].connection.arrows, [false, true]);
    render(Format::Mermaid, &out);
}

#[test]
fn adding_from_a_port_creates_one_directional_link_with_unique_names() {
    let s = "architecture-beta\n    service server(server)[Server]\n";
    let net = read(s).net;
    let part = net.fresh(Kind::Service, "server", None);
    let out = net.add(s, &part, Some(pin(&net, "server", Side::Bottom)));
    assert!(out.ends_with("    service server2(server)[Server 2]\n    server:B --> T:server2\n"));
    assert_eq!(read(&out).net.links.len(), 1);
}

#[test]
fn existing_shared_sockets_are_fanned_out_and_new_ambiguities_are_refused() {
    let s = "architecture-beta\nservice a\nservice b\nservice c\na:R --> L:b\na:R --> L:c\n";
    let graph = read(s);
    let net = &graph.net;
    let a = pin(net, "a", Side::Right);
    assert_eq!(net.sockets(a), &[0, 1]);
    let points = &graph.layout.routes;
    assert_ne!(points[0].points[0], points[1].points[0]);
    assert!(
        net.link_problem(None, &Connection::new(a, pin(net, "b", Side::Bottom)))
            .is_some()
    );
    let mut moved = net.links[1].connection.clone();
    moved.ends[0].side = Side::Top;
    assert!(net.link_problem(Some(1), &moved).is_none());
    let draft = net.change_link(s, 1, &moved);
    assert_eq!(read(&draft).net.sockets(a), &[0]);
}

#[test]
fn unsupported_edits_never_erase_a_dependency_or_create_a_group_cycle() {
    let s = "architecture-beta\ngroup outer\ngroup inner in outer\nservice app in inner\nservice db\napp{group}:R --> L:db\n";
    let net = read(s).net;
    for i in 0..4 {
        assert!(net.remove(s, i.into()).is_none());
    }
    let mut cycle = net.nodes[0].part.clone();
    cycle.parent = Some(1);
    assert!(net.part_problem(0, &cycle).is_some());
    let mut root = net.nodes[2].part.clone();
    root.parent = None;
    assert!(net.part_problem(2, &root).is_some());
    let mut invalid = net.nodes[3].part.clone();
    for id in ["app", "Left", "title2", "group", "has space", "in", "row"] {
        invalid.id = id.into();
        assert!(net.part_problem(3, &invalid).is_some());
    }
    assert!(Topology::read("architecture-beta\nservice a\na:R -- L:missing").is_err());
    let mut source = "architecture-beta\n".to_owned();
    for i in 0..=MAX_PARTS {
        source.push_str(&format!("service item{i}\n"));
    }
    assert!(Topology::read(&source).is_err());
}

#[test]
fn every_direction_pair_leaves_and_arrives_at_the_authored_side() {
    for a in SIDES {
        for b in SIDES {
            let source = format!(
                "architecture-beta\nservice a\nservice b\na:{} --> {}:b",
                a.code(),
                b.code()
            );
            let graph = read(&source);
            let path = &graph.layout.routes[0].points;
            let n = path.len() - 1;
            assert!(
                (path[1] - path[0]).dot(a.normal()) > 0.,
                "{source}\n{path:?}"
            );
            assert!(
                (path[n - 1] - path[n]).dot(b.normal()) > 0.,
                "{source}\n{path:?}"
            );
            assert!(
                path.windows(2)
                    .all(|pair| pair[0].x == pair[1].x || pair[0].y == pair[1].y)
            );
        }
    }
}

#[test]
fn vertical_and_horizontal_authored_alignment_hints_place_unconnected_services() {
    let source =
        "architecture-beta\nservice a\nservice b\nservice c\nalign column a b\nalign row b c\n";
    let [a, b, c]: [Rect; 3] = read(source).layout.frames.try_into().unwrap();
    assert_eq!(a.center().x, b.center().x);
    assert_eq!(c.center().y, b.center().y);
    assert!(!c.intersects(a));
}

#[test]
fn quoted_badges_and_titled_wires_keep_mixed_spacing_and_quotes() {
    let s = "architecture-beta\n  service a 'λ' [\"Apps\"]\n  service b(server)[Back]\n  a : R < - ['Read me'] - > L : b  %% intent\n";
    let net = read(s).net;
    let mut part = net.nodes[0].part.clone();
    part.badge.name = "API".into();
    part.title = "Public".into();
    assert!(net.part_problem(0, &part).is_none());
    let next = net.change_part(s, 0, &part);
    assert_eq!(next, s.replace("'λ'", "'API'").replace("Apps", "Public"));
    let net = read(&next).net;
    let mut connection = net.links[0].connection.clone();
    connection.title = "Sync".into();
    let changed = net.change_link(&next, 0, &connection);
    assert_eq!(changed, next.replace("Read me", "Sync"));
    let net = read(&changed).net;
    connection.arrows = [false, true];
    assert_eq!(
        net.change_link(&changed, 0, &connection),
        changed.replace("< -", " -")
    );
    let mut service = net.nodes[1].part.clone();
    service.badge = part.badge.clone();
    let badge = net.change_part(&changed, 1, &service);
    assert_eq!(badge, changed.replace("(server)", " \"API\""));
    assert_eq!(read(&badge).net.nodes[1].part, service);
    part.badge.name = "\"bad\"".into();
    assert!(net.part_problem(0, &part).is_some());
}

#[test]
fn repeated_geometry_reports_once_and_recommends_an_unoccupied_opposite_port() {
    use clip_ui::vectors::svg::Geometry;
    let s = STARTER.replace("L:db", "T:db");
    let mut diagram = read(&s);
    let icon = Rect::from_min_size(Pos2::ZERO, Vec2::splat(80.));
    let mut geometry = Geometry {
        size: vec2(480., 340.),
        groups: [
            ("graph-0-architecture-service-db".to_owned(), icon),
            ("graph-0-architecture-service-files".to_owned(), icon),
            (
                "graph-0-architecture-service-api".to_owned(),
                icon.translate(vec2(80., 0.)),
            ),
        ]
        .into_iter()
        .collect(),
        traces: Default::default(),
    };
    diagram.rendered(None);
    assert!(diagram.output.is_none());
    diagram.rendered(Some(&geometry));
    let db = diagram.net.find("db").unwrap();
    let disk = diagram.net.find("files").unwrap();
    let output = diagram.output.as_ref().unwrap();
    assert!(output.has_collision());
    assert!(output.affected(db) && output.affected(disk));
    assert!(!output.affected(diagram.net.find("api").unwrap()));
    assert_eq!(
        diagram.net.opposite_port([db, disk]),
        Some((2, 1, Side::Left))
    );
    geometry.groups.clear();
    diagram.rendered(Some(&geometry));
    assert!(diagram.output.as_ref().unwrap().affected(db));
    let mut next = read(STARTER);
    next.rendered(Some(&geometry));
    assert!(!next.output.as_ref().unwrap().has_collision());
}

#[test]
fn port_labels_with_an_external_icon_and_read_only_forward_references_open() {
    // The pinned renderer benchmark uses a generic icon key and an API group.
    let s = "architecture-beta\n  group api(icon)[API]\n  service web(icon)[Web] in api\n  service db(icon)[DB] in api\n  web:R --> L:db\n";
    let net = read(s).net;
    let mut db = net.nodes[2].part.clone();
    db.title = "Storage".into();
    let edited = net.change_part(s, 2, &db);
    assert_eq!(edited, s.replace("[DB]", "[Storage]"));
    render(Format::Mermaid, &edited);
}

#[test]
fn existing_mixed_direction_link_cycles_keep_other_services_clear() {
    let s = "architecture-beta\nservice a\nservice b\nservice c\nservice d\na:R --> L:b\nb:B --> T:c\nc:L --> R:d\nd:T --> B:a\n";
    let graph = read(s);
    for path in graph.layout.routes {
        assert_eq!(path.points.len(), 2);
        assert!(canvas::clear_segment(
            path.points[0],
            path.points[1],
            &graph.layout.frames
        ));
    }
}

#[test]
fn authored_same_side_return_uses_distinct_start_and_end_handles() {
    let graph = read("architecture-beta\nservice app\napp:L --> L:app\n");
    let route = &graph.layout.routes[0].points;
    assert!(route.len() >= 4);
    assert_ne!(route.first(), route.last());
}

#[test]
fn long_link_caption_keeps_both_arrowheads_clear_and_the_full_inspector_label() {
    let title = "Read timestamp from archive";
    let graph = read(&format!(
        "architecture-beta\nservice a\nservice b\na:R <-[{title}]-> L:b\n"
    ));
    let label = graph.layout.routes[0].label.unwrap();
    assert!(
        graph
            .layout
            .frames
            .iter()
            .all(|b| !b.expand(17.).intersects(label))
    );
    assert_eq!(graph.net.links[0].connection.title, title);
}
