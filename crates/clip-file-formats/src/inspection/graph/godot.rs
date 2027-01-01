use super::*;
use regex::Regex;

pub(super) fn read(text: &str, ext: &str) -> Result<Report, String> {
    let mut d = Diagram::new("Godot");
    d.sheet(if ext == "tscn" { "Scene" } else { "Resources" })?;
    let field = Regex::new(r#"(\w+)="((?:\\.|[^"\\])*)""#).map_err(|e| e.to_string())?;
    let mut sections = text.split("\n[").map(str::trim);
    let Some(first) = sections.next() else {
        return Err("Missing document".into());
    };
    if ext != "godot" && !first.starts_with("[gd_scene ") && !first.starts_with("[gd_resource ") {
        return Err("Expected a text scene or resource".into());
    }
    let initial = (ext == "godot").then(|| first.strip_prefix('[')).flatten();
    for s in initial.into_iter().chain(sections) {
        let Some((head, body)) = s.split_once(']') else {
            continue;
        };
        let kind = head.split_ascii_whitespace().next().unwrap_or("");
        let attrs: HashMap<_, _> = field
            .captures_iter(head)
            .map(|c| (c.get(1).unwrap().as_str(), c.get(2).unwrap().as_str()))
            .collect();
        let attr = |k| attrs.get(k).copied();
        // A project stores its title inside [application], not in the
        // section header used by scenes and resources.
        let project = (ext == "godot" && kind == "application")
            .then(|| {
                body.lines().find_map(|line| {
                    let (key, value) = line.split_once('=')?;
                    (key.trim() == "config/name").then(|| value.trim().trim_matches('"'))
                })
            })
            .flatten()
            .filter(|s| !s.is_empty());
        let name = project
            .or_else(|| attr("name"))
            .or_else(|| attr("path"))
            .or_else(|| attr("id"))
            .unwrap_or(kind);
        let parent = attr("parent").and_then(|p| d.ids.get(p).copied());
        if let Some(path) = attr("path").and_then(|s| s.strip_prefix("res://")) {
            d.report.media_reference(path);
        }
        let i = d.node(name, attr("type").unwrap_or(kind), s, parent, None)?;
        if kind == "node" {
            let path = match attr("parent") {
                Some(".") => name.into(),
                Some(p) => format!("{p}/{name}"),
                None => ".".into(),
            };
            d.ids.insert(path, i);
            let parent_pos = parent
                .and_then(|p| d.graph.nodes[p].scene)
                .unwrap_or_default();
            let offset = body.lines().find_map(vector);
            let [x, y] = offset.unwrap_or_default();
            let world = [parent_pos[0] + x, parent_pos[1] + y];
            if world.iter().all(|v| v.is_finite() && v.abs() < 1e8) {
                d.graph.nodes[i].scene = Some(world);
            }
            if let Some(pos) = offset {
                d.report.rows[i]
                    .value
                    .push_str(&format!("  [{}, {}]", pos[0], pos[1]));
            }
        }
    }
    d.finish()
}
fn vector(line: &str) -> Option<[f32; 2]> {
    let v = line
        .trim()
        .strip_prefix("position = Vector2(")?
        .strip_suffix(')')?;
    let (x, y) = v.split_once(',')?;
    Some([x.trim().parse().ok()?, y.trim().parse().ok()?])
}
#[test]
fn godot_keeps_nested_paths_and_missing_resources() {
    let r=read("[gd_scene format=3]\n[ext_resource path=\"res://media/a.png\" id=\"1\"]\n[node name=\"Main\" type=\"Node2D\"]\n[node name=\"Door\" parent=\".\"]\n[node name=\"Key\" parent=\"Door\"]","tscn").unwrap();
    let Visual::Graph(g) = r.visual else { panic!() };
    assert_eq!(g.nodes[3].parent, Some(2));
    assert_eq!(r.media[0].1, "media/a.png");
}
