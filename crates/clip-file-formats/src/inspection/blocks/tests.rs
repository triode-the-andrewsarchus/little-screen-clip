use super::*;
use std::io::{Seek, Write};

fn parse(input: &[u8], ext: &str) -> Result<Inspection, String> {
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(input).unwrap();
    file.rewind().unwrap();
    read(&mut file, ext, &AtomicBool::new(false))
}

#[test]
fn max_uses_local_ids_and_retains_ports_and_saved_rectangles() {
    let doc = parse(
        include_bytes!("../../../tests/fixtures/harbor.maxpat"),
        "maxpat",
    )
    .unwrap();
    let Visual::Graph(g) = doc.report.visual else {
        panic!()
    };
    assert_eq!(g.sheets, ["Patcher", "p adjust"]);
    assert_eq!(g.nodes[2].target, Some(1));
    assert_eq!(g.nodes[1].ports, [1, 2]);
    assert_eq!(g.nodes[0].size, Some([81., 24.]));
    assert_eq!(g.jacks[1], [1, 0]);
    assert_eq!(g.edges[4], (5, 6));
    assert!(doc.report.rows[1].detail.contains("Outlet 1 → #3 inlet 0"));
}

#[test]
fn workflow_detection_requires_topology_and_discards_payloads() {
    for (input, title, ports) in [
        (
            include_bytes!("../../../tests/fixtures/harbor-node-red.json").as_slice(),
            "Node-RED",
            vec![[0, 0], [0, 0], [1, 0]],
        ),
        (
            include_bytes!("../../../tests/fixtures/harbor-n8n.json").as_slice(),
            "n8n",
            vec![[0, 0], [0, 0]],
        ),
    ] {
        let mut value = json(input).unwrap();
        let node = if value.is_array() {
            &mut value[2]
        } else {
            &mut value["nodes"][1]
        };
        node["parameters"] = serde_json::json!({"password":"must-be-hidden"});
        node["credentials"] = serde_json::json!({"key":"must-be-hidden"});
        node["func"] = serde_json::json!("must-be-hidden");
        let data = serde_json::to_vec(&value).unwrap();
        assert!(detect_json(&data));
        let report = parse(&data, "blocks").unwrap().report;
        assert_eq!(report.title, title);
        let Visual::Graph(g) = report.visual else {
            panic!()
        };
        assert_eq!(g.jacks, ports);
        assert!(report.rows.iter().all(|r| {
            ![&r.name, &r.value, &r.detail]
                .iter()
                .any(|s| s.contains("must-be-hidden"))
        }));
    }
    for input in [
        br#"{"nodes":[],"connections":{}}"#.as_slice(),
        br#"{"nodes":[{"id":1,"type":"Math","pos":[4,8]}],"links":[]}"#,
        br#"[{"id":"1","type":"ordinary","x":4,"y":10}]"#,
        br#"{"blocks":{"blocks":[12]}}"#,
    ] {
        assert!(!detect_json(input));
    }
}

#[test]
fn node_red_wires_span_multiple_flows_and_report_dangling_nodes() {
    let data=br#"[{"id":"main","type":"tab","label":"First"},{"id":"branch","type":"subflow","name":"Branch"},{"id":"a","type":"subflow:branch","z":"main","x":1,"y":2,"wires":[["missing"]]},{"id":"b","type":"debug","z":"branch","x":3,"y":4,"wires":[]}]"#;
    let doc = parse(data, "json").unwrap();
    let Visual::Graph(g) = doc.report.visual else {
        panic!()
    };
    assert_eq!(g.sheets, ["First", "Branch"]);
    assert_eq!(g.nodes[0].target, Some(1));
    assert!(doc.report.limited);
}

#[test]
fn blockly_xml_and_json_share_nested_positions_and_shadow_rules() {
    let data=br#"{"blocks":{"languageVersion":0,"blocks":[{"type":"controls_repeat_ext","x":24,"y":32,"inputs":{"TIMES":{"block":{"type":"math_number","fields":{"NUM":3}},"shadow":{"type":"math_number","fields":{"NUM":100}}},"DO":{"block":{"type":"text_print","inputs":{"TEXT":{"block":{"type":"text","fields":{"TEXT":"Harbor"}}}}}}},"next":{"block":{"type":"text_print","inputs":{"TEXT":{"block":{"type":"text","fields":{"TEXT":"Clear"}}}}}}}]}}"#;
    assert!(detect_json(data));
    for source in [
        data.as_slice(),
        include_bytes!("../../../tests/fixtures/harbor.blocks"),
    ] {
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(source).unwrap();
        file.rewind().unwrap();
        assert_eq!(
            connection_counts(&mut file, "blocks", &AtomicBool::new(false)).unwrap(),
            [6, 5]
        );
        let report = parse(source, "blocks").unwrap().report;
        let Visual::Blocks(b) = report.visual else {
            panic!()
        };
        assert_eq!(b.bricks.len(), 6);
        assert_eq!(b.bricks[0].pos, [24., 32.]);
        assert!(b.bricks[0].nested);
        assert!(b.bricks[1].pos[0] > 24.);
        assert_eq!(b.bricks[4].pos, [24., 32. + b.bricks[0].size[1]]);
        assert!(b.bricks.iter().any(|n| n.label.contains("Harbor")));
        assert!(!b.bricks.iter().any(|n| n.label.contains("100")));
    }
}

