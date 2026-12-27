//! Terrain-limited terrestrial coverage. Distances and heights are metres,
//! bearings are clockwise from true north, coordinates are [latitude, longitude].
mod gpu;
#[cfg(test)]
mod tests;

use little_clip_core::geography::basemap::{BasemapAssets, ElevationSampler, ElevationSource};
use std::sync::atomic::{AtomicBool, Ordering};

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
            || !(1.0..=60.).contains(&self.radius_km)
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
        if !(1.0..=200_000.).contains(&distance) {
            return Err("Place the receiver between 1 m and 200 km from the transmitter.".into());
        }
        let steps = (distance / 30.).ceil() as usize;
        let step = distance / steps as f32;
        let mut terrain = Terrain::new(self, assets);
        let ground = terrain.transmitter(self.center)?;
        let mut profile = Vec::with_capacity(steps);
        for i in 1..=steps {
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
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

    /// Blocking worker entry point. Elevations are taken from the same asset
    /// snapshot as the map, independent of the current display LOD or tilt.
    pub fn simulate(self, assets: &BasemapAssets, cancel: &AtomicBool) -> Result<Coverage, String> {
        self.validate()?;
        let radius = self.radius_km * 1000.;
        let rays = self.rays();
        let spacing = if self.fine { 30. } else { 90. };
        let steps = (radius / spacing).ceil().max(64.) as usize;
        let step_m = radius / steps as f32;
        let mut terrain = Terrain::new(self, assets);
        let ground = terrain.transmitter(self.center)?;
        let mut heights = vec![UNKNOWN; rays * steps];
        for (i, row) in heights.chunks_exact_mut(steps).enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            let angle = 360. * i as f64 / rays as f64;
            for (j, h) in row.iter_mut().enumerate() {
                let Some(height) =
                    terrain.sample(self.destination(angle, (j + 1) as f64 * f64::from(step_m)))
                else {
                    break;
                };
                *h = height;
            }
        }
        let parameters = self.parameters(ground, step_m);
        let (backend, loss) = match gpu::compute(&heights, steps, parameters, cancel) {
            Ok(output) => output,
            Err(reason) => (
                format!("CPU · {reason}"),
                cpu(&heights, steps, parameters, cancel)?,
            ),
        };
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
}

impl Coverage {
    pub fn signals(&self, link: Link) -> impl Iterator<Item = impl Iterator<Item = Option<f32>>> {
        self.loss
            .chunks_exact(self.steps)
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

fn cpu(
    heights: &[f32],
    steps: usize,
    p: Parameters,
    cancel: &AtomicBool,
) -> Result<Vec<f32>, String> {
    let mut loss = Vec::with_capacity(heights.len());
    for row in heights.chunks_exact(steps) {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        loss.extend((1..=steps).map(|n| p.path(&row[..n])));
    }
    Ok(loss)
}

impl Parameters {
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
