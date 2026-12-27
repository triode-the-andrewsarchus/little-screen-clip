use super::*;
use crate::diagram::{ImagePolicy, figure::Mark, rasterize_svg};

const NESTED: &str = r#"{ direction: row; gap: 44; .hot { fill: #fa0; gap: 10 } }
|group#g| "Team" [
 |box#a| "Api" .hot; |cyl#b| "SQL"
 a:right -> b:left "Find"
 |oval| "anonymous"
]
g.a -> other -> cache & special "stack"
|diamond#question| -> other
|#other| "Service"
"#;

#[test]
fn marks_resolve_local_and_qualified_links_without_changing_pixels() {
    let source = NESTED.replace('\n', "\r\n");
    let scene = Scene::read(&source).unwrap();
    assert_eq!(scene.omitted, 0);
    assert_eq!(&source[scene.sheet.value(&source, "gap").unwrap()], "44");
    let (marked, _) = svg(&source).unwrap();
    let doc = roxmltree::Document::parse(&marked).unwrap();
    let ids: Vec<_> = doc
        .descendants()
        .filter_map(|n| Mark::read(n.attribute("id")?))
        .collect();
    assert!(
        ids.iter()
            .any(|m| matches!(m,Mark::Plane{width,..} if *width>0.))
    );
    for part in &scene.items {
        let expected = match &part.kind {
            Kind::Node { .. } => 1,
            Kind::Link { pairs, .. } => pairs.len(),
        };
        let count = ids
            .iter()
            .filter(|m| matches!(m, Mark::Statement(span) if *span==part.mark))
            .count();
        assert_eq!(expected, count, "{part:?}");
    }
    assert_eq!(ids.len(), 14);
    let original = lini::compile_str_with(
        &source,
        &lini::Options {
            static_mode: true,
            no_fs: true,
            ..Default::default()
        },
    )
    .unwrap();
    let pixels = |data| rasterize_svg(data, true, ImagePolicy::Block).unwrap().png;
    assert_eq!(pixels(original), pixels(marked));
}

#[test]
fn classes_strings_and_comments_do_not_steal_keys_or_scopes() {
    let text = r#"{ direction: column; .hot { stroke: red; fill: pink } }
|box#api-server| "Get \"page\" 猫 & <\"; // []" .hot { translate: -10 20; fill: #ffee99 } // [
|#alpha| "hello"
api-server --> alpha & beta "queued" { stroke: #009988; stroke-width: 3 }
beta <-> alpha // ]
"#;
    let scene = Scene::read(text).unwrap();
    let first = &scene.items[0];
    assert_eq!(first.address(), Some("api-server"));
    assert_eq!(first.label_text(text), "Get \"page\" 猫 & <\"; // []");
    assert_eq!(&text[first.style.value(text, "fill").unwrap()], "#ffee99");
    assert!(scene.sheet.value(text, "fill").is_none());
    assert_eq!(&text[scene.items[2].mark.clone()], "-->");
    assert!(matches!(&scene.items[2].kind,Kind::Link {shared:true,pairs} if pairs.len()==2));
    assert_eq!(scene.items[3].address(), Some("beta"));
    assert!(scene.items[3].implicit());
}

#[test]
fn bounded_or_incomplete_source_keeps_the_render_only_path() {
    assert!(Scene::read("|group#a| [ |box|").is_err());
    assert!(Scene::read(&"[".repeat(64)).is_err());
    assert!(Scene::read(&"|box|\n".repeat(65)).is_err());
    assert!(Scene::read(&"a -> b\n".repeat(257)).is_err());
    for pos in (0..NESTED.len()).filter(|&i| NESTED.is_char_boundary(i)) {
        let _ = Scene::read(&NESTED[..pos]);
    }
}
