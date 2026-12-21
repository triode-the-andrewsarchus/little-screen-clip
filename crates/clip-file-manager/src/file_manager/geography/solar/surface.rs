//! Display proxies for untextured moons and dwarf planets. The last column of each material
//! controls relief contrast, not a measured scattering or roughness angle.
use super::{Body, Id, Kind};

// Graykowski & Jewitt (2018), Table 3, B−R in hundredths of a magnitude.
// https://arxiv.org/abs/1803.01907. Omit missing colors and mapped Phoebe.
const COLORS: &[(Id, u8)] = &[
    (509, 125),
    (510, 113),
    (511, 124),
    (513, 109),
    (518, 128),
    (519, 126),
    (520, 131),
    (521, 132),
    (522, 112),
    (523, 115),
    (524, 124),
    (525, 114),
    (526, 131),
    (527, 103),
    (528, 123),
    (529, 116),
    (530, 122),
    (517, 104),
    (547, 129),
    (548, 119),
    (621, 113),
    (622, 140),
    (626, 129),
    (628, 119),
    (631, 129),
    (637, 112),
    (636, 130),
    (638, 110),
    (639, 132),
    (642, 140),
    (644, 123),
    (652, 137),
    (65091, 137),
    (716, 128),
    (717, 135),
    (718, 132),
    (719, 127),
    (720, 163),
    (809, 144),
    (802, 105),
];
// NEOWISE thermal fits, visible geometric albedo in thousandths.
// https://arxiv.org/abs/1505.07820
const ALBEDOS: &[(Id, u8)] = &[
    (506, 57),
    (507, 46),
    (508, 44),
    (509, 42),
    (510, 36),
    (511, 35),
    (512, 38),
    (513, 34),
    (517, 52),
    (523, 29),
    (527, 29),
    (626, 62),
    (629, 50),
];

fn observed(data: &[(Id, u8)], id: Id) -> Option<f32> {
    data.iter().find(|v| v.0 == id).map(|v| f32::from(v.1))
}

/// Relative reflectivity, color index and artistic roughness. Absent
/// measurements inherit a system or population prior, never a measured label.
fn material(body: &Body) -> [f32; 3] {
    match body.id {
        514..=516 => [0.055, 1.38, 0.91],      // inner Jovian satellites
        615 | 618 | 635 => [0.48, 1.31, 0.39], // ring dust
        610 | 611 | 616 | 617 => [0.55, 1.15, 0.81],
        632 => [0.65, 1.02, 0.07], // unusually smooth Methone
        612..=614 | 633..=634 | 649 | 653 => [0.73, 0.97, 0.38],
        706..=715 | 725..=727 | 75052 => [0.075, 1.10, 0.74],
        716 | 717 => [0.12, 1.30, 0.72],
        802 => [0.24, 1.05, 0.74], // Nereid
        803..=808 | 814 => [0.085, 1.06, 0.84],
        901..=905 | -2 | -1 => [0.63, 1.00, 0.64],
        -4 | -3 => [0.05, 1.15, 0.72],
        _ => population(body),
    }
}

fn population(body: &Body) -> [f32; 3] {
    // Mapped bodies may also need an interim material on a fresh install.
    match body.id {
        301 | 401 | 402 | 609 => [0.11, 1.19, 0.89],
        501 | 505 => [0.38, 1.53, 0.45],
        502 | 602 | 801 => [0.78, 0.99, 0.29],
        503 | 504 | 701..=705 => [0.27, 1.10, 0.72],
        601..=608 => [0.58, 1.12, 0.65],
        _ => match body.parent {
            Some(599) if body.semimajor() < 15e6 => [0.045, 1.09, 0.83],
            Some(599) => [0.04, 1.19, 0.82],
            Some(699) => [0.055, 1.23, 0.86],
            _ => [0.075, 1.21, 0.79],
        },
    }
}

/// Visible geometric albedo is approximate. The other two numbers control
/// display warmth (on the moons' B−R scale) and relief, both artistic.
pub(super) struct DwarfSurface {
    pub albedo: f32,
    tint: f32,
    roughness: f32,
    pub evidence: &'static str,
    pub credit: &'static str,
}

