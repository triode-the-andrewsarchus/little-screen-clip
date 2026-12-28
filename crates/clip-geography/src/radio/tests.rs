use super::*;

#[test]
fn clear_link_and_centered_ridge_match_hand_calculation() {
    let p = Parameters {
        tx: 10.,
        rx: 10.,
        step: 500.,
        wavelength: 0.3,
    };
    // 1 km at ~1 GHz. At grazing incidence v=0 and J(0) is about 6 dB.
    let free = p.path(&[0., 0.]);
    assert!((free - 92.44).abs() < 0.02);
    let ridge = 10. - 500. * 500. / (2. * EFFECTIVE_RADIUS);
    assert!((p.path(&[ridge, 0.]) - free - 12.4).abs() < 0.12);
    assert!(p.path(&[ridge + 20., 0.]) > free + 28.);
    assert_eq!(p.path(&[UNKNOWN]), UNKNOWN);
}

#[test]
fn placement_and_antenna_pattern_wrap() {
    let site = Site {
        center: [61., 179.99],
        ..Site::default()
    };
    let destination = site.destination(80., 15000.);
    assert!(destination[1] < 0.);
    let (angle, d) = site.polar(destination);
    assert!((angle - 80.).abs() < 0.01 && (d - 15000.).abs() < 0.01);
    for latitude in [-90., 90.] {
        let pole = Site {
            center: [latitude, 172.],
            ..site
        };
        let (angle, d) = pole.polar(pole.destination(125., 12000.));
        assert!((angle - 125.).abs() < 0.01 && (d - 12000.).abs() < 0.01);
    }
    let link = Link {
        azimuth: 350.,
        beamwidth: 40.,
        ..Link::default()
    };
    assert_eq!(link.received(350., 100.) - link.received(10., 100.), 3.);
    assert_eq!(link.received(350., 100.) - link.received(170., 100.), 30.);
    assert_eq!(link.margin(-100.), 0.);
}

#[test]
fn missing_terrain_invalid_parameters_and_cancel_end_a_request() {
    let assets = BasemapAssets::default();
    let flag = AtomicBool::new(false);
    assert!(Site::default().simulate(&assets, &flag).is_err());
    let mut site = Site {
        terrain: false,
        radius_km: f32::NAN,
        ..Site::default()
    };
    assert!(site.simulate(&assets, &flag).is_err());
    site.radius_km = 1.;
    flag.store(true, Ordering::Relaxed);
    assert!(site.simulate(&assets, &flag).is_err());
}

#[test]
#[ignore = "requires hardware compute"]
fn gpu_matches_cpu_for_ridges_valleys_and_missing_paths() {
    let p = Parameters {
        tx: 230.,
        rx: 1.5,
        step: 30.,
        wavelength: 299.79245 / 915.,
    };
    let steps = 1001;
    let mut heights: Vec<_> = (0..steps * 32)
        .map(|i| 200. + 50. * (i as f32 * 0.01).sin())
        .collect();
    heights[steps * 30..].fill(UNKNOWN);
    let flag = AtomicBool::new(false);
    let mut expected = Vec::new();
    for row in heights.chunks_exact(steps) {
        p.cpu_ray(row, &mut expected, &flag).unwrap();
    }
    let gpu = gpu::Solver::open().unwrap();
    let actual = gpu.compute(&heights, steps, p, &flag).unwrap();
    eprintln!("{}", gpu.name);
    assert_eq!(actual.len(), expected.len());
    for (i, (a, b)) in actual.iter().zip(expected).enumerate() {
        assert!((a - b).abs() < 0.05, "{i}: {a} vs {b}");
    }
}

#[test]
fn terrain_reader_preserves_a_ridge_and_does_not_fill_missing_sectors() {
    let root = tempfile::tempdir().unwrap();
    let mut row = vec![0u8; 1201 * 2];
    // The transmitter is close to the western edge, with a ridge 900 m east.
    for pair in row.as_chunks_mut::<2>().0.iter_mut().take(24).skip(20) {
        *pair = 200_i16.to_be_bytes();
    }
    std::fs::write(root.path().join("N20E000.hgt"), row.repeat(1201)).unwrap();
    let assets = BasemapAssets::load(root.path(), Some(root.path()));
    let site = Site {
        center: [20.5, 0.01],
        radius_km: 3.,
        fine: false,
        ..Site::default()
    };
    let map = site.simulate(&assets, &AtomicBool::new(false)).unwrap();
    assert!(!map.local_30m);
    assert!(map.missing > 0);
    let sample = |ray| map.loss[ray * map.steps + 52];
    assert!(sample(map.rays / 4) > sample(0) + 20.);
    assert_eq!(sample(map.rays * 3 / 4), UNKNOWN);
    let trace = |angle| {
        site.reception(
            site.destination(angle, 2500.),
            &assets,
            &AtomicBool::new(false),
        )
    };
    assert!(trace(90.).unwrap().loss > trace(0.).unwrap().loss + 20.);
    assert!(trace(270.).is_err());
}

#[test]
fn frequency_and_earth_curvature_change_received_power() {
    let p = Parameters {
        tx: 4.,
        rx: 4.,
        step: 500.,
        wavelength: 1.,
    };
    let high = Parameters {
        wavelength: 0.1,
        ..p
    };
    assert!((high.path(&[0.]) - p.path(&[0.]) - 20.).abs() < 0.001);
    let flat = [0.; 120];
    let horizon_loss = p.path(&flat);
    let elevated = Parameters {
        tx: 500.,
        rx: 500.,
        ..p
    }
    .path(&flat);
    assert!(horizon_loss > elevated + 10.);
}

