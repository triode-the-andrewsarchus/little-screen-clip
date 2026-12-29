use super::*;
use clip_harness::report::core;

fn project() -> Arc<Model> {
    Arc::new(Model::parse(clip_harness::examples::EXAMPLES[0].1).unwrap())
}

#[test]
fn picking_a_reordered_conductor_is_independent_of_header_selection() {
    let m = project();
    let cable = m.drawing.blocks.iter().find(|b| b.name == "W1").unwrap();
    let mut editor = WireEditor {
        model: Some(m.clone()),
        ..Default::default()
    };
    let hit = Hit::test(&m.drawing, cable.rect.center_top() + vec2(0., 10.), 1.);
    let block = &m.drawing.blocks[hit.header.unwrap()];
    editor.pick_part(block.body);
    assert!(editor.designer.whole);
    assert!(editor.connected.is_empty());
    editor.restore_selection();
    assert!(editor.connected.is_empty());
    let shield = Hit::test(&m.drawing, cable.center(0), 1.);
    assert_eq!(
        shield.port,
        Some(Endpoint::Cable {
            cable: 0,
            conductor: Conductor::Shield
        })
    );
    let hot = Hit::test(&m.drawing, cable.center(1), 1.);
    assert_eq!(hot.port, Some(core(0, 0)));
    editor.pick(hot.port.unwrap());
    assert!(!editor.designer.whole);
    assert_eq!(editor.label, "Hot");
    assert_eq!(editor.color, "RD");
    assert!(editor.connected.contains(&Endpoint::Pin {
        connector: 0,
        pin: 1
    }));
    assert!(!editor.connected.contains(&shield.port.unwrap()));
}

#[test]
fn each_wire_path_and_its_visible_terminal_have_one_pick_identity() {
    let m = project();
    for t in &m.drawing.traces {
        let [a, b] = [t.points[0], *t.points.last().unwrap()];
        let hit = Hit::test(&m.drawing, a.lerp(b, 0.5), 0.8);
        let id = hit.trace.unwrap();
        assert!(matches!(id, Endpoint::Cable { .. }));
        assert!(t.endpoints.contains(&id));
        assert_eq!(Hit::test(&m.drawing, a, 1.).port, Some(t.endpoints[0]));
        assert_eq!(Hit::test(&m.drawing, b, 1.).port, Some(t.endpoints[1]));
        let bounds = net_bounds(&m.drawing, &m.report.trace(id));
        assert!(bounds.contains(a) && bounds.contains(b));
    }
    let h = m.editable.harness();
    let folded = Drawing::new(h, &m.build, &HashSet::from(["W1".into()]));
    let cable = folded.blocks.iter().find(|b| b.folded).unwrap();
    let hit = Hit::test(&folded, cable.center(0), 0.8);
    assert!(hit.header.is_some() && hit.port.is_none());
}

#[test]
fn suggested_socket_is_a_view_only_preview_until_explicitly_accepted() {
    let m = project();
    assert!(m.build.items["J1"].definition().is_none());
    assert_eq!(m.part(0).gender(), Gender::Receptacle);
    assert_eq!(m.part(1).gender(), Gender::Plug);
    assert!(
        m.report
            .issues
            .rows
            .iter()
            .any(|r| r.cells[2].contains("housing"))
    );
    let native = m.editable.harness();
    assert_eq!(native.connectors[0].pins[1].label.as_deref(), Some("Hot"));
}
