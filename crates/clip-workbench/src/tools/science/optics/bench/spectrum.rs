//! Direct emission & absorption/transmission spectrum model (380–780 nm @ 10 nm),
//! CIE 1931 2° colorimetry, and Hunt-Pointer-Estevez human L/M/S cone sensitivity curves.
use super::{Part, light, view};
use egui::{
    Align2, Color32, FontId, Pos2, Rect, Sense, Shape, Stroke, Ui,
    ecolor::gamma_u8_from_linear_f32, pos2, vec2,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::sync::OnceLock;

pub(super) const BINS: usize = 41;
pub(super) const MIN_NM: f64 = 380.0;
pub(super) const MAX_NM: f64 = 780.0;
pub(super) const STEP_NM: f64 = 10.0;

#[inline]
pub(super) fn bin_nm(i: usize) -> f64 {
    MIN_NM + STEP_NM * i as f64
}

/// CIE 1931 2° standard observer color-matching functions (380..=780 nm, 10 nm step).
const CIE_XYZ: [[f64; 3]; BINS] = [
    [0.0014, 0.0000, 0.0065], // 380
    [0.0042, 0.0001, 0.0201], // 390
    [0.0143, 0.0004, 0.0679], // 400
    [0.0435, 0.0012, 0.2074], // 410
    [0.1344, 0.0040, 0.6456], // 420
    [0.2839, 0.0116, 1.3856], // 430
    [0.3483, 0.0230, 1.7471], // 440
    [0.3362, 0.0380, 1.7721], // 450
    [0.2908, 0.0600, 1.6692], // 460
    [0.1954, 0.0910, 1.2876], // 470
    [0.0956, 0.1390, 0.8130], // 480
    [0.0320, 0.2080, 0.4652], // 490
    [0.0049, 0.3230, 0.2720], // 500
    [0.0093, 0.5030, 0.1582], // 510
    [0.0633, 0.7100, 0.0782], // 520
    [0.1655, 0.8620, 0.0422], // 530
    [0.2904, 0.9540, 0.0203], // 540
    [0.4334, 0.9950, 0.0087], // 550
    [0.5945, 0.9950, 0.0039], // 560
    [0.7621, 0.9520, 0.0021], // 570
    [0.9163, 0.8700, 0.0017], // 580
    [1.0263, 0.7570, 0.0011], // 590
    [1.0622, 0.6310, 0.0008], // 600
    [1.0026, 0.5030, 0.0003], // 610
    [0.8544, 0.3810, 0.0002], // 620
    [0.6424, 0.2650, 0.0000], // 630
    [0.4479, 0.1750, 0.0000], // 640
    [0.2835, 0.1070, 0.0000], // 650
    [0.1649, 0.0610, 0.0000], // 660
    [0.0874, 0.0320, 0.0000], // 670
    [0.0468, 0.0170, 0.0000], // 680
    [0.0227, 0.0082, 0.0000], // 690
    [0.0114, 0.0041, 0.0000], // 700
    [0.0058, 0.0021, 0.0000], // 710
    [0.0029, 0.0010, 0.0000], // 720
    [0.0014, 0.0005, 0.0000], // 730
    [0.0007, 0.0002, 0.0000], // 740
    [0.0003, 0.0001, 0.0000], // 750
    [0.0002, 0.0001, 0.0000], // 760
    [0.0001, 0.0000, 0.0000], // 770
    [0.0000, 0.0000, 0.0000], // 780
];

fn interpolate_xyz(nm: f64) -> [f64; 3] {
    let t = ((nm - MIN_NM) / STEP_NM).clamp(0.0, (BINS - 1) as f64);
    let k = (t as usize).min(BINS - 2);
    let f = t - k as f64;
    std::array::from_fn(|c| CIE_XYZ[k][c] + f * (CIE_XYZ[k + 1][c] - CIE_XYZ[k][c]))
}

#[inline]
fn xyz_to_raw_linear_rgb([x, y, z]: [f64; 3]) -> [f64; 3] {
    [
        3.2406 * x - 1.5372 * y - 0.4986 * z,
        -0.9689 * x + 1.8758 * y + 0.0415 * z,
        0.0557 * x - 0.2040 * y + 1.0570 * z,
    ]
}

/// Normalized human L, M, S cone spectral sensitivity curves across 380..=780 nm (Hunt-Pointer-Estevez).
pub(super) fn cone_table() -> &'static [[f64; 3]; BINS] {
    static CONES: OnceLock<[[f64; 3]; BINS]> = OnceLock::new();
    CONES.get_or_init(|| {
        let mut raw = [[0.0_f64; 3]; BINS];
        let mut peaks = [1e-12_f64; 3];
        for (i, &[x, y, z]) in CIE_XYZ.iter().enumerate() {
            let lms = [
                (0.38971 * x + 0.68898 * y - 0.07868 * z).max(0.0),
                (-0.22981 * x + 1.18340 * y + 0.04641 * z).max(0.0),
                z.max(0.0),
            ];
            raw[i] = lms;
            for c in 0..3 {
                peaks[c] = peaks[c].max(lms[c]);
            }
        }
        for row in &mut raw {
            for c in 0..3 {
                row[c] /= peaks[c];
            }
        }
        raw
    })
}

