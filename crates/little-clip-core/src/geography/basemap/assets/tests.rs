use super::super::{
    GlobeCamera, LandCoverClass, MAX_MAP_ZOOM, ProjectionMode, oilslick_color,
    parse_cities_geojson, parse_lakes_geojson, tiles, wrap_lon, wrap_lon_delta,
};
use super::*;
use std::sync::atomic::AtomicBool;

#[test]
fn shoreline_parser_retains_a_valid_record_before_an_invalid_header() {
    let mut valid = [0u8; 44].to_vec();
    valid[4..8].copy_from_slice(&3_i32.to_be_bytes());
    valid.extend_from_slice(&[0; 24]);
    assert_eq!(parse_gshhg_b(&valid, 1).len(), 1);
    for point_count in [-1_i32, i32::MAX, 3] {
        let mut header = [0u8; 44];
        header[4..8].copy_from_slice(&point_count.to_be_bytes());
        assert!(parse_gshhg_b(&header, 2).is_empty());
        let mut records = valid.clone();
        records.extend_from_slice(&header);
        assert_eq!(parse_gshhg_b(&records, 2).len(), 1);
    }
}

#[test]
fn surface_preview_loads_ground_color_without_loading_elevation() {
    let root = tempfile::tempdir().unwrap();
    let mut cover = [1u32.to_le_bytes(); 2].concat();
    cover.push(LandCoverClass::Forest as u8);
    fs::write(root.path().join("land_cover.u8"), cover).unwrap();
    let mut dem = [1u32.to_le_bytes(); 2].concat();
    dem.extend_from_slice(&200i16.to_le_bytes());
    fs::write(root.path().join("gebco_overview.i16"), dem).unwrap();

    let cancel = std::sync::atomic::AtomicBool::new(false);
    let surface = BasemapAssets::load_surface(root.path(), &cancel);
    assert!(surface.status().has_land_cover);
    assert!(!surface.has_elevation());
    assert!(BasemapAssets::load(root.path(), None).status().has_gebco);
    let tile = tiles::SourceTile::prepare(&surface, tiles::TileId::at(0, 0., 0.), &cancel).unwrap();
    assert!(tile.elevation.is_empty());
    assert_eq!(&tile.color[..3], &LandCoverClass::Forest.rgb());
}

#[test]
fn detailed_dem_source_supersedes_preview_and_cached_overview() {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("gebco")).unwrap();
    for (name, width, height, value) in [("preview.tif", 16, 8, 100i16), ("fine.tif", 128, 64, 500)]
    {
        let file = fs::File::create(root.path().join("gebco").join(name)).unwrap();
        let mut encoder = tiff::encoder::TiffEncoder::new(file).unwrap();
        let pixels: Vec<_> = (0..width * height)
            .map(|i| value + (i % width) as i16)
            .collect();
        encoder
            .write_image::<tiff::encoder::colortype::GrayI16>(width, height, &pixels)
            .unwrap();
    }
    let mut cached = Vec::new();
    cached.extend_from_slice(&2u32.to_le_bytes());
    cached.extend_from_slice(&1u32.to_le_bytes());
    cached.extend_from_slice(&100i16.to_le_bytes());
    cached.extend_from_slice(&100i16.to_le_bytes());
    fs::write(root.path().join("gebco_overview.i16"), cached).unwrap();
    let assets = BasemapAssets::load(root.path(), None);
    assert!(assets.status().has_gebco);
    assert!(!assets.status().has_full_gebco);
    assert_eq!(assets.sample_elevation_at(40., -96., 512.), Some(100.));
    assert!(assets.sample_elevation_at(40., -96., 86400.).unwrap() > 500.);
    let tile = tiles::SourceTile::prepare(
        &assets,
        tiles::TileId::at(5, 40., -96.),
        &std::sync::atomic::AtomicBool::new(false),
    )
    .unwrap();
    let [low, high] = tile.elevation_range.unwrap();
    assert!(
        low > 500. && high > low,
        "Fine GPU tiles must retain source detail rather than magnify the overview"
    );
}

#[test]
fn invalid_dem_cache_does_not_hide_a_valid_source_overview() {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("gebco")).unwrap();
    fs::write(root.path().join("gebco_overview.i16"), [0u8; 8]).unwrap();
    let file = fs::File::create(root.path().join("gebco/source.tif")).unwrap();
    let mut encoder = tiff::encoder::TiffEncoder::new(file).unwrap();
    encoder
        .write_image::<tiff::encoder::colortype::GrayI16>(16, 8, &vec![123; 16 * 8])
        .unwrap();
    drop(encoder);
    assert_eq!(
        load_global_dem(root.path()).unwrap().sample(0.0, 0.0),
        Some(123.0)
    );
}

