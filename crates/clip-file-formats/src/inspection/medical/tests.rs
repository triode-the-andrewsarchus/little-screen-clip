use super::*;
#[test]
fn plan_never_slices_outside_its_raw_shape() {
    let plan = Plan::new([1024, 630, 90], 3, false, 8 << 20).unwrap();
    assert!(plan.len() <= 8 << 20);
    for i in 0..3 {
        assert!(plan.source(i, plan.size[i] - 1) < plan.raw[i]);
    }
}

use super::super::{fixture, read_strip, read_with_resources};
use std::{
    fs,
    io::{Seek, Write},
};

fn image(name: &str, ext: &str) -> Arc<Study> {
    let report = read_with_resources(&mut fixture(name), ext, &false.into(), None)
        .unwrap()
        .report;
    let Visual::Volume(Some(study)) = report.visual else {
        panic!("missing interactive volume")
    };
    study
}

fn with_bytes(bytes: &[u8], ext: &str) -> Result<Volume, String> {
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(bytes).unwrap();
    file.rewind().unwrap();
    match ext {
        "nrrd" => nrrd::read(&mut file, false, &false.into()),
        "dcm" => Ok(dicom::read(&file, None, false, &false.into())?
            .volumes
            .remove(0)),
        _ => nifti::read(&mut file, false, &false.into()),
    }
}

#[test]
fn strip_discards_voxels_keeps_pixels_and_obeys_cancellation() {
    for (name, ext) in [
        ("phantom.nii.gz", "nii.gz"),
        ("phantom.nrrd", "nrrd"),
        ("phantom.dcm", "dcm"),
    ] {
        let mut f = fixture(name);
        let p = read_strip(&mut f, ext, &false.into()).unwrap();
        let poster = p.image.unwrap();
        assert_eq!((poster.width, poster.height), (320, 180));
        assert!(
            poster
                .premultiplied_rgba
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[0] > 128)
        );
        assert!(matches!(p.report.visual, Visual::Volume(None)));
        assert!(read_strip(&mut f, ext, &true.into()).is_err());
    }
}

#[test]
fn nifti_scale_physical_coordinates_and_time_match_the_attached_nrrd() {
    let a = image("phantom.nii.gz", "nii.gz");
    let b = image("phantom.nrrd", "nrrd");
    let (v, w) = (&a.volumes[0], &b.volumes[0]);
    assert_eq!(v.grid.size, [64, 48, 24]);
    assert_eq!(v.frames, 2);
    assert!(v.grid.anatomical && w.grid.anatomical && v.grid.mm && w.grid.mm);
    assert_eq!(v.grid.spacing, w.grid.spacing);
    assert_eq!(v.grid.position([32, 24, 12]), [0., 0., 0.]);
    assert_eq!(v.grid.position([0, 0, 0]), [-24., -18., -18.]);
    assert_eq!(v.value([0, 0, 0], 0), Some(-25.));
    assert_eq!(v.value([49, 16, 12], 0), Some(475.));
    assert_eq!(v.value([55, 16, 12], 1), Some(475.));
    assert_eq!(v.value([55, 16, 12], 0), Some(-25.));
    assert_eq!(v.value([64, 0, 0], 0), None);
    assert_eq!(v.value([1, 1, 1], 2), None);
    for (original, scaled) in w.values.iter().zip(v.values.iter()) {
        assert_eq!(*scaled, 2. * original - 25.);
    }
}

#[test]
fn nifti_rejects_paired_magic_dimensions_out_of_range_and_truncated_rows() {
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(fixture("phantom.nii.gz"))
        .read_to_end(&mut bytes)
        .unwrap();
    assert_eq!(with_bytes(&bytes, "nii").unwrap().frames, 2);
    assert!(with_bytes(&bytes[..bytes.len() - 1], "nii").is_err());
    bytes[344..348].copy_from_slice(b"ni1\0");
    assert!(with_bytes(&bytes, "nii").is_err());
    bytes[344..348].copy_from_slice(b"n+1\0");
    bytes[40..42].copy_from_slice(&8_i16.to_le_bytes());
    assert!(with_bytes(&bytes, "nii").is_err());
}