/// Interpolated `[L, M, S]` human cone sensitivities (`0.0..=1.0`) at wavelength `nm`.
pub(super) fn cone_sensitivities(nm: f64) -> [f64; 3] {
    let table = cone_table();
    let t = ((nm - MIN_NM) / STEP_NM).clamp(0.0, (BINS - 1) as f64);
    let k = (t as usize).min(BINS - 2);
    let f = t - k as f64;
    std::array::from_fn(|c| table[k][c] + f * (table[k + 1][c] - table[k][c]))
}

#[derive(Clone, Copy, Debug)]
pub(super) struct SpectralBand {
    pub nm: f64,
    pub rgb: [f32; 3],
    pub lum: f64,
}

/// Visible spectral integration bands (`400..=700 nm`, 10 nm step = 31 bands).
/// Normalized so a flat `1.0` spectrum integrates to exact `[1.0, 1.0, 1.0]` linear RGB and `lum = 3.0`.
pub(super) fn integration_bands() -> &'static [SpectralBand] {
    static BANDS: OnceLock<Vec<SpectralBand>> = OnceLock::new();
    BANDS.get_or_init(|| {
        let start = 2usize; // 400 nm
        let end = 32usize; // 700 nm
        let mut raw_rgb = Vec::with_capacity(end - start + 1);
        let mut raw_lum = Vec::with_capacity(end - start + 1);
        let mut white = [0.0_f64; 3];
        let mut lum_sum = 0.0_f64;
        for (i, &xyz) in CIE_XYZ.iter().enumerate().take(end + 1).skip(start) {
            let rgb = xyz_to_raw_linear_rgb(xyz);
            for c in 0..3 {
                white[c] += rgb[c];
            }
            lum_sum += xyz[1];
            raw_rgb.push((bin_nm(i), rgb));
            raw_lum.push(xyz[1]);
        }
        raw_rgb
            .into_iter()
            .zip(raw_lum)
            .map(|((nm, rgb), y)| SpectralBand {
                nm,
                rgb: std::array::from_fn(|c| (rgb[c] / white[c]) as f32),
                lum: y * 3.0 / lum_sum.max(1e-12),
            })
            .collect()
    })
}

/// Midpoint quadrature on each 10 nm interval. Interpolate the response
/// functions, but trace the actual direction at every refined wavelength.
pub(super) fn resolved_bands(divisions: usize) -> &'static [SpectralBand] {
    static BANDS: [OnceLock<Vec<SpectralBand>>; 41] = [const { OnceLock::new() }; 41];
    if divisions <= 1 {
        return integration_bands();
    }
    BANDS[divisions].get_or_init(|| {
        let count = 30 * divisions;
        let mut white = [0.; 3];
        let mut lum = 0.;
        let mut bands = Vec::with_capacity(count);
        for i in 0..count {
            let nm = 400. + (i as f64 + 0.5) * 10. / divisions as f64;
            let xyz = interpolate_xyz(nm);
            let rgb = xyz_to_raw_linear_rgb(xyz);
            for c in 0..3 {
                white[c] += rgb[c];
            }
            lum += xyz[1];
            bands.push(SpectralBand {
                nm,
                rgb: rgb.map(|v| v as f32),
                lum: xyz[1],
            });
        }
        for b in &mut bands {
            b.rgb = std::array::from_fn(|c| (f64::from(b.rgb[c]) / white[c]) as f32);
            b.lum *= 3. / lum;
        }
        bands
    })
}

/// Convert a monochromatic wavelength (`nm`) to a displayable sRGB ray/spectrum color.
pub(super) fn wavelength_to_srgb(nm: f64) -> Color32 {
    let xyz = interpolate_xyz(nm);
    let raw = xyz_to_raw_linear_rgb(xyz);
    let mut lin = [
        raw[0].max(0.0) as f32,
        raw[1].max(0.0) as f32,
        raw[2].max(0.0) as f32,
    ];
    let peak = lin[0].max(lin[1]).max(lin[2]);
    if peak <= 1e-6 {
        // Gentle fallback deep-violet / deep-red edge hint inside 380..=780 nm.
        return if nm < 420.0 {
            let f = ((nm - 380.0) / 40.0).clamp(0.15, 1.0) as f32;
            Color32::from_rgb((95.0 * f) as u8, 0, (170.0 * f) as u8)
        } else if nm > 680.0 {
            let f = (1.0 - (nm - 680.0) / 100.0).clamp(0.15, 1.0) as f32;
            Color32::from_rgb((185.0 * f) as u8, 0, 0)
        } else {
            Color32::BLACK
        };
    }
    for v in &mut lin {
        *v /= peak;
    }
    let edge = if nm < 415.0 {
        (0.30 + 0.70 * ((nm - 380.0) / 35.0).clamp(0.0, 1.0)) as f32
    } else if nm > 680.0 {
        (0.30 + 0.70 * (1.0 - (nm - 680.0) / 100.0).clamp(0.0, 1.0)) as f32
    } else {
        1.0
    };
    let [r, g, b] = lin.map(|c| gamma_u8_from_linear_f32((c * edge).clamp(0.0, 1.0)));
    Color32::from_rgb(r, g, b)
}