#[test]
fn fitting_a_local_walk_uses_the_available_map_area() {
    let document = crate::geography::Document::gpx(include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/geography/harbor.gpx"
    )))
    .unwrap();
    let mut camera = GlobeCamera::default();
    camera.fit_bounds(document.geographic_bounds);
    let positions: Vec<_> = document
        .features
        .iter()
        .flat_map(|f| &f.paths)
        .flatten()
        .filter_map(|p| camera.project(p.point.lat, p.point.lon, 800.0, 280.0))
        .collect();
    let south = positions
        .iter()
        .map(|p| p[1])
        .fold(f32::NEG_INFINITY, f32::max);
    let north = positions.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min);
    assert!(
        south - north > 150.0 && south - north < 280.0,
        "Track spans {} px",
        south - north
    );
    assert!(camera.zoom > 512.0 && camera.zoom <= MAX_MAP_ZOOM);
}

#[test]
fn installed_status_requires_usable_data_and_both_quick_start_layers() {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("hydrorivers")).unwrap();
    fs::create_dir(root.path().join("gebco")).unwrap();
    for name in [
        "land_cover_lccs_class_2020_v2_1_1.nc",
        "land_cover.u8",
        "gebco/broken.tif",
        "ne2_overview.rgb",
    ] {
        fs::write(root.path().join(name), b"broken").unwrap();
    }
    let status = BasemapAssets::load(root.path(), None).status();
    assert!(
        !status.has_hydrorivers && !status.has_gebco && !status.has_land_cover && !status.has_ne2
    );
    let mut status = AssetStatus {
        has_ne2: true,
        ..AssetStatus::default()
    };
    assert!(!status.has_quick_start());
    status.has_cities = true;
    assert!(status.has_quick_start());
}

#[test]
fn local_hgt_inventory_is_lazy_and_cache_eviction_accounts_for_bytes() {
    let root = tempfile::tempdir().unwrap();
    fs::write(
        root.path().join("N00E000.hgt"),
        [0, 10, 0, 10, 0, 10, 0, 10],
    )
    .unwrap();
    let mut store = HgtStore::default();
    load_hgt_dir(root.path(), &mut store);
    assert_eq!(store.sources.len(), 1);
    assert!(store.cache.lock().unwrap().tiles.is_empty());
    assert_eq!(store.sample(0.5, 0.5), Some(10.0));
    let mut cache = HashMap::new();
    let mut order = VecDeque::new();
    for key in 0..10 {
        cache_chunk(&mut cache, &mut order, key, vec![0u8; 6], 10).unwrap();
    }
    assert_eq!(cache.len(), 1);
    assert_eq!(order.len(), 1);
    assert!(cache_chunk(&mut cache, &mut order, 10, vec![0u8; 11], 10).is_none());
}

fn hgt_fixture() -> (tempfile::TempDir, AssetDirectory, Vec<u8>) {
    let root = tempfile::tempdir().unwrap();
    let directory = AssetDirectory::open(root.path()).unwrap();
    (root, directory, 123_i16.to_be_bytes().repeat(4))
}

fn write_hgt_frame(directory: &AssetDirectory, name: &std::ffi::OsStr, raw: &[u8]) {
    let mut frame = Vec::new();
    hgt::encode(
        &mut &raw[..],
        &mut frame,
        raw.len() as u64,
        &std::sync::atomic::AtomicBool::new(false),
    )
    .unwrap();
    directory.write(name, &frame).unwrap();
}

