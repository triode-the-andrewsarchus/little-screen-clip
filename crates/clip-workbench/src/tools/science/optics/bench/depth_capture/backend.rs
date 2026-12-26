//! Bounded worker exchange for local camera registration and stereo matching.

use super::super::{
    capture::{Native, solve::Map as StokesMap},
    imaging,
    sampling::Exposure,
};
use clip_optics::depth::{Map, Units};
use egui::ecolor::gamma_u8_from_linear_f32;
use image::{Rgb, RgbImage, RgbaImage};
use little_clip_core::{CommandRequest, file_source::read_file_snapshot, raw_image};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{BufWriter, Write},
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

pub(super) const MAX_VIEWS: usize = 6;
pub(super) const EDGE: u32 = 1280;
const PYTHON: &str = r#"
import sys, runpy
root = sys.argv[1]
sys.path.insert(0, root)
try:
    import cv2, scipy
except ImportError:
    raise SystemExit(72)
runpy.run_path(root + '/worker.py', run_name='__main__')
"#;

pub(super) type Progress = Arc<Mutex<String>>;

pub(super) struct Photo {
    pub name: String,
    pub pixels: Arc<RgbaImage>,
    pub focal_35: Option<f64>,
    pub size: [u32; 2],
    pub crop: Option<Crop>,
    pub radiance: Option<Radiance>,
}

pub(super) enum Radiance {
    Original(Exposure),
    Stokes(Arc<StokesMap>),
}

