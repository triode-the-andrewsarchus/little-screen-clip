mod drawio;
mod process;
use super::super::tests::render;
use super::*;
use Format::{Bpmn, Drawio, Umlet};
use link::Bend;
const ORDER: &str = include_str!("../../../../../../docs/examples/diagrams/order.bpmn");
const DRAW: &str = include_str!("../../../../../../docs/examples/diagrams/pipeline.drawio");
const UML: &str =
    include_str!("../../../../../../docs/examples/diagrams/umlet/class-relations.uxf");
const ALL: [(Format, &str); 3] = [(Bpmn, ORDER), (Drawio, DRAW), (Umlet, UML)];

#[test]
fn shape_palettes_stay_in_one_row_at_fractional_split_widths() {
    let palette = AppPalette::for_appearance(little_clip_core::config::WorkbenchAppearance::Dark);
    for (format, source) in ALL {
        let mut layout = Layout::parse(format, source).unwrap();
        let ctx = egui::Context::default();
        clip_ui::test_support::run_ui(&ctx, Default::default(), |ui| {
            for (index, (title, _)) in kind::groups(format).iter().enumerate() {
                layout.tools.group = index;
                for width in [341.3, 416.75, 615.5, 722.1, 725.36, 733.92, 941.] {
                    let row = ui
                        .scope(|ui| {
                            ui.set_width(width);
                            layout.palette(ui, &palette);
                        })
                        .response
                        .rect;
                    assert!(
                        row.height() <= 56.,
                        "{format:?} {title} at {width}: {row:?}"
                    );
                }
            }
        });
    }
}

#[test]
fn unlabeled_umlet_shapes_keep_their_geometry_and_gain_a_label() {
    let s = "<diagram><element><id>UMLClass</id><coordinates><x>20</x><y>10</y><w>80</w><h>40</h></coordinates><panel_attributes/></element></diagram>";
    let layout = Layout::parse(Format::Umlet, s).unwrap();
    assert_eq!(layout.shapes[0].caption.value, "");
    let renamed = layout.rename(s, Pick::Port(0.into()), "A & B").unwrap();
    assert!(renamed.contains("<panel_attributes>A &amp; B</panel_attributes>"));
    assert_eq!(
        Layout::parse(Umlet, &renamed).unwrap().shapes[0]
            .caption
            .value,
        "A & B"
    );
    let moved = layout
        .move_shape(s, 0, layout.shapes[0].rect().translate(vec2(10., 0.)))
        .unwrap();
    assert_eq!(moved, s.replace("<x>20", "<x>30"));
}

#[test]
fn old_umlet_envelopes_keep_class_names_and_editable_geometry() {
    let source = "<umlet_diagram><element><type>com.umlet.element.base.Class</type>\
        <coordinates><x>20</x><y>10</y><w>80</w><h>40</h></coordinates>\
        <panel_attributes>Person</panel_attributes></element></umlet_diagram>";
    let layout = Layout::parse(Umlet, source).unwrap();
    assert_eq!(layout.shapes[0].kind, Kind::Class);
    let moved = layout
        .move_shape(source, 0, layout.shapes[0].rect().translate(vec2(10., 0.)))
        .unwrap();
    assert_eq!(moved, source.replace("<x>20", "<x>30"));
    render(Umlet, &moved);
}

#[test]
fn move_preserves_xml_and_moves_bpmn_waypoints() {
    for (f, s) in ALL {
        let plan = Layout::parse(f, s).unwrap();
        let rect = plan.shapes[0].rect();
        let next = plan
            .move_shape(s, 0, rect.translate(vec2(11., 10.)))
            .unwrap();
        if f == Bpmn {
            assert!(next.contains("waypoint x=\"87\" y=\"140\""))
        }
        if f == Umlet {
            assert!(next.contains("21;30;150;20"))
        }
        let moved = Layout::parse(f, &next).unwrap();
        assert_eq!(moved.move_shape(&next, 0, rect).unwrap(), s);
        render(f, &next);
    }
}