#[test]
fn regional_coverage_requires_1_arcsecond_tiles_on_both_sides_of_the_dateline() {
    let root = tempfile::tempdir().unwrap();
    let regional = root.path().join("terrain");
    let nasadem = root.path().join("nasadem/terrain");
    fs::create_dir_all(&regional).unwrap();
    fs::create_dir_all(&nasadem).unwrap();
    fs::File::create(regional.join("N00E179.hgt"))
        .unwrap()
        .set_len(hgt::MAX_BYTES as u64)
        .unwrap();
    fs::File::create(nasadem.join("N00W180.hgt"))
        .unwrap()
        .set_len(1201 * 1201 * 2)
        .unwrap();
    let mut assets = BasemapAssets::default();
    load_hgt_dir(&regional, &mut assets.terrain_tiles);
    load_hgt_dir(&nasadem, &mut assets.terrain_tiles);
    let cancel = AtomicBool::new(false);
    assert!(assets.has_local_1_arcsecond_coverage([179, 0, 180, 1], &cancel));
    assert!(!assets.has_local_1_arcsecond_coverage([179, 0, 181, 1], &cancel));
    let directory = AssetDirectory::open(&nasadem).unwrap();
    write_hgt_frame(
        &directory,
        std::ffi::OsStr::new("N00W180.hgt.zst"),
        &vec![0; hgt::MAX_BYTES],
    );
    fs::remove_file(nasadem.join("N00W180.hgt")).unwrap();
    assert!(assets.has_local_1_arcsecond_coverage([179, 0, 181, 1], &cancel));
    assert!(!assets.has_local_1_arcsecond_coverage([179, 0, 182, 1], &cancel));
}

#[test]
fn invalid_terrain_is_not_reopened_per_pixel_and_reload_can_retry_it() {
    let root = tempfile::tempdir().unwrap();
    let name = root.path().join("N00E000.hgt.zst");
    fs::write(&name, b"broken frame").unwrap();
    let mut store = HgtStore::default();
    load_hgt_dir(root.path(), &mut store);
    for _ in 0..10 {
        assert_eq!(store.sample(0.5, 0.5), None);
    }
    assert_eq!(store.cache.lock().unwrap().failed.len(), 1);
    let raw = 123_i16.to_be_bytes().repeat(4);
    write_hgt_frame(
        &AssetDirectory::open(root.path()).unwrap(),
        name.file_name().unwrap(),
        &raw,
    );
    assert_eq!(store.sample(0.5, 0.5), None);
    let mut reloaded = HgtStore::default();
    load_hgt_dir(root.path(), &mut reloaded);
    assert_eq!(reloaded.sample(0.5, 0.5), Some(123.));
}

#[test]
fn hgt_inventory_accepts_a_raw_entry_retired_after_enumeration() {
    let (root, directory, raw) = hgt_fixture();
    let name = std::ffi::OsStr::new("N00E000.hgt");
    directory.write(name, &raw).unwrap();
    let entry = fs::read_dir(directory.path())
        .unwrap()
        .next()
        .unwrap()
        .unwrap();
    write_hgt_frame(&directory, &hgt::compressed_name(name), &raw);
    fs::remove_file(root.path().join(name)).unwrap();
    assert!(entry.metadata().is_err());
    assert_eq!(
        hgt_entry(&directory, &entry),
        Some(((0, 0), name.to_owned()))
    );
}

#[test]
fn failed_raw_snapshot_uses_a_verified_frame_before_caching_failure() {
    let (root, directory, raw) = hgt_fixture();
    let name = std::ffi::OsStr::new("N00E000.hgt");
    write_hgt_frame(&directory, &hgt::compressed_name(name), &raw);
    // Guarded read failures and malformed raw data both reach the same
    // compressed fallback, rather than poisoning this degree tile's cache.
    std::os::unix::fs::symlink("/dev/zero", root.path().join(name)).unwrap();
    assert_eq!(load_hgt_tile(&directory, name).unwrap(), raw);
    fs::remove_file(root.path().join(name)).unwrap();
    directory.write(name, b"incomplete").unwrap();
    let mut store = HgtStore::default();
    load_hgt_dir(root.path(), &mut store);
    assert_eq!(store.sample(0.5, 0.5), Some(123.));
    assert!(store.cache.lock().unwrap().failed.is_empty());
}

#[test]
fn mixed_hgt_inventory_survives_raw_to_compressed_migration() {
    let (root, directory, raw) = hgt_fixture();
    let name = std::ffi::OsStr::new("N00E000.hgt");
    directory.write(name, &raw).unwrap();
    let mut store = HgtStore::default();
    load_hgt_dir(root.path(), &mut store);
    write_hgt_frame(&directory, &hgt::compressed_name(name), &raw);
    fs::remove_file(root.path().join(name)).unwrap();
    assert_eq!(store.sample(0.5, 0.5), Some(123.));
    let mut reloaded = HgtStore::default();
    load_hgt_dir(root.path(), &mut reloaded);
    assert_eq!(reloaded.sources.len(), 1);
    assert_eq!(reloaded.sample(0.5, 0.5), Some(123.));
}

