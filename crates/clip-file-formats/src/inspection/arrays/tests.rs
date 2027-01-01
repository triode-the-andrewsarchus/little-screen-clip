use super::*;
use crate::inspection::fixture;
use std::fs;

fn arrays(preview: Inspection) -> Box<Arrays> {
    let Visual::Arrays(data) = preview.report.visual else {
        panic!()
    };
    data
}

#[test]
fn catalogs_preserve_the_first_dataset_without_loading_a_plane() {
    let token = AtomicBool::new(false);
    for name in [
        "surface.npy",
        "surface.npz",
        "breeze.grib",
        "breeze.grib2",
        "tide.mat",
        "tide.nc",
        "tide.zarr",
    ] {
        let file = fixture(name);
        let ext = name.rsplit_once('.').unwrap().1;
        let reader = Reader::open(&file, ext, None).unwrap();
        let tags = reader.run(None, &token).unwrap();
        assert!(tags.plane.is_none() && tags.plan.is_none(), "{name}");
        let display = reader.run(Some((0, &[])), &token).unwrap();
        assert_eq!(tags.items.len(), display.items.len(), "{name}");
        assert_eq!(tags.items[0].shape, display.items[0].shape, "{name}");
        assert_eq!(tags.items[0].weather, display.items[0].weather, "{name}");
        assert!(catalog(&file, ext, None, &AtomicBool::new(true)).is_err());
    }
}

#[test]
fn native_dense_slices_come_from_the_selected_field_and_leave_the_handle_position_unchanged() {
    use std::io::{Seek, SeekFrom};
    let token = AtomicBool::new(false);
    let mut input = fixture("tide.mat");
    input.seek(SeekFrom::Start(32)).unwrap();
    let mut first = native::read(&input, "mat", 0, &[], "read", &token).unwrap();
    first.validate().unwrap();
    assert_eq!(first.items[0].shape, [3, 18, 32]);
    assert_eq!(first.items[3].shape, [1]);
    assert!(!first.items[3].numeric);
    let plane = first.plane.unwrap();
    assert_eq!(
        (plane.width, plane.height, plane.values[0]),
        (32, 18, Some(0.))
    );
    let next = native::read(&input, "mat", 0, &[1], "read", &token)
        .unwrap()
        .plane
        .unwrap();
    assert!((next.values[0].unwrap() - 1_f64.sin()).abs() < 0.00001);
    assert!(native::read(&input, "mat", 0, &[3], "read", &token).is_none());
    assert!(native::read(&fixture("tide73.mat"), "mat", 0, &[], "read", &token).is_none());
    assert_eq!(input.stream_position().unwrap(), 32);
}

#[test]
#[ignore = "requires cargo build -p clip-table-worker and the isolated scientific Python readers"]
fn native_packets_match_the_specialist_reader_across_slices() {
    let cancel = AtomicBool::new(false);
    for (name, ext, worker, rows) in [
        ("tide.mat", "mat", false, 2),
        ("tide.nc", "nc", false, 2),
        ("tide.zarr", "zarr", false, 1),
        ("tide.h5", "h5", true, 4),
        ("tide.nc4", "nc4", true, 4),
        ("tide73.mat", "mat", true, 1),
    ] {
        let file = fixture(name);
        assert_eq!(is_hdf5(&file, ext), worker, "{name}");
        let slices = (0..rows).map(|i| (i, &[][..])).chain([(0, &[2][..])]);
        for (row, fixed) in slices {
            let args = [
                ext.to_owned(),
                row.to_string(),
                serde_json::to_string(fixed).unwrap(),
                "read".to_owned(),
                EDGE.to_string(),
            ];
            // Require a native result here. Running the fallback on both sides
            // could hide a worker that incorrectly rejected every input.
            let native: Packet = if worker {
                let data = sandbox::Worker::Table
                    .read(&file, &args, &cancel)
                    .unwrap()
                    .unwrap_or_else(|| panic!("missing worker or unhandled {name}, row {row}"));
                serde_json::from_slice(&data).unwrap()
            } else {
                native::read(&file, ext, row, fixed, "read", &cancel).unwrap()
            };
            let data = sandbox::run(&file, include_str!("read.py"), &args, false, &cancel).unwrap();
            let reference: Packet = serde_json::from_slice(&data).unwrap();
            assert_eq!(native.title, reference.title, "{name}");
            if worker {
                assert_eq!(native.info, reference.info, "{name}");
            }
            assert_eq!(native.items.len(), reference.items.len(), "{name}");
            for (a, b) in native.items.iter().zip(&reference.items) {
                if worker {
                    assert_eq!(a.detail, b.detail, "{name}");
                }
                assert_eq!(
                    (&a.name, &a.shape, &a.dtype, &a.axes, &a.units, a.numeric),
                    (&b.name, &b.shape, &b.dtype, &b.axes, &b.units, b.numeric),
                    "{name}"
                );
            }
            let mut a = native.plane.unwrap();
            let mut b = reference.plane.unwrap();
            a.prepare().unwrap();
            b.prepare().unwrap();
            assert_eq!(
                (a.width, a.height, a.magnitude),
                (b.width, b.height, b.magnitude)
            );
            assert_eq!(a.histogram, b.histogram, "{name}");
            assert_eq!(a.rgba, b.rgba, "{name}");
            assert!(
                a.values.iter().zip(&b.values).all(|(a, b)| match (a, b) {
                    (Some(x), Some(y)) => (x - y).abs() < 1e-10,
                    _ => a == b,
                }),
                "{name} row {row} {fixed:?}"
            );
        }
    }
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
        let second = data
            .reader
            .as_ref()
            .unwrap()
            .request(0, &[1], &cancel)
            .unwrap();
        assert!((second.values[0].unwrap() - 1_f64.sin()).abs() < 0.00001);
    }
    let data = arrays(read(&fixture("tide.h5"), "h5", &cancel).unwrap());
    assert!(
        data.reader
            .as_ref()
            .unwrap()
            .request(0, &[3], &cancel)
            .is_err()
    );
    let scalar = data
        .reader
        .as_ref()
        .unwrap()
        .request(3, &[], &cancel)
        .unwrap();
    assert_eq!(scalar.values, vec![Some(271.)]);
}

