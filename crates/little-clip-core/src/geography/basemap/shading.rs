//! Basemap styles and elevation color ramps.

/// Terrain / basemap shading mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BasemapStyle {
    /// Natural Earth II / collapsed land-cover palette with flat ocean and DEM hillshade.
    #[default]
    Natural,
    /// Classic Natural Earth-style hypsometric elevation tints + DEM hillshade.
    Hypsometric,
    /// High-contrast 500 m cyclic lightness + rotating hue elevation bands (mrgris.com/projects/oilslick).
    Oilslick,
    /// Neutral monochrome shaded relief from DEM slopes.
    Hillshade,
}

/// Classic Natural Earth-style hypsometric elevation tint ramp modulated by DEM hillshade.
pub fn hypsometric_color(elevation_m: f32, hillshade: f32) -> [u8; 3] {
    if elevation_m <= 0.0 {
        return [26, 62, 108];
    }
    const STOPS: &[(f32, [f32; 3])] = &[
        (0.0, [96.0, 146.0, 88.0]),
        (250.0, [148.0, 174.0, 108.0]),
        (700.0, [204.0, 194.0, 132.0]),
        (1400.0, [194.0, 146.0, 96.0]),
        (2400.0, [168.0, 114.0, 88.0]),
        (3800.0, [196.0, 184.0, 178.0]),
        (5200.0, [240.0, 244.0, 248.0]),
    ];
    let mut base = STOPS[STOPS.len() - 1].1;
    for pair in STOPS.windows(2) {
        if elevation_m <= pair[1].0 {
            let t = ((elevation_m - pair[0].0) / (pair[1].0 - pair[0].0)).clamp(0.0, 1.0);
            base = [
                pair[0].1[0] + (pair[1].1[0] - pair[0].1[0]) * t,
                pair[0].1[1] + (pair[1].1[1] - pair[0].1[1]) * t,
                pair[0].1[2] + (pair[1].1[2] - pair[0].1[2]) * t,
            ];
            break;
        }
    }
    let shade = 0.64 + 0.36 * hillshade.clamp(0.0, 1.0);
    [
        (base[0] * shade).clamp(0.0, 255.0) as u8,
        (base[1] * shade).clamp(0.0, 255.0) as u8,
        (base[2] * shade).clamp(0.0, 255.0) as u8,
    ]
}

/// Maps elevation in meters and DEM hillshade (`0..=1`) to the `mrgris.com/projects/oilslick`
/// high-contrast cyclic color palette:
/// - Oceans (`<= 0.0 m`) are rendered flat slate-blue for a sharp sea-level discontinuity.
/// - Land cycles lightness `black -> white -> black` every `500 m` while rotating hue continuously.
pub fn oilslick_color(elevation_m: f32, hillshade: f32) -> [u8; 3] {
    if elevation_m <= 0.0 {
        return [0, 0, 0];
    }
    // 500 m cyclic lightness zig-zag
    let phase = (elevation_m / 500.0).rem_euclid(1.0);
    let zigzag = 1.0 - (2.0 * phase - 1.0).abs();
    let lightness = 0.14 + 0.76 * zigzag;

    // Continuous hue rotation starting at warm orange (~24°) right above sea level
    // for strong orange/blue coastline discontinuity.
    let hue = (24.0 + (elevation_m / 1850.0) * 360.0).rem_euclid(360.0);
    let sat = 0.86_f32;
    let [r, g, b] = hsl_to_rgb(hue, sat, lightness);
    let shade = 0.66 + 0.34 * hillshade.clamp(0.0, 1.0);
    [
        (r * shade * 255.0).clamp(0.0, 255.0) as u8,
        (g * shade * 255.0).clamp(0.0, 255.0) as u8,
        (b * shade * 255.0).clamp(0.0, 255.0) as u8,
    ]
}

fn hsl_to_rgb(h_deg: f32, s: f32, l: f32) -> [f32; 3] {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let h = h_deg / 60.0;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r1, g1, b1) = if h < 1.0 {
        (c, x, 0.0)
    } else if h < 2.0 {
        (x, c, 0.0)
    } else if h < 3.0 {
        (0.0, c, x)
    } else if h < 4.0 {
        (0.0, x, c)
    } else if h < 5.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    let m = l - c * 0.5;
    [r1 + m, g1 + m, b1 + m]
}