#[test]
fn byte_cached_hgt_matches_native_sampling_across_degree_boundaries() {
    let root = tempfile::tempdir().unwrap();
    let heights = [10_i16, 20, 30, i16::MIN, 50, 60, 70, 80, 90];
    let bytes: Vec<_> = heights.into_iter().flat_map(i16::to_be_bytes).collect();
    fs::write(root.path().join("N00E000.hgt"), &bytes).unwrap();
    fs::write(root.path().join("N00E001.hgt"), &bytes).unwrap();
    let native = SrtmTile::from_hgt_bytes(0, 0, &bytes).unwrap();
    let mut store = HgtStore::default();
    load_hgt_dir(root.path(), &mut store);
    let mut sampler = HgtSampler {
        store: &store,
        last: None,
    };
    for x in 0..20 {
        for y in 0..20 {
            let (lat, lon) = (y as f64 / 20., x as f64 / 20.);
            let expected = native.sample(lat, lon);
            assert_eq!(sampler.sample(lat, lon), expected);
            assert_eq!(sampler.sample(lat, lon + 1.), expected);
        }
    }
    assert_eq!(sampler.sample(f64::NAN, 0.), None);
}

#[test]
fn hgt_inventory_rejects_nonregular_entries_and_revalidates_on_use() {
    use std::os::unix::fs::symlink;
    let root = tempfile::tempdir().unwrap();
    let tile = root.path().join("N00E000.hgt");
    fs::write(&tile, [0, 10, 0, 10, 0, 10, 0, 10]).unwrap();
    symlink(&tile, root.path().join("N00E001.hgt")).unwrap();
    fs::create_dir(root.path().join("N00E002.hgt")).unwrap();
    let mut store = HgtStore::default();
    load_hgt_dir(root.path(), &mut store);
    assert_eq!(store.sources.len(), 1);
    fs::remove_file(&tile).unwrap();
    symlink("/dev/zero", &tile).unwrap();
    assert_eq!(store.sample(0.5, 0.5), None);
}

#[test]
fn nasadem_fills_local_coverage_without_replacing_explicit_overrides() {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir_all(root.path().join("terrain")).unwrap();
    fs::create_dir_all(root.path().join("nasadem/terrain")).unwrap();
    fs::write(
        root.path().join("terrain/N00E000.hgt"),
        700_i16.to_be_bytes().repeat(4),
    )
    .unwrap();
    fs::write(
        root.path().join("nasadem/terrain/n00e000.hgt"),
        300_i16.to_be_bytes().repeat(4),
    )
    .unwrap();
    fs::write(
        root.path().join("nasadem/terrain/n00e001.hgt"),
        500_i16.to_be_bytes().repeat(4),
    )
    .unwrap();
    let assets = BasemapAssets::load(root.path(), None);
    assert_eq!(assets.status().local_hgt_count, 2);
    assert_eq!(assets.sample_elevation_m(0.5, 0.5), Some(700.0));
    assert_eq!(assets.sample_elevation_m(0.5, 1.5), Some(500.0));
}

#[test]
fn local_terrain_is_decoded_only_when_global_resolution_is_insufficient() {
    let root = tempfile::tempdir().unwrap();
    fs::write(
        root.path().join("N00E000.hgt"),
        777_i16.to_be_bytes().repeat(4),
    )
    .unwrap();
    let mut assets = BasemapAssets::default();
    load_hgt_dir(root.path(), &mut assets.terrain_tiles);
    assert_eq!(assets.sample_elevation_at(0.5, 0.5, 512.0), None);
    assert!(assets.terrain_tiles.cache.lock().unwrap().tiles.is_empty());
    assets.global_dem = Some(GlobalDemGrid {
        width: 4,
        height: 2,
        heights: vec![100; 8],
    });
    assert_eq!(assets.sample_elevation_at(0.5, 0.5, 4.0), Some(100.0));
    assert!(assets.terrain_tiles.cache.lock().unwrap().tiles.is_empty());
    assert_eq!(assets.sample_elevation_at(0.5, 0.5, 8.0), Some(777.0));
    assert_eq!(assets.sample_elevation_m(0.5, 0.5), Some(777.0));
    assert_eq!(assets.terrain_tiles.cache.lock().unwrap().tiles.len(), 1);
}

