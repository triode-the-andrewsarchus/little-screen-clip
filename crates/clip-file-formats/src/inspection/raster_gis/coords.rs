use super::{super::arrays::atlas::BORDERS, AtomicBool, Ordering};
use glam::{DAffine2, DVec2};
use proj4rs::{Proj, transform::transform};

pub struct Location {
    pub native: [f64; 2],
    pub longitude_latitude: Option<[f64; 2]>,
}

pub(super) struct Map {
    world: DAffine2,
    projections: Option<(Proj, Proj)>,
}

impl Map {
    pub fn new([x, a, b, y, c, d]: [f64; 6], epsg: Option<u16>) -> Result<Self, String> {
        let world = DAffine2::from_cols_array(&[a, c, b, d, x, y]);
        if !world.is_finite() || world.matrix2.determinant() == 0. || !world.inverse().is_finite() {
            return Err("Invalid raster geotransform".into());
        }
        let projections = epsg.and_then(|code| {
            Some((
                Proj::from_epsg_code(code).ok()?,
                Proj::from_epsg_code(4326).ok()?,
            ))
        });
        Ok(Self { world, projections })
    }

    pub fn bounds(&self, [w, h]: [u32; 2]) -> [f64; 4] {
        let (w, h) = (f64::from(w), f64::from(h));
        let mut low = DVec2::splat(f64::INFINITY);
        let mut high = -low;
        for p in [[0., 0.], [w, 0.], [0., h], [w, h]] {
            let xy = self.world.transform_point2(DVec2::from_array(p));
            low = low.min(xy);
            high = high.max(xy);
        }
        [low.x, low.y, high.x, high.y]
    }

    pub fn location(&self, pixel: [f64; 2]) -> Location {
        let xy = self.world.transform_point2(DVec2::from_array(pixel));
        let longitude_latitude = self.projections.as_ref().and_then(|(local, earth)| {
            let mut p = if local.is_latlong() {
                (xy.x.to_radians(), xy.y.to_radians())
            } else {
                (xy.x, xy.y)
            };
            transform(local, earth, &mut p).ok()?;
            let lat = p.1.to_degrees();
            let lon = (p.0.to_degrees() + 180.).rem_euclid(360.) - 180.;
            (lon.is_finite() && lat.abs() <= 90.).then_some([lon, lat])
        });
        Location {
            native: xy.to_array(),
            longitude_latitude,
        }
    }

    pub fn outlines(&self, size: [u32; 2], cancel: &AtomicBool) -> Vec<[[f32; 2]; 2]> {
        let Some((native, earth)) = self.projections.as_ref() else {
            return vec![];
        };
        let size = DVec2::from_array(size.map(f64::from));
        let center = self.world.transform_point2(size * 0.5).x;
        let pixel = self.world.inverse();
        let uv = |xy: DVec2| {
            let mut p = (xy.x.to_radians(), xy.y.to_radians());
            transform(earth, native, &mut p).ok()?;
            let loc = if native.is_latlong() {
                let lon = p.0.to_degrees();
                DVec2::new(
                    lon + 360. * ((center - lon) / 360.).round(),
                    p.1.to_degrees(),
                )
            } else {
                DVec2::new(p.0, p.1)
            };
            let v = pixel.transform_point2(loc) / size;
            v.is_finite().then_some(v)
        };
        let mut segments = vec![];
        for arc in BORDERS.iter() {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let mut last = None;
            for point in arc.iter().copied().map(uv) {
                if let (Some(a), Some(b)) = (last, point)
                    && visible(a, b)
                {
                    segments.push([a.as_vec2().to_array(), b.as_vec2().to_array()]);
                }
                last = point;
            }
        }
        segments
    }
}

fn visible(a: DVec2, b: DVec2) -> bool {
    // Cull linework entirely outside the raster and antimeridian jumps.
    a.min(b).max_element() <= 1.
        && a.max(b).min_element() >= 0.
        && (a - b).abs().max_element() < 0.65
}
