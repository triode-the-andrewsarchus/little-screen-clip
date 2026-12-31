use crate::scene::{Header, Maps, Material};
use serde::Deserialize;

#[derive(Deserialize)]
pub(super) struct Record {
    #[serde(default)]
    properties: Vec<Property>,
}

#[derive(Deserialize)]
struct Property {
    key: String,
    #[serde(default)]
    semantic: u32,
    value: serde_json::Value,
}

impl Record {
    pub fn resolve(self, header: &mut Header, maps: &mut Maps) -> Result<Material, String> {
        let mut color = [0.65, 0.67, 0.7];
        let mut source = None;
        for prop in &self.properties {
            match prop.key.as_str() {
                "$clr.diffuse" => {
                    for (i, channel) in color.iter_mut().enumerate() {
                        *channel = prop.value[i]
                            .as_f64()
                            .ok_or("Invalid diffuse color")?
                            .clamp(0., 1.) as f32;
                    }
                }
                "$tex.file" if matches!(prop.semantic, 1 | 12) => source = prop.value.as_str(),
                "?mat.name" => header.detail("Material", prop.value.as_str().unwrap_or_default()),
                _ => (),
            }
        }
        let tile = source.and_then(|source| maps.tile(header, source));
        Ok(Material { color, tile })
    }
}
