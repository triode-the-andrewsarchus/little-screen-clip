use super::super::{fixture, probe::recognize};
use super::*;
use std::{
    io::{Seek, Write},
    path::Path,
};

#[test]
fn geo_keys_channels_and_cell_centers_survive_the_preview() {
    let mut f = fixture("ridge.tif");
    let token = &false.into();
    assert_eq!(
        recognize(&f, Path::new("scene.TIFF"), token),
        Some("geotiff")
    );
    assert_eq!(
        dimensions(&f, Path::new("ridge.tif"), token).unwrap(),
        ([96, 64], 4)
    );
    assert_eq!(
        metadata(&f, Path::new("ridge.tif"), token).unwrap().epsg,
        Some(4326)
    );
    assert_eq!(f.stream_position().unwrap(), 0);
    let result = super::super::read(&mut f, "geotiff", token).unwrap();
    let Visual::Raster(r) = result.report.visual else {
        panic!()
    };
    assert_eq!(r.epsg, Some(4326));
    assert_eq!(r.size, [96, 64]);
    assert_eq!(r.alpha, None);
    assert!(r.color);
    let sample = r.sample([0.5; 2]);
    assert_eq!(sample.pixel, [48, 32]);
    assert_eq!(sample.values, [66., 127., 75., 109.].map(Some));
    let xy = sample.location.unwrap().longitude_latitude.unwrap();
    assert!((xy[0] - 10.85).abs() < 1e-8 && (xy[1] - 46.75).abs() < 1e-8);
    assert!(!r.borders.is_empty());
    let rgba = result.image.unwrap().premultiplied_rgba;
    let offset = (32 * 96 + 48) * 4;
    assert_eq!(&rgba[..4], &[0; 4]);
    assert_eq!(&rgba[offset..offset + 4], &[66, 127, 75, 255]);
    let mut view = r.initial();
    view.channels = [3, 0, 1];
    let img = r.render(view, token).unwrap();
    assert_eq!(
        &img.premultiplied_rgba[offset..offset + 4],
        &[109, 66, 127, 255]
    );
    assert!(r.render(view, &true.into()).is_err());
    let reduced = tiff::native(&mut fixture("ridge.tif"), 24, token).unwrap();
    assert_eq!(reduced.preview, [24, 16]);
    let p = reduced.sample([0.5; 2]);
    assert_eq!(p.pixel, [50, 34]);
    assert_eq!(p.values, r.sample([50.5 / 96., 34.5 / 64.]).values);
}

#[test]
fn ascii_center_and_corner_conventions_and_nodata() {
    let mut file = fixture("ridge.asc");
    let token = &false.into();
    assert_eq!(recognize(&file, Path::new("a.asc"), token), Some("arcgrid"));
    let inspection = read(&mut file, "arcgrid", true, token).unwrap();
    let Visual::Raster(r) = inspection.report.visual else {
        panic!()
    };
    assert_eq!(r.bounds, Some([-1., 9., 9., 15.]));
    assert_eq!(r.sample([0.; 2]).values, [None]);
    assert_eq!(r.sample([0.5; 2]).location.unwrap().native, [4., 12.]);
    assert_eq!(r.sample([1.; 2]).values, [Some(44.)]);
    assert_eq!(r.bands[0].range, Some([-4., 200.]));
    let shade = r
        .render(
            Display {
                mode: Mode::Relief,
                ..r.initial()
            },
            token,
        )
        .unwrap();
    assert_eq!(shade.premultiplied_rgba[3], 0);
    assert_ne!(
        shade.premultiplied_rgba,
        inspection.image.unwrap().premultiplied_rgba
    );
    for data in [
        "ncols 4 nrows 3 xllcorner 1 yllcorner 2 cellsize 1 0",
        "ncols 90000000 nrows 10",
        "ncols -5 nrows 2",
    ] {
        let mut f = tempfile::tempfile().unwrap();
        f.write_all(data.as_bytes()).unwrap();
        f.rewind().unwrap();
        assert!(grids::ascii(&mut f, 256, token).is_err());
    }
}

