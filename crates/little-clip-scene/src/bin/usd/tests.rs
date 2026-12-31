use super::*;
use serde_json::{Value, json};

fn header(scene: &Scene) -> Value {
    let mut data = Vec::new();
    scene.write(&mut data).unwrap();
    let eol = data.iter().position(|&b| b == b'\n').unwrap();
    let header: Value = serde_json::from_slice(&data[..eol]).unwrap();
    let n = scene.faces.len();
    let textures = if scene.maps.image.is_some() {
        (1024 * 1024 * 4) + n * 24
    } else {
        0
    };
    assert_eq!(data.len() - eol - 1, n * 48 + textures);
    header
}

#[test]
fn text_and_crate_scenes_share_groups_units_colors_and_transforms() {
    for bytes in [
        &include_bytes!("../../../../little-clip-core/tests/fixtures/models/lantern.usda")[..],
        &include_bytes!("../../../../little-clip-core/tests/fixtures/models/lantern.usdc")[..],
    ] {
        let scene = import(bytes.to_vec(), false).unwrap().unwrap();
        let info = header(&scene);
        assert_eq!(
            info["groups"],
            json!([
                ["/Lantern/Roof", 0, 6],
                ["/Lantern/Light", 6, 18],
                ["/Lantern/Post", 18, 30]
            ])
        );
        assert_eq!(info["textured"], false);
        assert_eq!(info["properties"][0], json!(["Up axis", "Z"]));
        assert_eq!(info["properties"][2], json!(["Default prim", "/Lantern"]));
        assert_eq!(
            info["properties"][3],
            json!(["Description", "Roof and light on a harbor marker"])
        );
        assert_eq!(&scene.faces[0][..3], &[-1., 1., 1.]);
        assert_eq!(&scene.faces[0][9..], &[0.03, 0.44, 0.65]);
        assert_eq!(&scene.faces[18][..3], &[-0.3, -2.9, -0.3]);
    }
}

#[test]
fn package_texture_populates_the_atlas_and_preserves_plain_faces() {
    let data = include_bytes!("../../../../little-clip-core/tests/fixtures/models/lantern.usdz");
    let scene = import(data.to_vec(), true).unwrap().unwrap();
    assert_eq!(header(&scene)["textured"], true);
    assert_eq!(scene.maps.coords.len(), 30);
    assert_ne!(scene.maps.coords[0], [0.; 6]);
    assert!(
        scene.maps.coords[6..]
            .iter()
            .all(|&coords| coords == [0.; 6])
    );
    assert_ne!(&scene.faces[0][9..], &[1.; 3]);
}

#[test]
fn hidden_primitives_and_mirrored_faces_follow_the_stage_start_time() {
    let data = br#"#usda 1.0
(
    startTimeCode = 2
    metersPerUnit = 0.5
)
def Xform "Root" {
    double3 xformOp:scale = (-2, 1, 1)
    uniform token[] xformOpOrder = ["xformOp:scale"]
    def Mesh "Surface" {
        point3f[] points.timeSamples = {
            1: [(0,0,0),(1,0,0),(0,1,0)],
            2: [(0,0,0),(2,0,0),(0,2,0)],
        }
        int[] faceVertexCounts = [3]
        int[] faceVertexIndices = [0,1,2]
    }
    def Xform "Hidden" {
        token visibility = "invisible"
        def Cube "Box" {}
    }
}
"#;
    let scene = import(data.to_vec(), false).unwrap().unwrap();
    assert_eq!(scene.faces.len(), 1);
    assert_eq!(&scene.faces[0][..9], &[0., 1., 0., -2., 0., 0., 0., 0., 0.]);
}

#[test]
fn invalid_indices_and_bad_face_buffers_cannot_publish_partial_geometry() {
    let data = include_str!("../../../../little-clip-core/tests/fixtures/models/lantern.usda");
    for mesh in [
        data.replace("0,1,4", "0,1,-1"),
        data.replace("0,1,4", "0,1,5"),
        data.replace("3, 4]", "3, 5]"),
        data.replace("3, 4]", "3, 3]"),
    ] {
        assert!(import(mesh.into_bytes(), false).is_err());
    }
}

#[test]
fn composition_falls_back_as_a_whole_even_if_a_local_cube_is_available() {
    for input in [
        "#usda 1.0\n(subLayers = [@other.usda@])\ndef Cube \"Here\" {}\n",
        "#usda 1.0\ndef Cube \"Here\" {}\ndef Xform \"There\" (references = @other.usdc@) {}\n",
        "#usda 1.0\ndef Cube \"Here\" {}\ndef Xform \"There\" (references = </Here>) {}\n",
    ] {
        assert!(
            import(input.as_bytes().to_vec(), false).unwrap().is_none(),
            "{input}"
        );
    }
}

#[test]
fn all_round_primitives_use_the_same_tessellation_as_the_reference() {
    let scene = import(
        br#"#usda 1.0
def Sphere "S" {}
def Cylinder "Y" {
    uniform token axis = "Y"
}
def Cone "X" {
    uniform token axis = "X"
}
"#
        .to_vec(),
        false,
    )
    .unwrap()
    .unwrap();
    assert_eq!(scene.faces.len(), (12 + 3 + 3) * 48);
    assert_eq!(&scene.faces[12 * 48][..3], &[0., -0.01, 0.]);
    assert_eq!(&scene.faces[15 * 48][..3], &[-0.01, 0., 0.]);
}

#[test]
fn indexed_face_varying_uvs_stay_with_their_corners_when_fans_reverse() {
    let input = br#"#usda 1.0
def Mesh "Quad" {
    point3f[] points = [(0,0,0),(1,0,0),(1,1,0),(0,1,0)]
    int[] faceVertexCounts = [4]
    int[] faceVertexIndices = [3,0,1,2]
    uniform token orientation = "leftHanded"
    texCoord2f[] primvars:st = [(0,0),(1,0),(1,1),(0,1)] (
        interpolation = "faceVarying"
    )
    int[] primvars:st:indices = [0,1,2,3]
}
"#;
    let layer = sdf::Layer::from_bytes("quad", input.to_vec()).unwrap();
    let stage = usd::Stage::builder()
        .resolver(Sealed)
        .schema_registry(openusd_schemas::schema_registry())
        .open_layer(layer)
        .unwrap();
    let mut scene = Scene::new("USD", &[]).unwrap();
    scene.maps.image = Some(image::RgbaImage::new(1024, 1024));
    let mut shape = geometry::Shape {
        scene: &mut scene,
        material: scene::Material {
            tile: Some([2, 2]),
            color: [1.; 3],
        },
        matrix: openusd::gf::Mat4d::IDENTITY,
        axis: geom::UpAxis::Y,
        units: 1.,
        time: usd::TimeCode::new(0.),
    };
    shape.emit(&stage.prim("/Quad").unwrap(), "Mesh").unwrap();
    let (lo, hi) = (2.5 / 1024., 253.5 / 1024.);
    assert_eq!(
        scene.maps.coords,
        [[hi, lo, hi, hi, lo, hi], [lo, lo, hi, lo, lo, hi]]
    );
    assert_eq!(&scene.faces[0][..9], &[1., 0., 0., 0., 0., 0., 0., 1., 0.]);
}

#[test]
fn damaged_package_cannot_publish_unverified_geometry() {
    let data = include_bytes!("../../../../little-clip-core/tests/fixtures/models/lantern.usdz");
    let mut damaged = data.to_vec();
    let root = damaged.windows(8).position(|x| x == b"PXR-USDC").unwrap();
    damaged[root + 16] ^= 1;
    assert!(import(damaged, true).is_err());
}
