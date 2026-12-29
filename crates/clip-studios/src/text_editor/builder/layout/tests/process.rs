use super::*;
const DISPATCH: &str = include_str!("../../../../../../../docs/examples/diagrams/dispatch.bpmn");

#[test]
fn collaboration_drops_use_one_owner_and_record_lane_membership() {
    let p = Layout::parse(Bpmn, DISPATCH).unwrap();
    assert!(p.can_create());
    assert_eq!(p.shapes[0].kind, Kind::Pool);
    assert_eq!(p.shapes[2].kind, Kind::Lane);
    assert_eq!(p.shapes[7].kind, Kind::Send);
    assert_eq!(p.shapes[9].kind, Kind::Receive);
    assert!(p.create(DISPATCH, Kind::Task, pos2(100., 315.)).is_none());
    assert!(p.create(DISPATCH, Kind::Task, pos2(30., 210.)).is_none());
    let added = p.create(DISPATCH, Kind::Service, pos2(220., 205.)).unwrap();
    let lane = &added[added.find(r#"id="shipping""#).unwrap()..added.find("</laneSet>").unwrap()];
    assert!(lane.contains("<flowNodeRef>clip1</flowNodeRef>"));
    assert!(added.find("<serviceTask").unwrap() < added.find("</process>").unwrap());
    let mut parsed = Layout::parse(Bpmn, &added).unwrap();
    let linked = parsed.connect(&added, 5, 11).unwrap();
    assert!(linked.contains(r#"<sequenceFlow id="clip2" sourceRef="pack" targetRef="clip1"/>"#));
    assert!(linked.contains("<incoming>clip2</incoming>"));
    let deleted = parsed.remove(&added, Pick::Port(11.into())).unwrap();
    assert!(!deleted.contains("clip1"));
    render(Bpmn, &linked);
}

#[test]
fn crossing_a_lane_reassigns_the_existing_reference_and_preserves_explicit_flows() {
    let p = Layout::parse(Bpmn, DISPATCH).unwrap();
    let rect = p.shapes[5].rect();
    assert!(
        p.move_shape(DISPATCH, 5, rect.translate(vec2(0., 360.)))
            .is_none()
    );
    let next = p
        .move_shape(DISPATCH, 5, rect.translate(vec2(0., 150.)))
        .unwrap();
    assert_eq!(next.matches("<flowNodeRef>pack</flowNodeRef>").count(), 1);
    assert!(
        next.find(r#"id="shipping""#).unwrap()
            < next.find("<flowNodeRef>pack</flowNodeRef>").unwrap()
    );
    assert!(next.contains("<incoming>a</incoming><outgoing>b</outgoing>"));
    assert!(next.contains(r#"<di:waypoint x="220" y="245"/>"#));
    let q = Layout::parse(Bpmn, &next).unwrap();
    assert_eq!(q.shapes[5].rect().center(), pos2(290., 245.));
    render(Bpmn, &next);
}

#[test]
fn cross_pool_message_flows_do_not_mutate_activity_references() {
    let p = Layout::parse(Bpmn, DISPATCH).unwrap();
    assert!(!p.can_link(6, 9)); // gateway to a different pool
    assert!(p.can_link(5, 9));
    let next = p.connect(DISPATCH, 5, 9).unwrap();
    assert!(next.contains(r#"<messageFlow id="clip1" sourceRef="pack" targetRef="pickup"/>"#));
    assert_eq!(
        &next[next.find("<process").unwrap()..next.find("<layout:BPMNDiagram").unwrap()],
        &DISPATCH
            [DISPATCH.find("<process").unwrap()..DISPATCH.find("<layout:BPMNDiagram").unwrap()]
    );
    let mut q = Layout::parse(Bpmn, &next).unwrap();
    assert!(q.links[6].dashed);
    assert!(!q.remove(&next, Pick::Link(6)).unwrap().contains("clip1"));
    render(Bpmn, &next);
}

#[test]
fn dragging_a_pool_tracks_its_nodes_bends_and_external_label() {
    let p = Layout::parse(Bpmn, DISPATCH).unwrap();
    let courier = &p.shapes[3];
    let next = p
        .move_shape(DISPATCH, 3, courier.rect().translate(vec2(0., 50.)))
        .unwrap();
    let q = Layout::parse(Bpmn, &next).unwrap();
    assert_eq!(q.shapes[9].rect().top(), 465.);
    assert_eq!(q.shapes[10].rect().top(), 487.);
    assert_eq!(q.links[4].base, [pos2(605., 285.), pos2(605., 465.)]);
    assert_eq!(q.links[4].label_box.as_ref().unwrap().rect.top(), 365.);
    assert_eq!(q.links[5].base, [pos2(680., 505.), pos2(740., 505.)]);
    assert!(
        p.move_shape(DISPATCH, 3, courier.rect().translate(vec2(0., -90.)))
            .is_none()
    );
    render(Bpmn, &next);
}

#[test]
fn wrap_add_lanes_and_create_a_second_process_without_rewriting_the_original() {
    let p = Layout::parse(Bpmn, ORDER).unwrap();
    let outer = p
        .process
        .as_ref()
        .unwrap()
        .pool(ORDER, &p.next_id, &p.shapes)
        .unwrap();
    let mut q = Layout::parse(Bpmn, &outer).unwrap();
    assert_eq!(q.shapes[0].kind, Kind::Pool);
    let first = q
        .process
        .take()
        .unwrap()
        .lane(&outer, &q.next_id, &q.shapes, 0)
        .unwrap();
    assert_eq!(first.matches("<flowNodeRef>").count(), 4);
    let mut r = Layout::parse(Bpmn, &first).unwrap();
    let second = r
        .process
        .take()
        .unwrap()
        .lane(&first, &r.next_id, &r.shapes, 0)
        .unwrap();
    assert_eq!(second.matches("<lane id=").count(), 2);
    let d = Layout::parse(Bpmn, &second).unwrap();
    let extra = d
        .process
        .as_ref()
        .unwrap()
        .pool(&second, &d.next_id, &d.shapes)
        .unwrap();
    let e = Layout::parse(Bpmn, &extra).unwrap();
    assert_eq!(e.shapes[0].kind, Kind::Pool);
    assert_eq!(extra.matches("<process id=").count(), 2);
    let add = e
        .create(
            &extra,
            Kind::Receive,
            e.shapes[0].rect().min + vec2(95., 35.),
        )
        .unwrap();
    let parsed = Layout::parse(Bpmn, &add).unwrap();
    assert_eq!(parsed.shapes.last().unwrap().owner, parsed.shapes[0].owner);
    render(Bpmn, &add);
}

#[test]
fn distinct_bpmn_planes_only_touch_the_selected_layout() {
    let body =
        &ORDER[ORDER.find("<layout:BPMNDiagram").unwrap()..ORDER.find("</definitions>").unwrap()];
    let second = body.replace("id=\"", "id=\"other_");
    let s = ORDER.replace("</definitions>", &format!("{second}</definitions>"));
    let mut book = Book::parse(Bpmn, &s).unwrap();
    book.choose(1);
    assert_eq!(book.current(), 1);
    let region = book.region().unwrap();
    let modified = s.replacen(&second, &second.replace("x=\"130\"", "x=\"140\""), 1);
    let installed = region.install(&s, &modified).unwrap();
    assert!(installed.contains(body));
    region
        .verify(&mut Book::parse(Bpmn, &installed).unwrap())
        .unwrap();
    render(Bpmn, &installed);
}

#[test]
fn retarget_and_reverse_explicit_flows_preserve_referenced_records() {
    let p = Layout::parse(Bpmn, DISPATCH).unwrap();
    let switched = p.reroute(DISPATCH, 0, [4, 6], false).unwrap();
    assert!(switched.contains(r#"<sequenceFlow id="a" sourceRef="received" targetRef="packed"/>"#));
    assert!(switched.contains(r#"<userTask id="pack" name="Pack order"><outgoing>b</outgoing>"#));
    assert!(
        switched.contains("<incoming>b</incoming><incoming>a</incoming><outgoing>c</outgoing>")
    );
    assert_eq!(switched.matches("<incoming>a</incoming>").count(), 1);
    let q = Layout::parse(Bpmn, &switched).unwrap();
    assert_eq!(q.links[0].endpoints(), Some([4, 6]));
    assert_eq!(q.links[0].base.len(), 4);
    assert!(!q.can_change_ends(0, [4, 9]));
    assert!(!q.can_change_ends(0, [5, 6]));
    assert!(!q.can_change_ends(0, [6, 4]));
    let reverse = p.reroute(DISPATCH, 1, [6, 5], false).unwrap();
    assert!(reverse.contains("<incoming>a</incoming><incoming>b</incoming>"));
    assert!(reverse.contains("<outgoing>c</outgoing><outgoing>b</outgoing>"));
    render(Bpmn, &reverse);
    render(Bpmn, &switched);
}

#[test]
fn changing_message_endpoints_keeps_message_semantics_and_does_not_touch_the_process() {
    let p = Layout::parse(Bpmn, DISPATCH).unwrap();
    let switched = p.reroute(DISPATCH, 4, [5, 9], false).unwrap();
    assert!(switched.contains(
        r#"<messageFlow id="notice" name="Manifest" sourceRef="pack" targetRef="pickup"/>"#
    ));
    assert!(!switched.contains("<incoming>notice"));
    assert!(!p.can_change_ends(4, [5, 6]));
    assert!(!p.can_change_ends(4, [9, 7]));
    assert_eq!(
        Layout::parse(Bpmn, &switched).unwrap().links[4].endpoints(),
        Some([5, 9])
    );
    render(Bpmn, &switched);
}

#[test]
fn automatic_routing_does_not_drop_decorated_waypoints_or_external_records() {
    let s = DISPATCH
        .replace(
            r#"<di:waypoint x="605" y="95"/>"#,
            r#"<di:waypoint x="605" y="95" custom="keep"/>"#,
        )
        .replace(
            "<sequenceFlow id=\"c\"",
            "<documentation>c</documentation><sequenceFlow id=\"c\"",
        );
    let p = Layout::parse(Bpmn, &s).unwrap();
    assert!(!p.links[2].reattachable());
    assert!(p.links[2].bend(&s, 1, Bend::Remove).is_none());
    assert!(p.reroute(&s, 2, [6, 7], true).is_none());
    let direct = Layout::parse(Bpmn, DISPATCH)
        .unwrap()
        .reroute(DISPATCH, 2, [6, 7], true)
        .unwrap();
    assert_eq!(Layout::parse(Bpmn, &direct).unwrap().links[2].base.len(), 2);
    render(Bpmn, &direct);
}

#[test]
fn switching_task_types_keeps_namespaces_and_rejects_specialized_behavior() {
    let p = Layout::parse(Bpmn, DISPATCH).unwrap();
    let patches_for = p.change_kind(5, Kind::Service).unwrap();
    let changed = patches(DISPATCH, patches_for);
    assert_eq!(changed, DISPATCH.replace("userTask", "serviceTask"));
    assert!(p.change_kind(5, Kind::Parallel).is_none());
    assert!(p.change_kind(7, Kind::Receive).is_none());
    assert!(p.change_kind(9, Kind::Send).is_none());
    assert!(p.change_kind(6, Kind::Parallel).is_some());
    let s = DISPATCH.replace("<userTask id=", r#"<userTask implementation="review" id="#);
    assert!(
        Layout::parse(Bpmn, &s)
            .unwrap()
            .change_kind(5, Kind::Service)
            .is_none()
    );
    let s = DISPATCH
        .replace(
            "<definitions ",
            "<definitions xmlns:u=\"http://www.omg.org/spec/BPMN/20100524/MODEL\" ",
        )
        .replace("userTask", "u:userTask");
    let q = Layout::parse(Bpmn, &s).unwrap();
    let changed = patches(&s, q.change_kind(5, Kind::Manual).unwrap());
    assert_eq!(changed, s.replace("u:userTask", "u:manualTask"));
    render(Bpmn, &changed);
}

#[test]
fn outline_groups_collaboration_tasks_beneath_their_assigned_lane() {
    let p = Layout::parse(Bpmn, DISPATCH).unwrap();
    assert_eq!(
        p.tree(),
        [
            (0, 0),
            (1, 1),
            (4, 2),
            (5, 2),
            (6, 2),
            (2, 1),
            (7, 2),
            (8, 2),
            (3, 0),
            (9, 1),
            (10, 1)
        ]
    );
    let wire = p.links[1].style.as_ref().unwrap();
    let changed = patches(DISPATCH, vec![wire.stroke(DISPATCH, "#404659").unwrap()]);
    assert!(
        changed
            .contains(r##"<layout:BPMNEdge id="b_edge" bpmnElement="b" paint:stroke="#404659""##)
    );
    render(Bpmn, &changed);
}

#[test]
fn horizontal_pool_resize_adjusts_all_rows_and_the_bottom_lane_only() {
    let p = Layout::parse(Bpmn, DISPATCH).unwrap();
    let original = p.shapes[0].rect();
    let grow = Rect::from_min_max(original.min, original.max + vec2(50., 40.));
    let larger = p.move_shape(DISPATCH, 0, grow).unwrap();
    let q = Layout::parse(Bpmn, &larger).unwrap();
    assert_eq!(q.shapes[1].rect().size(), vec2(820., 150.));
    assert_eq!(q.shapes[2].rect().size(), vec2(820., 190.));
    assert_eq!(q.shapes[5].rect(), p.shapes[5].rect());
    assert_eq!(q.move_shape(&larger, 0, original).unwrap(), DISPATCH);
    assert!(
        p.move_shape(
            DISPATCH,
            0,
            Rect::from_min_size(original.min, vec2(300., 240.))
        )
        .is_none()
    );
    assert!(
        p.move_shape(
            DISPATCH,
            0,
            Rect::from_min_size(original.min, vec2(850., 400.))
        )
        .is_none()
    );
    render(Bpmn, &larger);
}

#[test]
fn an_empty_plane_and_process_are_fillable_without_manual_xml_expansion() {
    let s = r#"<definitions xmlns="http://www.omg.org/spec/BPMN/20100524/MODEL" xmlns:b="http://www.omg.org/spec/BPMN/20100524/DI" xmlns:c="http://www.omg.org/spec/DD/20100524/DC" xmlns:i="http://www.omg.org/spec/DD/20100524/DI" targetNamespace="test"><process id="ready"/><b:BPMNDiagram><b:BPMNPlane bpmnElement="ready"/></b:BPMNDiagram></definitions>"#;
    let p = Layout::parse(Bpmn, s).unwrap();
    assert!(p.shapes.is_empty() && p.can_create());
    let next = p.create(s, Kind::Start, pos2(70., 110.)).unwrap();
    assert!(next.contains(r#"<process id="ready"><startEvent"#));
    let q = Layout::parse(Bpmn, &next).unwrap();
    assert_eq!(q.shapes[0].rect().min, pos2(70., 110.));
    render(Bpmn, &next);
}
