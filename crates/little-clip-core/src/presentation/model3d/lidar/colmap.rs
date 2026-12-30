//! COLMAP exports use generic filenames. Check the first record before
//! claiming a text/binary source, and request only its fixed sibling names.
//! Never resolve photo paths from the export.
mod input;
use super::*;
use glam::DQuat;
use std::{collections::BTreeMap, fs::File, os::unix::fs::FileExt};

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Cameras,
    Images,
    Points,
}
const PARTS: [(Part, &str); 3] = [
    (Part::Cameras, "cameras"),
    (Part::Images, "images"),
    (Part::Points, "points3D"),
];

fn part(path: &Path) -> Option<Part> {
    if !matches!(path.extension()?.to_str()?, "txt" | "bin") {
        return None;
    }
    let name = path.file_stem()?.to_str()?;
    PARTS.iter().find(|(_, n)| name == *n).map(|v| v.0)
}
/// Filename hint only. Check [`colmap_input`] before overriding normal text routing.
pub fn is_colmap(path: &Path) -> bool {
    part(path).is_some()
}

/// Worker-side recognition for the Files inventory and viewer.
pub fn recognize_colmap(path: &Path) -> bool {
    is_colmap(path) && super::super::inputs::open(path).is_ok_and(|f| colmap_input(path, &f))
}

/// Bounded check of a pinned source. Preserves the caller's stream position.
pub fn colmap_input(path: &Path, file: &File) -> bool {
    let Some(p) = part(path) else {
        return false;
    };
    let mut head = [0; 8192];
    let Ok(n) = file.read_at(&mut head, 0) else {
        return false;
    };
    let data = &head[..n];
    if path.extension().is_some_and(|s| s == "bin") {
        return input::binary_probe(
            data,
            p,
            file.metadata().map(|m| m.len()).unwrap_or_default(),
        );
    }
    let line = data
        .split(|b| *b == b'\n')
        .filter_map(|s| std::str::from_utf8(s).ok())
        .map(str::trim)
        .find(|s| !s.is_empty() && !s.starts_with('#'));
    line.is_some_and(|s| input::parse_line(p, s).is_ok())
}

// Model ID order in COLMAP's sensor/models/base.h, parameters including lens
// coefficients. The frustum shows the pinhole approximation in pixel space.
const LENSES: [(&str, usize); 19] = [
    ("SIMPLE_PINHOLE", 3),
    ("PINHOLE", 4),
    ("SIMPLE_RADIAL", 4),
    ("RADIAL", 5),
    ("OPENCV", 8),
    ("OPENCV_FISHEYE", 8),
    ("FULL_OPENCV", 12),
    ("FOV", 5),
    ("SIMPLE_RADIAL_FISHEYE", 4),
    ("RADIAL_FISHEYE", 5),
    ("THIN_PRISM_FISHEYE", 12),
    ("RAD_TAN_THIN_PRISM_FISHEYE", 16),
    ("SIMPLE_DIVISION", 4),
    ("DIVISION", 5),
    ("SIMPLE_FISHEYE", 3),
    ("FISHEYE", 4),
    ("EUCM", 6),
    ("EQUIRECTANGULAR", 2),
    ("SKEWED_PINHOLE", 5),
];

struct Camera {
    id: u32,
    model: usize,
    width: u64,
    height: u64,
    params: Vec<f64>,
}
impl Camera {
    fn describe(&self) -> String {
        let params = self
            .params
            .iter()
            .map(|n| format!("{n:.4}"))
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "#{}  {} · {} × {} · [{}]",
            self.id, LENSES[self.model].0, self.width, self.height, params
        )
    }
    fn bounds(&self) -> [f64; 4] {
        if self.model == 17 {
            return [-1., 1., -0.5, 0.5];
        }
        let i = if matches!(self.model, 0 | 2 | 3 | 8 | 9 | 12 | 14) {
            1
        } else {
            2
        };
        let (fx, fy) = (self.params[0], self.params[i - 1]);
        let (cx, cy) = (self.params[i], self.params[i + 1]);
        [
            -cx / fx,
            (self.width as f64 - cx) / fx,
            -cy / fy,
            (self.height as f64 - cy) / fy,
        ]
    }
}
struct Image {
    name: String,
    id: u32,
    camera: u32,
    rotation: DQuat,
    center: DVec3,
}
impl Image {
    fn parse(id: u32, [w, x, y, z]: [f64; 4], t: DVec3, camera: u32, name: &str) -> Result<Self> {
        let q = DQuat::from_xyzw(x, y, z, w);
        if name.is_empty()
            || name.len() > 4096
            || !t.is_finite()
            || !(0.99..=1.01).contains(&q.length())
        {
            return Err("Invalid COLMAP image pose".into());
        }
        // COLMAP stores world-to-camera, while we draw in world coordinates.
        let rotation = q.normalize().conjugate();
        Ok(Self {
            id,
            name: name.into(),
            camera,
            rotation,
            center: rotation * (-t),
        })
    }
}
#[derive(Default)]
struct Reconstruction {
    cameras: BTreeMap<u32, Camera>,
    images: Vec<Image>,
    total_error: f64,
    limited: bool,
}

