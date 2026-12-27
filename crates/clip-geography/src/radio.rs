//! Terrain-limited terrestrial coverage. Distances and heights are metres,
//! bearings are clockwise from true north, coordinates are [latitude, longitude].
mod gpu;
#[cfg(test)]
mod tests;

use little_clip_core::geography::basemap::{BasemapAssets, ElevationSampler, ElevationSource};
use std::sync::atomic::{AtomicBool, Ordering};

/// Same range as an individual terrestrial link.
pub const MAX_RADIUS_KM: f32 = 200.;
const EARTH: f64 = 6_371_000.;
const EFFECTIVE_RADIUS: f32 = EARTH as f32 * (4. / 3.);
const UNKNOWN: f32 = -32_768.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Site {
    pub center: [f64; 2],
    pub radius_km: f32,
    pub mhz: f32,
    pub tx_height: f32,
    pub rx_height: f32,
    pub terrain: bool,
    pub fine: bool,
}

impl Default for Site {
    fn default() -> Self {
        Self {
            center: [20., 0.],
            radius_km: 15.,
            mhz: 915.,
            tx_height: 10.,
            rx_height: 1.5,
            terrain: true,
            fine: true,
        }
    }
}

/// The user specifies conducted power. Gains are relative to isotropic.
/// The optional horizontal main lobe rolls off to a 30 dB back attenuation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Link {
    pub power_dbm: f32,
    pub tx_dbi: f32,
    pub rx_dbi: f32,
    pub loss_db: f32,
    pub sensitivity_dbm: f32,
    pub reserve_db: f32,
    pub azimuth: f32,
    pub beamwidth: f32,
}

impl Default for Link {
    fn default() -> Self {
        Self {
            power_dbm: 20.,
            tx_dbi: 2.,
            rx_dbi: 2.,
            loss_db: 2.,
            sensitivity_dbm: -110.,
            reserve_db: 10.,
            azimuth: 0.,
            beamwidth: 360.,
        }
    }
}

impl Link {
    pub fn received(self, bearing: f32, path_loss: f32) -> f32 {
        let angle = (bearing - self.azimuth + 180.).rem_euclid(360.) - 180.;
        let pattern = if self.beamwidth >= 360. {
            0.
        } else {
            (12. * (angle / self.beamwidth).powi(2)).min(30.)
        };
        self.power_dbm + self.tx_dbi - pattern + self.rx_dbi - self.loss_db - path_loss
    }

    pub fn margin(self, received: f32) -> f32 {
        received - self.sensitivity_dbm - self.reserve_db
    }
}

/// Loss samples form a polar image. Each row is one great-circle path,
/// columns start one radial step from the transmitter.
pub struct Coverage {
    pub site: Site,
    pub backend: String,
    pub step_m: f32,
    pub rays: usize,
    pub steps: usize,
    pub missing: usize,
    pub local_30m: bool,
    loss: Vec<f32>,
}

struct Terrain<'a> {
    sampler: Option<ElevationSampler<'a>>,
    detailed: bool,
}

impl<'a> Terrain<'a> {
    fn new(site: Site, assets: &'a BasemapAssets) -> Self {
        Self {
            sampler: site.terrain.then(|| assets.elevation_sampler(360. * 3600.)),
            detailed: site.terrain,
        }
    }

    fn transmitter(&mut self, center: [f64; 2]) -> Result<f32, String> {
        self.sample(center).ok_or_else(|| {
            "No elevation at the transmitter. Install terrain in Assets or choose smooth Earth."
                .into()
        })
    }

    fn sample(&mut self, [lat, lon]: [f64; 2]) -> Option<f32> {
        let Some(sampler) = &mut self.sampler else {
            return Some(0.);
        };
        let (height, source) = sampler.sample_with_source(lat, lon)?;
        self.detailed &= source == ElevationSource::Hgt1;
        if !height.is_finite() {
            return None;
        }
        // GEBCO includes the ocean floor. Keep local below-sea-level land intact.
        Some(if source == ElevationSource::Gebco {
            height.max(0.)
        } else {
            height
        })
    }
}

