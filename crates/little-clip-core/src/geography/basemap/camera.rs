//! Globe and map camera projection and navigation.

use super::perspective;

/// Projection mode for the geography viewer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ProjectionMode {
    /// Smoothly transition from 3D globe at low zoom to 2D map when zooming in.
    #[default]
    Auto,
    /// Force 3D orthographic globe projection.
    Globe3D,
    /// Force 2D equirectangular / local-aspect map projection.
    Map2D,
}

pub const MIN_MAP_ZOOM: f64 = 0.14;
pub const MAX_MAP_ZOOM: f64 = 65_536.0;

/// Interactive camera supporting smooth 3D-globe to 2D-map transition.
#[derive(Clone, Copy, Debug)]
pub struct GlobeCamera {
    pub center_lat: f64,
    pub center_lon: f64,
    /// `1.0` = full globe; `>= 4.5` = 2D map; up to `MAX_MAP_ZOOM`.
    pub zoom: f64,
    pub mode: ProjectionMode,
    pub orbit: perspective::Orbit,
}

impl Default for GlobeCamera {
    fn default() -> Self {
        Self {
            center_lat: 20.0,
            center_lon: 0.0,
            zoom: 1.0,
            mode: ProjectionMode::Auto,
            orbit: perspective::Orbit::default(),
        }
    }
}

impl GlobeCamera {
    /// Fits the document's compact, unwrapped geographic bounds, retaining the
    /// chosen projection mode. Missing positions restore the default globe.
    pub fn fit_bounds(&mut self, bounds: Option<[f64; 4]>) {
        self.orbit = perspective::Orbit::default();
        let Some([west, south, east, north]) = bounds else {
            *self = Self::default();
            return;
        };
        self.center_lat = ((south + north) * 0.5).clamp(-85.0, 85.0);
        self.center_lon = wrap_lon((west + east) * 0.5);
        let lat_span = (north - self.center_lat)
            .abs()
            .max((south - self.center_lat).abs())
            * 2.0;
        let span = lat_span.max(east - west).max(0.001);
        self.zoom = (90.0 / span).clamp(1.15, MAX_MAP_ZOOM);
    }

    /// Returns `1.0` for full 3D globe, `0.0` for flat 2D map, and smoothstepped values between.
    pub fn globe_blend(&self) -> f64 {
        if self.orbit.active() {
            return 1.0;
        }
        match self.mode {
            ProjectionMode::Globe3D => 1.0,
            ProjectionMode::Map2D => 0.0,
            ProjectionMode::Auto => {
                if self.zoom <= 1.8 {
                    1.0
                } else if self.zoom >= 4.5 {
                    0.0
                } else {
                    let t = ((self.zoom - 1.8) / (4.5 - 1.8)).clamp(0.0, 1.0);
                    1.0 - t * t * (3.0 - 2.0 * t)
                }
            }
        }
    }

    /// Radius of the globe / scale of the map in pixels for a given viewport `(w, h)`.
    pub fn scale_px(&self, width: f32, height: f32) -> f64 {
        let base = (width.min(height) as f64) * 0.43;
        base * self.zoom
    }

    /// Keeps a flat viewport within the poles; longitude remains freely wrapping.
    pub fn constrain_view(&mut self, width: f32, height: f32) {
        if self.globe_blend() > 0.0 || width <= 0.0 || height <= 0.0 {
            return;
        }
        let minimum = height as f64 / (std::f64::consts::PI * width.min(height) as f64 * 0.43);
        self.zoom = self.zoom.max(minimum);
        let half_lat = (height as f64 / (2.0 * self.scale_px(width, height))).to_degrees();
        let limit = (90.0 - half_lat).max(0.0);
        self.center_lat = self.center_lat.clamp(-limit, limit);
    }

    /// Pixel width of a complete longitude revolution on the flat map.
    pub fn world_width_px(&self, width: f32, height: f32) -> f64 {
        std::f64::consts::TAU
            * self.scale_px(width, height)
            * self.center_lat.to_radians().cos().abs().max(0.25)
    }

    /// Copies covering the viewport, including the longitude seam guard copies.
    pub fn world_shifts(&self, width: f32, height: f32) -> std::ops::RangeInclusive<i32> {
        let copies = if self.globe_blend() > 0.0 {
            1
        } else {
            (width as f64 / (2.0 * self.world_width_px(width, height)).max(1.0) + 0.5).ceil() as i32
        }
        .clamp(1, 128);
        -copies..=copies
    }

    /// Projects `(lat, lon)` in degrees into viewport pixel coordinates `[x, y]`.
    /// Returns `None` if behind the visible hemisphere of the 3D globe.
    pub fn project(&self, lat: f64, lon: f64, width: f32, height: f32) -> Option<[f32; 2]> {
        self.project_relative(lat, wrap_lon_delta(lon - self.center_lon), width, height)
    }

