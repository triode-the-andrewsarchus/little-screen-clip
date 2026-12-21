//! Face-on density models for selected neighbors. RGB stores old stars,
//! young associations and dust, in the same order as the Milky Way pack.
//! Generate once on the catalog worker, keeping the ray marcher texture-only.
const SIDE: usize = 768;
pub(super) const SIZE: [i32; 2] = [3 * SIDE as i32, 2 * SIDE as i32];

pub(super) fn atlas() -> Vec<u8> {
    let mut data = vec![0; SIZE[0] as usize * SIZE[1] as usize * 3];
    for j in 0..SIDE {
        let y = (2 * j + 1) as f32 / SIDE as f32 - 1.;
        for i in 0..SIDE {
            let x = (2 * i + 1) as f32 / SIDE as f32 - 1.;
            let r = (x * x + y * y).sqrt();
            if r >= 1. {
                continue;
            }
            let angle = y.atan2(x);
            // Independent scales of structure, fixed in the galaxy frame.
            let cloud = noise(13. * x, 13. * y);
            let knot = noise(48. * x, 48. * y);
            let fine = noise(152. * x, 152. * y);
            let patch = 0.54 * cloud + 0.30 * knot + 0.16 * fine;
            let radius = r + 0.048 * (patch - 0.5);
            let theta = angle + 0.37 * (patch - 0.5);
            let models = [
                andromeda(x, y, r, theta, radius - r),
                triangulum(x, y, r, theta, cloud),
                large_cloud(x, y, r, theta),
                small_cloud(x, y, r),
                leo_a(x, y, r),
                late_spiral(r, theta, knot),
            ];
            let edge = ((1. - r) * 7.).min(1.);
            for (index, [old, young, dust]) in models.into_iter().enumerate() {
                let row = j + SIDE * (index / 3);
                let offset = 3 * (row * SIZE[0] as usize + i + SIDE * (index % 3));
                let clumps = if index % 2 == 0 { patch } else { 1. - patch };
                let stars = (clumps * 1.7).powi(4) + 0.08;
                let lanes = 0.23 + 1.65 * (0.5 * knot + 0.5 * fine).powi(2);
                let channels = [old * (0.88 + 0.24 * fine), young * stars, dust * lanes];
                data[offset..offset + 3]
                    .copy_from_slice(&channels.map(|d| (255. * edge * d) as u8));
            }
        }
    }
    data
}

fn noise(x: f32, y: f32) -> f32 {
    let hash = |i: i32, j: i32| {
        let n = (i as u32).wrapping_mul(0x9e3779b9) ^ (j as u32).wrapping_mul(0x85ebca77);
        let n = (n ^ (n >> 16)).wrapping_mul(0x7feb352d);
        (n ^ (n >> 15)) as f32 / u32::MAX as f32
    };
    let [i, j] = [x, y].map(|v| v.floor() as i32);
    let [a, b] = [x - i as f32, y - j as f32].map(|t| t * t * (3. - 2. * t));
    let row = |k| hash(i, k) * (1. - a) + hash(i + 1, k) * a;
    row(j) * (1. - b) + row(j + 1) * b
}

fn gaussian(x: f32, y: f32) -> f32 {
    (-x * x - y * y).exp()
}

// Kirk et al. 2013 (HELGA VI), Table 3 at i=77 degrees. Distances in kpc.
// The disk scale length follows Courteau et al. 2011. The bulge is volumetric.
fn andromeda(x: f32, y: f32, r: f32, theta: f32, warp: f32) -> [f32; 3] {
    let [x, y, r, warp] = [x, y, r, warp].map(|v| v * 23.5);
    let ring = |dx: f32, radius: f32, width: f32| {
        let d = ((x + dx).powi(2) + (y + 0.3).powi(2)).sqrt() + warp - radius;
        (-(d / width).powi(2)).exp()
    };
    let phase = theta + (r.max(0.1).ln() - 1.90) / 0.157;
    let arm = phase.cos().powi(10) * ((r - 3.) / 2.).clamp(0., 1.);
    let rings = ring(1.5, 10.5, 0.93) + 0.52 * ring(0.3, 15.5, 0.8);
    let disk = (-r / 5.3).exp();
    [
        1.45 * disk,
        0.53 * rings + 0.22 * arm,
        0.82 * rings + 0.51 * arm + 0.18 * disk,
    ]
}