#[test]
fn nrrd_permuted_signs_oblique_axes_and_big_endian_signed_samples() {
    let mut b=b"NRRD0005\ntype: short\ndimension: 3\nsizes: 2 3 4\nspace: left-posterior-superior\nspace directions: (0,0,2) (0.5,0,0) (0,1,0.04)\nspace origin: (10,20,30)\nencoding: raw\nendian: big\n\n".to_vec();
    for i in -12_i16..12 {
        b.extend(i.to_be_bytes());
    }
    let v = with_bytes(&b, "nrrd").unwrap();
    assert_eq!(v.grid.size, [3, 4, 2]);
    assert!(v.grid.oblique);
    assert_eq!(v.grid.position([2, 3, 0]), [-10., -20., 30.]);
    assert_eq!(v.value([2, 3, 0], 0), Some(-12.));
    assert_eq!(v.value([0, 0, 1], 0), Some(11.));
    assert_eq!(v.value([0, 0, 2], 0), None);
}

#[test]
fn nrrd_never_opens_detached_files_or_allocates_from_unbounded_dimensions() {
    for line in [
        "data file: image.raw",
        "datafile: ../other.raw",
        "data file: LIST",
        "encoding: raw",
        "sizes: 1 1 1",
    ] {
        let b = format!(
            "NRRD0005\ntype: uchar\ndimension: 3\nsizes: 1 1 1\nencoding: raw\n{line}\n\nx"
        );
        assert!(with_bytes(b.as_bytes(), "nrrd").is_err(), "{line}");
    }
    let bad = b"NRRD0005\ntype: uchar\ndimension: 3\nsizes: 65536 65536 65536\nencoding: raw\n\n";
    assert!(with_bytes(bad, "nrrd").is_err());
}

#[test]
fn linked_sections_select_the_same_intensity_and_projection_respects_controls() {
    let study = image("phantom.nrrd", "nrrd");
    let v = &study.volumes[0];
    let display = v.initial();
    let p = [49, 16, 12];
    let mut rgb = Vec::new();
    for plane in Plane::ALL {
        let [u, t, w] = plane.axes();
        let im = v.slice(plane, p[w], display, &false.into()).unwrap();
        let at = 4 * ((v.grid.size[t] - p[t] - 1) * v.grid.size[u] + p[u]);
        rgb.push(im.premultiplied_rgba[at]);
        assert!(
            v.slice(plane, v.grid.size[w], display, &false.into())
                .is_err()
        );
        assert!(v.slice(plane, 0, display, &true.into()).is_err());
    }
    assert_eq!(rgb, [255, 255, 255]);
    let projection = |max| {
        v.project(
            Projection {
                maximum: max,
                ..Default::default()
            },
            display,
            64,
            &false.into(),
        )
        .unwrap()
        .premultiplied_rgba
    };
    assert_ne!(projection(false), projection(true));
    assert!(
        v.project(Projection::default(), display, 64, &true.into())
            .is_err()
    );
}

#[test]
fn dicom_signed_subwords_rescaling_and_window_match_the_synthetic_phantom() {
    let study = image("phantom.dcm", "dcm");
    let v = &study.volumes[0];
    assert_eq!(v.single_plane(), Some(Plane::Axial));
    assert_eq!(
        v.window,
        Window {
            low: -300.,
            high: 699.
        }
    );
    assert_eq!(v.value([0, 0, 0], 0), Some(-215.));
    assert_eq!(v.value([32, 24, 0], 0), Some(285.));
    assert_eq!(v.value([49, 16, 0], 0), Some(785.));
    assert!(v.grid.anatomical && v.grid.mm);
    assert_eq!(v.grid.spacing, [0.75, 0.75, 1.5]);
    assert_eq!(v.grid.position([63, 47, 0]), [-24., -18., 0.]);
}

fn replace(b: &mut [u8], old: &[u8], new: &[u8]) {
    assert_eq!(old.len(), new.len());
    let i = b.windows(old.len()).position(|s| s == old).unwrap();
    b[i..i + new.len()].copy_from_slice(new);
}

fn slice(position: u8) -> Vec<u8> {
    let mut b = Vec::new();
    fixture("phantom.dcm").read_to_end(&mut b).unwrap();
    replace(
        &mut b,
        b"24.0\\18.0\\0.0",
        format!("24.0\\18.0\\{position}.0").as_bytes(),
    );
    // Give each slice its own SOP Instance UID and a recognizable first pixel.
    for _ in 0..2 {
        replace(
            &mut b,
            b"2.25.670401",
            format!("2.25.67041{position}").as_bytes(),
        );
    }
    b.last_chunk_mut::<2>()
        .unwrap()
        .copy_from_slice(&u16::from(position).to_le_bytes());
    b
}

