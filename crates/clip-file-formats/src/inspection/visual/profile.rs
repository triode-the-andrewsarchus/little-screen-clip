use super::{Report, Result};
use moxcms::{ColorProfile, ProfileText};

pub struct ProfileHeader {
    pub class: String,
    pub space: String,
    pub pcs: String,
    pub version: String,
}

impl ProfileHeader {
    /// Read the saved name without computing gamut or color samples.
    pub fn description(bytes: &[u8]) -> Option<String> {
        if bytes.len() > 2 << 20 {
            return None;
        }
        let profile = ColorProfile::new_from_slice(bytes).ok()?;
        let name = label(profile.description.as_ref()?)
            .trim_end_matches('\0')
            .trim();
        (!name.is_empty()).then(|| name.chars().take(256).collect())
    }
    /// The fixed ICC header identifies both color spaces without loading LUT tags.
    pub fn read(data: &[u8]) -> Option<Self> {
        use moxcms::{DataColorSpace, ProfileClass};
        if data.len() < 128 || &data[36..40] != b"acsp" {
            return None;
        }
        let word = |pos: usize| u32::from_be_bytes(data[pos..pos + 4].try_into().unwrap());
        let class = ProfileClass::try_from(word(12)).ok()?;
        let space = |pos| {
            DataColorSpace::try_from(word(pos))
                .ok()
                .map(|space| format!("{space:?}").to_ascii_uppercase())
        };
        Some(Self {
            class: format!("{class:?}").trim_end_matches("Device").to_owned(),
            space: space(16)?,
            pcs: space(20)?,
            version: format!("{}.{}.{}", data[8], data[9] >> 4, data[9] & 15),
        })
    }
}
pub struct Profile {
    pub source: ColorDiagram,
    pub references: [&'static ColorDiagram; 3],
}

/// ICC matrix colorants are stored relative to the profile connection space.
/// Keep reference gamuts in that space so overlays compare like with like.
pub struct ColorDiagram {
    pub primaries: Option<[[f32; 2]; 3]>,
    pub white: Option<[f32; 2]>,
    pub curves: [Option<[f32; 65]>; 4],
}

impl ColorDiagram {
    /// Ratio of the two RGB primary triangles in xy, not their intersection
    /// or a percentage of perceptual color volume.
    pub fn area_ratio(&self, other: &Self) -> Option<f32> {
        let area =
            |[[x, y], [u, v], [s, t]]: [[f32; 2]; 3]| ((u - x) * (t - y) - (s - x) * (v - y)).abs();
        let ratio = area(self.primaries?) / area(other.primaries?);
        (ratio.is_finite() && ratio > 0.).then_some(ratio)
    }

    fn sample(p: &ColorProfile) -> Self {
        let xy = |xyz: moxcms::Xyzd| {
            let sum = xyz.x + xyz.y + xyz.z;
            [(xyz.x / sum) as f32, (xyz.y / sum) as f32]
        };
        let valid = |pair: &[f32; 2]| pair.iter().all(|n| n.is_finite() && n.abs() < 4.);
        let triangle = [p.red_colorant, p.green_colorant, p.blue_colorant].map(xy);
        let white = xy(p.media_white_point.unwrap_or(p.white_point));
        let curves = [&p.red_trc, &p.green_trc, &p.blue_trc, &p.gray_trc].map(|curve| {
            let evaluator = curve.as_ref()?.make_linear_evaluator().ok()?;
            let samples: [f32; 65] =
                std::array::from_fn(|i| evaluator.evaluate_value(i as f32 / 64.));
            samples.iter().all(|v| v.is_finite()).then_some(samples)
        });
        Self {
            primaries: triangle.iter().all(valid).then_some(triangle),
            white: valid(&white).then_some(white),
            curves,
        }
    }
}

fn label(t: &ProfileText) -> &str {
    match t {
        ProfileText::PlainString(s) => s,
        ProfileText::Description(desc) if !desc.unicode_string.is_empty() => &desc.unicode_string,
        ProfileText::Description(desc) => &desc.ascii_string,
        ProfileText::Localizable(entries) => entries
            .iter()
            .find(|e| e.language == "en")
            .or_else(|| entries.first())
            .map_or("", |v| v.value.as_str()),
    }
}

pub(super) fn read(data: &[u8], report: &mut Report) -> Result<Profile> {
    use std::sync::LazyLock;
    static REFS: LazyLock<[ColorDiagram; 3]> = LazyLock::new(|| {
        [
            ColorProfile::new_srgb(),
            ColorProfile::new_display_p3(),
            ColorProfile::new_adobe_rgb(),
        ]
        .map(|p| ColorDiagram::sample(&p))
    });
    let p = ColorProfile::new_from_slice(data).map_err(|e| e.to_string())?;
    report.title = "ICC profile".into();
    report.summary = format!(
        "{} · {} → {} · {} intent",
        format!("{:?}", p.profile_class).trim_end_matches("Device"),
        format!("{:?}", p.color_space).to_ascii_uppercase(),
        format!("{:?}", p.pcs).to_ascii_uppercase(),
        format!("{:?}", p.rendering_intent).replace("Colorimetric", " colorimetric")
    );
    for (name, text) in [
        ("Description", &p.description),
        ("Manufacturer", &p.device_manufacturer),
        ("Model", &p.device_model),
        ("Copyright", &p.copyright),
    ] {
        if let Some(text) = text {
            report.row(name, label(text).trim_end_matches('\0'), "");
        }
    }
    let source = ColorDiagram::sample(&p);
    let w = p.media_white_point.unwrap_or(p.white_point);
    report.row(
        "White point",
        format!("XYZ {:.4}, {:.4}, {:.4}", w.x, w.y, w.z),
        "ICC profile connection space",
    );
    if let Some(triangle) = source.primaries {
        for (name, [x, y]) in ["Red", "Green", "Blue"].into_iter().zip(triangle) {
            report.row(
                name,
                format!("x {x:.4}   y {y:.4}"),
                "Colorant chromaticity · ICC PCS",
            );
        }
    }
    for (name, curve) in ["Red", "Green", "Blue", "Gray"]
        .into_iter()
        .zip(source.curves.iter())
    {
        if let Some(curve) = curve {
            report.row(
                format!("{name} TRC"),
                format!("0.50 → {:.4}", curve[32]),
                "Linearized signal at half input",
            );
        }
    }
    Ok(Profile {
        source,
        references: REFS.each_ref(),
    })
}

#[test]
fn display_profile_preserves_distinct_primaries_and_sampled_response() {
    let input = ColorProfile::new_display_p3().encode().unwrap();
    let result = read(&input, &mut Report::default()).unwrap();
    assert_ne!(
        result.source.primaries.unwrap(),
        result.references[0].primaries.unwrap()
    );
    let ratio = result.source.area_ratio(result.references[0]).unwrap();
    assert!((1.25..1.5).contains(&ratio));
    assert!((result.source.area_ratio(result.references[1]).unwrap() - 1.).abs() < 0.002);
    assert!(result.source.white.is_some());
    let curve = result.source.curves[0].unwrap();
    assert!((curve[32] - 0.214).abs() < 0.002);
    assert!(read(&input[..90], &mut Report::default()).is_err());
}
