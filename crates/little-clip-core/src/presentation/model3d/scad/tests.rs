use super::*;
use serde_json::json;
const EXAMPLE: &str = include_str!("../../../../tests/fixtures/models/flange.scad");

#[test]
fn immutable_parameter_edits_and_outline() {
    let s = Script::parse(EXAMPLE).unwrap();
    assert_eq!(s.symbols.len(), 2);
    assert_eq!(s.parameters.len(), 4);
    assert_eq!(s.parameters[0].help, "Outside diameter in millimeters");
    assert!(s.parameters[1].help.is_empty());
    assert_eq!(s.parameters[0].range, Some([50., 2., 90.]));
    assert_eq!(s.parameters[2].choices[2].0, "Hexagon");
    let result = s
        .variation(&[json!(60), json!(4.5), json!(4), json!(false)])
        .unwrap();
    let out = String::from_utf8(result).unwrap();
    assert!(out.contains("diameter =60;") && out.contains("collar =false;"));
    assert_eq!(s.source, EXAMPLE);
    assert!(s.variation(&[json!("2;cube();")]).is_err());
}

#[test]
fn dependencies_ignore_comments_and_stay_beneath_project() {
    let script = "// include <../bad.scad>\nuse <lib/shape.scad> import(\"cap.stl\");";
    assert_eq!(
        source::references(script, Path::new("")).unwrap(),
        ["lib/shape.scad", "cap.stl"]
    );
    for name in ["../other.scad", "/etc/passwd", "x/../../wrong.stl", "a.bin"] {
        assert!(source::references(&format!("include <{name}>"), Path::new("")).is_err());
    }
    let data = load(
        "missing".into(),
        b"include <missing.scad>",
        |_| None,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert!(data.details.scad.is_some() && data.details.scad_error.is_some());
}

#[test]
fn only_self_contained_reproducible_geometry_can_be_shared() {
    assert!(Script::parse(EXAMPLE).unwrap().standalone());
    assert!(Script::parse("// rands()\ncube(4);").unwrap().standalone());
    for source in [
        "use <part.scad> part();",
        "import(str(prefix, name));",
        "surface(file=map);",
        "text(\"label\");",
        "v = rands /* choose */ (0,10,1); cube(v[0]);",
    ] {
        assert!(!Script::parse(source).unwrap().standalone(), "{source}");
    }
}

#[test]
#[ignore = "Requires clip-scad-worker or OpenSCAD, and bubblewrap"]
fn scad_solid_flat_and_pinned_module_variation() {
    let cancel = AtomicBool::new(false);
    let mesh = Model3d::load_bytes(EXAMPLE.as_bytes(), "scad", "flange".into()).unwrap();
    assert!(mesh.triangles.len() > 100, "{:?}", mesh.details.scad_error);
    let script = mesh.details.scad.as_ref().unwrap();
    let copy = Model3d::load_bytes(EXAMPLE.as_bytes(), "scad", "copy".into()).unwrap();
    assert_eq!(copy.name, "copy");
    assert!(Arc::ptr_eq(script, copy.details.scad.as_ref().unwrap()));
    let changed = script
        .regenerate(
            mesh.name.clone(),
            &[json!(72), json!(6), json!(4), json!(false)],
            &cancel,
        )
        .unwrap();
    assert!((changed.size.x - 72.).abs() < 0.01 && (changed.size.z - 6.).abs() < 0.01);
    let mut file = tempfile::tempfile().unwrap();
    std::io::Write::write_all(&mut file, b"module panel(){square(8);}").unwrap();
    let data = load(
        "panel".into(),
        b"use <lib/case.scad>\nuse <missing.scad>\npanel();",
        |name| (name == "lib/case.scad").then(|| file.try_clone().unwrap()),
        &cancel,
    )
    .unwrap();
    assert_eq!(
        data.details.scad.as_ref().unwrap().missing,
        ["missing.scad"]
    );
    assert_eq!(data.details.marks.len(), 4, "{:?}", data.details.scad_error);
}

#[test]
#[ignore = "Requires clip-scad-worker and bubblewrap with the default renderer"]
fn bundled_mcad_fills_missing_modules_without_masking_local_overrides() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("part.scad");
    std::fs::write(
        &path,
        "include <MCAD/units.scad>\nuse <missing.scad>\ncube(cm);",
    )
    .unwrap();
    let first = Model3d::load_cached(&path).unwrap();
    assert_eq!(first.size.x, 10., "{:?}", first.details.scad_error);
    assert_eq!(&*first.details.scad_libraries, &["MCAD/units.scad"]);
    let script = first.details.scad.as_ref().unwrap();
    assert_eq!(
        script
            .unresolved(&first.details.scad_libraries)
            .collect::<Vec<_>>(),
        ["missing.scad"]
    );
    std::fs::create_dir(dir.path().join("MCAD")).unwrap();
    std::fs::write(dir.path().join("MCAD/units.scad"), "cm=7;").unwrap();
    let next = Model3d::load_cached(&path).unwrap();
    assert_eq!(next.size.x, 7.);
    assert!(next.details.scad_libraries.is_empty());
    // A parameter edit in the already open viewer still sees the snapshot.
    let again = script
        .regenerate("part".into(), &[], &false.into())
        .unwrap();
    assert_eq!(again.size.x, 10.);
}

#[test]
fn signature_and_scope_survive_multiline_declarations() {
    let s = Script::parse("width=3;\nfunction f(x=abs(-1))=x+1;\nheight=4;\nmodule\n brick(size) { local=1; }\nlength=7;").unwrap();
    assert_eq!(s.symbols[0].signature, "f(x=abs(-1))");
    assert_eq!(s.symbols[1].signature, "brick(size)");
    assert_eq!(
        s.parameters
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        ["width", "height", "length"]
    );
}

#[test]
fn missing_files_do_not_discard_other_snapshots() {
    let mut script = Script::parse("use <ok.scad>\nuse <missing.scad>\nbrick();").unwrap();
    let mut file = tempfile::tempfile().unwrap();
    std::io::Write::write_all(&mut file, b"module brick(){cube(4);}").unwrap();
    script
        .collect(
            |name| (name == "ok.scad").then(|| file.try_clone().unwrap()),
            &false.into(),
        )
        .unwrap();
    assert_eq!(script.references().collect::<Vec<_>>(), ["ok.scad"]);
    assert_eq!(script.missing, ["missing.scad"]);
}