#[test]
fn forecast_grids_have_coordinates_times_and_levels() {
    let cancel = AtomicBool::new(false);
    for ext in ["grib", "grib2"] {
        let data = arrays(read(&fixture(&format!("breeze.{ext}")), ext, &cancel).unwrap());
        assert_eq!(data.datasets.len(), 12);
        assert_ne!(data.datasets[0].weather, data.datasets[11].weather);
        let last = data
            .reader
            .as_ref()
            .unwrap()
            .request(11, &[], &cancel)
            .unwrap();
        assert!(!last.borders.is_empty());
        assert_eq!(last.lat[0], Some(60.));
        assert_eq!(last.lon[31], Some(62.));
        assert_ne!(last.values, data.first.as_ref().unwrap().values);
    }
}

#[test]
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
    let second = data
        .reader
        .as_ref()
        .unwrap()
        .request(0, &[1], &cancel)
        .unwrap();
    assert_eq!(second.values[0], Some(4.));
    assert_eq!(second.values[first.width - 1], Some(63.));
    fs::write(&header, "{}").unwrap();
    assert!(
        data.reader
            .as_ref()
            .unwrap()
            .request(0, &[1], &cancel)
            .is_err()
    );
}

#[test]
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

#[test]
fn numpy_storage_orders_and_compression_agree_on_slices() {
    use std::io::{Seek, SeekFrom, Write};
    let token = AtomicBool::new(false);
    let mut file = fixture("surface.npy");
    file.seek(SeekFrom::Start(43)).unwrap();
    let plain = arrays(read(&file, "npy", &token).unwrap());
    assert_eq!(plain.datasets[0].shape, [3, 30, 48]);
    let mut zip = zip::ZipWriter::new(tempfile::NamedTempFile::new().unwrap());
    zip.start_file(
        "test.npy",
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
    )
    .unwrap();
    zip.write_all(include_bytes!("../../../tests/fixtures/surface.npy"))
        .unwrap();
    let mut stored = zip.finish().unwrap();
    let pos = stored.stream_position().unwrap();
    let stored_set = arrays(read(stored.as_file(), "npz", &token).unwrap());
    let packed = arrays(read(&fixture("surface.npz"), "npz", &token).unwrap());
    assert_eq!(packed.datasets[0].name, "height");
    assert_eq!(packed.datasets[4].name, "label");
    assert!(!packed.datasets[4].numeric);
    let expected = plain.reader.unwrap().request(0, &[2], &token).unwrap();
    assert!((expected.values[0].unwrap() - 0.44f64.sin()).abs() < 1e-6);
    for array in [stored_set, packed] {
        assert_eq!(
            array.first.unwrap().values,
            plain.first.as_ref().unwrap().values
        );
        let reader = array.reader.unwrap();
        assert_eq!(
            reader.request(0, &[2], &token).unwrap().values,
            expected.values
        );
        assert!(reader.request(0, &[3], &token).is_err());
        assert!(reader.request(0, &[0], &true.into()).is_err());
    }
    assert_eq!(file.stream_position().unwrap(), 43);
    assert_eq!(stored.stream_position().unwrap(), pos);
}

#[test]
fn numpy_switches_dtypes_and_keeps_missing_values() {
    let token = AtomicBool::new(false);
    let array = arrays(read(&fixture("surface.npz"), "npz", &token).unwrap());
    let reader = array.reader.unwrap();
    let signal = reader.request(1, &[], &token).unwrap();
    assert!(signal.magnitude);
    assert_eq!(signal.values, [Some(5.), Some(12.)]);
    assert_eq!(
        reader.request(2, &[], &token).unwrap().values[11],
        Some(11.)
    );
    assert_eq!(reader.request(3, &[], &token).unwrap().values, [None]);
    assert!(reader.request(4, &[], &token).is_err());
}

#[test]
fn numpy_limits_shapes_never_executes_object_data_and_bounds_sparse_samples() {
    use std::io::Write;
    fn make(descr: &str, shape: &str, length: u64) -> tempfile::NamedTempFile {
        let header =
            format!("{{'descr': '{descr}', 'shape': ({shape},), 'fortran_order': False}}\n");
        let mut file = tempfile::NamedTempFile::new().unwrap();
        file.write_all(b"\x93NUMPY\x03\x00").unwrap();
        file.write_all(&(header.len() as u32).to_le_bytes())
            .unwrap();
        file.write_all(header.as_bytes()).unwrap();
        file.as_file()
            .set_len(12 + header.len() as u64 + length)
            .unwrap();
        file
    }
    let token = AtomicBool::new(false);
    for shape in ["256", "4294967296,4294967296", "9007199254740993"] {
        assert!(read(make("<f4", shape, 12).as_file(), "npy", &token).is_err());
    }
    let obj = arrays(read(make("|O", "1", 32).as_file(), "npy", &token).unwrap());
    assert!(obj.first.is_none() && !obj.datasets[0].numeric);
    let single =
        arrays(read(make("|b1", "167772160", 160 << 20).as_file(), "npy", &token).unwrap());
    assert_eq!(single.first.unwrap().values.len(), EDGE);
}
