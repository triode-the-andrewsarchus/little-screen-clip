use super::*;
const RELEASE: &str = include_str!("../../../../../../../docs/examples/diagrams/release.drawio");

fn first() -> &'static str {
    &RELEASE[RELEASE.find("<mxGraphModel").unwrap()..RELEASE.find("</diagram>").unwrap()]
}

#[test]
fn nested_shapes_wrappers_and_connections_keep_world_and_local_coordinates_distinct() {
    let s = first();
    let plan = Layout::parse(Drawio, s).unwrap();
    assert_eq!((plan.shapes.len(), plan.links.len()), (8, 5));
    let node = &plan.shapes[2];
    assert_eq!(node.id, "source");
    assert_eq!(node.name(), "Repository");
    assert_eq!(node.rect().min, pos2(80., 90.));
    assert_eq!(plan.links[0].from, Some(2));
    assert_eq!(plan.hit(pos2(140., 45.), 1.), Some(Pick::Port(0.into())));
    assert_eq!(plan.hit(pos2(80., 80.), 1.), None);
    assert_eq!(plan.hit(pos2(160., 115.), 1.), Some(Pick::Port(2.into())));
    let renamed = plan
        .rename(s, Pick::Port(2.into()), "Files & build")
        .unwrap();
    assert_eq!(renamed, s.replace("Repository", "Files &amp;amp; build"));
    let next = plan
        .move_shape(s, 2, node.rect().translate(vec2(10., -5.)))
        .unwrap();
    assert_eq!(next, s.replace(r#"x="40" y="60""#, r#"x="50" y="55""#));
    let edit = plan
        .move_shape(s, 0, plan.shapes[0].rect().translate(vec2(20., 10.)))
        .unwrap();
    assert_eq!(edit, s.replace(r#"x="40" y="30""#, r#"x="60" y="40""#));
    let after = Layout::parse(Drawio, &edit).unwrap();
    assert_eq!(after.shapes[2].rect().min, pos2(100., 100.));
    assert_eq!(after.shapes[6].rect(), plan.shapes[6].rect());
}

#[test]
fn nested_bends_stay_local_and_track_their_parent() {
    let s = first();
    let plan = Layout::parse(Drawio, s).unwrap();
    let next = plan.links[0]
        .bend(s, 1, Bend::Add(pos2(240., 70.)))
        .unwrap();
    assert!(next.contains(r#"<mxPoint x="200" y="40"/>"#));
    let after = Layout::parse(Drawio, &next).unwrap();
    assert_eq!(after.links[0].base[1], pos2(240., 70.));
    let moved = after.links[0]
        .bend(&next, 1, Bend::Move(pos2(255., 80.)))
        .unwrap();
    assert_eq!(
        moved,
        next.replace(r#"x="200" y="40""#, r#"x="215" y="50""#)
    );
    let group = &after.shapes[0];
    let layout = after
        .move_shape(&next, 0, group.rect().translate(vec2(30., 50.)))
        .unwrap();
    assert_eq!(
        Layout::parse(Drawio, &layout).unwrap().links[0].base[1],
        pos2(270., 120.)
    );
    render(Drawio, &layout);
}

#[test]
fn create_and_reparent_across_swimlanes_leave_other_adjustments_alone() {
    let s = first();
    let plan = Layout::parse(Drawio, s).unwrap();
    let added = plan.create(s, Kind::Box, pos2(90., 80.)).unwrap();
    assert!(added.contains(r#"parent="build"><mxGeometry x="50" y="50""#));
    let node = &plan.shapes[2];
    let next = plan
        .move_shape(s, 2, node.rect().translate(vec2(0., 200.)))
        .unwrap();
    assert_eq!(
        next,
        s.replacen(r#"parent="build""#, r#"parent="deploy""#, 1)
    );
    assert_eq!(
        Layout::parse(Drawio, &next).unwrap().shapes[2].rect().top(),
        290.
    );
}

#[test]
fn hidden_layers_and_relative_ports_never_become_absolute_edits() {
    let s=first().replace("</root>",r#"<mxCell id="extra" value="Notes" parent="0" visible="0"/>
    <mxCell id="hidden" vertex="1" parent="extra"><mxGeometry width="80" height="40"/></mxCell>
    <mxCell id="port" vertex="1" parent="test"><mxGeometry x="1" y="0.5" width="10" height="10" relative="1"><mxPoint x="-5" y="-5" as="offset"/></mxGeometry></mxCell>
    </root>"#);
    let p = Layout::parse(Drawio, &s).unwrap();
    assert_eq!(p.layers.len(), 2);
    assert_eq!(p.shapes.len(), 9);
    let port = &p.shapes[8];
    assert_eq!(port.rect().center(), p.shapes[3].rect().right_center());
    assert!(
        p.move_shape(&s, 8, port.rect().translate(Vec2::splat(10.)))
            .is_none()
    );
    let visible = patches(&s, vec![p.layers[1].toggle.put("1")]);
    assert_eq!(Layout::parse(Drawio, &visible).unwrap().shapes.len(), 10);
}

#[test]
fn formatted_labels_share_preview_text_and_preserve_unambiguous_wrappers() {
    let rich = first().replace("Repository", "&lt;b&gt;Source&lt;/b&gt;");
    let p = Layout::parse(Drawio, &rich).unwrap();
    assert_eq!(p.shapes[2].name(), "Source");
    let pick = Pick::Port(2.into());
    let next = p.rename(&rich, pick, "a < b & c").unwrap();
    assert_eq!(
        next,
        rich.replacen("&gt;Source&lt;", "&gt;a &amp;lt; b &amp;amp; c&lt;", 1)
    );
    assert_eq!(
        Layout::parse(Drawio, &next).unwrap().shapes[2].name(),
        "a < b & c"
    );
    let reloaded = Layout::parse(Drawio, &next).unwrap();
    assert_eq!(reloaded.rename(&next, pick, "Source").unwrap(), rich);
    let multi = rich.replace("Source&lt;", "Go&lt;/b&gt; now &amp;amp; &lt;i&gt;test&lt;");
    let p = Layout::parse(Drawio, &multi).unwrap();
    assert_eq!(p.shapes[2].name(), "Go now & test");
    assert!(p.rename(&multi, pick, "Source").is_none());
}

#[test]
fn route_replacement_is_local_to_the_selected_connection_and_preserves_styles() {
    let s = first().replacen(
        "endArrow=block;",
        "endArrow=block;custom;strokeColor=#873eff;",
        1,
    );
    let p = Layout::parse(Drawio, &s).unwrap();
    let changed = p.reroute(&s, 0, [2, 4], false).unwrap();
    assert!(changed.contains(r#"source="source" target="image" parent="build""#));
    assert!(changed.contains("endArrow=block;custom;strokeColor=#873eff;"));
    let modified = Layout::parse(Drawio, &changed).unwrap();
    assert_eq!(modified.links[0].endpoints(), Some([2, 4]));
    assert_eq!(modified.links[0].bend_count(), 2);
    let path = p.connection_path(2, 4, Some(0));
    assert_eq!(modified.links[0].base[1..3], path[1..3]);
    let direct = modified.reroute(&changed, 0, [2, 4], true).unwrap();
    let after = Layout::parse(Drawio, &direct).unwrap();
    assert_eq!(after.links[0].bend_count(), 0);
    assert!(direct.contains("strokeColor=#873eff;noEdgeStyle=1;"));
    assert_eq!(
        &s[p.links[1].source.start..],
        &direct[after.links[1].source.start..]
    );
}

#[test]
fn changing_shapes_keeps_user_defined_style_classes() {
    let s = first().replacen(
        "shape=folder;",
        "myStyle;shape=folder;gradientColor=none;",
        1,
    );
    let p = Layout::parse(Drawio, &s).unwrap();
    let Style::Mx(style) = &p.shapes[2].paint.source else {
        panic!()
    };
    let patch = style::mx_shape(style, Kind::Cloud).unwrap();
    let next = patches(&s, vec![patch]);
    assert!(next.contains("shape=cloud;myStyle;gradientColor=none;"));
    assert_eq!(
        Layout::parse(Drawio, &next).unwrap().shapes[2].kind,
        Kind::Cloud
    );
}