#[test]
fn bpmn_activities_and_flow_references_change_as_one_edit() {
    let s=ORDER.replace(r#"<userTask id="review" name="Review order"/>"#,
        r#"<userTask id="review" name="Review order"><incoming>a</incoming><outgoing>b</outgoing></userTask>"#);
    let plan = Layout::parse(Bpmn, &s).unwrap();
    let next = plan.create(&s, Kind::Service, pos2(300., 300.)).unwrap();
    let added = Layout::parse(Bpmn, &next).unwrap();
    let flow = added.connect(&next, 1, 4).unwrap();
    let result = Layout::parse(Bpmn, &flow).unwrap();
    assert_eq!(result.links[3].from, Some(1));
    assert_eq!(result.links[3].to, Some(4));
    assert!(flow.contains("<incoming>clip2</incoming></serviceTask>"));
    assert!(flow.contains("<outgoing>b</outgoing><outgoing>clip2</outgoing>"));
    assert_eq!(flow.matches("bpmnElement=\"clip2\"").count(), 1);
    assert!(result.connect(&flow, 3, 0).is_none());
    assert!(result.connect(&flow, 1, 4).is_none());
    assert!(result.removable(Pick::Port(4.into())).is_empty());
    render(Bpmn, &flow);
    let mut result = result;
    let without = result.remove(&flow, Pick::Link(3)).unwrap();
    assert!(!without.contains("clip2"));
    render(Bpmn, &without);
}

#[test]
fn every_shape_and_connection_in_the_palette_round_trips() {
    for (f, s) in ALL {
        let original = Layout::parse(f, s).unwrap();
        let count = original.shapes.len();
        let mut text = s.to_owned();
        for (i, kind) in kind::palette(f).enumerate() {
            let plan = Layout::parse(f, &text).unwrap();
            let at = pos2(20. + 185. * (i % 4) as f32, 400. + 150. * (i / 4) as f32);
            text = plan.create(&text, kind, at).unwrap();
            let next = Layout::parse(f, &text).unwrap();
            let added = &next.shapes[count + i];
            assert_eq!(added.kind, kind);
            assert_eq!(added.rect().min, at);
        }
        let plan = Layout::parse(f, &text).unwrap();
        text = plan.connect(&text, count, count + 1).unwrap();
        let after = Layout::parse(f, &text).unwrap();
        assert_eq!(after.links.len(), original.links.len() + 1);
        assert_eq!(after.links.last().unwrap().from, Some(count));
        assert_eq!(after.links.last().unwrap().to, Some(count + 1));
        render(f, &text);
    }
}

#[test]
fn bends_are_editable_and_reversible_in_the_three_coordinate_systems() {
    for (f, s) in ALL {
        let plan = Layout::parse(f, s).unwrap();
        let line = &plan.links[0];
        let at = pos2(270., 230.);
        let next = line.bend(s, 1, Bend::Add(at)).unwrap();
        let bent = Layout::parse(f, &next).unwrap();
        assert_eq!(bent.links[0].base[1], at);
        let next = bent.links[0]
            .bend(&next, 1, Bend::Move(at + vec2(40., 0.)))
            .unwrap();
        let moved = Layout::parse(f, &next).unwrap();
        assert_eq!(moved.links[0].base[1], pos2(310., 230.));
        let cleared = moved.links[0].bend(&next, 1, Bend::Remove).unwrap();
        let after = Layout::parse(f, &cleared).unwrap();
        assert_eq!(after.links[0].base, line.base);
        assert_eq!(after.links[0].caption.value, line.caption.value);
        render(f, &next);
    }
}

#[test]
fn drawio_missing_origin_and_style_preserve_single_quoted_attributes() {
    let s = DRAW
        .replace(r#"x="20" y="20" "#, "")
        .replace("value=\"Source\"", "value='Source'")
        .replace(
            "style=\"rounded=1;whiteSpace=wrap;html=1;fillColor=#dae8fc;strokeColor=#6c8ebf;\" ",
            "",
        );
    let plan = Layout::parse(Drawio, &s).unwrap();
    assert_eq!(plan.shapes[0].rect().min, Pos2::ZERO);
    let next = plan
        .move_shape(&s, 0, plan.shapes[0].rect().translate(vec2(25., 30.)))
        .unwrap();
    assert_eq!(
        Layout::parse(Drawio, &next).unwrap().shapes[0].rect().min,
        pos2(25., 30.)
    );
    let name = "Alice's \"A&B\"";
    let renamed = plan.rename(&s, Pick::Port(0.into()), name).unwrap();
    assert_eq!(
        Layout::parse(Drawio, &renamed).unwrap().shapes[0]
            .caption
            .value,
        name
    );
    let painted = patches(&s, vec![plan.shapes[0].paint.fill(&s, "#aabbcc").unwrap()]);
    assert!(painted.contains("style=\"fillColor=#aabbcc;\""));
}

#[test]
fn invalid_uml_relations_stay_in_source_and_out_of_the_editable_paths() {
    for points in [
        "1;2",
        "1;2;3;4;5",
        "1;2;3;NaN",
        "1;2;3;100001",
        &"1;2;".repeat(257),
    ] {
        let s = UML.replace("10;20;150;20", points);
        let layout = Layout::parse(Umlet, &s).unwrap();
        assert!(layout.links.is_empty());
    }
    let s = UML.replace("10;20;150;20", &"1;2;".repeat(256));
    assert_eq!(Layout::parse(Umlet, &s).unwrap().links[0].base.len(), 256);
}

#[test]
fn free_uml_points_do_not_attach_to_a_nearby_class() {
    let s = UML.replace("10;20;150;20", "23;20;150;20");
    let plan = Layout::parse(Umlet, &s).unwrap();
    assert_eq!(plan.links[0].from, None);
    let next = plan
        .move_shape(&s, 0, plan.shapes[0].rect().translate(vec2(0., 75.)))
        .unwrap();
    assert!(next.contains("23;20;150;20"));
}

#[test]
fn uml_members_and_attributes_keep_their_sections_and_entities() {
    let plan = Layout::parse(Umlet, UML).unwrap();
    let Style::Ux(panel) = &plan.shapes[0].paint.source else {
        panic!()
    };
    let name = "+serialize(): A & B";
    let next = patches(UML, vec![panel.member(UML, true, name).unwrap()]);
    assert_eq!(next.replace("+serialize(): A &amp; B\n", ""), UML);
    assert!(next.contains("+serialize(): A &amp; B\nbg="));
    let next = patches(UML, vec![panel.member(UML, false, "-buffer").unwrap()]);
    assert!(next.contains("Identity\n-buffer\n--\n+read"));
    render(Umlet, &next);
}

#[test]
fn a_new_shortcut_goes_around_the_decision_and_existing_flow() {
    let plan = Layout::parse(Bpmn, ORDER).unwrap();
    let path = plan.connection_path(1, 3, None);
    let decision = plan.shapes[2].rect();
    assert_eq!(path.len(), 4);
    assert!(
        path.array_windows::<2>()
            .all(|[a, b]| canvas::clear_segment(*a, *b, &[decision]))
    );
    let text = plan.connect(ORDER, 1, 3).unwrap();
    let next = Layout::parse(Bpmn, &text).unwrap();
    assert_eq!(next.links.last().unwrap().base, path);
    render(Bpmn, &text);
}

#[test]
fn orthogonal_paths_use_the_native_router_with_one_authored_handle() {
    let plan = Layout::parse(Drawio, DRAW).unwrap();
    let next = plan.links[0]
        .bend(DRAW, 1, Bend::Add(pos2(190., 120.)))
        .unwrap();
    let after = Layout::parse(Drawio, &next).unwrap();
    let line = &after.links[0];
    let path = line.project(&after.shapes, None, line.base.clone());
    assert_eq!(line.bend_count(), 1);
    assert_eq!(path.len(), 6);
    assert!(
        path.array_windows::<2>()
            .all(|[a, b]| a.x == b.x || a.y == b.y)
    );
    assert_eq!(after.hit(pos2(190., 120.), 1.), Some(Pick::Link(0)));
    assert_ne!(after.hit(pos2(190., 80.), 1.), Some(Pick::Link(0)));
}

#[test]
fn colors_and_names_in_sparse_bpmn_preserve_namespaces_and_extensions() {
    let s = ORDER
        .replace(r#" name="Order received""#, "")
        .replace("xmlns:paint", "xmlns:hue")
        .replace("paint:", "hue:");
    let plan = Layout::parse(Bpmn, &s).unwrap();
    let renamed = plan.rename(&s, Pick::Port(0.into()), "Begin <&>").unwrap();
    assert_eq!(renamed.replace(" name=\"Begin &lt;&amp;&gt;\"", ""), s);
    let painted = patches(&s, vec![plan.shapes[3].paint.fill(&s, "#ff00aa").unwrap()]);
    assert!(painted.contains("hue:fill=\"#ff00aa\""));
    render(Bpmn, &painted);
}

#[test]
fn uml_reconnect_uses_the_new_relation_bounds_and_preserves_end_descriptions() {
    let p = Layout::parse(Umlet, UML).unwrap();
    let next = p.reroute(UML, 0, [2, 1], false).unwrap();
    let after = Layout::parse(Umlet, &next).unwrap();
    assert_eq!(after.links[0].endpoints(), Some([2, 1]));
    assert_eq!(after.links[0].base.len(), 4);
    assert!(next.contains("m1=1\nm2=*\nsupplies"));
    render(Umlet, &next);
}

#[test]
fn saved_uml_zoom_and_relation_points_use_their_own_units() {
    let s = UML
        .replace("<zoom_level>10", "<zoom_level>8")
        .replace("<x>210</x><y>70</y>", "<x>212</x><y>74</y>")
        .replace("10;20;150;20", "10;20;185;20");
    let p = Layout::parse(Umlet, &s).unwrap();
    let line = &p.links[0];
    assert_eq!(line.endpoints(), Some([0, 1]));
    assert_eq!(line.base, [pos2(220., 90.), pos2(360., 90.)]);
    let next = p
        .move_shape(&s, 0, p.shapes[0].rect().translate(vec2(8., 0.)))
        .unwrap();
    assert!(next.contains("20;20;185;20"));
    let q = Layout::parse(Umlet, &next).unwrap();
    assert_eq!(q.links[0].endpoints(), Some([0, 1]));
    assert_eq!(q.tools.grid(pos2(7., 129.)), pos2(8., 128.));
    assert!(Layout::parse(Umlet, &s.replace("<zoom_level>8", "<zoom_level>0")).is_err());
    render(Umlet, &next);
}

#[test]
fn grouped_uml_rows_round_trip_escaped_content_and_indentation() {
    let s = UML
        .replace(
            "-revision: Identity",
            "  -value: A &amp; B\n   -λ: Identity",
        )
        .replace("<element>", "<group><element>")
        .replace("</element>", "</element></group>")
        .replace('\n', "\r\n");
    let mut plan = Layout::parse(Umlet, &s).unwrap();
    assert_eq!((plan.shapes.len(), plan.links.len()), (5, 1));
    plan.select(Some(Pick::Port(0.into())));
    assert_eq!(plan.row_at(pos2(62., 75.)).unwrap().0, 2);
    let Style::Ux(panel) = &plan.shapes[0].paint.source else {
        panic!()
    };
    let next = plan.update_row(&s, 3, "-labels: Vec<Key>").unwrap();
    assert_eq!(
        next,
        s.replace("   -λ: Identity", "-labels: Vec&lt;Key&gt;")
    );
    let swapped = panel.move_line(&s, 3, true).unwrap();
    assert_eq!(
        swapped,
        s.replace(
            "  -value: A &amp; B\r\n   -λ: Identity",
            "   -λ: Identity\r\n  -value: A &amp; B"
        )
    );
    assert!(panel.move_line(&s, 3, false).is_none());
    assert!(plan.update_row(&s, 3, "bg=yellow").is_none());
    assert!(plan.update_row(&s, 3, "--").is_none());
    let removed = patches(&s, vec![panel.delete_line(&s, 3).unwrap()]);
    assert_eq!(removed, s.replace("   -λ: Identity\r\n", ""));
    render(Umlet, &swapped);
}

#[test]
fn uml_body_text_and_relation_properties_survive_independent_changes() {
    let p = Layout::parse(Umlet, UML).unwrap();
    let Style::Ux(note) = &p.shapes[2].paint.source else {
        panic!()
    };
    let next = patches(UML, vec![note.add_note_line(UML, "Ready & done").unwrap()]);
    assert_eq!(
        next,
        UML.replace("bg=yellow", "Ready &amp; done\nbg=yellow")
    );
    let Style::Ux(relation) = p.links[0].style.as_ref().unwrap() else {
        panic!()
    };
    let composition = patches(
        UML,
        vec![
            relation.set(UML, "lt", "<<<<<-").unwrap(),
            relation.set(UML, "m2", "").unwrap(),
        ],
    );
    let after = Layout::parse(Umlet, &composition).unwrap();
    assert_eq!(after.links[0].tips[0], Tip::Diamond(true));
    assert!(!composition.contains("m2="));
    assert!(composition.contains("m1=1\nsupplies"));
    render(Umlet, &composition);
}
