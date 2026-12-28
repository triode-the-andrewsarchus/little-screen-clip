use super::{Target, artwork};
use crate::diagram::d2;
use Target::{Link, Row, Shape};

fn geometry(tree: &resvg::usvg::Tree) -> impl Fn(Target<'_>) -> resvg::usvg::Rect + '_ {
    move |id: Target<'_>| {
        let node = tree.node_by_id(&id.key()).unwrap();
        node.abs_bounding_box()
            .or_else(|| node.abs_stroke_bounding_box())
            .unwrap()
    }
}

const TABLES: &str = include_str!("../../../../../docs/examples/diagrams/tables.d2");

#[test]
fn explicit_engines_override_row_routing_and_the_default_matches_elk() {
    let preview = |engine: &str| {
        let source = format!("vars: {{ d2-config: {{ layout-engine: {engine} }} }}\n{TABLES}");
        d2::render(&source).unwrap().png
    };
    let implicit = d2::render(TABLES).unwrap().png;
    assert!(implicit == preview("elk"));
    assert!(implicit != preview("dagre"));
    assert!(implicit != preview("tala"));
}

#[test]
fn native_fields_match_the_painted_rows_and_link_after_viewport_translation() {
    let native = d2::render(TABLES).unwrap();
    let tree = artwork(&native.svg).unwrap().tree;
    let bounds = geometry(&tree);
    let posts = bounds(Shape("posts"));
    let users = bounds(Shape("users"));
    let key = bounds(Row("posts", "user_id"));
    let author = bounds(Link("(posts -> users)[0]"));
    assert!(key.top() > bounds(Row("posts", "post_id")).top());
    assert!((key.bottom() - posts.bottom()).abs() < 0.1);
    assert!(posts.right() < author.left() && author.right() < users.left());
    for row in [key, bounds(Row("users", "id"))] {
        let row_y = (row.top() + row.bottom()) * 0.5;
        let wire_y = (author.top() + author.bottom()) * 0.5;
        assert!((row_y - wire_y).abs() <= 1., "{row_y} vs {wire_y}");
    }
    // Check mapped pixels too. Group coordinates include D2's outer padding.
    let pixels = image::load_from_memory(&native.png).unwrap().to_rgb8();
    let sx = pixels.width() as f32 / tree.size().width();
    let sy = pixels.height() as f32 / tree.size().height();
    for at in [posts, users] {
        let x = (at.left() * sx).round() as u32;
        let y = ((at.top() + 8.) * sy).round() as u32;
        assert!(pixels[(x - 6, y)].0.into_iter().all(|v| v > 240));
        assert!(pixels[(x + 6, y)].0.into_iter().all(|v| v < 70));
    }
}

#[test]
fn absolute_paths_and_display_order_come_from_native_artwork() {
    let native = d2::render(
        r#"outer: {
      "x.y": Machine {shape: class; +run(): void; -id: int}
      b: Thing
      "x.y" -> b: message
    }"#,
    )
    .unwrap();
    let tree = artwork(&native.svg).unwrap().tree;
    let class = r#"outer."x.y""#;
    let bounds = geometry(&tree);
    assert!(bounds(Shape("outer")).width() > bounds(Shape(class)).width());
    assert!(bounds(Row(class, "id")).bottom() <= bounds(Row(class, "run()")).top() + 0.1);
    assert!(
        tree.node_by_id(&Link(r#"outer.("x.y" -> b)[0]"#).key())
            .is_some()
    );
}

#[test]
fn generated_ids_are_not_taken_from_css_or_user_controlled_descendants() {
    let outer = |body: &str| {
        format!(
            r#"<svg data-d2-version="v0.9.0" viewBox="0 0 80 40">
      <svg class="native d2-svg" viewBox="0 0 80 40">{body}</svg>
    </svg>"#
        )
    };
    let item = r#"<g class="YQ== Yg==" id="d2-clip-node_Yg">
      <g class="shape"><rect x="0" y="0" width="12" height="15"/>
      <g id="d2-clip-edge_bad"><path d="M0,0 L35,35"/></g>
      </g></g>"#;
    let tree = artwork(&outer(item)).unwrap().tree;
    assert!(tree.node_by_id(&Shape("a").key()).is_some());
    assert!(tree.node_by_id(&Shape("b").key()).is_none());
    assert!(tree.node_by_id("d2-clip-edge_bad").is_none());
    let caption = r#"<text x="6" y="26" style="text-anchor:middle;font-size:10px">Name</text>"#;
    let titled = item.replace("</g></g>", &format!("</g>{caption}</g>"));
    let tree = artwork(&outer(&titled)).unwrap().tree;
    assert!(geometry(&tree)(Shape("a")).bottom() > 26.);
    assert!(artwork(&outer(&item.repeat(2))).is_err());
    assert!(artwork(r#"<svg id="d2-clip-node_YQ" viewBox="0 0 5 5"/>"#).is_err());
}
