//! Align the bundled World Atlas with cell centers on regular lat/lon grids.
//! See vendor/vega-datasets/README.md and its World Atlas ISC notice.
use super::{Deserialize, Plane};
use glam::DVec2;
use std::sync::LazyLock;

#[derive(Deserialize)]
struct Atlas {
    transform: Transform,
    arcs: Vec<Vec<[i32; 2]>>,
}
#[derive(Deserialize)]
struct Transform {
    scale: [f64; 2],
    translate: [f64; 2],
}

pub(in crate::inspection) static BORDERS: LazyLock<Vec<Vec<DVec2>>> = LazyLock::new(|| {
    let source = include_bytes!("../../../../../vendor/vega-datasets/data/world-110m.json.zst");
    let Ok(data) = zstd::bulk::decompress(source, 2 << 20) else {
        return vec![];
    };
    let Ok(atlas) = serde_json::from_slice::<Atlas>(&data) else {
        return vec![];
    };
    let origin = DVec2::from_array(atlas.transform.translate);
    let scale = DVec2::from_array(atlas.transform.scale);
    atlas
        .arcs
        .into_iter()
        .map(|arc| {
            let mut position = DVec2::ZERO;
            arc.into_iter()
                .map(|[x, y]| {
                    position += DVec2::new(f64::from(x), f64::from(y));
                    origin + position * scale
                })
                .collect()
        })
        .collect()
});

fn wrap(longitude: f64) -> f64 {
    (longitude + 180.).rem_euclid(360.) - 180.
}

fn coordinates(plane: &Plane) -> Option<(DVec2, DVec2)> {
    if plane.width < 2 || plane.height < 2 || plane.lat.is_empty() {
        return None;
    }
    let first = DVec2::new(plane.lon[0]?, plane.lat[0]?);
    let step = DVec2::new(
        wrap(plane.lon[1]? - first.x),
        plane.lat[plane.width]? - first.y,
    );
    if step.abs().min_element() < 1e-6 {
        return None;
    }
    // Don't draw equirectangular borders on a rotated, Gaussian or projected grid.
    for i in 0..plane.values.len() {
        let cell = DVec2::new((i % plane.width) as f64, (i / plane.width) as f64);
        let pos = first + cell * step;
        if wrap(plane.lon[i]? - pos.x).abs() > 1e-4 || (plane.lat[i]? - pos.y).abs() > 1e-4 {
            return None;
        }
    }
    let extent = step * DVec2::new(plane.width as f64, plane.height as f64);
    Some((first - step * 0.5, extent))
}

pub(super) fn outlines(plane: &Plane) -> Vec<[[f32; 2]; 2]> {
    let Some((origin, size)) = coordinates(plane) else {
        return vec![];
    };
    let center = origin.x + size.x * 0.5;
    let mut result = Vec::new();
    for arc in BORDERS.iter() {
        for segment in arc.windows(2) {
            let x = center + wrap(segment[0].x - center);
            let a = DVec2::new(x, segment[0].y);
            let b = DVec2::new(x + wrap(segment[1].x - segment[0].x), segment[1].y);
            for offset in [0., -360., 360.] {
                let start = origin + DVec2::new(offset, 0.);
                let p = (a - start) / size;
                let q = (b - start) / size;
                if p.max(q).min_element() < 0. || p.min(q).max_element() > 1. {
                    continue;
                }
                result.push([p.as_vec2().to_array(), q.as_vec2().to_array()]);
            }
        }
    }
    result
}

#[test]
fn negative_scanning_and_dateline_wrap_fit_only_regular_grids() {
    let mut plane:Plane=serde_json::from_str(r#"{"width":3,"height":2,"values":[0,1,2,3,4,5],"lat":[50,50,50,40,40,40],"lon":[2,0,358,2,0,358]}"#).unwrap();
    assert_eq!(
        coordinates(&plane),
        Some((DVec2::new(3., 55.), DVec2::new(-6., -20.)))
    );
    assert!(!outlines(&plane).is_empty());
    plane.lat[1] = Some(51.);
    assert!(outlines(&plane).is_empty());
}