#[test]
fn point_to_point_uses_exact_coordinates_outside_the_sweep_and_rejects_stale_reads() {
    let site = Site {
        terrain: false,
        radius_km: 1.,
        ..Site::default()
    };
    let assets = BasemapAssets::default();
    let cancel = AtomicBool::new(false);
    let rx = site.destination(72.345, 13527.5);
    let path = site.reception(rx, &assets, &cancel).unwrap();
    assert!((path.distance - 13527.5).abs() < 0.01);
    assert!((path.bearing - 72.345).abs() < 0.001);
    assert_eq!(path.profile.len(), 451);
    let high = Site {
        tx_height: 120.,
        rx_height: 90.,
        ..site
    };
    assert!(high.reception(rx, &assets, &cancel).unwrap().loss < path.loss);
    assert!(site.reception(site.center, &assets, &cancel).is_err());
    assert!(
        site.reception(site.destination(22., 201000.), &assets, &cancel)
            .is_err()
    );
    cancel.store(true, Ordering::Relaxed);
    assert!(site.reception(rx, &assets, &cancel).is_err());
}

#[test]
fn long_sweeps_respect_the_limit_and_cancel_between_batches() {
    let mut site = Site {
        radius_km: MAX_RADIUS_KM,
        ..Site::default()
    };
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("N20E000.hgt"), vec![0u8; 1201 * 1201 * 2]).unwrap();
    let assets = BasemapAssets::load(root.path(), Some(root.path()));
    let cancel = AtomicBool::new(false);
    let mut done = 0;
    let result = site.simulate_with_progress(&assets, &cancel, |rays| {
        assert!(rays > done && rays < site.rays());
        done = rays;
        cancel.store(true, Ordering::Relaxed);
    });
    assert!(done > 0);
    assert_eq!(result.err().as_deref(), Some("Cancelled"));
    site.radius_km += 1.;
    assert!(site.validate().is_err());
}

#[test]
#[ignore = "requires hardware compute"]
fn full_radius_fine_coverage_finishes_on_gpu() {
    let root = tempfile::tempdir().unwrap();
    let tile = vec![0u8; 1201 * 1201 * 2];
    for lat in 18..22 {
        for lon in 0..4 {
            std::fs::write(root.path().join(format!("N{lat}E{lon:03}.hgt")), &tile).unwrap();
        }
    }
    let assets = BasemapAssets::load(root.path(), Some(root.path()));
    let site = Site {
        center: [20., 2.],
        radius_km: MAX_RADIUS_KM,
        ..Site::default()
    };
    let mut done = 0;
    let start = std::time::Instant::now();
    let cancel = AtomicBool::new(false);
    let coverage = site
        .simulate_with_progress(&assets, &cancel, |n| {
            assert!(n - done > 1, "GPU batch fell back to the CPU");
            done = n;
        })
        .unwrap();
    eprintln!(
        "{} · {} samples in {:?}",
        coverage.backend,
        coverage.loss.len(),
        start.elapsed()
    );
    assert!(coverage.backend.starts_with("GPU"));
    assert_eq!(done, site.rays());
    assert_eq!(coverage.missing, 0);
    assert_eq!(coverage.steps, 6667);
    assert!(coverage.step_m <= 30.);
    let expected = site
        .reception(site.destination(90., 200000.), &assets, &cancel)
        .unwrap();
    assert!((coverage.loss.last().unwrap() - expected.loss).abs() < 0.05);
}

#[test]
fn smooth_earth_reuses_one_path_with_directional_gain_at_every_bearing() {
    let site = Site {
        terrain: false,
        radius_km: 3.,
        ..Site::default()
    };
    let mut done = 0;
    let coverage = site
        .simulate_with_progress(&BasemapAssets::default(), &AtomicBool::new(false), |n| {
            done = n
        })
        .unwrap();
    assert_eq!(done, site.rays());
    assert_eq!(coverage.loss.len(), coverage.steps);
    let link = Link {
        beamwidth: 60.,
        ..Link::default()
    };
    let mut signals = coverage.signals(link);
    let north = signals.next().unwrap().next().unwrap().unwrap();
    let south = signals
        .nth(site.rays() / 2 - 1)
        .unwrap()
        .next()
        .unwrap()
        .unwrap();
    assert!((north - south - 30.).abs() < 0.001);
    assert_eq!(signals.count(), site.rays() / 2 - 1);
}

#[test]
fn cpu_fallback_preserves_finished_paths_and_stops_after_cancellation() {
    let p = Site::default().parameters(0., 30.);
    let mut solver = Err("no device".to_owned());
    let mut loss = vec![42.; 4];
    let cancel = AtomicBool::new(false);
    let result = p.solve_batch(&mut solver, &[0.; 12], 4, &cancel, &mut loss, |done| {
        assert_eq!(done, 2);
        cancel.store(true, Ordering::Relaxed);
    });
    assert_eq!(result.unwrap_err(), "Cancelled");
    assert_eq!(loss.len(), 8);
    assert_eq!(loss[..4], [42.; 4]);
    assert_eq!(loss[7], p.path(&[0.; 4]));
}