#[test]
fn srtm_is_positioned_by_filename_and_preserves_voids() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("N37W122.hgt");
    let mut data = vec![0; 2_884_802];
    data[..2].copy_from_slice(&i16::MIN.to_be_bytes());
    let offset = (600 * 1201 + 600) * 2;
    data[offset..offset + 2].copy_from_slice(&1337_i16.to_be_bytes());
    std::fs::write(&path, data).unwrap();
    let mut f = File::open(&path).unwrap();
    let token = &false.into();
    assert_eq!(recognize(&f, &path, token), Some("srtm"));
    assert_eq!(recognize(&f, Path::new("unknown.hgt"), token), None);
    let mut r = grids::srtm(&mut f, 1280, token).unwrap();
    r.finish(token).unwrap();
    assert_eq!(r.sample([0.; 2]).values, [None]);
    let p = r.sample([0.5; 2]);
    assert_eq!(p.values, [Some(1337.)]);
    assert_eq!(p.location.unwrap().native, [-121.5, 37.5]);
}

#[test]
fn unsupported_files_and_transforms_do_not_make_maps() {
    let mut f = tempfile::tempfile().unwrap();
    f.write_all(b"II*\0\x08\0\0\0\xff\xffI am not a TIFF")
        .unwrap();
    for name in ["a.TIF", "a.asc", "a.grd", "a.img", "a.bt"] {
        assert_eq!(recognize(&f, Path::new(name), &false.into()), None);
    }
    assert!(Map::new([0.; 6], Some(4326)).is_err());
    assert!(Raster::new([1, 1], 65, 1280).is_err());
    assert!(Raster::new([0, u32::MAX], 1, 1280).is_err());
}

#[test]
#[ignore = "requires sandbox helpers and GDAL"]
fn gdal_decodes_only_the_pinned_raster_with_the_requested_driver() {
    let mut source = tempfile::NamedTempFile::new().unwrap();
    let f = source.as_file_mut();
    f.write_all(b"DSAA\n3 2\n1 3\n2 3\n0 5\n0 1 2\n3 4 5\n")
        .unwrap();
    f.rewind().unwrap();
    let token = &false.into();
    let r = gdal::read(f, "gdal-gsag", 256, token).unwrap();
    assert_eq!(r.size, [3, 2]);
    assert_eq!(r.sample([0.; 2]).values, [Some(3.)]);
    assert_eq!(r.sample([1.; 2]).values, [Some(2.)]);
    assert!(gdal::read(f, "gdal-hfa", 256, token).is_err());
    if let Some(path) = std::env::var_os("LITTLE_CLIP_TEST_HFA") {
        let mut hfa = File::open(path).unwrap();
        let r = gdal::read(&mut hfa, "gdal-hfa", 256, token).unwrap();
        assert_eq!(r.size, [20, 20]);
        assert_eq!(r.sample([0.5; 2]).values, [Some(115.)]);
    }
}

#[test]
fn binary_grid_dimensions_skip_tiles_and_reject_imagine_sibling_loops() {
    let mut input = tempfile::tempfile().unwrap();
    input
        .write_all(b"binterr1.3\x80\x01\0\0\x14\0\0\0")
        .unwrap();
    let read = |file: &File, name: &str| dimensions(file, Path::new(name), &false.into());
    assert_eq!(read(&input, "tile.bt").unwrap(), ([384, 20], 1));
    let mut data = vec![0u8; 520];
    data[..16].copy_from_slice(b"EHFA_HEADER_TAG\0");
    for (at, n) in [
        (16, 20u32),
        (28, 64),
        (76, 200),
        (200, 350),
        (216, 512),
        (220, 8),
        (366, 512),
        (370, 8),
        (512, 192),
        (516, 48),
    ] {
        data[at..at + 4].copy_from_slice(&n.to_le_bytes());
    }
    for at in [200, 350] {
        data[at + 88..at + 98].copy_from_slice(b"Eimg_Layer")
    }
    input.rewind().unwrap();
    input.write_all(&data).unwrap();
    assert_eq!(read(&input, "tile.img").unwrap(), ([192, 48], 2));
    input.seek(std::io::SeekFrom::Start(350)).unwrap();
    input.write_all(&200u32.to_le_bytes()).unwrap();
    assert!(read(&input, "tile.img").is_err());
}