#[test]
fn dicom_stacks_use_spatial_order_only_within_the_same_series_and_open_the_selected_file() {
    let dir = tempfile::tempdir().unwrap();
    for (name, z) in [("b.DCM", 4), ("c.dcm", 0), ("a.dcm", 2)] {
        fs::write(dir.path().join(name), slice(z)).unwrap();
    }
    let mut other = slice(3);
    replace(&mut other, b"2.25.670500", b"2.25.670501");
    fs::write(dir.path().join("d.dcm"), other).unwrap();
    std::os::unix::fs::symlink("b.DCM", dir.path().join("link.dcm")).unwrap();
    let root = DocumentResources::in_directory(dir.path()).unwrap();
    let doc = directory(&root, false, &false.into()).unwrap();
    let Visual::Volume(Some(study)) = doc.report.visual else {
        panic!()
    };
    assert_eq!(study.volumes.len(), 2);
    let v = &study.volumes[0];
    assert_eq!(v.grid.size, [64, 48, 3]);
    assert_eq!(v.grid.spacing[2], 2.);
    for z in 0..3 {
        assert_eq!(v.value([0, 0, z], 0), Some(4. * z as f32 - 15.));
    }
    let selected = File::open(dir.path().join("b.DCM")).unwrap();
    let catalog = dicom_inventory(
        &selected,
        Some(&root),
        &false.into(),
        &[DicomColumn::MODALITY],
    )
    .unwrap();
    assert_eq!(catalog.geometry.size, [64, 48, 3]);
    assert_eq!(catalog.get(DicomColumn::MODALITY), Some("OT"));
    assert!(catalog.get(DicomColumn::THICKNESS).is_none());
    let selected_study = dicom::read(&selected, Some(&root), false, &false.into()).unwrap();
    assert_eq!(selected_study.volumes[0].start[2], 2);
    assert_eq!(
        dicom::read(&selected, None, false, &false.into())
            .unwrap()
            .volumes[0]
            .grid
            .size[2],
        1
    );
    fs::write(dir.path().join("e.dcm"), slice(7)).unwrap();
    let fallback = dicom::read(&selected, Some(&root), false, &false.into()).unwrap();
    assert_eq!(fallback.volumes[0].grid.size[2], 1);
    assert!(fallback.volumes[0].notice.is_some());
    assert!(directory(&root, false, &true.into()).is_err());
}

#[test]
fn dicom_big_endian_ow_frames_can_share_a_word_and_start_at_an_odd_byte() {
    // Two single-row, three-pixel images. Each pair is swapped as a word
    // irrespective of the frame boundary, with no per-frame padding.
    let mut data = Vec::new();
    for (tag, value) in [(0x0002, 1u16), (0x0010, 1), (0x0011, 3), (0x0100, 8)] {
        data.extend(0x0028u16.to_be_bytes());
        data.extend(u16::to_be_bytes(tag));
        data.extend(b"US\0\x02");
        data.extend(value.to_be_bytes());
    }
    data.extend(b"\0\x28\0\x08IS\0\x022 ");
    data.extend(b"\x7f\xe0\0\x10OW\0\0\0\0\0\x06");
    data.extend([2, 1, 4, 3, 6, 5]);
    let v = with_bytes(&data, "dcm").unwrap();
    assert_eq!(v.frames, 2);
    assert_eq!(v.values, [1., 2., 3., 4., 5., 6.]);
    data.pop();
    assert!(with_bytes(&data, "dcm").is_err());
}

