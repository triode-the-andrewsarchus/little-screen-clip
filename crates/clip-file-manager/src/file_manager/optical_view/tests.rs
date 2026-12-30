use super::*;
use clip_optics::{
    C,
    archive::{self, Drawing, Header, Origin, Simulation},
    field::{Field, Grid},
    mask::{Mask, Preset},
};
use egui_kittest::{Harness, kittest::Queryable};
use std::io::Write;

impl Viewer {
    fn raster(&self) -> &Raster {
        let Preview::Field(r) = &self.preview else {
            panic!("expected field preview")
        };
        r
    }
}

fn sample(name: &str, bytes: &[u8]) -> Result<Viewer, String> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    std::fs::write(&path, bytes).unwrap();
    let kind = media(&path).unwrap();
    let viewer = Viewer::load(&path, kind, &false.into())?;
    use little_clip_core::file_format::Format;
    assert_eq!(Format::for_path(&path), Some(Format::Reference));
    let preview = strip(&path, kind, &false.into()).unwrap();
    let mut file = std::fs::File::open(&path).unwrap();
    let (description, first) = cover(&mut file, kind, 768, &false.into()).unwrap();
    assert_eq!(viewer.description, description);
    assert_eq!(first.is_some(), preview.image.is_some());
    if let Preview::Field(raster) = &viewer.preview {
        assert_eq!(first.unwrap(), raster.pages[0].image);
    }
    Ok(viewer)
}

#[test]
fn strip_pairs_intensity_with_phase_in_display_order() {
    let g = Grid::new(32, 0.012, 610.).unwrap();
    let x = Field::generate(g, |u, v| C::new(u + 0.1, v));
    let bytes = archive::encode_field(&x, None, "Test plate").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("plate.lscfield");
    std::fs::write(&path, &bytes).unwrap();
    let data = crate::file_manager::reference::load(&path, &false.into());
    let image = data.image.unwrap();
    assert_eq!((image.width, image.height), (64, 32));
    let viewer = sample("plate.lscfield", &bytes).unwrap();
    for (plane, start) in [(0, 0), (2, 32)] {
        let expected = &viewer.raster().pages[plane].image;
        for (i, pixel) in expected.pixels().iter().enumerate() {
            let offset = (i / 32 * 64 + start + i % 32) * 4;
            assert_eq!(
                &image.premultiplied_rgba[offset..offset + 4],
                &pixel.to_array()
            );
        }
    }
    assert!(strip(&path, Media::Field, &true.into()).is_err());
}

#[test]
fn optical_strip_cache_tracks_replacements_and_rejects_cancelled_reads() {
    use crate::file_manager::reference::cached_strip;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("wave.lscfield");
    let grid = Grid::new(32, 0.012, 610.).unwrap();
    let wave = Field::generate(grid, |x, y| C::new(x, y));
    let bytes = archive::encode_field(&wave, None, "Source").unwrap();
    std::fs::write(&path, &bytes).unwrap();
    let load = || cached_strip(&path, &false.into()).unwrap();
    let first = load();
    let cached = load();
    assert!(Arc::ptr_eq(
        first.reference().unwrap(),
        cached.reference().unwrap()
    ));
    assert!(cached_strip(&path, &true.into()).is_none_or(|p| p.image.is_none()));
    let replaced = dir.path().join("replacement");
    std::fs::write(&replaced, &bytes).unwrap();
    std::fs::rename(replaced, &path).unwrap();
    assert!(!Arc::ptr_eq(
        first.reference().unwrap(),
        load().reference().unwrap()
    ));
}

#[test]
fn file_inspector_keeps_binary_field_phase_and_switches_axes() {
    let g = Grid::new(32, 0.012, 610.).unwrap();
    let x = Field::generate(g, |u, v| C::new(u + 0.7, v));
    let y = Field::generate(g, |_, _| C::i());
    let bytes = archive::encode_field(&x, Some(&y), "After plate").unwrap();
    let v = sample("exit.LSCFIELD", &bytes).unwrap();
    assert_eq!(v.raw.as_deref(), Some(&bytes));
    let map = v.raster();
    let mid = 16 * 32 + 16;
    assert_eq!(map.position(mid), [16, 16]);
    let [i, q, u, c] = map.samples[mid].state(None);
    assert!(
        (i - 1.49).abs() < 1e-10 && (q + 0.51).abs() < 1e-10 && u == 0. && (c - 1.4).abs() < 1e-12
    );
    let mut h = viewer(v);
    h.get_by_label("P phase").click();
    h.run_steps(3);
    assert_eq!(h.state().page, 3);
    assert!(h.query_by_label("Copy field").is_some());
    assert!(h.query_by_label("Orientation").is_some());
}

