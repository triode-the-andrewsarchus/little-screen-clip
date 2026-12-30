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
    let mut summary_parts = Vec::new();
    let mut project_name = None;
    let mut main_scene = None;
    let mut icon_path = None;
    let mut renderer = None;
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
        let name = attr("name")
            .or_else(|| attr("path"))
            .or_else(|| attr("id"))
            .unwrap_or(kind);
        let parent = attr("parent").and_then(|p| d.ids.get(p).copied());
        if let Some(path) = attr("path").and_then(|s| s.strip_prefix("res://")) {
            d.report.media_reference(path);
        }
        let i = d.node(name, attr("type").unwrap_or(kind), s, parent, None)?;
        if ext == "godot" {
            match kind {
                "application" => {
                    for (key, value) in kv_lines(body) {
                        match key {
                            "config/name" => {
                                project_name = Some(value.to_owned());
                                d.report.rows[i].value.push_str(&format!("  {value}"));
                            }
                            "run/main_scene" => {
                                main_scene = Some(value.to_owned());
                                d.report.rows[i].value.push_str(&format!("  scene={value}"));
                            }
                            "config/icon" => {
                                icon_path = Some(value.to_owned());
                                if let Some(rel) = value.strip_prefix("res://") {
                                    d.report.media_reference(rel);
                                }
                                d.report.rows[i].value.push_str(&format!("  icon={value}"));
                            }
                            _ => {}
                        }
                    }
                }
                "rendering" => {
                    for (key, value) in kv_lines(body) {
                        if matches!(
                            key,
                            "renderer/rendering_method" | "quality/driver/driver_name"
                        ) && renderer.is_none()
                        {
                            renderer = Some(value.to_owned());
                            d.report.rows[i]
                                .value
                                .push_str(&format!("  renderer={value}"));
                        }
                    }
                }
                _ => {}
            }
        }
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
    let mut report = d.finish()?;
    if ext == "godot" {
        if let Some(name) = project_name {
            summary_parts.push(name);
        }
        if let Some(backend) = renderer {
            summary_parts.push(backend);
        }
        if let Some(scene) = main_scene {
            summary_parts.push(format!("scene {scene}"));
        }
        if let Some(icon) = icon_path {
            summary_parts.push(format!("icon {icon}"));
        }
        if !summary_parts.is_empty() {
            if !report.summary.is_empty() {
                report.summary.push_str(" · ");
            }
            report.summary.push_str(&summary_parts.join(" · "));
        }
    }
    Ok(report)
}

fn kv_lines(body: &str) -> impl Iterator<Item = (&str, &str)> {
    body.lines().filter_map(|line| {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with(';') {
            return None;
        }
        let (key, value) = trimmed.split_once('=')?;
        let unquoted = value
            .trim()
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .unwrap_or_else(|| value.trim());
        Some((key.trim(), unquoted))
    })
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

#[test]
fn project_godot_extracts_name_scene_renderer_and_icon() {
    let g4 = "[application]\nconfig/name=\"Harbor\"\nrun/main_scene=\"res://main.tscn\"\nconfig/icon=\"res://icon.svg\"\n\n[rendering]\nrenderer/rendering_method=\"forward_plus\"\n";
    let r4 = read(g4, "godot").unwrap();
    assert!(r4.summary.contains("Harbor"), "summary={}", r4.summary);
    assert!(
        r4.summary.contains("forward_plus"),
        "summary={}",
        r4.summary
    );
    assert!(
        r4.summary.contains("res://main.tscn"),
        "summary={}",
        r4.summary
    );
    assert!(
        r4.summary.contains("res://icon.svg"),
        "summary={}",
        r4.summary
    );
    assert_eq!(r4.media[0].1, "icon.svg");

    let g3 = "[application]\nconfig/name=\"Legacy\"\nrun/main_scene=\"res://root.tscn\"\n\n[rendering]\nquality/driver/driver_name=\"GLES2\"\n";
    let r3 = read(g3, "godot").unwrap();
    assert!(r3.summary.contains("Legacy"), "summary={}", r3.summary);
    assert!(r3.summary.contains("GLES2"), "summary={}", r3.summary);
}