    /// Projects a latitude and an already chosen longitude offset from the camera.
    ///
    /// Connected geometry can choose its longitude interval before projection,
    /// including both copies of the seam at ±180°.
    pub fn project_relative(
        &self,
        lat: f64,
        d_lon: f64,
        width: f32,
        height: f32,
    ) -> Option<[f32; 2]> {
        if self.orbit.active() {
            return perspective::Perspective::new(
                self,
                [width, height],
                perspective::EARTH_RADIUS_M,
            )
            .project(lat, self.center_lon + d_lon, self.orbit.target_height_m);
        }
        let blend = self.globe_blend();
        let scale = self.scale_px(width, height);
        let cx = width as f64 * 0.5;
        let cy = height as f64 * 0.5;

        // 2D local equirectangular/cosine-corrected tangent map centered at (center_lat, center_lon)
        let d_lat = lat - self.center_lat;
        let cos_c = self.center_lat.to_radians().cos().abs().max(0.25);
        let rad_per_deg = std::f64::consts::PI / 180.0;
        let x_2d = d_lon * rad_per_deg * cos_c * scale;
        let y_2d = -d_lat * rad_per_deg * scale;

        if blend <= 0.0 {
            return Some([(cx + x_2d) as f32, (cy + y_2d) as f32]);
        }

        // 3D orthographic sphere rotated to (center_lat, center_lon)
        let phi = lat.to_radians();
        let phi0 = self.center_lat.to_radians();
        let dl = d_lon.to_radians();
        let cos_phi = phi.cos();
        let sin_phi = phi.sin();
        let cos_phi0 = phi0.cos();
        let sin_phi0 = phi0.sin();

        let z_3d = sin_phi0 * sin_phi + cos_phi0 * cos_phi * dl.cos();
        if blend > 0.2 && z_3d < -0.02 * (1.0 - blend) {
            return None;
        }
        let x_3d = cos_phi * dl.sin() * scale;
        let y_3d = -(cos_phi0 * sin_phi - sin_phi0 * cos_phi * dl.cos()) * scale;

        let px = cx + x_3d * blend + x_2d * (1.0 - blend);
        let py = cy + y_3d * blend + y_2d * (1.0 - blend);
        Some([px as f32, py as f32])
    }

    /// Inverse-projects the same blended surface used by the GPU and `project`.
    /// Pixels outside the visible geographic surface return `None`.
    pub fn unproject(&self, px: f32, py: f32, width: f32, height: f32) -> Option<(f64, f64)> {
        let scale = self.scale_px(width, height);
        if !scale.is_finite() || scale <= 0.0 || !px.is_finite() || !py.is_finite() {
            return None;
        }
        if self.orbit.active() {
            return perspective::Perspective::new(
                self,
                [width, height],
                perspective::EARTH_RADIUS_M,
            )
            .unproject(px, py);
        }
        let x = (px as f64 - width as f64 * 0.5) / scale;
        let y = -(py as f64 - height as f64 * 0.5) / scale;
        self.unproject_blended(x, y, scale)
    }

    fn unproject_blended(&self, x: f64, y: f64, scale: f64) -> Option<(f64, f64)> {
        let blend = self.globe_blend();
        let phi0 = self.center_lat.to_radians();
        let aspect = phi0.cos().abs().max(0.25);
        if blend <= 0.0 {
            let phi = phi0 + y;
            let lambda = x / aspect;
            return valid_inverse(
                phi,
                lambda.rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI,
            )
            .then(|| {
                (
                    phi.to_degrees(),
                    wrap_lon(self.center_lon + lambda.to_degrees()),
                )
            });
        }
        let globe = orthographic_inverse(x, y, phi0);
        if blend >= 1.0 - 1e-12 {
            return globe.map(|(phi, lambda)| {
                (
                    phi.to_degrees(),
                    wrap_lon(self.center_lon + lambda.to_degrees()),
                )
            });
        }
        // The inverse of a blend is not a blend of its inverses. Solve the two
        // forward equations with their analytic Jacobian, in radians, with a
        // bounded damped Newton iteration. Pure globe/map modes remain analytic.
        let guess = if blend > 0.5 { globe } else { None };
        let (mut phi, mut lambda) = guess.unwrap_or((
            (phi0 + y).clamp(-std::f64::consts::FRAC_PI_2, std::f64::consts::FRAC_PI_2),
            (x / aspect).clamp(-std::f64::consts::PI, std::f64::consts::PI),
        ));
        let (s0, c0) = phi0.sin_cos();
        for _ in 0..32 {
            let (sp, cp) = phi.sin_cos();
            let (sl, cl) = lambda.sin_cos();
            let fx = blend * cp * sl + (1.0 - blend) * aspect * lambda - x;
            let fy = blend * (c0 * sp - s0 * cp * cl) + (1.0 - blend) * (phi - phi0) - y;
            let front = s0 * sp + c0 * cp * cl;
            if fx.hypot(fy) * scale < 0.002 {
                return (valid_inverse(phi, lambda)
                    && (blend <= 0.2 || front >= -0.02 * (1.0 - blend)))
                    .then(|| {
                        (
                            phi.to_degrees(),
                            wrap_lon(self.center_lon + lambda.to_degrees()),
                        )
                    });
            }
            let a = -blend * sp * sl;
            let b = blend * cp * cl + (1.0 - blend) * aspect;
            let c = blend * (c0 * cp + s0 * sp * cl) + (1.0 - blend);
            let d = blend * s0 * cp * sl;
            let determinant = a * d - b * c;
            if determinant.abs() < 1e-14 {
                return None;
            }
            let dp = (d * fx - b * fy) / determinant;
            let dl = (-c * fx + a * fy) / determinant;
            let damping = (0.35 / dp.abs().max(dl.abs()).max(0.35)).min(1.0);
            phi = (phi - dp * damping)
                .clamp(-std::f64::consts::FRAC_PI_2, std::f64::consts::FRAC_PI_2);
            lambda = (lambda - dl * damping).clamp(-std::f64::consts::PI, std::f64::consts::PI);
        }
        None
    }