impl Site {
    pub fn rays(self) -> usize {
        if self.fine { 2048 } else { 512 }
    }

    fn validate(self) -> Result<(), String> {
        let [lat, lon] = self.center;
        if !(-90.0..=90.).contains(&lat)
            || !(-180.0..=180.).contains(&lon)
            || !(1.0..=MAX_RADIUS_KM).contains(&self.radius_km)
            || !(30.0..=6000.).contains(&self.mhz)
            || !(0.5..=1000.).contains(&self.tx_height)
            || !(0.5..=1000.).contains(&self.rx_height)
        {
            return Err("Invalid site, distance, frequency or antenna height".into());
        }
        Ok(())
    }

    pub fn destination(self, bearing: f64, distance_m: f64) -> [f64; 2] {
        let (s, c) = self.center[0].to_radians().sin_cos();
        let (sd, cd) = (distance_m / EARTH).sin_cos();
        let (sb, cb) = bearing.to_radians().sin_cos();
        let lat = (s * cd + c * sd * cb).clamp(-1., 1.).asin();
        let lon = self.center[1] + (sb * sd).atan2(c * cd - s * sd * cb).to_degrees();
        [lat.to_degrees(), (lon + 180.).rem_euclid(360.) - 180.]
    }

    pub fn polar(self, [lat, lon]: [f64; 2]) -> (f32, f32) {
        let (s, c) = self.center[0].to_radians().sin_cos();
        let (sl, cl) = lat.to_radians().sin_cos();
        let (sd, cd) = (lon - self.center[1]).to_radians().sin_cos();
        let x = c * sl - s * cl * cd;
        let y = cl * sd;
        let bearing = y.atan2(x).to_degrees().rem_euclid(360.);
        let distance = EARTH * y.hypot(x).atan2(s * sl + c * cl * cd);
        (bearing as f32, distance as f32)
    }

    fn parameters(self, ground: f32, step: f32) -> Parameters {
        Parameters {
            tx: ground + self.tx_height,
            rx: self.rx_height,
            step,
            wavelength: 299.792_45 / self.mhz,
        }
    }

    /// Trace one exact endpoint on a worker. A single linear scan is cheaper
    /// than uploading the profile to a GPU and reading back one scalar.
    pub fn reception(
        self,
        target: [f64; 2],
        assets: &BasemapAssets,
        cancel: &AtomicBool,
    ) -> Result<Reception, String> {
        self.validate()?;
        if !(-90.0..=90.).contains(&target[0]) || !(-180.0..=180.).contains(&target[1]) {
            return Err("Invalid receiver coordinates".into());
        }
        let (bearing, distance) = self.polar(target);
        if !(1.0..=MAX_RADIUS_KM * 1000.).contains(&distance) {
            return Err("Place the receiver between 1 m and 200 km from the transmitter.".into());
        }
        let steps = (distance / 30.).ceil() as usize;
        let step = distance / steps as f32;
        let mut terrain = Terrain::new(self, assets);
        let ground = terrain.transmitter(self.center)?;
        let mut profile = Vec::with_capacity(steps);
        for i in 1..=steps {
            check_cancel(cancel)?;
            let point = if i == steps {
                target
            } else {
                self.destination(bearing.into(), i as f64 * f64::from(step))
            };
            profile.push(
                terrain
                    .sample(point)
                    .ok_or("Missing terrain on the receiver path.")?,
            );
        }
        let loss = self.parameters(ground, step).path(&profile);
        Ok(Reception {
            bearing,
            loss,
            distance,
            ground,
            local_30m: terrain.detailed,
            profile,
        })
    }

