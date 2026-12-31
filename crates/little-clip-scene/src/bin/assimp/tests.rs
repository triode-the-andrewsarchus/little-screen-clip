use super::*;
use serde_json::{Value, json};

const IDENTITY: [i32; 16] = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1];

fn document() -> Value {
    json!({
        "rootnode": {
            "name":"root", "transformation":IDENTITY,
            "children":[{
                "name":"Part", "transformation":[-1,0,0,4, 0,1,0,0, 0,0,1,0, 0,0,0,1],
                "meshes":[0]
            }]
        },
        "meshes":[{"materialindex":0, "vertices":[0,0,0, 1,0,0, 0,1,0], "faces":[[0,1], [0,1,2]]}],
        "materials":[{"properties":[{"key":"$clr.diffuse","value":[0.25, -1.0, 1.3]}]}]
    })
}

fn build(doc: &Value) -> Result<Scene, String> {
    let bytes = serde_json::to_vec(doc).unwrap();
    Scene::build(
        serde_json::from_slice(&bytes).unwrap(),
        "/asset/__preview__.dae",
        b"",
    )
}

#[test]
fn mirror_reverses_winding_and_retains_group_and_color() {
    let mut doc = document();
    doc["rootnode"]["transformation"][7] = json!(3);
    let scene = build(&doc).unwrap();
    assert_eq!(
        scene.faces,
        [[4., 4., 0., 3., 3., 0., 4., 3., 0., 0.25, 0., 1.]]
    );
    let mut bytes = Vec::new();
    scene.write(&mut bytes).unwrap();
    let mut parts = bytes.splitn(2, |&v| v == b'\n');
    let header: Value = serde_json::from_slice(parts.next().unwrap()).unwrap();
    assert_eq!(header["groups"], json!([["Part", 0, 1]]));
    assert_eq!(header["textured"], false);
    assert_eq!(parts.next().unwrap().len(), 48);
}

#[test]
fn invalid_indices_never_publish_a_partial_mesh() {
    let mut doc = document();
    doc["meshes"][0]["faces"] = json!([[0, 1, 2], [0, 1, 3]]);
    assert!(build(&doc).is_err());
    doc["rootnode"]["children"][0]["meshes"] = json!([7]);
    assert!(build(&doc).is_err());
}

#[test]
fn textured_faces_require_a_complete_uv_tuple_per_vertex() {
    let mut mesh: Mesh = serde_json::from_value(document()["meshes"][0].take()).unwrap();
    let mut scene = Scene::new("example.dae", &[]).unwrap();
    let material = Material {
        color: [0.; 3],
        tile: Some([2, 2]),
    };
    mesh.texturecoords = vec![vec![0.; 5]];
    let err = scene
        .emit(&mesh, &material, &Matrix4::identity())
        .unwrap_err();
    assert!(err.contains("texture coordinates"));
    assert!(scene.faces.is_empty());
}

#[test]
fn rigs_beyond_the_default_json_depth_still_have_a_scene_limit() {
    let mut doc = document();
    let mut branch = doc["rootnode"].take();
    for i in 0..128 {
        let mut parent = json!({"name":"Joint","transformation":IDENTITY});
        parent["children"] = Value::Array(vec![branch]);
        branch = parent;
        if i == 70 {
            doc["rootnode"] = branch;
            assert_eq!(build(&doc).unwrap().faces.len(), 1);
            branch = doc["rootnode"].take();
        }
    }
    doc["rootnode"] = branch;
    assert!(build(&doc).is_err());
}

#[test]
fn cone_correction_requires_a_collapsed_tip_and_uniform_rim() {
    let mut vertices = [[0., -1., 0.]; 12];
    vertices[..6].fill([1., 1., 0.]);
    assert!(inverted_cone(&vertices));
    vertices[5][0] = 1.2;
    assert!(!inverted_cone(&vertices));
    vertices[5][0] = 1.;
    vertices[8][0] = 0.5;
    assert!(!inverted_cone(&vertices));
}

#[test]
fn building_storeys_use_the_original_name_from_the_source() {
    let mut doc = document();
    doc["rootnode"]["children"][0]["name"] = json!("IfcBuildingStorey_LevelB_a00001");
    let bytes = serde_json::to_vec(&doc).unwrap();
    let input = b"FILE_SCHEMA(('IFC2X3')); #1=IFCBUILDINGSTOREY('a00001',#101,'Level B');";
    let scene = Scene::build(
        serde_json::from_slice(&bytes).unwrap(),
        "/asset/__preview__.ifc",
        input,
    )
    .unwrap();
    let mut bytes = Vec::new();
    scene.write(&mut bytes).unwrap();
    let header: Value =
        serde_json::from_slice(bytes.split(|&v| v == b'\n').next().unwrap()).unwrap();
    assert_eq!(header["groups"], json!([["Level B", 0, 1]]));
    assert!(
        header["properties"]
            .as_array()
            .unwrap()
            .contains(&json!(["Storeys", "1"]))
    );
}
