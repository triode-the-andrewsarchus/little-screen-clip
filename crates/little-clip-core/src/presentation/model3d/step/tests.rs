use super::*;

// A circular edge in an inch-based component, placed twice in a metric parent.
// The second placement rotates the component's X axis onto the parent's Y.
const ASSEMBLY: &str = "ISO-10303-21;
HEADER; FILE_DESCRIPTION(('rim; #333'), '2;1'); ENDSEC;
DATA;
#1=(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.));
#2=(GEOMETRIC_REPRESENTATION_CONTEXT(3) GLOBAL_UNIT_ASSIGNED_CONTEXT((#1)));
#3=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(25.4),#1);
#4=(CONVERSION_BASED_UNIT('inch',#3) LENGTH_UNIT() NAMED_UNIT(*));
#5=(GEOMETRIC_REPRESENTATION_CONTEXT(3) GLOBAL_UNIT_ASSIGNED_CONTEXT((#4)));
#6=CARTESIAN_POINT('',(0.,0.,0.));
#7=DIRECTION('',(0.,0.,1.));
#8=DIRECTION('',(1.,0.,0.));
#9=AXIS2_PLACEMENT_3D('',#6,#7,#8);
#10=SHAPE_REPRESENTATION('',(#9,#13),#2);
#11=CARTESIAN_POINT('',(100.,20.,0.));
#12=DIRECTION('',(0.,1.,0.));
#13=AXIS2_PLACEMENT_3D('',#11,#7,#12);
#14=MANIFOLD_SURFACE_SHAPE_REPRESENTATION('rim''s (#999)',(#9,#15),#5);
#15=SHELL_BASED_SURFACE_MODEL('',(#16));
#16=OPEN_SHELL('',(#17));
#17=ADVANCED_FACE('',(#18),#25,.T.);
#18=FACE_OUTER_BOUND('',#19,.T.);
#19=EDGE_LOOP('',(#20));
#20=ORIENTED_EDGE('',*,*,#21,.T.);
#21=EDGE_CURVE('',#22,#22,#24,.T.);
#22=VERTEX_POINT('',#23);
#23=CARTESIAN_POINT('',(1.,0.,0.));
#24=CIRCLE('',#9,1.);
#25=PLANE('',#9);
#26=ITEM_DEFINED_TRANSFORMATION('','',#9,#9);
#27=ITEM_DEFINED_TRANSFORMATION('','',#9,#13);
#28=(REPRESENTATION_RELATIONSHIP('','',#14,#10)
  REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#26) SHAPE_REPRESENTATION_RELATIONSHIP());
#29=(REPRESENTATION_RELATIONSHIP('','',#14,#10)
  REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION(#27) SHAPE_REPRESENTATION_RELATIONSHIP());
ENDSEC; END-ISO-10303-21;";

#[test]
fn placed_edges_are_provisional_and_never_cached_as_a_surface() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rims.STP");
    let token = AtomicBool::new(false);
    std::fs::write(&path, ASSEMBLY).unwrap();
    let mut file = File::open(&path).unwrap();
    let mesh = Model3d::step_preview_input(&path, &mut file, &token)
        .unwrap()
        .unwrap();
    assert!(mesh.is_step_outline());
    assert!(mesh.summary().contains("edges"));
    assert_eq!(mesh.name, "rims");
    assert_eq!(mesh.details.marks.len(), 64);
    let rings = &mesh.details.marks;
    assert_eq!(rings[0].start, Vec3::new(25.4, 0., 0.));
    assert_eq!(rings[32].start, Vec3::new(100., 45.4, 0.));
    for path in rings.as_chunks::<32>().0 {
        assert!(
            path.windows(2)
                .all(|pair| pair[0].end == Some(pair[1].start))
        );
        assert_eq!(path[31].end, Some(path[0].start));
    }
    let source = pinned_revision(&file).unwrap();
    let key = super::super::model_cache_identity(&path, &mut file, &source, MAX_INPUT);
    assert!(ModelCache::lookup(&path, key.as_ref()).is_none());
    let changed = ASSEMBLY.replace("100.", "200.");
    std::fs::write(&path, changed).unwrap();
    let next = Model3d::step_preview_input(&path, &mut file, &token)
        .unwrap()
        .unwrap();
    assert_eq!(next.details.marks[32].start.x, 200.);
    assert!(Model3d::step_preview_input(&path, &mut file, &true.into()).is_err());
}

