//! Only bundled Iconify data can reach the renderer. There is no URL resolver.
use super::super::icons::{BRANDS, MATERIAL, Pack, SOLID};
use super::source;
use merman::svg::{IconPack, IconRegistry};
use roxmltree::Node;
use std::{collections::HashMap, sync::LazyLock};

pub(super) fn registry() -> Result<IconRegistry, String> {
    static REGISTRY: LazyLock<Result<IconRegistry, String>> = LazyLock::new(|| {
        IconRegistry::from_packs([
            IconPack::new(MATERIAL),
            IconPack::new(SOLID),
            IconPack::new(BRANDS),
        ])
        .map_err(|error| format!("Bundled Mermaid icons: {error}"))
    });
    REGISTRY.clone()
}

fn solid(icon: &str) -> Option<String> {
    // Merman's mindmap layout marks icon nodes but its portable SVG contains
    // only the caption. Mindmap uses CSS classes instead of Iconify names.
    let brands = icon.starts_with("fa6-brands:")
        || icon
            .split_whitespace()
            .any(|c| matches!(c, "fab" | "fa-brands"));
    let pack = if brands { Pack::Brands } else { Pack::Solid };
    let name = icon
        .strip_prefix("fa6-solid:")
        .or_else(|| icon.strip_prefix("fa6-brands:"))
        .or_else(|| {
            icon.split_whitespace()
                .filter(|c| !matches!(*c, "fa-solid" | "fa-brands"))
                .find_map(|c| c.strip_prefix("fa-"))
        })?;
    // The mindmap stylesheet colors all paths like the surrounding node.
    Some(pack.svg(name, 16, "#24364a")?.replace(
        r##"fill="#24364a""##,
        r##"style="fill:#24364a;stroke:none""##,
    ))
}

fn icon_slot(node: Node<'_, '_>, icon: &str) -> Option<String> {
    let offset = node
        .attribute("transform")?
        .parse::<svgtypes::Transform>()
        .ok()?;
    let top = -offset.f - 8.;
    // The layout reserves 20 px on each side of the caption. Share this
    // padding between glyph and text without scaling or moving the node.
    Some(format!(r#"<g transform="translate(-22 {top})">{icon}</g>"#))
}

pub(super) fn mindmap(svg: &mut String, input: &str) -> Result<bool, String> {
    let source::Model::Mindmap(model) = source::read(input)? else {
        return Ok(false);
    };
    let mut icons = model
        .nodes
        .into_iter()
        .filter_map(|node| Some((format!("mindmap-node_{}", node.id), node.icon?)))
        .collect::<HashMap<_, _>>();
    let mut missing = false;
    let mut edits = Vec::new();
    let doc = super::super::engine_document(svg)?;
    for node in doc.descendants().filter(|n| n.has_tag_name("g")) {
        let Some(name) = node.attribute("id").and_then(|id| icons.remove(id)) else {
            continue;
        };
        let slot = node
            .children()
            .find(|n| n.attribute("class") == Some("label"));
        let Some((label, glyph)) = slot.zip(solid(&name)) else {
            missing = true;
            continue;
        };
        let Some(mark) = icon_slot(label, &glyph) else {
            missing = true;
            continue;
        };
        let start = label.range().start;
        let end = label.range().end;
        let Some(content) = label.first_element_child() else {
            missing = true;
            continue;
        };
        let pos = content.range().start;
        edits.push((start..start, r#"<g transform="translate(10 0)">"#.into()));
        edits.push((pos..pos, mark));
        edits.push((end..end, "</g>".into()));
    }
    *svg = little_clip_core::diagram::apply_edits(svg, edits)?;
    Ok(missing || !icons.is_empty())
}

#[cfg(test)]
mod tests {
    #[test]
    fn offline_icons_follow_the_named_node() {
        let (image, warnings) = super::super::svg("mindmap\n  root((Trip))\n    Budget\n      ::icon(fa fa-wallet)\n    Activities\n      ::icon(fa fa-person-hiking)").unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(image.matches("#24364a").count() >= 2);
        let (_, warnings) = super::super::svg(
            "mindmap\n  root((Trip))\n    Budget\n      ::icon(fa fa-no-such-symbol)",
        )
        .unwrap();
        assert!(warnings.iter().any(|w| w.contains("icon")));
    }

    #[test]
    fn configured_file_icons_replace_the_question_mark_glyph() {
        let (image, warnings) = super::super::svg("---\nconfig:\n  treeView:\n    showIcons: true\n    defaultIconPack: material-icon-theme\n    filenameIcons:\n      Dockerfile: docker\n    extensionIcons:\n      .ts: typescript\n      .tsx: react-ts\n---\ntreeView-beta\n  project/\n    App.tsx\n    api.ts\n    Dockerfile").unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(image.contains("#0288d1"));
        assert!(!image.contains("#087ebf"));
    }
}
