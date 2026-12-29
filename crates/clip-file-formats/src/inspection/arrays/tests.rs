use super::*;
use std::{fs, path::Path};

fn fixture(name: &str) -> File {
    File::open(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name),
    )
    .unwrap()
}

fn arrays(preview: Inspection) -> Box<Arrays> {
    let Visual::Arrays(data) = preview.report.visual else {
        panic!()
    };
    data
}

#[test]
fn missing_samples_stay_transparent_and_out_of_histograms() {
    let mut p: Plane =
        serde_json::from_str(r#"{"width":2,"height":2,"values":[null,1,2,3]}"#).unwrap();
    p.prepare().unwrap();
    assert_eq!(p.limits, Some([1., 3.]));
    assert_eq!(p.histogram.iter().sum::<usize>(), 3);
    assert_eq!(p.histogram[31], 1);
    assert_eq!(&p.rgba[..4], &[0; 4]);
    p.values.pop();
    assert!(p.prepare().is_err());
}

#[test]
fn invalid_coordinates_are_rejected() {
    let mut p: Plane =
        serde_json::from_str(r#"{"width":1,"height":1,"values":[1],"lon":[5,6],"lat":[6]}"#)
            .unwrap();
    assert!(p.prepare().is_err());
}

#[test]
#[ignore = "requires bubblewrap and the scientific Python readers"]
fn tide_planes_change_and_dimension_bounds_are_checked() {
    let cancel = AtomicBool::new(false);
    for (name, ext) in [
        ("tide.hdf", "hdf"),
        ("tide.h5", "h5"),
        ("tide.mat", "mat"),
        ("tide73.mat", "mat"),
        ("tide.nc", "nc"),
        ("tide.nc4", "nc4"),
        ("tide.zarr", "zarr"),
    ] {
        let data =
            arrays(read(&fixture(name), ext, &cancel).unwrap_or_else(|e| panic!("{name}: {e}")));
        assert_eq!(data.datasets[0].shape, [3, 18, 32], "{name}");
        let first = data.first.as_ref().unwrap();
        assert_eq!((first.width, first.height), (32, 18));
        assert_eq!(first.values[0], Some(0.));
        let second = data.reader.request(0, &[1], &cancel).unwrap();
        assert!((second.values[0].unwrap() - 1_f64.sin()).abs() < 0.00001);
    }
    let data = arrays(read(&fixture("tide.h5"), "h5", &cancel).unwrap());
    assert!(data.reader.request(0, &[3], &cancel).is_err());
    let scalar = data.reader.request(3, &[], &cancel).unwrap();
    assert_eq!(scalar.values, vec![Some(271.)]);
}

#[test]
#[ignore = "requires bubblewrap and ecCodes"]
fn forecast_grids_have_coordinates_times_and_levels() {
    let cancel = AtomicBool::new(false);
    for ext in ["grib", "grib2"] {
        let data = arrays(read(&fixture(&format!("breeze.{ext}")), ext, &cancel).unwrap());
        assert_eq!(data.datasets.len(), 12);
        assert_ne!(data.datasets[0].weather, data.datasets[11].weather);
        let last = data.reader.request(11, &[], &cancel).unwrap();
        assert!(!last.borders.is_empty());
        assert_eq!(last.lat[0], Some(60.));
        assert_eq!(last.lon[31], Some(62.));
        assert_ne!(last.values, data.first.as_ref().unwrap().values);
    }
}

#[test]
#[ignore = "requires bubblewrap and zarr"]
fn directory_plans_read_only_selected_chunks_and_recheck_metadata() {
    let cancel = AtomicBool::new(false);
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let dir = DocumentResources::in_directory(root).unwrap();
    let header = root.join(".zarray");
    fs::write(&header,r#"{"zarr_format":2,"filters":null,"compressor":null,"order":"C","dtype":"|u1","shape":[2,1,400],"chunks":[1,1,200],"fill_value":4}"#).unwrap();
    fs::write(root.join("0.0.0"), [17; 200]).unwrap();
    fs::write(root.join("1.0.1"), [63; 200]).unwrap();
    let data = arrays(read_directory(&File::open(&header).unwrap(), &dir, &cancel).unwrap());
    let first = data.first.as_ref().unwrap();
    assert!(first.width <= EDGE);
    assert_eq!(first.values[0], Some(17.));
    assert_eq!(first.values[first.width - 1], Some(4.));
    let second = data.reader.request(0, &[1], &cancel).unwrap();
    assert_eq!(second.values[0], Some(4.));
    assert_eq!(second.values[first.width - 1], Some(63.));
    fs::write(&header, "{}").unwrap();
    assert!(data.reader.request(0, &[1], &cancel).is_err());
}

#[test]
#[ignore = "requires bubblewrap and zarr"]
fn nested_zarr_v3_directories_preserve_group_paths() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let mut archive = zip::ZipArchive::new(fixture("tide.zarr")).unwrap();
    archive.extract(root).unwrap();
    let dir = DocumentResources::in_directory(root).unwrap();
    let data = arrays(
        read_directory(
            &File::open(root.join("zarr.json")).unwrap(),
            &dir,
            &AtomicBool::new(false),
        )
        .unwrap(),
    );
    assert_eq!(data.datasets[0].name, "ocean/surge");
    assert_eq!(data.first.as_ref().unwrap().width, 32);
}