#[test]
fn unsupported_shapes_missing_links_and_cycles_defer_to_full_reader() {
    for (a, b) in [
        (
            "#10=SHAPE_REPRESENTATION",
            "#10=TESSELLATED_SHAPE_REPRESENTATION",
        ),
        ("#14,#10", "#14,#14"),
        ("#13=AXIS2", "#33=AXIS2"),
        ("#17=ADVANCED_FACE", "#17=UNKNOWN_FACE"),
        ("#24=CIRCLE", "#24=UNKNOWN_CURVE"),
        ("#21=EDGE_CURVE", "#999999999=EDGE_CURVE"),
        ("#23=CARTESIAN_POINT", "#22=CARTESIAN_POINT"),
        ("LENGTH_MEASURE(25.4)", "LENGTH_MEASURE(NaN)"),
        ("#9,1.", "#9,inf"),
        ("ENDSEC; END-ISO", "ENDSEC; DATA; ENDSEC; END-ISO"),
        ("#6,#7,#8", "#6,#7,#7"),
    ] {
        assert!(
            project(ASSEMBLY.replace(a, b).as_bytes(), &false.into()).is_none(),
            "{a} -> {b}"
        );
    }
    assert!(project(ASSEMBLY.as_bytes(), &true.into()).is_none());
}

#[test]
fn rational_spline_preserves_homogeneous_weights_and_rejects_bad_knots() {
    let cancel = AtomicBool::new(false);
    let db = Index::read(ASSEMBLY.as_bytes(), &cancel).unwrap();
    let curve = "(B_SPLINE_CURVE(2,(#6,#11,#23),.UNSPECIFIED.,.F.,.F.)
        B_SPLINE_CURVE_WITH_KNOTS((3,3),(0.,1.),.UNSPECIFIED.)
        RATIONAL_B_SPLINE_CURVE((1.,0.5,1.)))";
    let mut points = vec![];
    spline::sample(&db, Entity::new(curve).unwrap(), &mut points).unwrap();
    assert_eq!(points[0], Vec3::ZERO);
    assert!((points[1].x - 101. / 3.).abs() < 1e-5);
    assert_eq!(points[2], Vec3::new(1., 0., 0.));
    for weights in ["(1.,1.)", "(1.,1.,1.,1.)", "(1.,0.,1.)"] {
        let wrong = curve.replace("(1.,0.5,1.)", weights);
        assert!(spline::sample(&db, Entity::new(&wrong).unwrap(), &mut points).is_none());
    }
    for change in ["(3,99999999)", "(0,6)", "(3,1)"] {
        let bad = curve.replace("(3,3)", change);
        assert!(spline::sample(&db, Entity::new(&bad).unwrap(), &mut points).is_none());
    }
}

#[test]
fn incomplete_or_misoriented_faces_cannot_finish_a_planar_import() {
    let part = cad::unpack(
        include_bytes!("../../../../tests/fixtures/models/box-cad.zip"),
        &["step"],
        32 << 10,
    )
    .unwrap();
    let text = std::str::from_utf8(&part).unwrap();
    for (field, bad) in [
        (
            "#17,#137,#237,#284,#331,#338));",
            "#17,#1177)); #1177=ADVANCED_FACE('',(#1178),#32,.T.); #1178=FACE_BOUND('',#19,.T.);",
        ),
        ("#331,#338", "#331"),
        ("#331,#338", "#331,#33invalid"),
        ("#331,#338", "#331,#331"),
        ("#19,.F.", "#19,.T."),
        ("#32,.F.", "#32,.T."),
        ("(#18),#32", "(#18,#18),#32"),
        ("#21,.F.", "#21,.T."),
        ("#338)", "#338,#999999999999999999999999)"),
    ] {
        let changed = text.replacen(field, bad, 1);
        assert_ne!(text, changed);
        let geometry = project(changed.as_bytes(), &false.into());
        assert!(
            geometry.is_none_or(|g| g.triangles.is_empty()),
            "{field} -> {bad}"
        );
    }
}