#[test]
fn physical_mask_needs_an_incident_spectrum_only_for_adaptive_filters() {
    for preset in [Preset::LowPass, Preset::Matched] {
        let bytes = Drawing::new(
            Mask {
                preset,
                ..Default::default()
            },
            None,
        )
        .encode()
        .unwrap();
        let v = sample("aperture.lscmask", &bytes).unwrap();
        assert_eq!(matches!(v.preview, Preview::Description), preset.adaptive());
        assert_eq!(v.raw.as_deref(), Some(&bytes));
    }
    assert!(
        sample(
            "aperture.lscmask",
            br#"{"version":1,"mask":{"width_mm":-1}}"#
        )
        .is_err()
    );
}

#[test]
fn polarization_mask_preview_propagates_the_reference_and_keeps_the_archive() {
    use clip_optics::relay::polarized::PolarMask;
    let pupil = PolarMask {
        delay_nm: 137.5,
        ..Default::default()
    };
    let bytes = Drawing::new(Mask::default(), Some(pupil)).encode().unwrap();
    let v = sample("waveplate.lscmask", &bytes).unwrap();
    assert_eq!(v.raw.as_deref(), Some(&bytes));
    assert!(v.description.contains("linear +45°"));
    let frame = v.raster();
    assert_eq!(frame.header.samples, Samples::Jones64);
    let Pixel::Wave([s, p]) = frame.samples[0] else {
        panic!("Missing Jones components")
    };
    assert!((p - C::i() * s).norm() < 1e-12);
    assert!((s.norm_sqr() - 0.5).abs() < 1e-12);
}

fn detector(width: u32, height: u32) -> Header {
    Header {
        width,
        height,
        pitch_mm: Some(0.0125),
        wavelength_nm: None,
        array: None,
        samples: Samples::StokesRgb32,
        simulation: Some(Simulation {
            source: Some(Origin::MeasuredLinear),
            wavelengths_nm: [645., 520., 431.],
            rgb: true,
        }),
        origin: Origin::Generated,
        plane: "Measured plus retarder".into(),
        convention: archive::CONVENTION.into(),
    }
}

#[test]
fn maps_keep_detector_provenance_and_reject_wrong_extensions_and_unphysical_light() {
    let mut bytes = detector(1, 1).begin().unwrap();
    for c in [[3f32, 4., 5.], [0.; 3], [0.; 3], [-3., 0., 5.]]
        .into_iter()
        .flatten()
    {
        bytes.extend_from_slice(&c.to_le_bytes());
    }
    let v = sample("camera.lscstokes", &bytes).unwrap();
    assert!(v.description.contains("MeasuredLinear"));
    let r = v.raster();
    assert_eq!(r.samples[0].state(Some(2)), [5., 0., 0., 5.]);
    assert!(sample("fake.lscfield", &bytes).is_err());
    let last = bytes.len() - 4;
    bytes[last..].copy_from_slice(&6f32.to_le_bytes());
    assert!(sample("camera.lscstokes", &bytes).is_err());
    assert!(sample("camera.lscstokes", &bytes[..last]).is_err());
}

#[test]
fn large_stokes_map_reads_only_a_bounded_grid_and_never_copies_a_partial_map() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("scan.lscstokes");
    let h = detector(512, 6000);
    let mut f = std::fs::File::create(&path).unwrap();
    let bytes = h.begin().unwrap();
    f.write_all(&bytes).unwrap();
    f.set_len((bytes.len() + 512 * 6000 * 48) as u64).unwrap();
    drop(f);
    let v = Viewer::load(&path, Media::Stokes, &false.into()).unwrap();
    assert!(v.raw.is_none());
    let r = v.raster();
    assert_eq!(r.size, [66, 768]);
    assert_eq!(r.position(0), [3, 3]);
    assert_eq!(r.position(r.samples.len() - 1), [508, 5996]);
    let image = strip(&path, Media::Stokes, &false.into())
        .unwrap()
        .image
        .unwrap();
    assert_eq!((image.width, image.height), (34, 192));
    let mut file = std::fs::File::open(&path).unwrap();
    let (_, cover) = cover(&mut file, Media::Stokes, 80, &false.into()).unwrap();
    assert_eq!(cover.unwrap().resolution(), [7, 80]);
    assert!(Viewer::load(&path, Media::Stokes, &true.into()).is_err());
}

#[test]
fn optical_copy_checks_even_pixels_skipped_by_the_viewer() {
    let mut data = detector(2048, 1).begin().unwrap();
    let first = data.len();
    data.resize(first + 2048 * 48, 0);
    assert!(Raster::validate_copy(&data, &false.into()).is_ok());
    data[first..first + 4].copy_from_slice(&f32::NAN.to_le_bytes());
    let v = sample("skip.lscstokes", &data).unwrap();
    assert_eq!(v.raster().position(0), [1, 0]);
    assert!(Raster::validate_copy(&data, &false.into()).is_err());
}

