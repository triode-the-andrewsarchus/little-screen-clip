//! Direct values from the first surface. No defaults, shader execution,
//! composition of layers, or lookups of textures named in an asset.
use serde_json::Value;

#[derive(Default)]
pub struct Appearance {
    pub name: String,
    pub shading: String,
    pub roughness: Option<f32>,
    pub shininess: Option<f32>,
    pub metalness: Option<f32>,
    pub emission: Option<f32>,
    pub opacity: Option<f32>,
    pub ior: Option<f32>,
    pub transmission: Option<f32>,
    pub subsurface: Option<f32>,
    pub coat: Option<f32>,
    pub coat_roughness: Option<f32>,
    pub sheen: Option<f32>,
    pub sheen_roughness: Option<f32>,
    pub anisotropy: Option<f32>,
    pub rotation_rad: Option<f32>,
    pub specular: Option<f32>,
    pub bump_scale: Option<f32>,
    pub height_gain: Option<f32>,
    pub ao_strength: Option<f32>,
    pub emissive: Option<[f32; 3]>,
    pub albedo: Option<[f32; 3]>,
    pub scatter_color: Option<[f32; 3]>,
    pub scatter_radius: Option<[f32; 3]>,
    pub sheen_color: Option<[f32; 3]>,
    pub specular_color: Option<[f32; 3]>,
    pub normal: Option<bool>,
    pub height: Option<bool>,
    pub two_sided: Option<bool>,
}

fn weight(v: f32) -> Option<f32> {
    (0.0..=1.0).contains(&v).then_some(v)
}

fn argument(map: &str, key: &str, pos: usize) -> Option<f32> {
    let mut words = map.split_ascii_whitespace();
    words.find(|w| *w == key)?;
    words.nth(pos)?.parse().ok()
}

impl Appearance {
    pub(super) fn wavefront(m: &tobj::Material) -> Self {
        let param = |key: &str| m.unknown_param.get(key).map(String::as_str);
        let factor = |key: &str| param(key)?.parse().ok().and_then(weight);
        let disp = param("disp").or_else(|| param("map_disp"));
        let bump = m.normal_texture.as_deref();
        let pbr = ["Pr", "Pm", "Ps", "Pc", "Pcr", "aniso"]
            .iter()
            .any(|p| param(p).is_some());
        let shading = if pbr {
            "PBR".to_owned()
        } else {
            m.illumination_model
                .map(|n| format!("illum {n}"))
                .unwrap_or_default()
        };
        let opacity = m
            .dissolve
            .and_then(weight)
            .or_else(|| factor("Tr").map(|t| 1. - t));
        Self {
            name: m.name.clone(),
            shading,
            roughness: factor("Pr"),
            metalness: factor("Pm"),
            sheen: factor("Ps"),
            coat: factor("Pc"),
            coat_roughness: factor("Pcr"),
            anisotropy: factor("aniso"),
            opacity,
            shininess: m.shininess.filter(|v| *v >= 0.),
            ior: m.optical_density.filter(|v| *v > 0.),
            albedo: m.diffuse,
            specular_color: m.specular,
            emissive: m.emissive,
            normal: Some(param("norm").is_some_and(|s| !s.is_empty()) || bump.is_some()),
            bump_scale: bump.and_then(|v| argument(v, "-bm", 0)),
            height: Some(disp.is_some_and(|s| !s.is_empty())),
            height_gain: disp.and_then(|v| argument(v, "-mm", 1)),
            ..Self::default()
        }
    }

