//! Resolve only the diffuse channel used by scene strips and the studio.
//! A packed image is read from the in-memory package, never extracted.
use super::Result;
use crate::scene::{Material, Scene};
use openusd::{gf, usd, usdz};
use openusd_schemas::shade::{self, Channel};
use std::path::{Component, Path};

pub(super) fn read(
    prim: &usd::Prim,
    scene: &mut Scene,
    archive: Option<&mut usdz::Archive>,
) -> Result<Option<Material>> {
    let binding = shade::MaterialBindingAPI::from_prim_unchecked(prim.clone());
    if let Some(material) = binding.bound_material("", true)? {
        scene.header.detail("Material", material.path());
        let Some(surface) = shade::read_preview_surface(prim.stage(), material.path())? else {
            // The reference can read materials outside UsdPreviewSurface.
            return Ok(None);
        };
        match surface.diffuse_color {
            Channel::Value(color) => return Ok(Some(solid(color))),
            Channel::Texture(path) => {
                let source = path.asset_path();
                let tile = if let Some(archive) = archive {
                    let Some(name) = member(source) else {
                        return Ok(None);
                    };
                    let key = format!("/asset/__preview__.usdz[{name}]");
                    scene.maps.tile_from(&mut scene.header, &key, || {
                        let data = archive.entry(name).ok()?;
                        if data.len() > 16 << 20 {
                            return None;
                        }
                        archive.verify(name).ok()?;
                        crate::scene::picture_bytes(&data)
                    })
                } else {
                    scene.maps.tile(&mut scene.header, source)
                };
                return Ok(Some(Material {
                    color: [1.; 3],
                    tile,
                }));
            }
            Channel::Unset => {}
        }
    }
    let display = prim
        .attribute("primvars:displayColor")
        .get::<Vec<gf::Vec3f>>()?;
    Ok(Some(
        display
            .as_ref()
            .and_then(|colors| colors.first())
            .copied()
            .map(solid)
            .unwrap_or(Material {
                color: [0.7; 3],
                tile: None,
            }),
    ))
}

fn solid(color: gf::Vec3f) -> Material {
    Material {
        color: <[f32; 3]>::from(color).map(|v| v.clamp(0., 1.)),
        tile: None,
    }
}

fn member(name: &str) -> Option<&str> {
    let name = name.strip_prefix("./").unwrap_or(name);
    (!name.is_empty()
        && !name.contains([':', '[', ']', '\\'])
        && Path::new(name)
            .components()
            .all(|part| matches!(part, Component::Normal(_))))
    .then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_maps_have_local_member_names() {
        for name in [
            "",
            "./",
            "../map.png",
            "/etc/map.png",
            "a/../map.png",
            "C:\\map.png",
            "file:map.png",
            "nested.usdz[a.png]",
        ] {
            assert_eq!(member(name), None, "{name}");
        }
        assert_eq!(member("./maps/top.png"), Some("maps/top.png"));
    }
}