#[test]
fn scratch_stage_composites_and_scripts_keep_their_actor() {
    let project = parse(include_bytes!("../../../tests/fixtures/harbor.sb3"), "sb3").unwrap();
    let Visual::Blocks(blocks) = project.report.visual else {
        panic!()
    };
    assert_eq!(blocks.actors.len(), 2);
    assert_eq!(blocks.bricks.len(), 5);
    assert!(blocks.bricks[0].row > blocks.actors[1].row);
    assert!(blocks.bricks[1].nested);
    assert_eq!(blocks.bricks[1].pos[0], blocks.bricks[4].pos[0]);
    assert!(blocks.bricks[2].pos[0] > blocks.bricks[1].pos[0]);
    assert_eq!(blocks.sounds.len(), 1);
    assert!(blocks.sounds[0].peaks.iter().any(|sample| *sample > 0.5));
    assert!(blocks.heap_bytes() > 480 * 360 * 4);
    let image = project.image.unwrap();
    assert_eq!((image.width, image.height), (480, 360));
    assert_eq!(blocks.costumes.len(), 3);
    let [x, y, right, bottom] = blocks.actors[1].bounds.unwrap();
    assert!((x + right - 576.).abs() < 0.1 && (y + bottom - 396.).abs() < 0.1);
    let offset = 4 * (200 * 480 + 300);
    assert_eq!(
        &image.premultiplied_rgba[offset..offset + 3],
        &[232, 87, 61]
    );
}

#[test]
fn scratch_cycle_and_cancelled_layout_are_bounded() {
    let actor = serde_json::json!({"blocks":{"a":{"topLevel":true,"opcode":"event","next":"b"},"b":{"parent":"a","opcode":"control","inputs":{"DO":[2,"a"]}}}});
    let cancel = AtomicBool::new(false);
    let mut p = Project::new("Scratch", &cancel);
    assert!(
        layout::scripts(&mut p, &actor)
            .unwrap_err()
            .contains("cycle")
    );
    cancel.store(true, Ordering::Relaxed);
    assert!(
        layout::scripts(&mut p, &actor)
            .unwrap_err()
            .contains("cancelled")
    );
}

#[test]
fn n8n_multi_export_scopes_names_and_edges_per_workflow() {
    let one = json(include_bytes!("../../../tests/fixtures/harbor-n8n.json")).unwrap();
    let data = serde_json::to_vec(&[&one, &one]).unwrap();
    assert!(detect_json(&data));
    let report = parse(&data, "blocks").unwrap().report;
    let Visual::Graph(graph) = report.visual else {
        panic!()
    };
    assert_eq!(graph.sheets.len(), 2);
    let mut edges = graph.edges;
    edges.sort_unstable();
    assert_eq!(edges, [(0, 1), (1, 2), (3, 4), (4, 5)]);
    assert_eq!(graph.nodes[3].sheet, 1);
}

#[test]
fn invalid_port_or_dangling_max_object_never_creates_a_phantom_node() {
    let mut project = json(include_bytes!("../../../tests/fixtures/harbor.maxpat")).unwrap();
    for invalid in [
        serde_json::json!(["obj-2", 65536]),
        serde_json::json!(["missing", 0]),
    ] {
        project["patcher"]["lines"][0]["patchline"]["destination"] = invalid;
        assert!(parse(&serde_json::to_vec(&project).unwrap(), "maxpat").is_err());
    }
}

#[test]
fn scratch_reporters_keep_saved_coordinates_and_procedure_names() {
    let actor = serde_json::json!({"blocks":{
        "a":[12,"depth","var",20,70],
        "b":[13,"samples","list",180,120],
        "c":{"opcode":"procedures_call","mutation":{"proccode":"measure %s"},"topLevel":true,"x":260,"y":200}
    }});
    let cancel = AtomicBool::new(false);
    let mut p = Project::new("Scratch", &cancel);
    layout::scripts(&mut p, &actor).unwrap();
    let found = |name: &str, at: [f32; 2]| {
        p.blocks
            .bricks
            .iter()
            .any(|b| b.pos == at && b.label.contains(name))
    };
    assert!(found("depth", [20., 70.]));
    assert!(found("samples", [180., 120.]));
    assert!(found("measure %s", [260., 200.]));
}

#[test]
fn n8n_distinguishes_socket_types_sharing_a_numeric_index() {
    let mut value = json(include_bytes!("../../../tests/fixtures/harbor-n8n.json")).unwrap();
    value["connections"]["Inspect"]["ai_tool"] =
        serde_json::json!([[{"node":"Check","type":"ai_tool","index":0}]]);
    let doc = parse(&serde_json::to_vec(&value).unwrap(), "blocks").unwrap();
    let Visual::Graph(graph) = doc.report.visual else {
        panic!()
    };
    assert_eq!(graph.nodes[0].ports[1], 2);
    assert_eq!(graph.nodes[1].ports[0], 2);
    assert!(doc.report.rows[1].detail.contains("ai_tool 0"));
    assert!(doc.report.rows[1].detail.contains("main 0"));
}