/// Non-negative CIE linear RGB across 400..=700 nm, normalized so equal-power white integrates to `[1, 1, 1]`.
pub(super) fn glow_spectral_rgb(nm: f64) -> [f32; 3] {
    static TABLE: OnceLock<Vec<[f32; 3]>> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let mut rows: Vec<[f32; 3]> = resolved_bands(4)
            .iter()
            .map(|b| b.rgb.map(|v| v.max(0.0)))
            .collect();
        let n = rows.len().max(1) as f64;
        let mut mean = [0.0_f64; 3];
        for r in &rows {
            for c in 0..3 {
                mean[c] += f64::from(r[c]) / n;
            }
        }
        for r in &mut rows {
            for c in 0..3 {
                r[c] = (f64::from(r[c]) / mean[c].max(1e-9)) as f32;
            }
        }
        rows
    });
    let t = ((nm - 400.0) / 2.5).clamp(0.0, (table.len() - 1) as f64);
    let k = (t as usize).min(table.len() - 2);
    let f = (t - k as f64) as f32;
    std::array::from_fn(|c| table[k][c] + f * (table[k + 1][c] - table[k][c]))
}

pub(super) fn uses_spectral(scene: &[Part]) -> bool {
    scene.iter().any(|p| {
        !p.muted && (p.light.spectral || p.light.curve != super::imaging::Curve::default())
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct SpectralCurve(pub [f64; BINS]);

impl Default for SpectralCurve {
    fn default() -> Self {
        Self([1.0; BINS])
    }
}

impl Serialize for SpectralCurve {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.as_slice().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for SpectralCurve {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let vec = Vec::<f64>::deserialize(deserializer)?;
        if vec.len() == BINS {
            let mut arr = [1.0; BINS];
            arr.copy_from_slice(&vec);
            return Ok(Self(arr));
        }
        if vec.len() == 9 {
            let mut arr = [1.0; BINS];
            for (i, slot) in arr.iter_mut().enumerate() {
                let nm = bin_nm(i);
                let t = ((nm - 380.0) / 50.0).clamp(0.0, 8.0);
                let k = (t as usize).min(7);
                *slot = vec[k] + (t - k as f64) * (vec[k + 1] - vec[k]);
            }
            return Ok(Self(arr));
        }
        Err(serde::de::Error::invalid_length(
            vec.len(),
            &"41 or 9 spectral bins",
        ))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SpectrumRole {
    Emission,
    Transmission,
}

fn gaussian(nm: f64, center: f64, sigma: f64) -> f64 {
    let z = (nm - center) / sigma;
    (-0.5 * z * z).exp()
}

fn normalize_peak(mut bins: [f64; BINS]) -> [f64; BINS] {
    let peak = bins.iter().copied().fold(0.0_f64, f64::max);
    if peak > 1e-12 {
        for v in &mut bins {
            *v = (*v / peak).clamp(0.0, 1.0);
        }
    }
    bins
}

/// Solve `A * x = b` for 3×3 matrix via Gaussian elimination with partial pivoting.
fn solve_3x3(mut a: [[f64; 3]; 3], mut b: [f64; 3]) -> Option<[f64; 3]> {
    for col in 0..3 {
        let (piv, _) = (col..3)
            .map(|r| (r, a[r][col].abs()))
            .max_by(|x, y| x.1.total_cmp(&y.1))?;
        if a[piv][col].abs() < 1e-12 {
            return None;
        }
        a.swap(col, piv);
        b.swap(col, piv);
        let inv = 1.0 / a[col][col];
        for x in &mut a[col][col..] {
            *x *= inv;
        }
        let pivot = a[col];
        b[col] *= inv;
        for r in 0..3 {
            if r == col {
                continue;
            }
            let f = a[r][col];
            for (x, &y) in a[r][col..].iter_mut().zip(&pivot[col..]) {
                *x -= f * y;
            }
            b[r] -= f * b[col];
        }
    }
    Some(b)
}

/// Combine 3 spectral basis shapes with non-negative weights so their human CIE integral is neutral white.
fn white_balanced_triad(peaks: [(f64, f64); 3]) -> SpectralCurve {
    let bands = integration_bands();
    let basis: [[f64; BINS]; 3] = std::array::from_fn(|k| {
        std::array::from_fn(|i| gaussian(bin_nm(i), peaks[k].0, peaks[k].1))
    });
    let mut mat = [[0.0_f64; 3]; 3];
    for (k, shape) in basis.iter().enumerate() {
        for band in bands {
            let t = ((band.nm - MIN_NM) / STEP_NM).round() as usize;
            let val = shape[t.min(BINS - 1)];
            for (row, v) in mat.iter_mut().zip(band.rgb) {
                row[k] += val * f64::from(v);
            }
        }
    }
    let weights = solve_3x3(mat, [1.0, 1.0, 1.0]).unwrap_or([1.0; 3]);
    let mut out = [0.0_f64; BINS];
    for i in 0..BINS {
        out[i] = (0..3)
            .map(|k| weights[k].max(0.0) * basis[k][i])
            .sum::<f64>();
    }
    SpectralCurve(normalize_peak(out))
}

fn blackbody_bins(kelvin: f64) -> [f64; BINS] {
    let bins = std::array::from_fn(|i| {
        let nm = bin_nm(i);
        // Planck spectral radiance proportionality factor 1 / (λ^5 * (exp(c2 / (λ T)) - 1))
        let lam_um = nm * 1e-3;
        1.0 / (lam_um.powi(5) * (1.4387769e7 / (nm * kelvin)).exp_m1())
    });
    normalize_peak(bins)
}

fn paint_cones(p: &egui::Painter, graph: egui::Rect) {
    let cones = cone_table();
    let specs = [
        (2, "S", 442.0_f64, Color32::from_rgb(80, 155, 255)),
        (1, "M", 543.0_f64, Color32::from_rgb(70, 215, 115)),
        (0, "L", 570.0_f64, Color32::from_rgb(255, 100, 90)),
    ];
    for (ch, label, peak_nm, col) in specs {
        let mut pts = Vec::with_capacity(BINS);
        for (i, row) in cones.iter().enumerate() {
            pts.push(graph.lerp_inside(egui::vec2(
                i as f32 / (BINS - 1) as f32,
                1. - row[ch] as f32,
            )));
        }
        let mut fill = egui::Mesh::default();
        let tint = col.gamma_multiply(0.07);
        for (i, &point) in pts.iter().enumerate() {
            fill.colored_vertex(point, tint);
            fill.colored_vertex(pos2(point.x, graph.bottom()), tint);
            if i > 0 {
                let k = 2 * i as u32;
                fill.add_triangle(k - 2, k - 1, k);
                fill.add_triangle(k, k - 1, k + 1);
            }
        }
        p.add(fill);
        p.add(Shape::line(pts, (1.4, col.gamma_multiply(0.85))));
        let label_x =
            graph.left() + graph.width() * ((peak_nm - MIN_NM) / (MAX_NM - MIN_NM)) as f32;
        p.text(
            pos2(label_x, graph.top() + 2.0),
            Align2::CENTER_TOP,
            label,
            FontId::proportional(9.5),
            col,
        );
    }
}

impl SpectralCurve {
    pub fn is_default(&self) -> bool {
        self.0 == [1.0; BINS]
    }

    pub fn valid(&self) -> bool {
        self.0
            .iter()
            .all(|v| v.is_finite() && (0.0..=1.0).contains(v))
    }

    pub fn at(&self, nm: f64) -> f64 {
        let t = ((nm - MIN_NM) / STEP_NM).clamp(0.0, (BINS - 1) as f64);
        let k = (t as usize).min(BINS - 2);
        (self.0[k] + (t - k as f64) * (self.0[k + 1] - self.0[k])).clamp(0.0, 1.0)
    }

    pub fn from_rgb_tint(tint: [u8; 3]) -> Self {
        Self(std::array::from_fn(|i| {
            light::tint_at(tint, bin_nm(i)).clamp(0.0, 1.0)
        }))
    }

    // --- Emission presets ---
    pub fn flat() -> Self {
        Self::default()
    }

    pub fn daylight_d65() -> Self {
        // Smooth daylight approximation peaking around 460 nm with a gradual atmospheric IR tail.
        let bb = blackbody_bins(6500.0);
        let bins = std::array::from_fn(|i| {
            let nm = bin_nm(i);
            let o2 = 1.0 - 0.12 * gaussian(nm, 760.0, 7.0);
            let h2o = 1.0 - 0.08 * gaussian(nm, 690.0, 10.0);
            let uv = (1.0 - 0.38 * gaussian(nm, 380.0, 20.0)).max(0.35);
            bb[i] * o2 * h2o * uv
        });
        Self(normalize_peak(bins))
    }

    pub fn tungsten() -> Self {
        Self(blackbody_bins(2856.0))
    }

    /// Cheap RGB LED that mixes 3 narrow primary spikes (blue/green/red) to appear white to humans.
    pub fn rgb_led() -> Self {
        white_balanced_triad([(622.0, 11.0), (528.0, 12.0), (455.0, 11.0)])
    }

    /// Typical white LED: 450 nm blue GaN pump + broad YAG yellow-green phosphor hump.
    pub fn phosphor_led() -> Self {
        let bands = integration_bands();
        let blue_shape = |nm: f64| gaussian(nm, 452.0, 10.0);
        let phos_shape = |nm: f64| {
            if nm > 565.5 {
                gaussian(nm, 565.5, 56.0)
            } else {
                gaussian(nm, 565.5, 42.0)
            }
        };
        let mut b_rgb = [0.0_f64; 3];
        let mut p_rgb = [0.0_f64; 3];
        for band in bands {
            let bw = blue_shape(band.nm);
            let pw = phos_shape(band.nm);
            for c in 0..3 {
                b_rgb[c] += bw * f64::from(band.rgb[c]);
                p_rgb[c] += pw * f64::from(band.rgb[c]);
            }
        }
        // Choose blue weight so overall perceived brightness in B matches avg(R, G) of phosphor+blue.
        let num = 0.5 * (p_rgb[0] + p_rgb[1]) - p_rgb[2];
        let den = b_rgb[2] - 0.5 * (b_rgb[0] + b_rgb[1]);
        let blue_gain = if den.abs() > 1e-6 {
            (num / den).clamp(0.2, 2.5)
        } else {
            1.0
        };
        let bins = std::array::from_fn(|i| {
            let nm = bin_nm(i);
            blue_gain * blue_shape(nm) + phos_shape(nm)
        });
        Self(normalize_peak(bins))
    }

    pub fn fluorescent() -> Self {
        white_balanced_triad([(611.0, 8.0), (546.0, 8.0), (436.0, 8.0)])
    }

    pub fn sodium_589() -> Self {
        Self(normalize_peak(std::array::from_fn(|i| {
            gaussian(bin_nm(i), 589.0, 8.0)
        })))
    }

    pub fn laser_532() -> Self {
        Self(normalize_peak(std::array::from_fn(|i| {
            gaussian(bin_nm(i), 532.0, 7.0)
        })))
    }

    // --- Absorption / Transmission presets ---
    pub fn warm_amber() -> Self {
        Self(std::array::from_fn(|i| {
            let t = ((bin_nm(i) - 430.0) / 230.0).clamp(0.0, 1.0);
            (0.12 + 0.88 * t * t * (3.0 - 2.0 * t)).clamp(0.0, 1.0)
        }))
    }

    pub fn cool_blue() -> Self {
        Self(std::array::from_fn(|i| {
            let t = ((660.0 - bin_nm(i)) / 220.0).clamp(0.0, 1.0);
            (0.14 + 0.86 * t * t * (3.0 - 2.0 * t)).clamp(0.0, 1.0)
        }))
    }

    pub fn bandpass_550() -> Self {
        Self(std::array::from_fn(|i| gaussian(bin_nm(i), 550.0, 22.0)))
    }

    pub fn sodium_pass_589() -> Self {
        Self(std::array::from_fn(|i| gaussian(bin_nm(i), 589.0, 14.0)))
    }

    pub fn sodium_notch_589() -> Self {
        Self(std::array::from_fn(|i| {
            (1.0 - 0.96 * gaussian(bin_nm(i), 589.0, 12.0)).clamp(0.0, 1.0)
        }))
    }

    /// Rare-earth didymium / neodymium glass with classic sharp multi-band absorption notches.
    pub fn didymium() -> Self {
        Self(std::array::from_fn(|i| {
            let nm = bin_nm(i);
            let t = 0.96
                * (1.0 - 0.45 * gaussian(nm, 442.0, 8.0))
                * (1.0 - 0.58 * gaussian(nm, 524.0, 10.0))
                * (1.0 - 0.95 * gaussian(nm, 585.0, 12.0))
                * (1.0 - 0.65 * gaussian(nm, 740.0, 14.0));
            t.clamp(0.0, 1.0)
        }))
    }

    pub fn uv_ir_cut() -> Self {
        Self(std::array::from_fn(|i| {
            let nm = bin_nm(i);
            let lo = 1.0 / (1.0 + (-(nm - 410.0) / 8.0).exp());
            let hi = 1.0 / (1.0 + ((nm - 685.0) / 10.0).exp());
            (lo * hi).clamp(0.0, 1.0)
        }))
    }

    pub fn longpass_580() -> Self {
        Self(std::array::from_fn(|i| {
            let nm = bin_nm(i);
            (1.0 / (1.0 + (-(nm - 575.0) / 10.0).exp())).clamp(0.0, 1.0)
        }))
    }

    /// Relative human `[L, M, S]` cone excitation normalized against equal-energy white `[1.0; 3]`.
    pub fn cone_response(&self) -> [f64; 3] {
        let cones = cone_table();
        let mut resp = [0.0_f64; 3];
        let mut white = [0.0_f64; 3];
        for (sample, cone) in self.0.iter().zip(cones) {
            for c in 0..3 {
                resp[c] += sample * cone[c];
                white[c] += cone[c];
            }
        }
        std::array::from_fn(|c| (resp[c] / white[c].max(1e-12)).clamp(0.0, 1.0))
    }

    /// Linear sRGB triplet integrated over visible bands (`[1.0, 1.0, 1.0]` for flat spectrum).
    pub fn linear_rgb(&self) -> [f32; 3] {
        let mut out = [0.0_f32; 3];
        for band in integration_bands() {
            let w = self.at(band.nm) as f32;
            for (channel, weight) in out.iter_mut().zip(band.rgb) {
                *channel += w * weight;
            }
        }
        out.map(|v| v.max(0.0))
    }

    /// Perceived sRGB color under CIE 1931 / human cones.
    /// If `normalize_brightness`, peaks scale up to preserve vivid chromaticity for narrow emitters.
    pub fn perceived_srgb(&self, normalize_brightness: bool) -> [u8; 3] {
        let mut rgb = self.linear_rgb();
        let max_ch = rgb[0].max(rgb[1]).max(rgb[2]);
        if (normalize_brightness && max_ch > 1e-4) || max_ch > 1.0 {
            for c in &mut rgb {
                *c /= max_ch;
            }
        }
        rgb.map(|c| gamma_u8_from_linear_f32(c.clamp(0.0, 1.0)))
    }

    fn smooth_once(&mut self) {
        let prev = self.0;
        for i in 1..(BINS - 1) {
            self.0[i] = (0.25 * prev[i - 1] + 0.5 * prev[i] + 0.25 * prev[i + 1]).clamp(0.0, 1.0);
        }
    }

    fn invert(&mut self) {
        for v in &mut self.0 {
            *v = (1.0 - *v).clamp(0.0, 1.0);
        }
    }

    pub fn editor(&mut self, ui: &mut Ui, role: SpectrumRole) -> bool {
        let before = *self;
        let abs_id = ui.make_persistent_id("spectrum_abs_view");
        let cones_id = ui.make_persistent_id("spectrum_show_cones");
        let mut abs_view = if role == SpectrumRole::Transmission {
            ui.data(|d| d.get_temp::<bool>(abs_id)).unwrap_or(false)
        } else {
            false
        };
        let mut show_cones = ui.data(|d| d.get_temp::<bool>(cones_id)).unwrap_or(true);

        let swatch_rgb = self.perceived_srgb(role == SpectrumRole::Emission);
        let swatch_col = Color32::from_rgb(swatch_rgb[0], swatch_rgb[1], swatch_rgb[2]);

        ui.horizontal_wrapped(|ui| {
            ui.strong(match role {
                SpectrumRole::Emission => "Emission SPD",
                SpectrumRole::Transmission if abs_view => "Absorption",
                SpectrumRole::Transmission => "Transmission",
            });
            let (swatch, _) = ui.allocate_exact_size(vec2(22.0, 14.0), Sense::hover());
            ui.painter().rect(
                swatch,
                3.0,
                swatch_col,
                Stroke::new(1.0, ui.visuals().weak_text_color()),
                egui::StrokeKind::Inside,
            );
            ui.weak("Eye")
                .on_hover_text("Approximate perceived color under human L / M / S cones");
            if role == SpectrumRole::Transmission {
                ui.selectable_value(&mut abs_view, false, "Pass");
                ui.selectable_value(&mut abs_view, true, "Absorb");
                ui.data_mut(|d| d.insert_temp(abs_id, abs_view));
            }
            if ui
                .toggle_value(&mut show_cones, "L/M/S cones")
                .on_hover_text("Overlay human photopic L (red), M (green), and S (blue) cone sensitivity curves")
                .changed()
            {
                ui.data_mut(|d| d.insert_temp(cones_id, show_cones));
            }
        });

        let presets: &[(&str, SpectralCurve)] = match role {
            SpectrumRole::Emission => &[
                ("Flat", Self::flat()),
                ("Daylight", Self::daylight_d65()),
                ("Tungsten", Self::tungsten()),
                ("RGB LED", Self::rgb_led()),
                ("White LED", Self::phosphor_led()),
                ("Fluorescent", Self::fluorescent()),
                ("Na 589", Self::sodium_589()),
                ("532 nm", Self::laser_532()),
            ],
            SpectrumRole::Transmission => &[
                ("Flat", Self::flat()),
                ("Warm", Self::warm_amber()),
                ("Cool", Self::cool_blue()),
                ("Band 550", Self::bandpass_550()),
                ("Pass 589", Self::sodium_pass_589()),
                ("Notch 589", Self::sodium_notch_589()),
                ("Didymium", Self::didymium()),
                ("UV/IR cut", Self::uv_ir_cut()),
                ("LP 580", Self::longpass_580()),
            ],
        };
        ui.horizontal_wrapped(|ui| {
            for &(name, preset) in presets {
                if ui.selectable_label(*self == preset, name).clicked() {
                    *self = preset;
                }
            }
        });

        let (r, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 168.0), Sense::click_and_drag());
        let p = ui.painter_at(r);
        p.rect_filled(r, 5.0, view::plot_bg(ui));
        let graph = Rect::from_min_max(r.min + vec2(30.0, 12.0), r.max - vec2(10.0, 22.0));

        // Handle drag / click painting onto the 41 bins (interpolated if fast cursor movement skips bins).
        let drag_id = ui.make_persistent_id("spectral_curve_drag_prev");
        let prev = if response.dragged() {
            ui.data(|d| d.get_temp::<(usize, f64)>(drag_id))
        } else {
            None
        };
        if let Some(pt) = response.interact_pointer_pos() {
            let idx = (((pt.x - graph.left()) / graph.width()).clamp(0.0, 1.0) * (BINS - 1) as f32)
                .round() as usize;
            let raw_val = ((graph.bottom() - pt.y) / graph.height()).clamp(0.0, 1.0) as f64;
            let store_val = if abs_view { 1.0 - raw_val } else { raw_val };
            interpolate_bins_n(&mut self.0, prev, (idx, store_val));
            if response.dragged() || response.clicked() {
                ui.data_mut(|d| d.insert_temp(drag_id, (idx, store_val)));
            }
        } else {
            ui.data_mut(|d| d.remove::<(usize, f64)>(drag_id));
        }

        // Rainbow spectrum backdrop across 380..=780 nm.
        for i in 0..80 {
            let f0 = i as f64 / 80.0;
            let nm = MIN_NM + f0 * (MAX_NM - MIN_NM);
            let a = graph.left() + f0 as f32 * graph.width();
            let col = wavelength_to_srgb(nm).gamma_multiply(0.22);
            p.rect_filled(
                Rect::from_min_size(
                    pos2(a, graph.top()),
                    vec2(graph.width() / 80.0 + 0.6, graph.height()),
                ),
                0.0,
                col,
            );
        }

        let grid = view::plot_grid(ui);
        let tick_color = ui.visuals().weak_text_color();
        for (frac, label) in [(0.0, "0"), (0.5, "50"), (1.0, "100")] {
            let y = graph.bottom() - graph.height() * frac;
            p.hline(graph.x_range(), y, (1.0, grid));
            p.text(
                pos2(graph.left() - 4.0, y),
                Align2::RIGHT_CENTER,
                label,
                FontId::monospace(9.5),
                tick_color,
            );
        }
        for nm in [400, 450, 500, 550, 600, 650, 700, 750] {
            let x = graph.left() + graph.width() * (nm - 380) as f32 / 400.0;
            p.vline(x, graph.y_range(), (1.0, grid));
            if matches!(nm, 400 | 500 | 600 | 700) {
                p.text(
                    pos2(x, graph.bottom() + 4.0),
                    Align2::CENTER_TOP,
                    format!("{nm}"),
                    FontId::monospace(9.5),
                    tick_color,
                );
            }
        }

        let x_of = |i: usize| graph.left() + graph.width() * i as f32 / (BINS - 1) as f32;
        let y_of = |v: f64| graph.bottom() - graph.height() * v as f32;

        // Draw human L, M, S cone sensitivity curves.
        if show_cones {
            paint_cones(&p, graph);
        }

        // Translucent fill under editable curve.
        let disp = |v: f64| if abs_view { 1.0 - v } else { v };
        for i in 0..(BINS - 1) {
            let x0 = x_of(i);
            let x1 = x_of(i + 1);
            let y0 = y_of(disp(self.0[i]));
            let y1 = y_of(disp(self.0[i + 1]));
            let col = if abs_view {
                ui.visuals().warn_fg_color.gamma_multiply(0.22)
            } else {
                wavelength_to_srgb(0.5 * (bin_nm(i) + bin_nm(i + 1))).gamma_multiply(0.28)
            };
            p.add(Shape::convex_polygon(
                vec![
                    pos2(x0, y0),
                    pos2(x1, y1),
                    pos2(x1, graph.bottom()),
                    pos2(x0, graph.bottom()),
                ],
                col,
                Stroke::NONE,
            ));
        }

        let curve_pts: Vec<Pos2> = (0..BINS)
            .map(|i| pos2(x_of(i), y_of(disp(self.0[i]))))
            .collect();
        let line_color = ui.visuals().strong_text_color();
        p.add(Shape::line(curve_pts.clone(), (2.0, line_color)));

        if response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        if let Some(q) = response.hover_pos() {
            let idx = (((q.x - graph.left()) / graph.width()).clamp(0.0, 1.0) * (BINS - 1) as f32)
                .round() as usize;
            let nm = bin_nm(idx);
            let x = x_of(idx);
            p.vline(x, graph.y_range(), (1.0, line_color.gamma_multiply(0.35)));
            p.circle_filled(curve_pts[idx], 4.0, line_color);
            let [l, m, s] = cone_sensitivities(nm);
            let val = disp(self.0[idx]) * 100.0;
            let kind = match role {
                SpectrumRole::Emission => "Emit",
                SpectrumRole::Transmission if abs_view => "Absorb",
                SpectrumRole::Transmission => "Pass",
            };
            response.on_hover_text(format!(
                "{nm:.0} nm · {kind} {val:.1}%\nHuman cones: S {:.0}% · M {:.0}% · L {:.0}%\nClick or drag to draw",
                s * 100.0,
                m * 100.0,
                l * 100.0
            ));
        }

        ui.horizontal_wrapped(|ui| {
            if ui.small_button("Smooth").clicked() {
                self.smooth_once();
            }
            if ui.small_button("Invert").clicked() {
                self.invert();
            }
            if ui.small_button("Zero").clicked() {
                self.0 = [0.0; BINS];
            }
            let [l, m, s] = self.cone_response();
            ui.weak(format!(
                "Drag graph · S:{:.0}% M:{:.0}% L:{:.0}%",
                s * 100.0,
                m * 100.0,
                l * 100.0
            ));
        });

        *self != before
    }
}

pub(super) fn interpolate_bins_n<const N: usize>(
    bins: &mut [f64; N],
    prev: Option<(usize, f64)>,
    curr: (usize, f64),
) {
    let (ci, cv) = (curr.0.min(N - 1), curr.1.clamp(0.0, 1.0));
    let Some((pi, pv)) = prev else {
        bins[ci] = cv;
        return;
    };
    let (pi, pv) = (pi.min(N - 1), pv.clamp(0.0, 1.0));
    if pi == ci {
        bins[ci] = cv;
        return;
    }
    let span = pi.abs_diff(ci) as f64;
    let lo = pi.min(ci);
    let hi = pi.max(ci);
    for (k, slot) in bins.iter_mut().enumerate().take(hi + 1).skip(lo) {
        let t = k.abs_diff(pi) as f64 / span;
        *slot = (pv + t * (cv - pv)).clamp(0.0, 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_spectrum_integrates_to_unity_white() {
        let flat = SpectralCurve::default();
        let rgb = flat.linear_rgb();
        for c in rgb {
            assert!((c - 1.0).abs() < 1e-4, "expected 1.0, got {rgb:?}");
        }
        assert_eq!(flat.perceived_srgb(true), [255, 255, 255]);
    }

    #[test]
    fn human_cone_curves_peak_at_expected_wavelengths() {
        let table = cone_table();
        let peak_nm = |col: usize| {
            let (i, _) = table
                .iter()
                .enumerate()
                .max_by(|a, b| a.1[col].total_cmp(&b.1[col]))
                .unwrap();
            bin_nm(i)
        };
        let l_peak = peak_nm(0);
        let m_peak = peak_nm(1);
        let s_peak = peak_nm(2);
        assert!((560.0..=585.0).contains(&l_peak), "L peak {l_peak}");
        assert!((535.0..=555.0).contains(&m_peak), "M peak {m_peak}");
        assert!((435.0..=455.0).contains(&s_peak), "S peak {s_peak}");
    }

    #[test]
    fn rgb_led_and_phosphor_led_are_metameric_whites_with_spectral_gaps() {
        let rgb_led = SpectralCurve::rgb_led();
        let phosphor = SpectralCurve::phosphor_led();
        for (name, spd) in [("rgb_led", rgb_led), ("phosphor_led", phosphor)] {
            let [r, g, b] = spd.perceived_srgb(true);
            let span = r.max(g).max(b) - r.min(g).min(b);
            assert!(
                span <= 18 && r > 235 && g > 235 && b > 235,
                "{name} perceived white was [{r}, {g}, {b}]"
            );
        }
        assert!(rgb_led.at(490.0) < 0.08, "gap 490 = {}", rgb_led.at(490.0));
        assert!(rgb_led.at(585.0) < 0.08, "gap 585 = {}", rgb_led.at(585.0));
        assert!(
            phosphor.at(485.0) < 0.45,
            "phosphor cyan trough = {}",
            phosphor.at(485.0)
        );
    }

    #[test]
    fn spectral_curve_serde_roundtrip_and_legacy_9bin_upgrade() {
        let spd = SpectralCurve::didymium();
        let json = serde_json::to_vec(&spd).unwrap();
        let decoded: SpectralCurve = serde_json::from_slice(&json).unwrap();
        assert_eq!(spd, decoded);

        let legacy: [f64; 9] = [0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9];
        let legacy_json = serde_json::to_vec(&legacy).unwrap();
        let upgraded: SpectralCurve = serde_json::from_slice(&legacy_json).unwrap();
        assert!((upgraded.0[0] - 0.1).abs() < 1e-12);
        assert!((upgraded.0[20] - 0.5).abs() < 1e-12);
        assert!((upgraded.0[40] - 0.9).abs() < 1e-12);
    }

    #[test]
    fn spectrum_editor_renders_with_cones_without_panic() {
        let ctx = egui::Context::default();
        let mut emit = SpectralCurve::rgb_led();
        let mut pass = SpectralCurve::didymium();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            emit.editor(ui, SpectrumRole::Emission);
            pass.editor(ui, SpectrumRole::Transmission);
        });
        assert!(!out.shapes.is_empty());
        out.textures_delta.clear();
    }
}