#[test]
fn light_field_shows_the_middle_view_and_checks_the_whole_stack_for_copy() {
    let mut h = detector(2, 1);
    h.simulation = None;
    h.samples = Samples::RadianceRgb32;
    h.array = Some(clip_optics::lightfield::Array {
        count: [3, 3],
        ..Default::default()
    });
    let mut bytes = h.begin().unwrap();
    let offset = bytes.len();
    for v in 0..9 {
        for x in 0..6 {
            bytes.extend_from_slice(&((v * 10 + x) as f32).to_le_bytes());
        }
    }
    let v = sample("rays.lsclight", &bytes).unwrap();
    assert!(v.description.contains("3 × 3 views"));
    let r = v.raster();
    assert_eq!(r.samples[1].state(Some(1)), [44., 0., 0., 0.]);
    assert_eq!(r.pages.len(), 2);
    assert!(sample("rays.lscstokes", &bytes).is_err());
    assert!(Raster::validate_copy(&bytes, &false.into()).is_ok());
    bytes[offset..offset + 4].copy_from_slice(&(-1f32).to_le_bytes());
    assert!(Raster::validate_copy(&bytes, &false.into()).is_err());
}

fn viewer(v: Viewer) -> Harness<'static, Viewer> {
    let palette = crate::ui_appearance::palette(Default::default());
    Harness::builder()
        .with_context_setup(clip_ui::ui_ext::configure_workbench_style)
        .with_size(egui::vec2(1120., 780.))
        .build_ui_state(
            move |ui, v: &mut Viewer| v.ui(ui, &mut false, &palette, &mut Copies::default()),
            v,
        )
}

#[test]
fn a_calibration_file_shows_empty_slots_and_the_selected_instrument() {
    use clip_optics::polarimetry::capture::{Manifest, Options, encode};
    let mut options = Options::default();
    options.analyzer[2].angle = 89.7;
    options.analyzer[2].leakage = 0.0225;
    let mut bytes = Vec::new();
    encode(
        &mut bytes,
        &Manifest {
            options,
            exposures: vec![None; 4],
        },
        &false.into(),
        |_| None,
    )
    .unwrap();
    let v = sample("instrument.lsccapture", &bytes).unwrap();
    assert!(v.description.contains("Settings only"));
    let mut h = viewer(v);
    h.get_by_label("3 · 89.7°").click();
    h.run_steps(3);
    h.get_by_label("Analyzer 89.70° · exposure 1.000× · transmission 100.00% · leakage 2.250%");
    assert!(h.query_by_label("Copy capture").is_some());
    assert!(h.query_by_label("Copy image").is_none());
}

#[test]
fn image_mask_preserves_calibrated_opd_and_edges_in_the_reference_preview() {
    use clip_optics::mask::plate::{Bitmap, ImageMask, Plate};
    let doc = MaskFile {
        drawing: Drawing::new(Mask::default(), None),
        image: Some(Bitmap {
            mode: ImageMask::Delay,
            delay_nm: 137.5,
            size: [8, 5],
            plate: Some(Plate {
                angle_deg: 23.,
                span_mm: 0.1,
                clear_outside: false,
                ..Default::default()
            }),
        }),
    };
    let mut bytes = doc.encode(&[255; 8 * 5 * 4], &false.into()).unwrap();
    let v = sample("quarter.lscmask", &bytes).unwrap();
    assert_eq!(v.raw.as_deref(), Some(&bytes));
    assert!(v.description.contains("white OPD 137.5 nm"));
    let r = v.raster();
    let Pixel::Wave([s, _]) = r.samples[128 + 256 * 128] else {
        panic!()
    };
    assert!((s - C::i()).norm() < 1e-9);
    assert_eq!(r.samples[0].state(None)[0], 0.);
    *bytes.last_mut().unwrap() ^= 4;
    assert!(sample("corrupt.lscmask", &bytes).is_err());
}

#[test]
fn project_inspection_reads_only_the_cover_and_copy_checks_the_whole_package() {
    use archive::bundle::{self, Asset, Role};
    let mut bytes = Vec::new();
    let items = [
        (
            Role::Preview,
            Asset::Rgba([3, 2], [1, 2, 3, 255].repeat(6).into()),
        ),
        (Role::Layout, Asset::Layout(b"{}".as_slice().into())),
        (
            Role::Photo,
            Asset::Rgba([384, 256], vec![89; 384 * 256 * 4].into()),
        ),
    ];
    bundle::encode(&mut bytes, &items, &false.into()).unwrap();
    let mut input = bytes.as_slice();
    let (description, preview) = project::view(&mut input, bytes.len() as u64).unwrap();
    assert!(input.len() >= 384 * 256 * 4);
    assert!(description.contains("shared photograph 384 × 256"));
    let Preview::Input(cover) = preview else {
        panic!("missing project preview")
    };
    assert_eq!(cover.image.resolution(), [3, 2]);
    assert_eq!(cover.image.pixels()[3], Color32::from_rgb(1, 2, 3));
    let view = sample("instrument.LSCBENCH", &bytes).unwrap();
    assert_eq!(view.raw.as_deref(), Some(&bytes));
    assert!(viewer(view).query_by_label("Copy project").is_some());
    project::validate_copy(&bytes, &false.into()).unwrap();
    bytes[9000] ^= 1;
    assert!(
        project::validate_copy(&bytes, &false.into())
            .unwrap_err()
            .contains("checksum")
    );
}