pub(in super::super) fn reconstruction(
    path: &Path,
    input: &mut File,
    preview: bool,
    token: &AtomicBool,
    mut open: impl FnMut(&str) -> Option<File>,
) -> Result<Geometry> {
    use super::super::pinned_revision;
    let source = part(path).ok_or("Unrecognized COLMAP component")?;
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .ok_or("Missing COLMAP extension")?;
    let mut model = Reconstruction::default();
    let mut sample = Samples::with_budget(preview);
    let mut companions = Vec::new();
    for (p, stem) in PARTS {
        let name = format!("{stem}.{ext}");
        let file = if p == source {
            &mut *input
        } else {
            let Some(other) = open(&name) else {
                continue;
            };
            let revision = pinned_revision(&other).ok_or("Missing reconstruction component")?;
            if !colmap_input(Path::new(&name), &other) {
                continue;
            }
            companions.push((other, revision));
            &mut companions.last_mut().expect("pushed component").0
        };
        model.read(file, p, ext == "bin", &mut sample, token)?;
    }
    if companions
        .iter()
        .any(|(file, rev)| pinned_revision(file).as_ref() != Some(rev))
    {
        return Err("COLMAP companion changed while reading".into());
    }
    model.draw(sample)
}

impl Reconstruction {
    fn draw(&self, mut sample: Samples) -> Result<Geometry> {
        let details = &mut sample.geometry.details;
        details.add(
            "Reconstruction",
            format!(
                "{} cameras · {} images · {} sampled points",
                self.cameras.len(),
                self.images.len(),
                sample.cloud.sample_count()
            ),
        );
        if self.limited || sample.cloud.partial {
            details.add("Coverage", "Partial reconstruction within preview limits");
        }
        if sample.cloud.sample_count() > 0 {
            details.add(
                "Mean error (sample)",
                format!(
                    "{:.4} px",
                    self.total_error / sample.cloud.sample_count() as f64
                ),
            );
        }
        sample.cloud.cameras = true;
        if self.images.is_empty() {
            details.add(
                "Poses",
                "No image poses. Camera outlines show calibration only.",
            );
            for (i, cam) in self.cameras.values().enumerate() {
                let image = Image {
                    id: cam.id,
                    camera: cam.id,
                    name: "Calibration".into(),
                    rotation: DQuat::IDENTITY,
                    center: DVec3::X * (i as f64 * 2.),
                };
                if sample.cloud.sample_count() == 0 {
                    frustum(&mut sample, &image, Some(cam), 1.)?;
                }
            }
        } else {
            details.add(
                "Camera display",
                "Pinhole approximation · no distortion correction",
            );
            let size = self.extent(&sample) * 0.073;
            for image in &self.images {
                frustum(&mut sample, image, self.cameras.get(&image.camera), size)?;
            }
        }
        let details = &mut sample.geometry.details;
        if let Some(origin) = sample.origin {
            details.add("Local origin", format!("{origin:.4}"));
        }
        for camera in self.cameras.values() {
            details.add("Intrinsics", camera.describe());
        }
        Ok(sample.complete())
    }
    fn extent(&self, sample: &Samples) -> f64 {
        let origin = sample.origin.unwrap_or(self.images[0].center);
        let mut lo = DVec3::ZERO;
        let mut hi = DVec3::ZERO;
        for p in self.images.iter().map(|i| i.center - origin).chain(
            sample.geometry.details.marks.iter().map(|m| {
                let p = m.start;
                DVec3::new(p.x.into(), p.y.into(), p.z.into())
            }),
        ) {
            lo = lo.min(p);
            hi = hi.max(p);
        }
        let size = (hi - lo).max_element();
        if size > 1e-6 { size } else { 1. }
    }
}

fn frustum(sample: &mut Samples, image: &Image, cam: Option<&Camera>, size: f64) -> Result<()> {
    let origin = sample.local(image.center);
    let [l, r, t, b] = cam.map_or([-0.6, 0.6, -0.45, 0.45], Camera::bounds);
    let vertex = |p: DVec3| -> Result<Vec3> {
        let [x, y, z] = p.as_vec3().to_array();
        Ok(Vec3::new(coordinate(x)?, coordinate(y)?, coordinate(z)?))
    };
    let center = vertex(origin)?;
    let mut corners = [Vec3::ZERO; 4];
    for (p, (x, y)) in corners.iter_mut().zip([(l, t), (r, t), (r, b), (l, b)]) {
        *p = vertex(origin + image.rotation * DVec3::new(x, y, 1.) * size)?;
    }
    let marks = &mut sample.geometry.details.marks;
    let first = marks.len();
    for i in 0..4 {
        for start in [center, corners[(i + 1) % 4]] {
            marks.push(Mark {
                start,
                end: Some(corners[i]),
                color: Some([250, 177, 63]),
            });
        }
    }
    let intrinsics = cam.map_or_else(
        || format!("#{} · intrinsics unavailable", image.camera),
        Camera::describe,
    );
    sample.cloud.stations.push(Station {
        label: format!("{}  {:.80}", image.id, image.name),
        info: format!("Center {:.4} · {intrinsics}", image.center),
        marks: first..marks.len(),
        has_rgb: sample.cloud.has_rgb,
        has_intensity: false,
    });
    Ok(())
}