impl Radiance {
    fn prepare(&self, cancel: &AtomicBool) -> Result<RgbaImage, String> {
        match self {
            Self::Original(e) => camera_image(
                e.shot.size,
                |x, y| e.shot.native.pixel(x, y, e.linear),
                cancel,
            ),
            Self::Stokes(map) => camera_image(
                map.size,
                |x, y| map.pixels[(x + y * map.size[0]) as usize].i,
                cancel,
            ),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Crop {
    pub original: [u32; 2],
    pub working: [u32; 2],
    pub start: [u32; 2],
}

impl Crop {
    fn intrinsics(self, [fx, fy, cx, cy]: [f64; 4]) -> [f64; 4] {
        let [x, y] = [0, 1].map(|i| f64::from(self.working[i]) / f64::from(self.original[i]));
        [
            fx * x,
            fy * y,
            (cx + 0.5) * x - 0.5 - f64::from(self.start[0]),
            (cy + 0.5) * y - 0.5 - f64::from(self.start[1]),
        ]
    }
}

impl Photo {
    pub fn open(path: &Path, cancel: &AtomicBool) -> Result<Self, String> {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let bytes = read_file_snapshot(path, super::super::capture::original::LIMIT)?;
        let raw = raw_image::is_raw_image_path(path) || raw_image::is_raw_image_bytes(&bytes);
        let focal_35 = raw_image::focal_length_35mm(&bytes, raw);
        let native = Native::decode(&name, &bytes)?;
        let (w, h) = native.dimensions();
        let pixels = camera_image([w, h], |x, y| native.pixel(x, y, false), cancel)?;
        Ok(Self {
            name,
            pixels: Arc::new(pixels),
            focal_35,
            size: [w, h],
            crop: None,
            radiance: None,
        })
    }

    fn working_size(&self) -> [u32; 2] {
        limited(self.pixels.dimensions().into())
    }
}

fn camera_image(
    native_size: [u32; 2],
    rgb: impl Fn(u32, u32) -> [f32; 3],
    cancel: &AtomicBool,
) -> Result<RgbaImage, String> {
    let size = limited(native_size);
    let average = super::super::sampling::integrate(native_size, size, cancel, rgb, None)?;
    // Compress highlights for correspondence and inference only. The bench
    // still uses the original linear radiance and its physical exposure.
    let peak = average
        .pixels()
        .map(|p| p.0[0].max(p.0[1]).max(p.0[2]))
        .filter(|v| v.is_finite())
        .fold(0., f32::max);
    let white = peak.ln_1p();
    Ok(RgbaImage::from_fn(size[0], size[1], |x, y| {
        let [r, g, b] = average[(x, y)].0.map(|v| {
            let v = if v.is_finite() { v.max(0.) } else { 0. };
            gamma_u8_from_linear_f32(if peak > 1. { v.ln_1p() / white } else { v })
        });
        image::Rgba([r, g, b, 255])
    }))
}

pub(super) fn limited([w, h]: [u32; 2]) -> [u32; 2] {
    let s = (f64::from(EDGE) / f64::from(w.max(h).max(1))).min(1.);
    [w, h].map(|n| (f64::from(n) * s).round().max(1.) as u32)
}

/// A calibrated view references the original oriented input dimensions.
/// The pose is a row-major world-to-camera transform in the reference frame.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Camera {
    pub name: Option<String>,
    pub size: [u32; 2],
    pub intrinsics: [f64; 4],
    pub pose: Option<[[f64; 4]; 3]>,
}

impl Camera {
    fn validate(&self) -> Result<(), String> {
        let [w, h] = self.size.map(f64::from);
        let [fx, fy, cx, cy] = self.intrinsics;
        let valid_axis = |edge: f64, focal, center| {
            edge >= 2.
                && (0.1 * edge..=80. * edge).contains(&focal)
                && (-edge..=2. * edge).contains(&center)
        };
        let valid_pose = self.pose.is_none_or(|pose| {
            pose.as_flattened()
                .iter()
                .all(|v| v.is_finite() && v.abs() <= 1e6)
        });
        if valid_axis(w, fx, cx) && valid_axis(h, fy, cy) && valid_pose {
            Ok(())
        } else {
            Err("Invalid focal length, principal point or camera pose.".into())
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Calibration {
    pub views: Vec<Camera>,
    #[serde(default)]
    pub poses_in_meters: bool,
}

impl Calibration {
    pub fn open(path: &Path) -> Result<Self, String> {
        let bytes = read_file_snapshot(path, 64 * 1024)?;
        let calibration: Self = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        if !(2..=MAX_VIEWS + 1).contains(&calibration.views.len()) {
            return Err("Calibration must describe the reference and its additional views.".into());
        }
        for view in &calibration.views {
            view.validate()?;
        }
        let count = calibration.views[1..]
            .iter()
            .filter(|c| c.pose.is_some())
            .count();
        if calibration.views[0].pose.is_some()
            || (count != 0 && count != calibration.views.len() - 1)
            || (count == 0 && calibration.poses_in_meters)
        {
            return Err("Leave the reference pose implicit and provide either all or none of the other poses.".into());
        }
        Ok(calibration)
    }
}

#[derive(Serialize)]
struct View {
    focal_35: Option<f64>,
    intrinsics: Option<[f64; 4]>,
    pose: Option<[[f64; 4]; 3]>,
}

#[derive(Serialize)]
struct Request {
    size: [u32; 2],
    views: Vec<View>,
    focal_35: f64,
    baseline_view: usize,
    baseline_m: f64,
    rectified: bool,
    poses_in_meters: bool,
}

pub(super) struct Settings {
    pub focal_35: Option<f64>,
    pub baseline_view: usize,
    pub baseline_m: f64,
    pub rectified: bool,
    pub calibration: Option<Calibration>,
    pub fill: bool,
}

#[derive(Debug, Deserialize)]
pub(super) struct Status {
    pub matches: Option<usize>,
    pub inliers: Option<usize>,
    pub parallax: Option<f32>,
    pub coverage: f32,
    pub message: Option<String>,
}

#[derive(Deserialize)]
struct Report {
    metric: bool,
    views: Vec<Status>,
}

pub(super) struct Output {
    pub field: Arc<Map>,
    pub views: Vec<Status>,
    pub note: Option<String>,
}

impl Settings {
    fn request(&self, photos: &[&Photo]) -> std::result::Result<Request, String> {
        let size = photos[0].working_size();
        let median = || {
            let mut focal = photos.iter().filter_map(|v| v.focal_35).collect::<Vec<_>>();
            focal.sort_by(f64::total_cmp);
            focal.get(focal.len() / 2).copied()
        };
        let focal_35 = self.focal_35.or_else(median).unwrap_or(28.);
        let cameras = self.calibration.as_ref().map(|c| c.views.as_slice());
        if cameras.is_some_and(|c| c.len() != photos.len()) {
            return Err("Calibration needs one camera per photo in display order.".into());
        }
        let mut views = Vec::with_capacity(photos.len());
        for (i, photo) in photos.iter().enumerate() {
            let camera = cameras.map(|c| &c[i]);
            let crop = photo.crop.filter(|crop| {
                camera.is_none_or(|c| c.size == crop.original && c.size != photo.size)
            });
            if let Some(c) = camera
                && (c.size != photo.size && crop.is_none()
                    || i > 0 && c.name.as_ref().is_some_and(|n| n != &photo.name))
            {
                return Err(format!(
                    "Calibration does not match {} or its oriented image size.",
                    photo.name
                ));
            }
            let [w, h] = photo.working_size();
            let [sw, sh] = photo.size;
            let sx = f64::from(w) / f64::from(sw);
            let sy = f64::from(h) / f64::from(sh);
            let focal = self.focal_35.or(photo.focal_35);
            let intrinsics = camera.map(|c| c.intrinsics).or_else(|| {
                crop.map(|crop| {
                    let [w, h] = crop.original.map(f64::from);
                    let f = w.hypot(h) * focal.unwrap_or(focal_35) / 43.2666;
                    [f, f, (w - 1.) * 0.5, (h - 1.) * 0.5]
                })
            });
            views.push(View {
                focal_35: focal,
                intrinsics: intrinsics.map(|values| {
                    let [fx, fy, cx, cy] = crop.map_or(values, |c| c.intrinsics(values));
                    [
                        fx * sx,
                        fy * sy,
                        (cx + 0.5) * sx - 0.5,
                        (cy + 0.5) * sy - 0.5,
                    ]
                }),
                pose: camera.and_then(|c| c.pose),
            });
        }
        Ok(Request {
            size,
            views,
            focal_35,
            baseline_view: self.baseline_view,
            baseline_m: self.baseline_m,
            rectified: self.rectified,
            poses_in_meters: self.calibration.as_ref().is_some_and(|c| c.poses_in_meters),
        })
    }
}

pub(super) fn solve(
    reference: &Photo,
    views: &[Arc<Photo>],
    settings: &Settings,
    progress: &Progress,
    cancel: &AtomicBool,
) -> std::result::Result<Output, String> {
    let prepared;
    let reference = if let Some(radiance) = &reference.radiance {
        stage(progress, "Preparing reference photo");
        prepared = Photo {
            pixels: Arc::new(radiance.prepare(cancel)?),
            name: reference.name.clone(),
            focal_35: reference.focal_35,
            size: reference.size,
            crop: reference.crop,
            radiance: None,
        };
        &prepared
    } else {
        reference
    };
    if views.is_empty() {
        stage(progress, "Estimating depth from the reference");
        let field = imaging::infer_depth(&reference.pixels, cancel)?;
        return Ok(Output {
            field: Arc::new(field),
            views: vec![],
            note: Some("Depth inferred from one photo.".into()),
        });
    }
    solve_stereo(reference, views, settings, progress, cancel)
}

fn solve_stereo(
    reference: &Photo,
    views: &[Arc<Photo>],
    settings: &Settings,
    progress: &Progress,
    cancel: &AtomicBool,
) -> Result<Output, String> {
    let photos = std::iter::once(reference)
        .chain(views.iter().map(Arc::as_ref))
        .collect::<Vec<_>>();
    let request = settings.request(&photos)?;
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let root = dir.path();
    stage(progress, "Preparing reference and depth views");
    prepare(root, &photos, &request, cancel)?;
    let report = worker(root, progress, cancel)?;
    if report.views.len() != views.len() {
        return Err("The stereo worker returned the wrong number of camera views.".into());
    }
    let mut field = read_field(root, request.size, report.metric)?;
    let mut note = report
        .metric
        .then_some("Scale supplied by the capture calibration.".into());
    if !report.metric && settings.baseline_m > 0. {
        note = Some("The scale reference did not register. Depth is relative.".into());
    }
    if settings.fill && field.measured() < field.pixels().len() {
        stage(progress, "Estimating depth in gaps");
        let (filled, message) = with_inferred_gaps(field, &reference.pixels, cancel)?;
        field = filled;
        if message.is_some() {
            note = message;
        }
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled".into());
    }
    Ok(Output {
        field: Arc::new(field),
        views: report.views,
        note,
    })
}

fn with_inferred_gaps(
    field: Map,
    reference: &RgbaImage,
    cancel: &AtomicBool,
) -> Result<(Map, Option<String>), String> {
    let inferred = match imaging::infer_depth(reference, cancel) {
        Ok(inferred) => inferred,
        Err(reason) if field.measured() > 0 => {
            let note = format!("Some depth is missing. Inference was unavailable. {reason}");
            return Ok((field, Some(note)));
        }
        Err(reason) => return Err(reason),
    };
    if field.measured() == 0 {
        let note = "The views did not yield reliable depth. Showing single-photo inference.";
        return Ok((inferred, Some(note.into())));
    }
    let field = fill(field, &inferred)?;
    let missed = field.pixels().iter().all(|&[z, c]| z == 0. || c > 0.);
    let note =
        missed.then(|| "The inferred depths could not be aligned with the camera matches.".into());
    Ok((field, note))
}

fn fill(field: Map, inferred: &Map) -> std::result::Result<Map, String> {
    let [w, h] = field.size();
    let [iw, ih] = inferred.size();
    let at = |i: usize| {
        let x = ((i % w as usize) * iw as usize / w as usize).min(iw as usize - 1);
        let y = ((i / w as usize) * ih as usize / h as usize).min(ih as usize - 1);
        inferred.pixels()[y * iw as usize + x][0]
    };
    // Align relative monocular depth with the geometry. Fit a robust slope
    // and intercept from the central halves so outliers do not set the scale.
    let step = (field.pixels().len() / 24_000).max(1);
    let mut pairs = field
        .pixels()
        .iter()
        .enumerate()
        .step_by(step)
        .filter(|(_, sample)| sample[1] > 0.)
        .map(|(i, &[z, _])| (at(i), z))
        .collect::<Vec<_>>();
    if pairs.len() < 16 {
        return Ok(field);
    }
    let m = |v: &mut [f32]| {
        v.sort_unstable_by(f32::total_cmp);
        v[v.len() / 2]
    };
    pairs.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    let quart = pairs.len() / 4;
    let low = &pairs[..quart];
    let high = &pairs[pairs.len() - quart..];
    let a = low[quart / 2].0;
    let b = high[quart / 2].0;
    let u = m(&mut low.iter().map(|p| p.1).collect::<Vec<_>>());
    let v = m(&mut high.iter().map(|p| p.1).collect::<Vec<_>>());
    let slope = (v - u) / (b - a);
    if !slope.is_finite() || slope <= 0. {
        return Ok(field);
    }
    let lo = field
        .pixels()
        .iter()
        .filter(|p| p[1] > 0.)
        .map(|p| p[0])
        .fold(f32::INFINITY, f32::min);
    let hi = field
        .pixels()
        .iter()
        .filter(|p| p[1] > 0.)
        .map(|p| p[0])
        .fold(0., f32::max);
    let pixels = field
        .pixels()
        .iter()
        .enumerate()
        .map(|(i, &p)| {
            if p[0] == 0. {
                [((at(i) - a) * slope + u).clamp(lo, hi), 0.]
            } else {
                p
            }
        })
        .collect();
    Map::new(field.size(), field.units(), pixels)
}

fn stage(progress: &Progress, message: &str) {
    *progress.lock().unwrap_or_else(|p| p.into_inner()) = message.to_owned();
}

fn prepare(
    root: &Path,
    photos: &[&Photo],
    request: &Request,
    cancel: &AtomicBool,
) -> std::result::Result<(), String> {
    for (i, photo) in photos.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        // Repeated secondary frames would bias both the camera fit and
        // the depth consensus. The reference is not a secondary vote.
        if let Some((j, _)) = photos[..i]
            .iter()
            .enumerate()
            .skip(1)
            .find(|(_, other)| other.pixels == photo.pixels)
        {
            return Err(format!(
                "Views {j} and {i} are identical. Remove one and reconstruct again."
            ));
        }
        let [w, h] = limited(photo.pixels.dimensions().into());
        let raster = image::imageops::resize(
            photo.pixels.as_ref(),
            w,
            h,
            image::imageops::FilterType::Triangle,
        );
        let rgb = RgbImage::from_fn(w, h, |x, y| {
            let [r, g, b, _] = raster[(x, y)].0;
            Rgb([r, g, b])
        });
        rgb.save_with_format(root.join(format!("{i}.png")), image::ImageFormat::Png)
            .map_err(|e| e.to_string())?;
    }
    let save = |name, bytes: &[u8]| fs::write(root.join(name), bytes).map_err(|e| e.to_string());
    save("pose.py", include_bytes!("pose.py"))?;
    save("stereo.py", include_bytes!("stereo.py"))?;
    save("worker.py", include_bytes!("worker.py"))?;
    let mut out =
        BufWriter::new(fs::File::create(root.join("request.json")).map_err(|e| e.to_string())?);
    serde_json::to_writer(&mut out, request).map_err(|e| e.to_string())?;
    out.flush().map_err(|e| e.to_string())
}

fn worker(
    root: &Path,
    progress: &Progress,
    cancel: &AtomicBool,
) -> std::result::Result<Report, String> {
    let request = |uv| {
        let mut cmd = if uv {
            CommandRequest::new("uv").args([
                "run",
                "--no-project",
                "--with",
                "opencv-python-headless==5.1.0.95",
                "--with",
                "scipy==1.18.1",
                "python",
            ])
        } else {
            CommandRequest::new("python3")
        };
        cmd = cmd.args(["-I", "-u", "-c", PYTHON]).arg(root.as_os_str());
        cmd.env("OPENBLAS_NUM_THREADS", "2")
            .env("OMP_NUM_THREADS", "4")
            .max_output_bytes(32 * 1024)
            .timeout(Duration::from_secs(180))
            .die_with_parent()
    };
    let run = |uv| {
        let progress = progress.clone();
        request(uv).run_cancellable_observing_stderr(cancel, move |bytes| {
            if let Ok(log) = std::str::from_utf8(bytes)
                && let Some(line) = log.lines().rev().find(|p| {
                    p.len() < 125
                        && ["Matching ", "Refining ", "Finding "]
                            .iter()
                            .any(|s| p.starts_with(s))
                })
            {
                stage(&progress, line);
            }
        })
    };
    let mut output = run(false);
    if output.as_ref().is_ok_and(|o| o.status.code() == Some(72)) {
        stage(progress, "Preparing local OpenCV stereo support");
        output = run(true);
    }
    let output = output.map_err(|e| format!("Local stereo worker unavailable. Install OpenCV and SciPy for Python, or install uv. {e}"))?;
    if !output.status.success() || output.stdout_truncated {
        let error = String::from_utf8_lossy(&output.stderr);
        let reason = error
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("No report received.");
        return Err(format!("Depth reconstruction failed. {reason}"));
    }
    serde_json::from_slice(&output.stdout).map_err(|e| format!("Invalid stereo report. {e}"))
}

fn read_field(root: &Path, [w, h]: [u32; 2], metric: bool) -> std::result::Result<Map, String> {
    let count = w as usize * h as usize;
    let raw = read_file_snapshot(&root.join("depth.bin"), count * 8)?;
    Map::from_le_samples(
        [w, h],
        if metric {
            Units::Meters
        } else {
            Units::Relative
        },
        &raw,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> Settings {
        Settings {
            focal_35: None,
            baseline_view: 1,
            baseline_m: 0.08,
            rectified: true,
            calibration: None,
            fill: false,
        }
    }

    fn texture([w, h]: [u32; 2], shift: u32) -> Photo {
        Photo {
            name: "Test view".into(),
            size: [w, h],
            focal_35: None,
            crop: None,
            radiance: None,
            pixels: Arc::new(RgbaImage::from_fn(w, h, |x, y| {
                let key = (x + shift).wrapping_mul(1_009_919_017) ^ y.wrapping_mul(2_654_435_761);
                let v = key.wrapping_mul(2_240_682_519).rotate_left(13) as u8;
                image::Rgba([v, v, v, 255])
            })),
        }
    }

    #[test]
    fn repeated_secondary_photo_cannot_vote_twice_in_depth_fusion() {
        let reference = texture([96, 64], 0);
        let mut duplicate = texture([96, 64], 8);
        duplicate.name = "Renamed copy".into();
        let views = [Arc::new(texture([96, 64], 8)), Arc::new(duplicate)];
        let mut unposed = settings();
        unposed.rectified = false;
        let error = solve(
            &reference,
            &views,
            &unposed,
            &Progress::default(),
            &false.into(),
        )
        .err()
        .unwrap();
        assert!(error.contains("Views 1 and 2 are identical"), "{error}");
    }

    #[test]
    fn correspondence_image_keeps_detail_above_display_white() {
        let image = camera_image(
            [3, 1],
            |x, _| [[2.; 3], [4.; 3], [20.; 3]][x as usize],
            &false.into(),
        )
        .unwrap();
        assert!(image[(0, 0)][0] < image[(1, 0)][0]);
        assert!(image[(1, 0)][0] < image[(2, 0)][0]);
    }

    #[test]
    fn original_camera_intrinsics_follow_the_cropped_reference() {
        let mut reference = texture([400, 240], 0);
        reference.crop = Some(Crop {
            original: [1_000, 600],
            working: [500, 300],
            start: [50, 30],
        });
        let other = texture([1_000, 600], 0);
        let camera = Camera {
            name: None,
            size: [1_000, 600],
            intrinsics: [700., 720., 499.5, 299.5],
            pose: None,
        };
        let settings = Settings {
            focal_35: None,
            baseline_view: 1,
            baseline_m: 0.,
            rectified: false,
            calibration: Some(Calibration {
                views: vec![camera.clone(), camera],
                poses_in_meters: false,
            }),
            fill: false,
        };
        let request = settings.request(&[&reference, &other]).unwrap();
        assert_eq!(request.size, [400, 240]);
        assert_eq!(
            request.views[0].intrinsics,
            Some([350., 360., 199.5, 119.5])
        );
    }

    #[test]
    fn filling_gaps_keeps_measured_depth_and_does_not_invent_confidence() {
        let truth = (0..64)
            .map(|x| [1. + x as f32 * 0.02, 0.6])
            .collect::<Vec<_>>();
        let mut samples = truth.clone();
        samples[32] = [0., 0.];
        let result = fill(
            Map::new([8, 8], Units::Meters, samples).unwrap(),
            &Map::new(
                [8, 8],
                Units::Relative,
                (0..64).map(|i| [2. + i as f32 * 0.04, 0.]).collect(),
            )
            .unwrap(),
        )
        .unwrap();
        assert!((result.pixels()[32][0] - truth[32][0]).abs() < 0.08);
        assert_eq!(result.pixels()[32][1], 0.);
        assert_eq!(result.pixels()[40], truth[40]);
        assert_eq!(result.units(), Units::Meters);
    }

    #[test]
    #[ignore = "requires the local Python stereo worker dependencies"]
    fn worker_reconstructs_depth_and_rejects_a_duplicate_unposed_view() {
        let size = [352, 240];
        let reference = texture(size, 0);
        let other = Arc::new(texture(size, 16));
        let progress = Progress::default();
        let result = solve(&reference, &[other], &settings(), &progress, &false.into()).unwrap();
        let expected = 28. * (f64::from(size[0]).hypot(f64::from(size[1]))) / 43.2666 * 0.08 / 16.;
        assert_eq!(result.field.units(), Units::Meters);
        assert!(result.field.measured() > 50_000, "{:?}", result.views);
        assert!((f64::from(result.field.pixels()[120 * 352 + 170][0]) - expected).abs() < 0.01);
        let mut unposed = settings();
        unposed.rectified = false;
        let result = solve(
            &reference,
            &[Arc::new(texture(size, 0))],
            &unposed,
            &progress,
            &false.into(),
        )
        .unwrap();
        assert_eq!(result.field.measured(), 0);
        assert!(result.views[0].message.is_some());
    }
}
