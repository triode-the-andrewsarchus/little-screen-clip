//! MGS MOLA elevations in metres above the Martian areoid. Keep the 16 ppd
//! overview resident and read a moving 16 degree window of the 128 ppd DEM.
use super::world::Frame;
use little_clip_core::{
    geography::basemap::{
        GlobeCamera,
        perspective::{Perspective, unit},
    },
    jobs::task::Task,
    kernel_interface::open_content,
};
use std::{
    fs::File,
    io,
    os::unix::fs::FileExt,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

pub(in crate::file_manager) const DIRECTORY: &str = "mars-relief-v1";
pub(in crate::file_manager) const SOURCE: &str =
    "https://astrogeology.usgs.gov/search/map/mars_mgs_mola_dem_463m";
pub(in crate::file_manager) const FILES: [(&str, &str, u64); 2] = [
    (
        "megt90n000eb.img",
        "https://pds-geosciences.wustl.edu/mgs/urn-nasa-pds-mgs_mola_topography_derived/meg016/megt90n000eb.img",
        33_177_600,
    ),
    (
        "mola-128.tif",
        "https://planetarymaps.usgs.gov/mosaic/Mars_MGS_MOLA_DEM_mosaic_global_463m.tif",
        2_125_771_142,
    ),
];
pub(in crate::file_manager) const BYTES: u64 = FILES[0].2 + FILES[1].2;
const WIDTH: i32 = 46_080;
const EDGE: i32 = 2048;
const OVERVIEW: i32 = 5760;
// The pinned USGS little-endian TIFF has one uncompressed signed strip per row.
// Reject other layouts instead of interpreting arbitrary TIFFs as raw heights.
const FIRST: u64 = 184_973;

pub(in crate::file_manager) fn verify(name: &str, file: &File) -> bool {
    if name == FILES[0].0 {
        return true;
    }
    let mut header = [0; 8];
    let mut offsets = [0; 23040 * 4];
    file.read_exact_at(&mut header, 0).is_ok()
        && header == *b"II*\0\0\xdf\xb1\x7e"
        && file.read_exact_at(&mut offsets, 2_125_678_546).is_ok()
        && offsets
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .all(|(i, b)| *b == (FIRST as u32 + i as u32 * 92_160).to_le_bytes())
}

pub(in crate::file_manager::geography) fn installed(root: &Path) -> Result<bool, String> {
    for (name, _, bytes) in FILES {
        match open_content(&root.join(DIRECTORY).join(name), false) {
            Ok(f) => {
                if f.metadata().map_err(|e| e.to_string())?.len() != bytes || !verify(name, &f) {
                    return Ok(false);
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(true)
}

#[derive(Clone)]
pub(in crate::file_manager::geography) struct Grid {
    pub pixels: Arc<[u8]>,
    pub size: [i32; 2],
    // Top left in the USGS raster. The PDS overview starts at zero east.
    origin: Option<[i32; 2]>,
}

fn position(lat: f64, lon: f64) -> [f64; 2] {
    [
        (lon + 180.).rem_euclid(360.) * 128.,
        (90. - lat).clamp(0., 180.) * 128.,
    ]
}

fn window(lat: f64, lon: f64) -> [i32; 2] {
    let [x, y] = position(lat, lon).map(|n| (n / 512.).round() as i32 * 512 - EDGE / 2);
    [x.rem_euclid(WIDTH), y.clamp(0, WIDTH / 2 - EDGE)]
}

impl Grid {
    fn load(root: &Path, origin: Option<[i32; 2]>, cancel: &AtomicBool) -> io::Result<Self> {
        let (name, _, expected) = FILES[usize::from(origin.is_some())];
        let file = open_content(&root.join(DIRECTORY).join(name), false)?;
        if file.metadata()?.len() != expected || !verify(name, &file) {
            return Err(io::Error::other("Unexpected MOLA file layout"));
        }
        let size = if origin.is_some() {
            [EDGE, EDGE]
        } else {
            [OVERVIEW, OVERVIEW / 2]
        };
        let mut pixels = vec![0; (2 * size[0] * size[1]) as usize];
        if let Some([x, y]) = origin {
            let split = (2 * EDGE.min(WIDTH - x)) as usize;
            let (rows, _) = pixels.as_chunks_mut::<{ 2 * EDGE as usize }>();
            for (i, row) in rows.iter_mut().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    return Err(io::Error::other("Cancelled"));
                }
                let start = FIRST + 2 * (y as u64 + i as u64) * WIDTH as u64;
                file.read_exact_at(&mut row[..split], start + 2 * x as u64)?;
                if split < row.len() {
                    file.read_exact_at(&mut row[split..], start)?;
                }
            }
        } else {
            file.read_exact_at(&mut pixels, 0)?;
        }
        if origin.is_some() != cfg!(target_endian = "little") {
            for pair in pixels.as_chunks_mut::<2>().0 {
                pair.swap(0, 1);
            }
        }
        Ok(Self {
            pixels: pixels.into(),
            size,
            origin,
        })
    }

    pub fn bounds(&self) -> [f32; 4] {
        let [x, y] = self.origin.unwrap_or_default();
        [x as f32, y as f32, EDGE as f32, WIDTH as f32]
    }

    fn sample(&self, lat: f64, lon: f64) -> Option<f64> {
        let [x, y] = position(lat, lon);
        let [w, h] = self.size;
        let (x, y) = if let Some([left, top]) = self.origin {
            let u = (x - left as f64).rem_euclid(WIDTH as f64);
            let v = y - top as f64;
            if u >= w as f64 || !(0.0..=h as f64).contains(&v) {
                return None;
            }
            (u, v)
        } else {
            (
                lon.rem_euclid(360.) * f64::from(w) / 360.,
                y * f64::from(h) / (0.5 * f64::from(WIDTH)),
            )
        };
        let (x, y) = (x - 0.5, y - 0.5);
        let at = |i: i32, j: i32| {
            let col = if self.origin.is_some() {
                i.clamp(0, w - 1)
            } else {
                i.rem_euclid(w)
            };
            let k = (2 * (j.clamp(0, h - 1) * w + col)) as usize;
            i16::from_ne_bytes([self.pixels[k], self.pixels[k + 1]]) as f64
        };
        let i = x.floor() as i32;
        let j = y.floor() as i32;
        let line = |r| at(i, r) + (at(i + 1, r) - at(i, r)) * (x - x.floor());
        Some(line(j) + (line(j + 1) - line(j)) * (y - y.floor()))
    }
}

#[derive(Clone)]
pub(in crate::file_manager::geography) struct Relief {
    pub global: Grid,
    pub detail: Option<Grid>,
    pub scale: f32,
    pub color: bool,
    pub contours: bool,
    /// Maximum elevation and metres per signed sample for moon models.
    pub shape_m: Option<[f32; 2]>,
}

mod shape;

impl Relief {
    pub(super) fn height(&self, lat: f64, lon: f64) -> f64 {
        self.detail
            .as_ref()
            .and_then(|g| g.sample(lat, lon))
            .or_else(|| self.global.sample(lat, lon))
            .unwrap_or_default()
            * self.shape_m.map_or(1., |s| f64::from(s[1]))
    }
    fn pick(&self, mut pose: Perspective, p: egui::Vec2) -> Option<(f64, f64)> {
        // Refine the pointer hit against the loaded elevations on tilted views.
        for _ in 0..6 {
            let (lat, lon) = pose.unproject(p.x, p.y)?;
            let next = 1. + self.height(lat, lon) * f64::from(self.scale) / pose.radius_m;
            if (next - pose.reference_radius).abs() < 1e-6 {
                return Some((lat, lon));
            }
            pose.reference_radius = next;
        }
        pose.unproject(p.x, p.y)
    }

    fn displaced(&self, lat: f64, lon: f64) -> f64 {
        // The shared orbit controller requires a nonnegative ground height.
        (self.height(lat, lon) + 9000.) * self.scale as f64
    }
}

#[derive(Default)]
pub(in crate::file_manager::geography) struct Terrain {
    relief: Option<Relief>,
    pending: Option<Task<Result<Option<Grid>, String>>>,
    missing: bool,
    error: Option<String>,
    request: Option<([i32; 2], std::time::Instant)>,
}

impl Terrain {
    pub fn reload(&mut self) {
        self.pending = None;
        self.missing = false;
        self.error = None;
        self.request = None;
    }
    pub fn controls(&mut self, ui: &mut egui::Ui) {
        if let Some(r) = &mut self.relief {
            ui.separator();
            ui.hyperlink_to("MOLA", SOURCE)
                .on_hover_text("Mars Global Surveyor · elevation above the areoid");
            ui.toggle_value(&mut r.color, "Elevation");
            ui.toggle_value(&mut r.contours, "Contours")
                .on_hover_text("1 km elevation intervals");
            ui.add(
                egui::DragValue::new(&mut r.scale)
                    .range(0.0..=5.)
                    .speed(0.05)
                    .suffix("× relief"),
            );
        }
        if let Some(e) = &self.error
            && ui.button("Retry MOLA").on_hover_text(e).clicked()
        {
            self.reload();
        }
    }
    pub fn needs_download(&self) -> bool {
        self.missing
    }

    fn accept(&mut self, grid: Grid) {
        if grid.origin.is_none() {
            self.relief = Some(Relief {
                global: grid,
                detail: None,
                scale: 1.,
                color: false,
                contours: false,
                shape_m: None,
            });
        } else if let Some(r) = &mut self.relief {
            r.detail = Some(grid);
        }
    }
    pub fn poll(&mut self, ctx: &egui::Context, root: &Path, camera: &GlobeCamera) {
        if let Some(done) = self.pending.as_ref().and_then(Task::poll) {
            self.pending = None;
            match done.map_err(|e| e.to_string()).and_then(|v| v) {
                Ok(Some(grid)) => self.accept(grid),
                Ok(None) => self.missing = true,
                Err(e) => self.error = Some(e),
            }
        }
        if self.missing || self.error.is_some() {
            return;
        }
        if self.pending.is_none() {
            self.schedule(ctx, root, camera);
        }
        if self.pending.is_some() {
            ctx.request_repaint_after(Duration::from_millis(45));
        }
    }

    fn schedule(&mut self, ctx: &egui::Context, root: &Path, camera: &GlobeCamera) {
        let origin = if let Some(r) = &self.relief {
            let desired = window(camera.center_lat, camera.center_lon);
            if camera.zoom < 6. || r.detail.as_ref().is_some_and(|g| g.origin == Some(desired)) {
                return;
            }
            if self.request.is_none_or(|(key, _)| key != desired) {
                self.request = Some((desired, std::time::Instant::now()));
            }
            if self
                .request
                .is_some_and(|(_, time)| time.elapsed() < Duration::from_millis(110))
            {
                ctx.request_repaint_after(Duration::from_millis(115));
                return;
            }
            Some(desired)
        } else {
            None
        };
        let root = root.to_owned();
        self.pending = Some(Task::start(
            super::super::tiles::workers(),
            Duration::from_secs(90),
            move |cancel| {
                if origin.is_none() && !installed(&root)? {
                    return Ok(None);
                }
                Grid::load(&root, origin, cancel)
                    .map(Some)
                    .map_err(|e| e.to_string())
            },
        ));
    }

    pub fn align_camera(&self, camera: &mut GlobeCamera, size: [f32; 2], radius: f64) {
        if let Some(r) = &self.relief {
            super::super::map_camera::update_ground(camera, size, radius, |lat, lon| {
                Some(r.displaced(lat, lon))
            });
        }
    }

    pub fn frame(
        &self,
        response: &egui::Response,
        frame: &mut Frame,
        camera: &GlobeCamera,
    ) -> Option<Relief> {
        let r = self.relief.as_ref()?;
        // Remove the positive datum shift used only for the camera controller.
        // The renderer and atmospheric shell use the physical mean radius.
        let offset = 9000. * f64::from(r.scale) / frame.pose.radius_m;
        let normal = unit(camera.center_lat, camera.center_lon);
        frame.pose.reference_radius -= offset;
        for (eye, axis) in frame.pose.eye.iter_mut().zip(normal) {
            *eye -= axis * offset;
        }
        if let Some(pos) = response.hover_pos() {
            let p = pos - response.rect.min;
            let ll = if frame.map[2] > 0. {
                let [x, y, w, h] = frame.map;
                Some((
                    (y + h * (1. - 2. * p.y / response.rect.height())).to_degrees() as f64,
                    (x + w * (2. * p.x / response.rect.width() - 1.)).to_degrees() as f64,
                ))
            } else {
                r.pick(frame.pose, p)
            };
            if let Some((lat, lon)) = ll {
                response
                    .clone()
                    .on_hover_text(format!("MOLA  {:+.0} m", r.height(lat, lon)));
            }
        }
        Some(r.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_wrap_at_the_dateline_and_stop_at_poles() {
        assert_eq!(window(0., -180.), window(0., 180.));
        assert_eq!(window(90., 0.)[1], 0);
        assert_eq!(window(-90., 0.)[1], WIDTH / 2 - EDGE);
    }
    #[test]
    fn signed_heights_interpolate_across_a_window_straddling_the_dateline() {
        let grid = Grid {
            pixels: [-1200i16, 400, 1200, 2000]
                .into_iter()
                .flat_map(i16::to_ne_bytes)
                .collect(),
            size: [2, 2],
            origin: Some([WIDTH - 1, WIDTH / 4 - 1]),
        };
        assert_eq!(grid.sample(0., 180.), Some(600.));
        assert_eq!(grid.sample(0., -180.), Some(600.));
        assert_eq!(grid.sample(0.5 / 128., 180. - 0.5 / 128.), Some(-1200.));
        assert_eq!(grid.sample(0., 0.), None);
    }

    #[test]
    #[ignore = "requires the downloaded MOLA grids"]
    fn official_mola_windows_load() {
        let root = std::path::PathBuf::from(std::env::var_os("CLIP_TEST_LOLA_ROOT").unwrap());
        assert!(installed(&root).unwrap());
        let cancel = AtomicBool::new(false);
        let overview = Grid::load(&root, None, &cancel).unwrap();
        for (lat, lon) in [(18.65, -133.8), (-42., 70.), (0., 180.), (89., 100.)] {
            let grid = Grid::load(&root, Some(window(lat, lon)), &cancel).unwrap();
            let h = grid.sample(lat, lon).unwrap();
            assert!(
                (h - overview.sample(lat, lon).unwrap()).abs() < 500.,
                "{lat} {lon} {h}"
            );
            if lat == 18.65 {
                assert!(h > 19_000.);
            }
            if lat == 0. {
                assert_eq!(grid.sample(lat, -180.), Some(h));
            }
        }
    }
}