    fn sample_ray(
        self,
        terrain: &mut Terrain<'_>,
        angle: f64,
        step: f32,
        row: &mut [f32],
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        if !self.terrain {
            row.fill(0.);
            return Ok(());
        }
        for i in 0..row.len() {
            check_cancel(cancel)?;
            let point = self.destination(angle, (i + 1) as f64 * f64::from(step));
            let Some(height) = terrain.sample(point) else {
                // The preceding batch may have had valid terrain here.
                row[i..].fill(UNKNOWN);
                break;
            };
            row[i] = height;
        }
        Ok(())
    }

    /// Blocking worker entry point. Elevations are taken from the same asset
    /// snapshot as the map, independent of the current display LOD or tilt.
    pub fn simulate(self, assets: &BasemapAssets, cancel: &AtomicBool) -> Result<Coverage, String> {
        self.simulate_with_progress(assets, cancel, |_| {})
    }

    /// Reports completed bearings, including CPU fallback. The callback runs
    /// on the worker and never receives partial output for display.
    pub fn simulate_with_progress(
        self,
        assets: &BasemapAssets,
        cancel: &AtomicBool,
        completed: impl FnMut(usize),
    ) -> Result<Coverage, String> {
        self.validate()?;
        check_cancel(cancel)?;
        let radius = self.radius_km * 1000.;
        let rays = self.rays();
        let spacing = if self.fine { 30. } else { 90. };
        let steps = (radius / spacing).ceil().max(64.) as usize;
        let step_m = radius / steps as f32;
        let mut terrain = Terrain::new(self, assets);
        let ground = terrain.transmitter(self.center)?;
        let parameters = self.parameters(ground, step_m);
        let (backend, loss) = self.trace(&mut terrain, parameters, steps, cancel, completed)?;
        let missing = loss.iter().filter(|&&v| v == UNKNOWN).count();
        if missing == loss.len() {
            return Err("No complete paths. Install elevation tiles around the site.".into());
        }
        Ok(Coverage {
            site: self,
            backend,
            step_m,
            rays,
            steps,
            missing,
            local_30m: terrain.detailed,
            loss,
        })
    }

    /// Stream terrain through the solver in bearing order. Only completed
    /// losses are retained across batches, bounding staging memory per job.
    fn trace(
        self,
        terrain: &mut Terrain<'_>,
        parameters: Parameters,
        steps: usize,
        cancel: &AtomicBool,
        mut completed: impl FnMut(usize),
    ) -> Result<(String, Vec<f32>), String> {
        let rays = self.rays();
        check_cancel(cancel)?;
        let mut solver = gpu::Solver::open();
        // Smooth Earth is rotationally symmetric. Solve it once, then apply
        // directional antenna gain separately when coloring the disk.
        let paths = if self.terrain { rays } else { 1 };
        let mut loss = Vec::with_capacity(paths * steps);
        const BATCH: usize = 32;
        let mut heights = vec![UNKNOWN; steps * paths.min(BATCH)];
        for first in (0..paths).step_by(BATCH) {
            let count = BATCH.min(paths - first);
            let batch = &mut heights[..count * steps];
            for (offset, row) in batch.chunks_exact_mut(steps).enumerate() {
                let angle = 360. * (first + offset) as f64 / rays as f64;
                self.sample_ray(terrain, angle, parameters.step, row, cancel)?;
            }
            parameters.solve_batch(&mut solver, batch, steps, cancel, &mut loss, |done| {
                completed(done * rays / paths)
            })?;
        }
        check_cancel(cancel)?;
        let backend = match solver {
            Ok(gpu) => format!("GPU · {}", gpu.name),
            Err(reason) => format!("CPU · {reason}"),
        };
        Ok((backend, loss))
    }
}

impl Coverage {
    pub fn signals(&self, link: Link) -> impl Iterator<Item = impl Iterator<Item = Option<f32>>> {
        self.loss
            .chunks_exact(self.steps)
            // Smooth Earth stores just one path. Apply each bearing's gain
            // as we stream it instead of allocating identical copies.
            .cycle()
            .take(self.rays)
            .enumerate()
            .map(move |(i, row)| {
                let bearing = 360. * i as f32 / self.rays as f32;
                row.iter()
                    .map(move |&loss| (loss != UNKNOWN).then(|| link.received(bearing, loss)))
            })
    }
}

