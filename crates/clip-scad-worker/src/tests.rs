use super::*;
use engine::{Failure, render};
use lang::loader::FileSystem;

fn snapshots(args: &[&str], input: &[u8]) -> Result<MemFs, &'static str> {
    project(
        std::iter::once("--render-v1")
            .chain(args.iter().copied())
            .map(str::to_owned),
        input,
    )
}

#[test]
fn bounded_attachments_are_the_only_files_in_the_project() {
    let source = b"include <lib/size.scad>\nuse <lib/part.scad>\npart(size);";
    let size = b"size = 8;";
    let part = b"module part(s) {square(s);}";
    let bytes = [size.as_slice(), part, source].concat();
    let files = snapshots(
        &[
            &format!("{}:./lib/size.scad", size.len()),
            &format!("{}:lib/part.scad", part.len()),
        ],
        &bytes,
    )
    .unwrap();
    assert_eq!(
        files
            .read(Path::new("/project/.preview.scad"))
            .unwrap()
            .as_slice(),
        source
    );
    assert!(!files.exists(Path::new("/proc/self/exe")));
    assert!(!files.exists(Path::new("/etc/passwd")));
    let (kind, bytes) = encode(render(files, true).unwrap().geometry).unwrap();
    assert_eq!(kind, b"DXF\0");
    let outline = std::str::from_utf8(&bytes).unwrap();
    assert!(outline.contains("LWPOLYLINE"));
    assert!(outline.contains(" 90\n4\n 70\n1\n"));
}

#[test]
fn malformed_or_excessive_snapshots_are_refused() {
    for bad in [
        "0:/tmp/input",
        "0:lib/../escape",
        "0:.preview.scad",
        ":x",
        "1:",
        "8:short",
        "x:bad",
    ] {
        assert!(snapshots(&[bad], b"part").is_err(), "{bad}");
    }
    assert!(snapshots(&["0:part"; 33], b"").is_err());
    assert!(snapshots(&[], &vec![b' '; MAX_SOURCE + 1]).is_err());
    assert!(project(["--render-v2".into()].into_iter(), b"").is_err());
}

#[test]
fn solid_geometry_is_binary_stl_and_echo_cannot_contaminate_it() {
    let files = snapshots(&[], br#"echo("ERROR: test"); cube([2,3,4]);"#).unwrap();
    let (kind, bytes) = encode(render(files, true).unwrap().geometry).unwrap();
    assert_eq!(kind, b"STL\0");
    assert_eq!(&bytes[80..84], &12u32.to_le_bytes());
    assert_eq!(bytes.len(), 84 + 12 * 50);
}

#[test]
fn fallback_is_reserved_for_unsupported_language_features() {
    for (script, reason) in [
        ("extra_module();cube();", Failure::Unsupported),
        ("extra_module();assert(false);", Failure::Failed),
        ("extra_module();sphere(10,$fn=100000);", Failure::Failed),
        ("sphere(10,$fn=100000);", Failure::Failed),
        ("assert(false);cube();", Failure::Failed),
        ("!(", Failure::Failed),
        ("echo(1);", Failure::Failed),
    ] {
        let files = snapshots(&[], script.as_bytes()).unwrap();
        assert_eq!(render(files, true).err(), Some(reason), "{script}");
    }
}

#[test]
fn evaluated_labels_choose_the_font_backend_only_in_the_selected_tree() {
    let source = br#"
        module label(f) { text("a", font=f); }
        text("ignore", font="Other Family");
        !label(str("Liberation", " Serif:style=Bold"));
    "#;
    let root = render(snapshots(&[], source).unwrap(), true).unwrap();
    let (kind, _) = encode(root.geometry).unwrap();
    assert_eq!(kind, b"DXF\0");

    let custom = br#"f="Bitstream"; text("M",font=str(f," Vera Sans"));"#;
    assert_eq!(
        render(snapshots(&[], custom).unwrap(), true).err(),
        Some(Failure::Unsupported)
    );
    assert!(render(snapshots(&[], custom).unwrap(), false).is_ok());
}

#[test]
fn text_and_boolean_cutouts_survive_export() {
    let script = br#"
        difference() {
            cube([40, 40, 4],center=true);
            translate([0,0,-3]) linear_extrude(6)
                text("O",size=16,halign="center",valign="center");
        }"#;
    let root = render(snapshots(&[], script).unwrap(), true).unwrap();
    let (_, bytes) = encode(root.geometry).unwrap();
    assert!(
        bytes.len() > 84 + 50 * 50,
        "a cube without lettering has only 12 triangles"
    );
}

#[test]
fn project_libraries_override_bundled_mcad_and_only_loaded_sources_are_reported() {
    let main = b"include <MCAD/units.scad>\nassert(cm==10); cube(cm);";
    let builtin = render(snapshots(&[], main).unwrap(), true).unwrap();
    assert_eq!(builtin.libraries, ["MCAD/units.scad".to_owned()].into());

    let local = b"cm=7;";
    let main = b"include <MCAD/units.scad>\nassert(cm==7); cube(cm);";
    let project = snapshots(&["5:MCAD/units.scad"], &[local.as_slice(), main].concat()).unwrap();
    assert!(render(project, true).unwrap().libraries.is_empty());
}