#[test]
fn malformed_grids_and_unicode_tile_names_are_rejected() {
    for name in [
        "é12E123",
        "Né2E123",
        "N90E180",
        "N12E999",
        "N12E123extra",
        "N1xE123",
    ] {
        assert_eq!(parse_hgt_name(name), None, "{name}");
    }
    assert_eq!(parse_hgt_name("s12w123"), Some((-12, -123)));
    let root = tempfile::tempdir().unwrap();
    for (w, h) in [(0u32, 0u32), (u32::MAX, u32::MAX), (1, 0), (100, 100)] {
        let mut bytes = w.to_le_bytes().to_vec();
        bytes.extend(h.to_le_bytes());
        for name in ["land_cover.u8", "gebco_overview.i16", "ne2_overview.rgb"] {
            fs::write(root.path().join(name), &bytes).unwrap();
        }
        assert!(load_land_cover(root.path()).is_none());
        assert!(load_global_dem(root.path()).is_none());
        assert!(
            load_ne2_overview(root.path(), &std::sync::atomic::AtomicBool::new(false)).is_none()
        );
    }
    assert!(
        GlobalDemGrid {
            width: 0,
            height: 0,
            heights: vec![]
        }
        .sample(0.0, 0.0)
        .is_none()
    );
    assert!(
        SrtmTile {
            lat_floor: 0,
            lon_floor: 0,
            samples: 0,
            heights: Arc::new(vec![])
        }
        .sample(0.0, 0.0)
        .is_none()
    );
}
#[test]
fn oilslick_has_sharp_sea_level_contrast_and_500m_cycle() {
    let ocean = oilslick_color(0.0, 0.8);
    let coast = oilslick_color(1.0, 0.8);
    assert_eq!(ocean, [0, 0, 0]);
    assert_eq!(oilslick_color(-5000.0, 1.0), [0, 0, 0]);
    assert_ne!(ocean, coast);
    // 500 m cyclic palette repeats hue/lightness structure while shifting hue
    let low = oilslick_color(250.0, 1.0);
    let high = oilslick_color(500.0, 1.0);
    assert_ne!(low, high);
}

#[test]
fn globe_camera_transitions_smoothly_between_3d_and_2d() {
    let mut cam = GlobeCamera {
        center_lat: 35.0,
        center_lon: -105.0,
        zoom: 1.0,
        mode: ProjectionMode::Auto,
        orbit: Default::default(),
    };
    assert_eq!(cam.globe_blend(), 1.0);
    // Point on the opposite side of the Earth is culled on the 3D globe.
    assert!(cam.project(-35.0, 75.0, 800.0, 600.0).is_none());
    // Center point projects to center of viewport.
    let center = cam.project(35.0, -105.0, 800.0, 600.0).unwrap();
    assert!((center[0] - 400.0).abs() < 1.0);
    assert!((center[1] - 300.0).abs() < 1.0);

    cam.zoom = 3.15;
    let mid = cam.globe_blend();
    assert!(mid > 0.0 && mid < 1.0);

    cam.zoom = 5.0;
    assert_eq!(cam.globe_blend(), 0.0);
}

