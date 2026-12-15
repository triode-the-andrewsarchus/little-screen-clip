//! Rasterize only the built-in icon set. egui caches each uploaded texture
//! by URI and size hint, so no second cache of CPU pixels is needed here.
use super::Icon;
use egui::load::{ImageLoadResult, ImageLoader, ImagePoll, LoadError, SizeHint};
use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg,
};
use std::sync::Arc;

struct Icons;

pub fn install(ctx: &egui::Context) {
    if !ctx.is_loader_installed(Icons.id()) {
        ctx.add_image_loader(Arc::new(Icons));
    }
}

impl ImageLoader for Icons {
    fn id(&self) -> &str {
        egui::generate_loader_id!(Icons)
    }

    fn load(&self, _: &egui::Context, uri: &str, hint: SizeHint) -> ImageLoadResult {
        let icon = Icon::ALL
            .iter()
            .find(|icon| icon.uri() == uri)
            .ok_or(LoadError::NotSupported)?;
        let tree = usvg::Tree::from_data(icon.svg_bytes(), &usvg::Options::default())
            .map_err(|error| LoadError::Loading(error.to_string()))?;
        let size = tree.size();
        let scale = match hint {
            SizeHint::Scale(value) => egui::Vec2::splat(value.into_inner()),
            SizeHint::Width(pixels) => egui::Vec2::splat(pixels as f32 / size.width()),
            SizeHint::Height(pixels) => egui::Vec2::splat(pixels as f32 / size.height()),
            SizeHint::Size {
                width,
                height,
                maintain_aspect_ratio,
            } => {
                let x = width as f32 / size.width();
                let y = height as f32 / size.height();
                if maintain_aspect_ratio {
                    egui::Vec2::splat(x.min(y))
                } else {
                    egui::vec2(x, y)
                }
            }
        };
        let width = (size.width() * scale.x).round() as u32;
        let height = (size.height() * scale.y).round() as u32;
        if width.max(height) > 2048 {
            return Err(LoadError::Loading("Icon exceeds the raster limit".into()));
        }
        let mut pixmap = Pixmap::new(width, height)
            .ok_or_else(|| LoadError::Loading("Invalid icon dimensions".into()))?;
        let transform =
            Transform::from_scale(width as f32 / size.width(), height as f32 / size.height());
        resvg::render(&tree, transform, &mut pixmap.as_mut());
        let image = egui::ColorImage::from_rgba_premultiplied(
            [width as usize, height as usize],
            pixmap.data(),
        );
        Ok(ImagePoll::Ready {
            image: Arc::new(image),
        })
    }

    fn forget(&self, _: &str) {}
    fn forget_all(&self) {}
    fn byte_size(&self) -> usize {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loader_only_rasterizes_known_uris_at_bounded_sizes() {
        let ctx = egui::Context::default();
        assert!(matches!(
            Icons.load(&ctx, "bytes://icons/unknown.svg", SizeHint::Width(32)),
            Err(LoadError::NotSupported)
        ));
        assert!(matches!(
            Icons.load(&ctx, Icon::Folder.uri(), SizeHint::Width(u32::MAX)),
            Err(LoadError::Loading(_))
        ));
    }
}