// PHATTER V: asymmetric old arms and ~1 kpc bar, fragmented young arms.
fn triangulum(x: f32, y: f32, r: f32, theta: f32, cloud: f32) -> [f32; 3] {
    let phase = theta - 2.55 * (r + 0.06).ln();
    let old = phase.cos().powi(6) * (0.75 + 0.25 * phase.cos());
    let spur = (1.5 * phase + cloud + 5. * r).cos().powi(6);
    let bar = gaussian(x / 0.11, y / 0.04);
    let disk = (-3.35 * r).exp();
    [
        disk * (0.77 + old * 0.55) + 0.38 * bar,
        (0.13 + 0.73 * old + 0.52 * spur) * (1. - 0.68 * r),
        0.32 * old + 0.14 * spur,
    ]
}

fn large_cloud(x: f32, y: f32, r: f32, theta: f32) -> [f32; 3] {
    let bar = gaussian((x + 0.06) / 0.53, (y - 0.095 + 0.12 * x) / 0.105);
    let arc = (0.5 + 0.5 * (theta - 4.4 * r + 1.5).cos()).powi(6);
    let knot = gaussian((x - 0.29) / 0.13, (y - 0.23) / 0.12);
    [
        0.51 * (-2.8 * r).exp() + 0.78 * bar,
        0.085 + 0.32 * bar + 0.52 * arc + 1.2 * knot,
        0.23 * arc + 0.25 * bar,
    ]
}

fn small_cloud(x: f32, y: f32, r: f32) -> [f32; 3] {
    let body = gaussian((x + 0.1) / 0.46, (y + 0.08) / 0.24);
    let wing = gaussian((x - 0.24) / 0.17, (y - 0.4) / 0.46);
    [
        0.3 * (-2.6 * r).exp() + 0.52 * body,
        0.7 * body + 0.62 * wing,
        0.17 * body,
    ]
}

// Vansevicius et al. 2004: RGB disk and halo with a break at 5.5 arcmin
// and a stellar edge at 7.5–8 arcmin. Compress contrast for the display.
fn leo_a(x: f32, y: f32, r: f32) -> [f32; 3] {
    let a = r * 1996. / 230.;
    let depth = a.min(5.5) / 1.03 + (a - 5.5).max(0.) / 1.84;
    let old = (-0.57 * depth).exp() * ((8. - a) * 2.).clamp(0., 1.);
    let young = gaussian((x + 0.06) / 0.35, (y - 0.04) / 0.21);
    [0.63 * old, 0.53 * young, 0.04 * young]
}

// An illustrative late-type disk for NGC 300.
fn late_spiral(r: f32, theta: f32, knot: f32) -> [f32; 3] {
    let phase = theta + 3.7 * (r + 0.045).ln();
    let lanes = phase.cos().powi(8) + 0.5 * (1.5 * phase + 2. * knot).sin().powi(6);
    let disk = (-3.8 * r).exp();
    [
        disk * (1.07 + lanes * 0.6),
        (0.09 + 0.58 * lanes) * (1. - r),
        0.4 * lanes,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn andromeda_has_independent_offset_rings_and_exponential_disk() {
        let density = |x: f32| andromeda(x / 23.5, -0.3 / 23.5, x / 23.5, 0., 0.);
        assert!(density(9.)[1] > density(7.)[1] + 0.25);
        assert!(density(15.2)[1] > density(13.)[1] + 0.03);
        assert!((density(10.6)[0] / density(5.3)[0] - (-1_f32).exp()).abs() < 1e-5);
    }

    #[test]
    fn leo_a_stellar_edge_lies_outside_the_young_population() {
        let inside = leo_a(0.79, 0., 0.79);
        assert!(inside[0] > inside[1] * 8.);
        assert_eq!(leo_a(0.94, 0., 0.94)[0], 0.);
    }
}