    pub(in super::super) fn gltf(m: &Value) -> Self {
        let ext = &m["extensions"];
        let spec = &ext["KHR_materials_pbrSpecularGlossiness"];
        let pbr = &m["pbrMetallicRoughness"];
        let (shading, base) = if ext["KHR_materials_unlit"].is_object() {
            ("Unlit", &pbr["baseColorFactor"])
        } else if spec.is_object() {
            ("Specular-glossiness", &spec["diffuseFactor"])
        } else {
            ("Metallic-roughness", &pbr["baseColorFactor"])
        };
        let coat = &ext["KHR_materials_clearcoat"];
        let sheen = &ext["KHR_materials_sheen"];
        let anisotropy = &ext["KHR_materials_anisotropy"];
        let reflection = &ext["KHR_materials_specular"];
        Self {
            name: m["name"].as_str().unwrap_or_default().into(),
            shading: shading.into(),
            albedo: rgb(base),
            opacity: unit(&base[3]),
            roughness: unit(&pbr["roughnessFactor"]),
            metalness: unit(&pbr["metallicFactor"]),
            emissive: rgb(&m["emissiveFactor"]),
            emission: num(&ext["KHR_materials_emissive_strength"]["emissiveStrength"]),
            ior: num(&ext["KHR_materials_ior"]["ior"]),
            transmission: unit(&ext["KHR_materials_transmission"]["transmissionFactor"]),
            coat: unit(&coat["clearcoatFactor"]),
            coat_roughness: unit(&coat["clearcoatRoughnessFactor"]),
            sheen_color: rgb(&sheen["sheenColorFactor"]),
            sheen_roughness: unit(&sheen["sheenRoughnessFactor"]),
            anisotropy: unit(&anisotropy["anisotropyStrength"]),
            rotation_rad: num(&anisotropy["anisotropyRotation"]),
            specular: unit(&reflection["specularFactor"]),
            specular_color: rgb(&reflection["specularColorFactor"])
                .or_else(|| rgb(&spec["specularFactor"])),
            normal: Some(m["normalTexture"]["index"].as_u64().is_some()),
            bump_scale: num(&m["normalTexture"]["scale"]),
            ao_strength: unit(&m["occlusionTexture"]["strength"]),
            two_sided: m["doubleSided"].as_bool(),
            ..Self::default()
        }
    }
}

fn num(v: &Value) -> Option<f32> {
    v.as_f64().map(|n| n as f32).filter(|x| x.is_finite())
}
fn unit(v: &Value) -> Option<f32> {
    num(v).and_then(weight)
}
fn rgb(v: &Value) -> Option<[f32; 3]> {
    Some([num(&v[0])?, num(&v[1])?, num(&v[2])?])
}

// Follow only direct, single-line literal inputs of the first recognized
// shader. Bindings, connections and referenced layers require USD composition.
pub(in super::super) fn usd(source: &str) -> Option<Appearance> {
    let mut shader = None;
    let mut values = std::collections::HashMap::new();
    for line in source.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix("def Shader ") {
            shader = name.split('"').nth(1);
            values.clear();
            continue;
        }
        let Some(name) = shader else { continue };
        if line.starts_with('}') {
            if let Some(a) = surface(name, &values) {
                return Some(a);
            }
            shader = None;
        } else if let Some((key, value)) = line.split_once('=')
            && let Some(key) = key.split_ascii_whitespace().last()
            && (key == "info:id" || key.starts_with("inputs:"))
            && values.len() < 128
        {
            values.insert(
                key.trim_start_matches("inputs:"),
                value.trim().trim_matches('"'),
            );
        }
    }
    None
}
fn surface(name: &str, values: &std::collections::HashMap<&str, &str>) -> Option<Appearance> {
    let scalar = |key: &str| values.get(key)?.parse::<f32>().ok();
    let color = |key: &str| {
        let mut v = values
            .get(key)?
            .strip_prefix('(')?
            .strip_suffix(')')?
            .split(',')
            .map(|s| s.trim().parse::<f32>().ok());
        let rgb = [v.next()??, v.next()??, v.next()??];
        v.next().is_none().then_some(rgb)
    };
    let mut m = Appearance {
        name: name.into(),
        ..Default::default()
    };
    match *values.get("info:id")? {
        "UsdPreviewSurface" => {
            m.shading = "USD Preview Surface".into();
            m.albedo = color("diffuseColor");
            m.emissive = color("emissiveColor");
            m.specular_color = color("specularColor");
            m.metalness = scalar("metallic");
            m.ior = scalar("ior");
            m.roughness = scalar("roughness");
            m.coat = scalar("clearcoat");
            m.coat_roughness = scalar("clearcoatRoughness");
            m.opacity = scalar("opacity");
        }
        "ND_standard_surface_surfaceshader" | "ND_standard_surface_surfaceshader_100" => {
            m.shading = "Standard Surface".into();
            m.albedo = color("base_color");
            m.emissive = color("emission_color");
            m.emission = scalar("emission");
            m.specular_color = color("specular_color");
            m.specular = scalar("specular");
            m.ior = scalar("specular_IOR");
            m.metalness = scalar("metalness");
            m.roughness = scalar("specular_roughness");
            m.anisotropy = scalar("specular_anisotropy");
            m.subsurface = scalar("subsurface");
            m.scatter_color = color("subsurface_color");
            m.scatter_radius = color("subsurface_radius");
            m.sheen = scalar("sheen");
            m.sheen_color = color("sheen_color");
            m.sheen_roughness = scalar("sheen_roughness");
            m.coat = scalar("coat");
            m.coat_roughness = scalar("coat_roughness");
            m.transmission = scalar("transmission");
        }
        _ => return None,
    }
    Some(m)
}