pub(super) fn dwarf(id: Id) -> Option<DwarfSurface> {
    let (albedo, tint, roughness, evidence, credit) = match id {
        2_136_199 => (
            0.96,
            1.04,
            0.21,
            "Eris brightens and dims by only about 3% as it turns. Infrared spectra reveal methane and nitrogen ice. The model shows a nearly white frost layer over faint relief.",
            "Sicardy, Grundy and Bernstein et al.",
        ),
        2_136_472 => (
            0.77,
            1.32,
            0.34,
            "Methane ice dominates Makemake’s spectrum. Its reddish color inspired the warmer patches between bright expanses of frost.",
            "Ortiz et al. · Grundy et al.",
        ),
        2_136_108 => (
            0.51,
            1.01,
            0.46,
            "Haumea has a bright water-ice surface. Changes in color as it rotates suggest a darker, redder patch. Its outline and location here are illustrative.",
            "Ortiz et al. · Lacerda",
        ),
        2_090_482 => (
            0.23,
            1.02,
            0.62,
            "Orcus has a nearly neutral color and clear water-ice absorption bands. The model mixes gray terrain with brighter exposures of ice.",
            "Fornasier et al. · Delsanti et al.",
        ),
        2_050_000 => (
            0.11,
            1.44,
            0.49,
            "Quaoar’s red surface shows strong water-ice absorption and traces of ethane. The model exposes pale ice through a darker coating.",
            "Braga-Ribas et al. · Emery et al.",
        ),
        2_225_088 => (
            0.14,
            1.64,
            0.43,
            "Gonggong appears very red. Webb detected water ice and ethane. The model shows dark copper terrain with scattered frost.",
            "Kiss et al. · Emery et al.",
        ),
        2_090_377 => (
            0.32,
            1.76,
            0.37,
            "Sedna is exceptionally red. Webb found prominent ethane absorption bands. The model gives its surface a mottled rust-colored mantle.",
            "Pál et al. · Emery et al.",
        ),
        _ => return None,
    };
    Some(DwarfSurface {
        albedo,
        tint,
        roughness,
        evidence,
        credit,
    })
}

pub(super) fn model(body: &Body) -> [f32; 4] {
    if let Some(d) = dwarf(body.id) {
        return [body.id as f32, d.albedo, d.tint, d.roughness];
    }
    // Interim materials only. Dawn and New Horizons mosaics take priority.
    if body.id == 2_000_001 {
        return [body.id as f32, 0.09, 1.08, 0.85];
    }
    if body.id == 999 {
        return [999., 0.52, 1.36, 0.36];
    }
    if body.kind() != Kind::Moon {
        return [0.; 4];
    }
    let [reflectance, color, relief] = material(body);
    let albedo = observed(ALBEDOS, body.id).map_or(reflectance, |v| v / 1000.);
    let br = observed(COLORS, body.id).map_or(color, |v| v / 100.);
    [body.id as f32, albedo, br, relief]
}

pub(in crate::file_manager::geography) fn evidence(body: &Body) -> String {
    if let Some(d) = dwarf(body.id) {
        return format!(
            "{}\nVisible geometric albedo ≈ {:.2} · {}\nTerrain, local colors and markings are illustrative.",
            d.evidence, d.albedo, d.credit
        );
    }
    if body.kind() == Kind::DwarfPlanet {
        return "Illustrative terrain. The downloaded spacecraft map takes priority when available.".into();
    }
    let mut lines =
        vec!["Illustrative surface. Craters, relief and local markings are invented.".to_owned()];
    if let Some(v) = observed(COLORS, body.id) {
        lines.push(format!(
            "Observed B−R color index {:.2} mag · Graykowski & Jewitt",
            v / 100.
        ));
    }
    if let Some(v) = observed(ALBEDOS, body.id) {
        lines.push(format!(
            "Visible geometric albedo {:.1}% · NEOWISE thermal fit",
            v / 10.
        ));
    }
    lines.push("Missing colors and reflectivity use estimates for similar moons.".into());
    if body.radius.is_none() {
        lines.push("Size is illustrative.".into());
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_manager::geography::solar::{bodies, body};

    #[test]
    fn solid_materials_are_bounded_and_use_available_photometry() {
        for b in bodies() {
            let [id, a, c, r] = model(b);
            if b.kind() == Kind::DwarfPlanet {
                assert_eq!(id, b.id as f32);
                assert!((0.0..=1.).contains(&a) && (0.0..1.).contains(&r));
                assert_eq!(dwarf(b.id).is_some(), !matches!(b.id, 999 | 2_000_001));
                assert!(evidence(b).to_lowercase().contains("illustrative"));
                continue;
            }
            if b.kind() != Kind::Moon {
                assert_eq!(id, 0.);
                continue;
            }
            assert_eq!(id, b.id as f32);
            assert!((0.01..1.).contains(&a) && (0.8..1.7).contains(&c) && (0.0..1.).contains(&r));
        }
        let sample = |id| model(body(id).unwrap());
        assert_eq!(sample(511), [511., 0.035, 1.24, 0.82]);
        assert!(sample(632)[3] < sample(610)[3]);
        assert!(sample(902)[1] > 10. * sample(-3)[1]);
        assert!(sample(720)[2] > sample(802)[2]);
        assert!(
            COLORS
                .iter()
                .chain(ALBEDOS)
                .all(|(id, _)| body(*id).is_some())
        );
    }
}
