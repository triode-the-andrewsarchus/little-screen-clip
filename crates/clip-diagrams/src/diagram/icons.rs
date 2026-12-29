//! Offline symbols shared by diagram engines. A URL here can identify an
//! icon in a bundled pack. It never supplies SVG, style, color or a file path.
use serde_json::Value;
use std::sync::LazyLock;

pub(super) const MATERIAL: &[u8] =
    include_bytes!("../../../../vendor/mermaid-icons/material-icon-theme.json");
pub(super) const SOLID: &[u8] = include_bytes!("../../../../vendor/mermaid-icons/fa6-solid.json");
pub(super) const BRANDS: &[u8] = include_bytes!("../../../../vendor/mermaid-icons/fa6-brands.json");

pub(super) enum Pack {
    Material,
    Solid,
    Brands,
}

impl Pack {
    fn data(&self) -> &'static Value {
        static FILES: LazyLock<Value> = LazyLock::new(|| {
            serde_json::from_slice(MATERIAL).expect("bundled Material Icon Theme")
        });
        static SHAPES: LazyLock<Value> =
            LazyLock::new(|| serde_json::from_slice(SOLID).expect("bundled Font Awesome Solid"));
        static LOGOS: LazyLock<Value> =
            LazyLock::new(|| serde_json::from_slice(BRANDS).expect("bundled Font Awesome Brands"));
        match self {
            Self::Material => &FILES,
            Self::Solid => &SHAPES,
            Self::Brands => &LOGOS,
        }
    }

    pub(super) fn svg(&self, name: &str, size: u32, color: &str) -> Option<String> {
        let pack = self.data();
        let key = pack["aliases"][name]["parent"].as_str().unwrap_or(name);
        let glyph = pack["icons"].get(key)?;
        let width = glyph.get("width").unwrap_or(&pack["width"]).as_u64()?;
        let height = glyph.get("height").unwrap_or(&pack["height"]).as_u64()?;
        let body = glyph["body"].as_str()?.replace("currentColor", color);
        Some(format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{size}" height="{size}" viewBox="0 0 {width} {height}">{body}</svg>"#
        ))
    }
}

fn brand(name: &str) -> Option<String> {
    let name = name.to_ascii_lowercase();
    let key = name.trim_end_matches("logo").trim_end_matches(['_', '-']);
    match key {
        "graphql" | "gcp" | "azure" | "android" => Pack::Material.svg(key, 128, "#34445a"),
        "google_cloud" | "google_cloud_platform" => Pack::Material.svg("gcp", 128, "#34445a"),
        "firefox" => Pack::Brands.svg(key, 128, "#e65d12"),
        "twitter" => Pack::Brands.svg(key, 128, "#1d9bf0"),
        _ => Pack::Brands.svg(key, 128, "#34445a"),
    }
}

fn terrastruct(path: &str) -> Option<String> {
    let (collection, name) = path.strip_suffix(".svg")?.split_once('/')?;
    if collection == "azure" && name.ends_with("/App%20Service%20Domains") {
        return Pack::Solid.svg("globe", 128, "#1984bd");
    }
    let name = match name.split_once('-') {
        Some((id, symbol)) if id.parse::<u32>().is_ok() => symbol,
        _ => name,
    };
    match collection {
        "social" => brand(name.trim_end_matches("-1")),
        "essentials" => {
            let symbol = match name {
                "layers" => "layer-group",
                "settings" => "gear",
                "network" => "network-wired",
                "time" => "clock",
                _ => name,
            };
            Pack::Solid.svg(symbol, 128, "#355b83")
        }
        _ => None,
    }
}

fn wikimedia(path: &str) -> Option<String> {
    let (_, path) = path.strip_prefix("wikipedia/")?.split_once('/')?;
    let mut parts = path.rsplit('/');
    let last = parts.next()?;
    let file = if path.starts_with("thumb/") {
        parts.next()?
    } else {
        last
    };
    let name = file.strip_suffix(".svg")?;
    (name.to_ascii_lowercase().ends_with("logo"))
        .then(|| brand(name))
        .flatten()
}

/// Recognize public icon catalog names only. Other web resources, including
/// photographs and generic image links, remain outside the renderer.
pub(super) fn linked(source: &str) -> Option<String> {
    let (host, path) = source
        .strip_prefix("https://")
        .or_else(|| source.strip_prefix("http://"))?
        .split_once('/')?;
    if path.len() > 512
        || path.contains(['?', '#', '\\'])
        || path.split('/').any(|part| matches!(part, "" | "." | ".."))
    {
        return None;
    }
    match host {
        "icons.terrastruct.com" => terrastruct(path),
        "upload.wikimedia.org" => wikimedia(path),
        "api.iconify.design" => {
            let (prefix, key) = path.strip_suffix(".svg")?.split_once('/')?;
            match prefix {
                "fa6-solid" => Pack::Solid,
                "fa6-brands" => Pack::Brands,
                "material-icon-theme" => Pack::Material,
                _ => return None,
            }
            .svg(key, 128, "#34445a")
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linked_icons_are_catalog_keys_and_unknown_urls_are_unavailable() {
        for url in [
            "https://icons.terrastruct.com/essentials/117-database.svg",
            "https://icons.terrastruct.com/essentials/time.svg",
            "https://icons.terrastruct.com/social/013-twitter-1.svg",
            "https://upload.wikimedia.org/wikipedia/de/8/89/FirefoxLogo.svg",
            "https://api.iconify.design/fa6-brands/github.svg",
        ] {
            let svg = linked(url).unwrap();
            assert!(svg.contains("<path"));
            assert!(!svg.contains(url));
        }
        for url in [
            "file:///FirefoxLogo.svg",
            "https://other.invalid/essentials/117-database.svg",
            "https://icons.terrastruct.com/essentials/../essentials/117-database.svg",
            "https://api.iconify.design/fa6-solid/gear.svg?color=red",
            "https://api.iconify.design/unknown/gear.svg",
            "https://upload.wikimedia.org/wikipedia/commons/a/ad/Photo.jpg",
        ] {
            assert!(linked(url).is_none(), "{url}");
        }
    }
}
