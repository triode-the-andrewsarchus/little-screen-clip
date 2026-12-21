use std::{path::Path, sync::Arc};

pub(in crate::file_manager::geography) type Mesh = [[f32; 6]];

pub(in crate::file_manager::geography) struct View {
    pub mesh: Option<Arc<Mesh>>,
    pub procedural_diameter: Option<f64>,
    pub seed: u32,
    pub axes: [[f32; 3]; 3],
    pub sun: [f32; 3],
    pub radius_scale: f32,
    pub spin: f32,
    pub body_basis: [[f32; 3]; 3],
}

pub(super) struct Known {
    pub designation: &'static str,
    pub file: Option<&'static str>,
    pub credit: &'static str,
    pub framing_km: f64,
    pub pole: [f32; 2],
    pub period_hours: f64,
}

pub(super) const KNOWN: [Known; 4] = [
    Known {
        designation: "67P",
        file: Some("67p-mtp019.obj"),
        credit: "Rosetta NAVCAM MTP019 mesh",
        framing_km: 8.0,
        pole: [69.54, 64.11],
        period_hours: 12.4,
    },
    Known {
        designation: "486958",
        file: Some("arrokoth-porter-2024.obj"),
        credit: "New Horizons LORRI · Porter 2024 mesh",
        framing_km: 50.0,
        pole: [317.5, -24.9],
        period_hours: 15.92,
    },
    Known {
        designation: "1",
        file: Some("ceres-dawn.obj"),
        credit: "Dawn cartography and gravity team mesh",
        framing_km: 1000.0,
        pole: [291.421, 66.758],
        period_hours: 9.074,
    },
    Known {
        designation: "136108",
        file: None,
        credit: "Occultation and light-curve ellipsoid · Ortiz et al. 2017",
        framing_km: 2300.0,
        pole: [285.0, -10.0],
        period_hours: 3.91534,
    },
];

impl Known {
    pub fn geometry(&self, root: &Path) -> Result<Arc<Mesh>, String> {
        match self.file {
            Some(file) => load(&root.join(file)),
            None => Ok(ellipsoid([1161.0, 852.0, 513.0], 0.0, 0.0)),
        }
    }

    pub fn basis(&self) -> [[f32; 3]; 3] {
        let (sra, cra) = self.pole[0].to_radians().sin_cos();
        let (sdec, cdec) = self.pole[1].to_radians().sin_cos();
        [
            [-sra, cra, 0.0],
            [-cra * sdec, -sra * sdec, cdec],
            [cra * cdec, sra * cdec, sdec],
        ]
        .map(|[x, y, z]| [x, 0.917482 * y + 0.397777 * z, -0.397777 * y + 0.917482 * z])
    }
}

pub(super) fn load(path: &Path) -> Result<Arc<Mesh>, String> {
    let bytes = little_clip_core::file_source::read_file_snapshot(path, 18_000_000)?;
    let text = std::str::from_utf8(&bytes).map_err(|error| error.to_string())?;
    let mut vertices = Vec::new();
    let mut triangles = Vec::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("v ") {
            let mut coords = rest
                .split_ascii_whitespace()
                .filter_map(|value| value.parse::<f32>().ok());
            let point = [coords.next(), coords.next(), coords.next()];
            match point {
                [Some(x), Some(y), Some(z)]
                    if [x, y, z]
                        .iter()
                        .all(|v| v.is_finite() && v.abs() < 10_000.0) =>
                {
                    vertices.push([x, y, z]);
                }
                _ => return Err("Invalid position in nucleus mesh".into()),
            }
        } else if let Some(rest) = line.strip_prefix("f ") {
            let mut corners = rest.split_ascii_whitespace().map(|value| {
                let index: usize = value.split('/').next()?.parse().ok()?;
                vertices.get(index.checked_sub(1)?).copied()
            });
            if let (Some(Some(a)), Some(Some(b)), Some(Some(c)), None) = (
                corners.next(),
                corners.next(),
                corners.next(),
                corners.next(),
            ) {
                push_triangle(&mut triangles, [a, b, c]);
            } else {
                return Err("Invalid triangle in nucleus mesh".into());
            }
        }
    }
    if triangles.is_empty() {
        return Err("Nucleus mesh has no triangles".into());
    }
    Ok(triangles.into())
}

pub(super) fn seed(id: &str) -> u32 {
    id.bytes().fold(2_166_136_261, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(16_777_619)
    })
}

pub(in crate::file_manager::geography) fn procedural(seed: u32, diameter: f64) -> Arc<Mesh> {
    let phase = seed as f32 * (std::f32::consts::TAU / u32::MAX as f32);
    let roughness = (1.0 - (diameter / 900.0).sqrt()).clamp(0.02, 0.95) as f32;
    let radius = diameter as f32 * 0.5;
    ellipsoid(
        [
            radius,
            radius * (1.0 - 0.30 * roughness),
            radius * (1.0 - 0.20 * roughness),
        ],
        roughness,
        phase,
    )
}

fn ellipsoid(axes: [f32; 3], roughness: f32, phase: f32) -> Arc<Mesh> {
    let point = |longitude: i32, latitude: i32| {
        let (sl, cl) = (longitude as f32 * std::f32::consts::TAU / 28.0).sin_cos();
        let (st, ct) = (latitude as f32 * std::f32::consts::PI / 14.0).sin_cos();
        let relief = 1.0
            + roughness
                * st
                * (0.18 * (phase + 2.0 * cl).sin() + 0.12 * (5.0 * sl * ct + phase).cos());
        [st * cl * axes[0], st * sl * axes[1], ct * axes[2]].map(|v| v * relief)
    };
    let mut triangles = Vec::new();
    for lat in 0..14 {
        for lon in 0..28 {
            let a = point(lon, lat);
            let b = point(lon + 1, lat);
            let c = point(lon, lat + 1);
            let d = point(lon + 1, lat + 1);
            push_triangle(&mut triangles, [a, c, b]);
            push_triangle(&mut triangles, [b, c, d]);
        }
    }
    triangles.into()
}

fn push_triangle(target: &mut Vec<[f32; 6]>, [a, b, c]: [[f32; 3]; 3]) {
    let u: [f32; 3] = std::array::from_fn(|i| b[i] - a[i]);
    let v: [f32; 3] = std::array::from_fn(|i| c[i] - a[i]);
    let normal: [f32; 3] =
        std::array::from_fn(|i| u[(i + 1) % 3] * v[(i + 2) % 3] - u[(i + 2) % 3] * v[(i + 1) % 3]);
    let length = normal.into_iter().map(|v| v * v).sum::<f32>().sqrt();
    if length > 1e-12 {
        let [nx, ny, nz] = normal.map(|v| v / length);
        target.extend([a, b, c].map(|[x, y, z]| [x, y, z, nx, ny, nz]));
    }
}