#[test]
fn blended_projection_roundtrips_visible_points_across_the_transition() {
    for center_lat in [-70.0, 0.0, 35.0, 70.0] {
        for center_lon in [-179.0, -105.0, 179.0] {
            for zoom in [1.0, 1.8, 2.0, 2.5, 3.15, 3.8, 4.49, 5.0, 512.0] {
                let camera = GlobeCamera {
                    center_lat,
                    center_lon,
                    zoom,
                    mode: ProjectionMode::Auto,
                    orbit: Default::default(),
                };
                for dy in [-40.0, -15.0, 0.0, 15.0, 40.0] {
                    for dx in [-80.0, -20.0, 0.0, 20.0, 80.0] {
                        let lat = (center_lat + dy).clamp(-89.5, 89.5);
                        let lon = wrap_lon(center_lon + dx);
                        let Some(p) = camera.project(lat, lon, 960.0, 720.0) else {
                            continue;
                        };
                        let result = camera.unproject(p[0], p[1], 960.0, 720.0);
                        let (actual_lat, actual_lon) = result.unwrap_or_else(|| {
                            panic!("inverse missing for {camera:?}, point {lat},{lon} at {p:?}")
                        });
                        let q = camera
                            .project(actual_lat, actual_lon, 960.0, 720.0)
                            .unwrap();
                        assert!(
                            (p[0] - q[0]).hypot(p[1] - q[1]) < 0.02,
                            "{camera:?}: {p:?} -> {q:?}"
                        );
                    }
                }
            }
        }
    }
}
#[test]
fn fitting_dateline_documents_keeps_the_track_visible() {
    let document = crate::geography::Document::geojson(
        br#"{"type":"LineString","coordinates":[[179,0],[-179,0]]}"#,
    )
    .unwrap();
    let mut camera = GlobeCamera::default();
    camera.fit_bounds(document.geographic_bounds);
    assert!(wrap_lon_delta(camera.center_lon - 180.0).abs() < 1e-8);
    assert!(camera.zoom > 10.0);
    for point in document.features.iter().flat_map(|f| &f.paths).flatten() {
        let p = camera
            .project(point.point.lat, point.point.lon, 960.0, 720.0)
            .unwrap();
        assert!((0.0..960.0).contains(&p[0]) && (0.0..720.0).contains(&p[1]));
    }
    camera.mode = ProjectionMode::Globe3D;
    camera.fit_bounds(document.geographic_bounds);
    assert_eq!(camera.mode, ProjectionMode::Globe3D);
    camera.fit_bounds(None);
    assert_eq!(camera.zoom, 1.0);
}

#[test]
fn flat_view_repeats_longitude_and_never_exposes_polar_background() {
    for (width, height) in [(2400.0, 800.0), (600.0, 1200.0)] {
        let mut camera = GlobeCamera {
            mode: ProjectionMode::Map2D,
            zoom: 0.75,
            center_lat: 70.0,
            center_lon: 179.0,
            orbit: Default::default(),
        };
        camera.constrain_view(width, height);
        let period = camera.world_width_px(width, height) as f32;
        let a = camera
            .unproject(width * 0.5, height * 0.5, width, height)
            .unwrap();
        let b = camera
            .unproject(width * 0.5 + period, height * 0.5, width, height)
            .unwrap();
        assert!((a.1 - b.1).abs() < 0.0001);
        for x in [0.0, width * 0.5, width] {
            for y in [0.0, height * 0.5, height] {
                assert!(camera.unproject(x, y, width, height).is_some());
            }
        }
        assert!(camera.world_shifts(width, height).contains(&1));
    }
}

#[test]
fn inverse_rejects_background_pixels_and_invalid_viewports() {
    let mut camera = GlobeCamera::default();
    assert!(camera.unproject(0.0, 0.0, 960.0, 720.0).is_none());
    camera.mode = ProjectionMode::Map2D;
    assert!(camera.unproject(480.0, -10000.0, 960.0, 720.0).is_none());
    assert!(camera.unproject(f32::NAN, 0.0, 960.0, 720.0).is_none());
    assert!(camera.unproject(0.0, 0.0, 0.0, 0.0).is_none());
}

#[test]
fn lake_parser_preserves_island_rings_for_gpu_tessellation() {
    let json=br#"{"features":[{"geometry":{"type":"Polygon","coordinates":[[[0,0],[4,0],[4,4],[0,4],[0,0]],[[1,1],[2,1],[2,2],[1,2],[1,1]]]}}]}"#;
    let lakes = parse_lakes_geojson(json).unwrap();
    assert_eq!(lakes.len(), 1);
    assert_eq!(lakes[0].holes.len(), 1);
    assert_eq!(lakes[0].holes[0][0], [1.0, 1.0]);
}

#[test]
fn parses_all_cities_and_sorts_largest_first() {
    let json = br#"{
          "type": "FeatureCollection",
          "features": [
            {"type":"Feature","properties":{"NAME":"SmallTown","POP_MAX":120000},"geometry":{"type":"Point","coordinates":[0.0,0.0]}},
            {"type":"Feature","properties":{"NAME":"MidCity","POP_MAX":300000},"geometry":{"type":"Point","coordinates":[1.0,2.0]}},
            {"type":"Feature","properties":{"NAME":"MegaCity","POP_MAX":9500000},"geometry":{"type":"Point","coordinates":[139.7,35.6]}}
          ]
        }"#;
    let cities = parse_cities_geojson(json).unwrap();
    assert_eq!(cities.len(), 3);
    assert_eq!(cities[0].name, "MegaCity");
    assert_eq!(cities[1].name, "MidCity");
    assert_eq!(cities[2].name, "SmallTown");
}
