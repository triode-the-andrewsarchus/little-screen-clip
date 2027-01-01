use super::*;
use clip_optics::{
    C,
    archive::{self, Drawing, Header, Origin, bundle::Asset},
    field::{Field, Grid},
    lightfield::Array,
    mask::{Mask, Preset},
    polarimetry::capture::{Encoding, Exposure, Options, Pixels, encode},
};

fn copied(name: &str, bytes: &[u8]) -> Option<Preview> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    std::fs::write(&path, bytes).unwrap();
    assert!(candidate(&path));
    assert!(load(&path, &true.into()).is_none());
    load(&path, &false.into())
}

fn thumbnail(preview: Option<Preview>) -> ImageThumbnail {
    let Some(Preview::Page(page)) = preview else {
        panic!("expected optical artwork");
    };
    page.thumbnail
}

fn header(samples: Samples) -> Header {
    Header {
        width: 2,
        height: 2,
        samples,
        array: None,
        simulation: None,
        pitch_mm: Some(0.01),
        wavelength_nm: None,
        origin: Origin::Generated,
        plane: "Test detector".into(),
        convention: archive::CONVENTION.into(),
    }
}

#[test]
fn field_pairs_intensity_with_phase_and_rejects_mismatched_or_truncated_data() {
    let grid = Grid::new(32, 0.01, 550.).unwrap();
    let field = Field::generate(grid, C::new);
    let bytes = archive::encode_field(&field, None, "Test beam").unwrap();
    let image = thumbnail(copied("beam.LSCFIELD", &bytes));
    assert_eq!((image.width, image.height), (67, 32));
    let row = image.premultiplied_rgba.as_chunks::<4>().0;
    assert!(row[..32].iter().all(|p| p[0] == p[1] && p[1] == p[2]));
    assert_eq!(row[33], [0; 4]);
    assert!(row[35..67].iter().any(|p| p[0] != p[1]));
    assert!(copied("wrong.lscstokes", &bytes).is_none());
    assert!(copied("truncated.lscfield", &bytes[..bytes.len() - 1]).is_none());
}

#[test]
fn stokes_uses_orientation_and_lightfield_uses_the_center_view() {
    let mut bytes = header(Samples::StokesRgb32).begin().unwrap();
    for _ in 0..4 {
        for color in [1f32, 0.75, 0.5, 1., 0.75, 0.5, 0., 0., 0., 0., 0., 0.] {
            bytes.extend_from_slice(&color.to_le_bytes());
        }
    }
    let image = thumbnail(copied("camera.lscstokes", &bytes));
    let row = image.premultiplied_rgba.as_chunks::<4>().0;
    assert_eq!((image.width, image.height), (7, 2));
    assert_eq!(row[0][0], 255);
    assert!(row[5][0] > 220);
    assert_eq!(row[5][1..], [0, 0, 255]);

    let mut light = header(Samples::RadianceRgb32);
    light.array = Some(Array {
        count: [3, 3],
        ..Default::default()
    });
    let mut bytes = light.begin().unwrap();
    for index in 0..9 {
        let radiance = if index == 4 {
            [0f32, 1., 0.]
        } else {
            [1f32, 0., 0.]
        };
        for _ in 0..4 {
            for channel in radiance {
                bytes.extend_from_slice(&channel.to_le_bytes());
            }
        }
    }
    let image = thumbnail(copied("rays.lsclight", &bytes));
    assert_eq!((image.width, image.height), (2, 2));
    assert_eq!(&image.premultiplied_rgba[..4], &[0, 255, 0, 255]);
}

#[test]
fn masks_use_reference_illumination_or_explain_the_missing_input() {
    let drawing = |preset| {
        Drawing::new(
            Mask {
                preset,
                ..Default::default()
            },
            None,
        )
        .encode()
        .unwrap()
    };
    let fixed = thumbnail(copied("aperture.lscmask", &drawing(Preset::LowPass)));
    assert_eq!((fixed.width, fixed.height), (515, 256));
    assert_eq!(&fixed.premultiplied_rgba[..4], &[0, 0, 0, 255]);
    let center = (128 * fixed.width as usize + 128) * 4;
    assert_eq!(&fixed.premultiplied_rgba[center..center + 4], &[255; 4]);
    let Some(Preview::Summary(summary)) = copied("adaptive.lscmask", &drawing(Preset::PhaseOnly))
    else {
        panic!("expected adaptive mask explanation")
    };
    assert_eq!(summary.rows[0].1, "Needs an input spectrum");
}

#[test]
fn captures_display_the_first_present_exposure_or_settings() {
    let mut manifest = Manifest {
        options: Options::default(),
        exposures: vec![None; 4],
    };
    let mut bytes = Vec::new();
    encode(&mut bytes, &manifest, &false.into(), |_| None).unwrap();
    let Some(Preview::Summary(summary)) = copied("settings.lsccapture", &bytes) else {
        panic!("expected saved capture settings")
    };
    assert_eq!(summary.subtitle, "Settings only");
    manifest.exposures[2] = Some(Exposure {
        name: "Second analyzer".into(),
        size: [2, 2],
        encoding: Encoding::Rgb8,
        demo: false,
        simulated: false,
    });
    bytes.clear();
    encode(&mut bytes, &manifest, &false.into(), |i| {
        (i == 2).then(|| Pixels::Byte([0, 170, 255].repeat(4).into()))
    })
    .unwrap();
    let image = thumbnail(copied("reading.lsccapture", &bytes));
    assert_eq!((image.width, image.height), (2, 2));
    assert_eq!(&image.premultiplied_rgba[..4], &[0, 170, 255, 255]);
}

#[test]
fn projects_use_only_the_saved_cover_or_directory() {
    let mut bytes = Vec::new();
    bundle::encode(
        &mut bytes,
        &[(Role::Layout, Asset::Layout(b"{}".as_slice().into()))],
        &false.into(),
    )
    .unwrap();
    let Some(Preview::Summary(summary)) = copied("layout.lscbench", &bytes) else {
        panic!("expected saved project inputs")
    };
    assert_eq!(summary.rows[0].1, "2 bytes");
    bytes.clear();
    bundle::encode(
        &mut bytes,
        &[
            (
                Role::Preview,
                Asset::Rgba([2, 2], [255, 20, 0, 128].repeat(4).into()),
            ),
            (Role::Layout, Asset::Layout(b"{}".as_slice().into())),
        ],
        &false.into(),
    )
    .unwrap();
    let image = thumbnail(copied("layout.lscbench", &bytes));
    assert_eq!((image.width, image.height), (2, 2));
    assert_eq!(&image.premultiplied_rgba[..4], &[128, 10, 0, 128]);
}

#[test]
fn malformed_public_sample_grids_and_protected_inputs_are_rejected() {
    let invalid = SampleGrid {
        original: [0, 1],
        shown: [1, 1],
        stride: 16,
        offset: 0,
    };
    assert!(
        invalid
            .read(&mut std::io::Cursor::new([]), &false.into(), |_| Ok(()))
            .is_err()
    );
    assert_eq!(preview::source(usize::MAX, 0, 0), 0);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kernel.lscfield");
    std::os::unix::fs::symlink("/dev/zero", &path).unwrap();
    assert!(load(&path, &false.into()).is_none());
}