    /// Pans the camera by screen pixel delta `(dx, dy)`.
    pub fn pan_by(&mut self, dx: f32, dy: f32, width: f32, height: f32) {
        if self.orbit.active() {
            self.pan_perspective_by([dx, dy], [width, height], perspective::EARTH_RADIUS_M);
        } else {
            self.pan_in_geographic_axes(f64::from(dx), f64::from(dy), width, height);
        }
    }

    /// Pans a perspective view, including a nadir view of another body.
    pub fn pan_perspective_by(
        &mut self,
        [dx, dy]: [f32; 2],
        [width, height]: [f32; 2],
        radius_m: f64,
    ) {
        let pose = perspective::Perspective::new(self, [width, height], radius_m);
        if let Some((lat, lon)) = pose.unproject(width * 0.5 - dx, height * 0.5 - dy) {
            self.center_lat = lat.clamp(-85.0, 85.0);
            self.center_lon = wrap_lon(lon);
            return;
        }
        let (sin, cos) = self.orbit.bearing.to_radians().sin_cos();
        let tilt_scale = self.orbit.tilt.to_radians().cos().max(0.2);
        let x = f64::from(dx);
        let y = f64::from(dy) / tilt_scale;
        self.pan_in_geographic_axes(x * cos - y * sin, y * cos + x * sin, width, height);
    }

    fn pan_in_geographic_axes(&mut self, dx: f64, dy: f64, width: f32, height: f32) {
        let scale = self.scale_px(width, height).max(1.0);
        let deg_per_px = (180.0 / std::f64::consts::PI) / scale;
        let cos_c = self.center_lat.to_radians().cos().abs().max(0.25);
        self.center_lon = wrap_lon(self.center_lon - (dx * deg_per_px) / cos_c);
        self.center_lat = (self.center_lat + dy * deg_per_px).clamp(-85.0, 85.0);
    }
}

fn valid_inverse(phi: f64, lambda: f64) -> bool {
    phi.is_finite()
        && lambda.is_finite()
        && phi.abs() <= std::f64::consts::FRAC_PI_2 + 1e-10
        && lambda.abs() <= std::f64::consts::PI + 1e-10
}
fn orthographic_inverse(x: f64, y: f64, phi0: f64) -> Option<(f64, f64)> {
    let r2 = x * x + y * y;
    if r2 > 1.0 {
        return None;
    }
    if r2 < 1e-16 {
        return Some((phi0, 0.0));
    }
    let z = (1.0 - r2).sqrt();
    let (s0, c0) = phi0.sin_cos();
    Some((
        (z * s0 + y * c0).clamp(-1.0, 1.0).asin(),
        x.atan2(c0 * z - y * s0),
    ))
}

pub fn choose_contour_interval_m(span_m: f32, zoom: f64) -> f32 {
    let target = (span_m.max(20.0) / 14.0) / (zoom as f32 / 6.0).clamp(0.6, 2.5);
    for &step in &[10.0_f32, 20.0, 50.0, 100.0, 200.0, 500.0, 1000.0] {
        if target <= step {
            return step;
        }
    }
    1000.0
}

/// Wraps longitude into the canonical half-open `[-180, 180)` interval.
pub fn wrap_lon(lon: f64) -> f64 {
    ((lon + 180.0).rem_euclid(360.0)) - 180.0
}

pub fn wrap_lon_delta(dlon: f64) -> f64 {
    ((dlon + 180.0).rem_euclid(360.0)) - 180.0
}
