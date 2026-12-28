//! Convert PDS shape tables to east-positive, cell-centred radial heights.
//! A single radius per direction retains limb relief but cannot show overhangs.
use super::super::{Id, body};
use super::{Grid, Relief};

const SHAPE_WIDTH: i32 = 192;
const SHAPE_HEIGHT: i32 = SHAPE_WIDTH / 2;
struct RadialGrid(Vec<[f64; 2]>);
impl RadialGrid {
    fn accumulate(&mut self, x: f64, y: f64, z: f64, r: f64, radius: f64, reach: f64) {
        let angle = std::f64::consts::PI / f64::from(SHAPE_HEIGHT);
        let lon = y.atan2(x) / angle - 0.5;
        let lat = (z / r).acos() / angle - 0.5;
        let scale = (x.hypot(y) / r).max(0.025);
        let span = (reach / scale).ceil() as i32;
        let rows = reach.ceil() as i32;
        for j in
            (lat.round() as i32 - rows).max(0)..=(lat.round() as i32 + rows).min(SHAPE_HEIGHT - 1)
        {
            let dy = lat - f64::from(j);
            for i in (lon.round() as i32 - span)..=(lon.round() as i32 + span) {
                let dx = (lon - f64::from(i)) * scale;
                let weight = (1. - (dx * dx + dy * dy) / (reach * reach))
                    .max(0.)
                    .powi(if reach > 2. { 12 } else { 5 });
                let s = &mut self.0[(j * SHAPE_WIDTH + i.rem_euclid(SHAPE_WIDTH)) as usize];
                s[0] += weight * (r - radius) * 1000.;
                s[1] += weight;
            }
        }
    }
}

impl Relief {
    pub(in super::super) fn moon(id: Id, data: &[u8]) -> Option<Self> {
        let text = std::str::from_utf8(data).ok()?;
        let radius = body(id)?.radius?;
        let heights = if id == 402 {
            deimos(text, radius)?
        } else {
            vertices(text, radius)?
        };
        let peak = heights.iter().copied().fold(0., f64::max);
        let unit = if heights.iter().any(|h| h.abs() > 32767.) {
            2.
        } else {
            1.
        };
        if peak <= 0.
            || heights
                .iter()
                .any(|h| !h.is_finite() || h.abs() > 32767. * unit)
        {
            return None;
        }
        let pixels: Vec<_> = heights
            .into_iter()
            .flat_map(|h| ((h / unit).round() as i16).to_ne_bytes())
            .collect();
        Some(Self {
            global: Grid {
                size: [SHAPE_WIDTH, SHAPE_HEIGHT],
                pixels: pixels.into(),
                origin: None,
            },
            detail: None,
            scale: 1.,
            color: false,
            contours: false,
            shape_m: Some([peak as f32 + 2., unit as f32]),
        })
    }
}

fn triple(fields: &mut std::str::SplitAsciiWhitespace<'_>) -> Option<[f64; 3]> {
    let mut next = || fields.next()?.parse().ok();
    Some([next()?, next()?, next()?])
}

// Thomas 1993 includes both 0 and 360 west. Validate row order and
// interpolate between the actual node locations, including both poles.
fn deimos(text: &str, radius: f64) -> Option<Vec<f64>> {
    let mut fields = text.split_ascii_whitespace();
    let mut nodes = [[0.; 73]; 37];
    for (j, row) in nodes.iter_mut().enumerate() {
        for (i, cell) in row.iter_mut().enumerate() {
            let [lat, west, r] = triple(&mut fields)?;
            if lat != (j as f64 * 5. - 90.) || west != i as f64 * 5. || !(3.0..=10.).contains(&r) {
                return None;
            }
            *cell = (r - radius) * 1000.;
        }
    }
    if fields.next().is_some() {
        return None;
    }
    let mut heights = Vec::with_capacity((SHAPE_WIDTH * SHAPE_HEIGHT) as usize);
    for j in 0..SHAPE_HEIGHT {
        let y = 36. * (1. - (f64::from(j) + 0.5) / f64::from(SHAPE_HEIGHT));
        for i in 0..SHAPE_WIDTH {
            let x = 72. * (1. - (f64::from(i) + 0.5) / f64::from(SHAPE_WIDTH));
            let line = |row: usize| {
                let col = x as usize;
                nodes[row][col] * (1. - x.fract()) + nodes[row][col + 1] * x.fract()
            };
            heights.push(line(y as usize) * (1. - y.fract()) + line(y as usize + 1) * y.fract());
        }
    }
    Some(heights)
}

// ICQ starts with the subdivision count of each cube face. Cassini
// plates specify both counts and describe a closed triangular surface.
fn model_counts(fields: &mut std::str::SplitAsciiWhitespace<'_>) -> Option<(usize, usize)> {
    match fields.next()?.parse::<usize>().ok()? {
        64 => Some((6 * 65 * 65, 0)),
        points @ 13000..15000 => {
            let faces = fields.next()?.parse::<usize>().ok()?;
            (faces == 2 * points - 4).then_some((points, faces))
        }
        _ => None,
    }
}

fn vertices(text: &str, radius: f64) -> Option<Vec<f64>> {
    let mut fields = text.split_ascii_whitespace();
    let (points, faces) = model_counts(&mut fields)?;
    // Widen support for the sparser plate models.
    let reach = if faces == 0 { 2. } else { 3.8 };
    let mut grid = RadialGrid(vec![[0., 0.]; (SHAPE_WIDTH * SHAPE_HEIGHT) as usize]);
    for _ in 0..points {
        let [x, y, z] = triple(&mut fields)?;
        let r = x.hypot(y).hypot(z);
        if !(0.35..1.9).contains(&(r / radius)) {
            return None;
        }
        grid.accumulate(x, y, z, r, radius, reach);
    }
    for _ in 0..3 * faces {
        if fields.next()?.parse::<usize>().ok()? >= points {
            return None;
        }
    }
    if fields.next().is_some() {
        return None;
    }
    grid.0
        .into_iter()
        .map(|[sum, w]| (w > 0.).then(|| sum / w))
        .collect()
}
