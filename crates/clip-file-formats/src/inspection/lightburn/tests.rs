use super::*;
use std::io::Write;

fn project(source: &str) -> Result<Inspection, String> {
    let mut f = tempfile::NamedTempFile::new().unwrap();
    f.write_all(source.as_bytes()).unwrap();
    super::super::read(f.as_file_mut(), "lbrn2", &false.into())
}

#[test]
fn paths_can_reuse_transformed_geometry_and_separate_the_engraving_from_the_cut() {
    let info = inventory(
        include_bytes!("../../../tests/fixtures/tile.lbrn2"),
        &false.into(),
    )
    .unwrap();
    assert_eq!(
        (
            info.layers,
            info.enabled,
            info.engraving,
            info.paths,
            info.images
        ),
        (2, 2, 1, 6, 0)
    );
    let doc = read(
        &mut super::super::fixture("tile.lbrn2"),
        &false.into(),
        true,
    )
    .unwrap();
    let Visual::LightBurn(p) = &doc.report.visual else {
        panic!()
    };
    assert_eq!(p.skipped, 0);
    assert_eq!(p.layers[0].index, 1);
    assert!(doc.report.rows[0].detail.contains("140 mm/s"));
    assert_eq!(p.layers[0].shapes.len(), 4);
    assert_eq!(p.size(), [70., 46.]);
    assert_eq!(p.bounds.left(), 25.);
    let pixels = |mask| {
        p.render([148, 100], 2., [4., 4.], mask, true, &false.into())
            .unwrap()
            .premultiplied_rgba
    };
    let cut = pixels(1 << 2);
    let fill = pixels(1 << 1);
    let has_red = |data: &[u8]| {
        data.as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[0] > 200 && p[1] < 120)
    };
    assert!(has_red(&cut));
    assert!(!has_red(&fill));
    assert!(
        fill.as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[2] > 200 && p[1] < 120)
            .count()
            > 1000
    );
    assert!(
        p.render([512, 384], 4., [4., 4.], p.visible(), true, &true.into())
            .is_err()
    );
    assert!(
        p.render([5000, 1], 1., [0., 0.], 0, true, &false.into())
            .is_err()
    );
}

#[test]
fn legacy_curves_handle_mirrored_device_origins() {
    let doc = read(
        &mut super::super::fixture("pennant.lbrn"),
        &false.into(),
        false,
    )
    .unwrap();
    let Visual::LightBurn(p) = doc.report.visual else {
        panic!()
    };
    assert_eq!(p.bounds.left(), -12.);
    assert_eq!(p.size()[0], 40.);
    assert!(p.size()[1] > 25.);
    assert_eq!(p.skipped, 0);
}

#[test]
fn unsupported_shapes_and_out_of_range_vertices_are_disclosed() {
    let doc = project(
        r#"<LightBurnProject>
    <Shape Type="Path"><VertList>V0 0V1 1</VertList><PrimList>L0 5</PrimList></Shape>
    <Shape Type="Bitmap" File="/dev/zero"/>
    <Shape Type="Path" VertID="1" PrimID="3"/>
    <Shape Type="Path"><VertList>V0 0V2 0V1 1</VertList><PrimList>LineClosed</PrimList></Shape>
    </LightBurnProject>"#,
    )
    .unwrap();
    assert!(doc.report.limited);
    let Visual::LightBurn(p) = doc.report.visual else {
        panic!()
    };
    assert_eq!(p.skipped, 3);
    assert_eq!(p.size(), [2., 1.]);
    assert!(project("<anything/>").is_err());
}

#[test]
fn bitmap_sample_order_is_preserved_after_flipping_the_board() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let bytes = image::GrayImage::from_raw(1, 2, vec![30, 220]).unwrap();
    let mut png = std::io::Cursor::new(vec![]);
    bytes.write_to(&mut png, image::ImageFormat::Png).unwrap();
    let doc=project(&format!(r#"<LightBurnProject MirrorY="True"><Shape Type="Bitmap" W="1" H="2" Data="{}"/></LightBurnProject>"#,STANDARD.encode(png.into_inner()))).unwrap();
    let Visual::LightBurn(p) = doc.report.visual else {
        panic!()
    };
    let img = p
        .render([10, 20], 10., [0., 0.], 1, true, &false.into())
        .unwrap();
    assert!(img.premultiplied_rgba[220] < 60);
    assert!(img.premultiplied_rgba[620] > 190);
}
