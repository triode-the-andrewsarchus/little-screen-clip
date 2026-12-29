//! Match linked icons to the offline catalog. A diagram sometimes names
//! the device in a caption and uses an opaque URL for a product photo.
//! Use a neutral device symbol only when every use agrees on its role.
use super::super::{
    icons::{Pack, linked},
    pinned_images,
};
use d2_rs_scenebuild as scene;
use std::{collections::HashMap, sync::Arc};

#[derive(Debug, Default)]
pub(super) struct PreviewImages {
    captions: HashMap<String, Option<&'static str>>,
    pictures: HashMap<String, scene::ImageResource>,
}

fn role(label: &str) -> Option<&'static str> {
    let label = label.trim().to_ascii_lowercase();
    match label.as_str() {
        "android" => Some("android"),
        "phone" | "mobile" | "smartphone" | "iphone" => Some("mobile-screen-button"),
        "cache" | "memcache" | "memcached" => Some("memory"),
        "database" | "db" | "sql" => Some("database"),
        "browser" | "web" => Some("globe"),
        "server" => Some("server"),
        "cloud" => Some("cloud"),
        name if name.split_ascii_whitespace().last() == Some("service") => Some("gears"),
        _ => None,
    }
}

impl PreviewImages {
    pub(super) fn new(target: &d2_rs_target::Diagram) -> Self {
        let mut images = Self::default();
        for shape in target.shapes() {
            if let Some(icon) = &shape.icon {
                images.record(icon.string(), &shape.text.label);
            }
        }
        for (name, image) in pinned_images::load(images.captions.keys().map(String::as_str)) {
            let (width, height) = image.pixels.dimensions();
            images.pictures.insert(
                name,
                scene::ImageResource {
                    kind: scene::ImageKind::Raster,
                    mime_type: "image/png".into(),
                    data: Arc::from(image.png.as_slice()),
                    pixel_width: width.into(),
                    pixel_height: height.into(),
                    decoded_bytes: i64::from(width) * i64::from(height) * 4,
                },
            );
        }
        images
    }

    fn record(&mut self, source: String, label: &str) {
        if !source.starts_with("https://") && !source.starts_with("http://") {
            return;
        }
        let key = role(label);
        let previous = self.captions.entry(source).or_insert(key);
        if *previous != key {
            *previous = None;
        }
    }

    fn symbol(&self, source: &str) -> Option<String> {
        let key = self.captions.get(source)?.as_ref()?;
        let pack = match *key {
            "android" => Pack::Material,
            _ => Pack::Solid,
        };
        pack.svg(key, 128, "#355b83")
    }
}

impl scene::ImageResolver for PreviewImages {
    fn resolve(
        &self,
        source: &str,
    ) -> Result<Option<scene::ImageResource>, scene::ImageResolveError> {
        if let Some(image) = self.pictures.get(source) {
            return Ok(Some(image.clone()));
        }
        if let Some(svg) = linked(source).or_else(|| self.symbol(source)) {
            return Ok(Some(scene::ImageResource {
                kind: scene::ImageKind::Svg,
                mime_type: "image/svg+xml".into(),
                data: Arc::from(svg.into_bytes()),
                pixel_width: 128,
                pixel_height: 128,
                decoded_bytes: 128 * 128 * 4,
            }));
        }
        // Never instantiate the CLI's filesystem/HTTP image resolver. Preserve
        // diagram geometry using the engine's explicit unavailable placeholder.
        Err(scene::ImageResolveError {
            unavailable: true,
            message: "Image loading is disabled in diagram previews".into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_glyphs_require_unambiguous_labels_and_never_echo_caption_or_url() {
        let mut images = PreviewImages::default();
        let link = "https://example.invalid/artwork.png";
        images.record(link.into(), "Payment service");
        let svg = images.symbol(link).unwrap();
        assert!(svg.contains("<path") && !svg.contains("Payment") && !svg.contains(link));
        images.record(link.into(), "Android");
        images.record(link.into(), "Android");
        assert!(images.symbol(link).is_none());
        images.record("local.png".into(), "Phone");
        assert!(images.symbol("local.png").is_none());
    }
}
