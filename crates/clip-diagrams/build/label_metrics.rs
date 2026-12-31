//! Generate the small type scale shared by passive BlockDiag previews.
//! The reference layout measures pixel-aligned glyphs. Rounding unhinted
//! font units instead can lose a pixel on every message in a sequence.
use skrifa::{
    FontRef, MetadataProvider,
    instance::{LocationRef, Size},
    outline::{DrawSettings, Engine, HintingInstance, HintingOptions, OutlinePen},
};
use std::{fs, path::Path};

pub(super) fn generate(root: &Path, out: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let data =
        fs::read(root.join("crates/little-clip-render/assets/fonts/graphviz/Arimo[wght].ttf"))?;
    let font = FontRef::new(&data)?;
    let outlines = font.outline_glyphs();
    let chars = font.charmap();
    let mut scale = Vec::new();
    for px in 4..=28 {
        let size = Size::new(px as f32);
        let location = LocationRef::default();
        let metrics = font.glyph_metrics(size, location);
        let options = HintingOptions {
            engine: Engine::Auto(None),
            ..Default::default()
        };
        let hint = HintingInstance::new(&outlines, size, location, options)?;
        let mut glyphs = Vec::new();
        for c in ' '..='~' {
            let id = chars.map(c).ok_or("Missing ASCII glyph")?;
            let advance = metrics.advance_width(id).ok_or("Missing glyph width")?;
            let glyph = outlines.get(id).ok_or("Missing glyph outline")?;
            let mut bounds = InkBounds::default();
            glyph.draw(DrawSettings::hinted(&hint, false), &mut bounds)?;
            glyphs.push((
                (advance * 64.).round() as u16,
                bounds.above.ceil() as u8,
                bounds.below.ceil() as u8,
                bounds.left.floor() as i8,
                bounds.right.ceil() as u8,
            ));
        }
        scale.push(glyphs);
    }
    fs::write(out.join("arimo_metrics.rs"), format!("{scale:?}"))?;
    Ok(())
}

// Collect the control box relative to the glyph origin. No raster
// allocation or host font configuration is needed.
#[derive(Default)]
struct InkBounds {
    left: f32,
    right: f32,
    above: f32,
    below: f32,
}

impl OutlinePen for InkBounds {
    fn move_to(&mut self, x: f32, y: f32) {
        self.left = self.left.min(x);
        self.right = self.right.max(x);
        self.above = self.above.max(y);
        self.below = self.below.max(-y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.move_to(x, y);
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.move_to(cx, cy);
        self.move_to(x, y);
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.move_to(a, b);
        self.quad_to(c, d, x, y);
    }
    fn close(&mut self) {}
}