#[test]
fn a_single_registered_mask_changes_only_the_selected_regions_and_retains_base_samples() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("study.nii.gz");
    let mut src = fixture("phantom.nii.gz");
    std::io::copy(&mut src, &mut File::create(&path).unwrap()).unwrap();
    let root = DocumentResources::in_directory(dir.path()).unwrap();
    let open = |local: bool| {
        let doc = read_with_resources(
            &mut File::open(&path).unwrap(),
            "nii.gz",
            &false.into(),
            local.then_some(&root),
        )
        .unwrap();
        let Visual::Volume(Some(study)) = doc.report.visual else {
            panic!()
        };
        study
    };
    let mask = dir.path().join("study.seg.nrrd");
    std::io::copy(
        &mut fixture("phantom.nrrd"),
        &mut File::create(&mask).unwrap(),
    )
    .unwrap();
    let study = open(true);
    let base = open(false);
    let v = &study.volumes[0];
    let layer = v.mask.as_ref().unwrap();
    assert_eq!(layer.at([32, 24, 12]), Some(125));
    assert_eq!(layer.at([0, 0, 0]), None);
    assert!(layer.regions.contains(&250));
    assert!(base.volumes[0].mask.is_none());
    assert_eq!(v.values, base.volumes[0].values);
    let normal = v.initial();
    let render = |style| {
        v.slice(Plane::Axial, 12, style, &false.into())
            .unwrap()
            .premultiplied_rgba
    };
    let original = render(Display {
        opacity: 0,
        ..normal
    });
    let overlay = render(normal);
    let isolated = render(Display {
        region: 125,
        ..normal
    });
    let pixel = |data: &[u8], x: usize, y: usize| {
        let i = ((47 - y) * 64 + x) * 4;
        data[i..i + 3].to_owned()
    };
    assert_eq!(pixel(&isolated, 32, 24), pixel(&overlay, 32, 24));
    assert_ne!(pixel(&isolated, 32, 24), pixel(&original, 32, 24));
    assert_eq!(pixel(&isolated, 49, 16), pixel(&original, 49, 16));
    assert_ne!(pixel(&overlay, 49, 16), pixel(&original, 49, 16));
    let projection = |style| {
        v.project(Projection::default(), style, 64, &false.into())
            .unwrap()
            .premultiplied_rgba
    };
    assert_ne!(
        projection(normal),
        projection(Display {
            opacity: 0,
            ..normal
        })
    );

    // No first-match fallback, even if one of the candidates is a valid file.
    fs::write(dir.path().join("study_seg.nii"), "incorrect").unwrap();
    assert!(open(true).volumes[0].mask.is_none());
    fs::remove_file(dir.path().join("study_seg.nii")).unwrap();
    let mut data = fs::read(&mask).unwrap();
    replace(&mut data, b"(-24,-18,-18)", b"(-25,-18,-18)");
    fs::write(&mask, &data).unwrap();
    assert!(open(true).volumes[0].mask.is_none());
    fs::remove_file(&mask).unwrap();
    let target = dir.path().join("different.nrrd");
    std::io::copy(
        &mut fixture("phantom.nrrd"),
        &mut File::create(&target).unwrap(),
    )
    .unwrap();
    std::os::unix::fs::symlink(target, &mask).unwrap();
    assert!(open(true).volumes[0].mask.is_none());
}

#[test]
fn volume_mask_rejects_fractional_labels_and_different_physical_geometry() {
    let raw = |xscale: f32, sample: f32| {
        let hdr = format!(
            "NRRD0005\ntype: float\ndimension: 3\nsizes: 2 2 2\nspace: ras\nspace directions: ({xscale},0,0) (0,1,0) (0,0,1)\nencoding: raw\nendian: little\n\n"
        );
        let mut data = hdr.into_bytes();
        for _ in 0..8 {
            data.extend(sample.to_le_bytes());
        }
        with_bytes(&data, "nrrd").unwrap()
    };
    let base = raw(1., 0.);
    let attach = |v| mask::Mask::build("data.seg.nrrd".to_owned(), v, &base.grid, &false.into());
    assert!(attach(raw(1., 1.)).is_ok());
    assert!(attach(raw(2., 1.)).is_err());
    assert!(attach(raw(1., -3.)).is_err());
    assert!(attach(raw(1., 3.75)).is_err());
}

#[test]
fn geometry_matches_the_full_reader_without_loading_voxels() {
    for (name, ext) in [
        ("phantom.nii.gz", "nii.gz"),
        ("phantom.nrrd", "nrrd"),
        ("phantom.dcm", "dcm"),
    ] {
        let data = geometry(&mut fixture(name), ext, None, &false.into()).unwrap();
        let study = image(name, ext);
        let vol = &study.volumes[0];
        assert_eq!(data.size, vol.grid.original);
        assert_eq!(data.frames, vol.original_frames);
        assert_eq!(data.spacing_mm, vol.grid.mm.then_some(vol.grid.spacing));
    }
    let mut input = tempfile::tempfile().unwrap();
    input
        .write_all(b"NRRD0005\ntype: uchar\ndimension: 3\nsizes: 640 240 110\nencoding: raw\n\n")
        .unwrap();
    input.rewind().unwrap();
    assert_eq!(
        geometry(&mut input, "nrrd", None, &false.into())
            .unwrap()
            .size,
        [640, 240, 110]
    );
}
