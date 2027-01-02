use super::*;

const H5: &[u8] = include_bytes!("../../../clip-file-formats/tests/fixtures/tide.h5");
const NC4: &[u8] = include_bytes!("../../../clip-file-formats/tests/fixtures/tide.nc4");
const MAT: &[u8] = include_bytes!("../../../clip-file-formats/tests/fixtures/tide73.mat");

#[test]
fn catalogs_preserve_group_names_coordinates_and_scalar_order() {
    let h5 = packet(H5.into(), "h5", Some((3, &[], 192))).unwrap();
    let catalog = packet(H5.into(), "h5", None).unwrap();
    assert!(catalog.plane.is_none());
    assert_eq!(catalog.items.len(), h5.items.len());
    assert_eq!(h5.info, "station = Beacon");
    let names = h5.items.iter().map(|f| f.name.as_str()).collect::<Vec<_>>();
    assert_eq!(
        names,
        ["ocean/surge", "ocean/east", "ocean/north", "station/id"]
    );
    assert_eq!(h5.items[0].axes, ["time", "dim 1", "dim 2"]);
    assert_eq!(h5.items[0].units, "m");
    assert_eq!(h5.plane.as_ref().unwrap().values, [Some(271.)]);

    let nc4 = packet(NC4.into(), "nc4", Some((0, &[], 192))).unwrap();
    assert_eq!(nc4.title, "NetCDF · NETCDF4");
    assert_eq!(nc4.items[0].axes, ["time", "north", "east"]);
    assert_eq!(nc4.items[0].name, "/surge");
    assert_eq!(nc4.items[1].name, "/time");
    assert_eq!(nc4.items[0].units, "m");
    assert_eq!(nc4.items[0].compression, "None");
    assert_eq!(catalog.items[0].compression, "None");
}

#[test]
fn sampled_planes_match_even_with_matlab_axis_reversal() {
    let reference = packet(H5.into(), "hdf", Some((0, &[2], 192))).unwrap();
    assert_eq!(reference.plane.as_ref().unwrap().values.len(), 32 * 18);
    assert!((reference.plane.as_ref().unwrap().values[0].unwrap() - 2.0_f64.sin()).abs() < 0.00001);
    for (bytes, ext) in [(H5, "hdf5"), (NC4, "nc"), (MAT, "mat")] {
        let data = packet(bytes.into(), ext, Some((0, &[2], 8))).unwrap();
        assert_eq!(data.items[0].shape, [3, 18, 32]);
        assert_eq!(
            (
                data.plane.as_ref().unwrap().width,
                data.plane.as_ref().unwrap().height
            ),
            (8, 6)
        );
        for (i, value) in data.plane.as_ref().unwrap().values.iter().enumerate() {
            let offset = (i / 8) * 3 * 32 + (i % 8) * 4;
            assert_eq!(
                value,
                &reference.plane.as_ref().unwrap().values[offset],
                "{ext} sample {i}"
            );
        }
    }
}

#[test]
fn invalid_selection_or_data_never_returns_an_unrelated_field() {
    for (row, fixed) in [(0, &[3][..]), (0, &[0, 1][..]), (1, &[0][..]), (4, &[][..])] {
        assert!(packet(H5.into(), "h5", Some((row, fixed, 192))).is_none());
    }
    assert!(packet(H5.into(), "mat", Some((0, &[], 192))).is_none());
    assert!(packet(H5[..100].into(), "h5", Some((0, &[], 192))).is_none());
    assert!(
        packet(
            b"not a dataset".as_slice().into(),
            "nc",
            Some((0, &[], 192))
        )
        .is_none()
    );
}