/// A single receiver is independent of the coverage radius and angular grid.
pub struct Reception {
    pub bearing: f32,
    pub loss: f32,
    pub distance: f32,
    pub ground: f32,
    pub local_30m: bool,
    pub profile: Vec<f32>,
}

impl Reception {
    pub fn curved_profile(&self) -> impl Iterator<Item = f32> + '_ {
        self.profile.iter().enumerate().map(|(i, &z)| {
            let x = self.distance * (i + 1) as f32 / self.profile.len() as f32;
            z + x * (self.distance - x) / (2. * EFFECTIVE_RADIUS)
        })
    }
}

#[derive(Clone, Copy)]
struct Parameters {
    tx: f32,
    rx: f32,
    step: f32,
    wavelength: f32,
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err("Cancelled".into())
    } else {
        Ok(())
    }
}

impl Parameters {
    /// Append complete rows only. A device failure retires the GPU for the
    /// remaining batches without discarding paths already delivered.
    fn solve_batch(
        self,
        solver: &mut Result<gpu::Solver, String>,
        heights: &[f32],
        steps: usize,
        cancel: &AtomicBool,
        loss: &mut Vec<f32>,
        mut completed: impl FnMut(usize),
    ) -> Result<(), String> {
        check_cancel(cancel)?;
        if let Ok(gpu) = solver {
            match gpu.compute(heights, steps, self, cancel) {
                Ok(values) => {
                    loss.extend(values);
                    completed(loss.len() / steps);
                    return Ok(());
                }
                Err(reason) => *solver = Err(reason),
            }
        }
        for row in heights.chunks_exact(steps) {
            self.cpu_ray(row, loss, cancel)?;
            completed(loss.len() / steps);
        }
        Ok(())
    }

    fn cpu_ray(self, row: &[f32], loss: &mut Vec<f32>, cancel: &AtomicBool) -> Result<(), String> {
        for n in 1..=row.len() {
            check_cancel(cancel)?;
            loss.push(self.path(&row[..n]));
        }
        Ok(())
    }

    // ITU-R P.526 §4.5.1, actual-profile Bullington component. Slopes
    // here are in m/m. Each elevation above the chord includes Earth bulge.
    fn path(self, row: &[f32]) -> f32 {
        let (&end, interior) = row.split_last().unwrap();
        if end == UNKNOWN {
            return UNKNOWN;
        }
        let d = row.len() as f32 * self.step;
        let rx = end + self.rx;
        let direct = (rx - self.tx) / d;
        let mut tx_slope = f32::NEG_INFINITY;
        let mut rx_slope = f32::NEG_INFINITY;
        let mut v = f32::NEG_INFINITY;
        for (i, &height) in interior.iter().enumerate() {
            let x = (i + 1) as f32 * self.step;
            let z = height + x * (d - x) / (2. * EFFECTIVE_RADIUS);
            tx_slope = tx_slope.max((z - self.tx) / x);
            rx_slope = rx_slope.max((z - rx) / (d - x));
            v = v.max(
                (z - self.tx - direct * x) * (2. * d / (self.wavelength * x * (d - x))).sqrt(),
            );
        }
        if tx_slope > direct {
            let x = ((rx - self.tx + rx_slope * d) / (tx_slope + rx_slope)).clamp(0.001, d - 0.001);
            v = (tx_slope - direct) * x * (2. * d / (self.wavelength * x * (d - x))).sqrt();
        }
        let free =
            20. * (4. * std::f32::consts::PI * d.hypot(rx - self.tx) / self.wavelength).log10();
        if v <= -0.78 {
            return free;
        }
        let u = v - 0.1;
        let knife = 6.9 + 20. * (u.hypot(1.) + u).log10();
        free + knife + (1. - (-knife / 6.).exp()) * (10. + 0.00002 * d)
    }
}
