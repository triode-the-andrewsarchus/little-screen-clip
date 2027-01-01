//! Render one bounded dotLottie window in the read-only preview sandbox.
//! tlottie accepts JSON bytes and has no file or network resolver.
#![forbid(unsafe_code)]

#[cfg(test)]
mod tests;

use little_clip_core::{kernel_interface, zip_content};
use serde::Deserialize;
use serde_json::json;
use std::{
    fs::File,
    io::{self, Write},
    path::Path,
};
use tlottie::{CPURenderer, Composition, Limits, RenderOptions};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const JSON_LIMIT: usize = 8 << 20;

#[derive(Deserialize)]
struct Manifest {
    animations: Vec<Animation>,
}

#[derive(Deserialize)]
struct Animation {
    id: String,
}

#[derive(Deserialize)]
struct LayerIndex {
    #[serde(default)]
    layers: Vec<Layer>,
    #[serde(default)]
    assets: Vec<Precomp>,
}

#[derive(Deserialize)]
struct Precomp {
    #[serde(default)]
    layers: Vec<Layer>,
}

#[derive(Deserialize)]
struct Layer {
    ty: Option<u32>,
}

struct Document {
    sections: Vec<String>,
    composition: Composition,
    omitted_images: bool,
}

fn document(file: File, section: usize) -> Result<Document> {
    let mut archive = zip_content::archive_file(file, 128 << 20)?;
    let manifest = zip_content::entry(&mut archive, "manifest.json", JSON_LIMIT)?;
    let manifest: Manifest = serde_json::from_slice(&manifest)?;
    let sections: Vec<_> = manifest
        .animations
        .into_iter()
        .take(256)
        .map(|a| a.id)
        .collect();
    if sections.iter().any(|id| {
        id.is_empty()
            || id.len() > 480
            || id.chars().count() > 120
            || id.contains(['/', '\\'])
            || id.chars().any(char::is_control)
    }) {
        return Err("Invalid animation identifier".into());
    }
    let name = sections.get(section).ok_or("Invalid animation selection")?;
    let key = ["a", "animations"]
        .map(|dir| format!("{dir}/{name}.json"))
        .into_iter()
        .find(|key| archive.index_for_name(key).is_some())
        .ok_or("Missing animation")?;
    let raw = zip_content::entry(&mut archive, &key, JSON_LIMIT)?;
    let index: LayerIndex = serde_json::from_slice(&raw)?;
    // Asset paths can also point to audio or unused images. Inspect layer
    // types instead, including image layers inside precompositions.
    let omitted_images = index
        .layers
        .iter()
        .chain(index.assets.iter().flat_map(|asset| &asset.layers))
        .any(|layer| layer.ty == Some(2));
    let composition = Composition::parse(&raw, &Limits::default())?;
    Ok(Document {
        sections,
        composition,
        omitted_images,
    })
}

fn render(doc: Document, first: usize, large: bool, mut output: impl Write) -> Result<()> {
    let composition = doc.composition;
    let total = composition.frame_count() as usize;
    let fps = composition.frame_rate;
    let (w, h) = (composition.width, composition.height);
    if w.min(h) == 0 || !(0.0 < fps && fps <= 1000.) || first >= total || total > 1_000_000 {
        return Err("Invalid animation timeline".into());
    }
    let (edge, window) = if large { (320., 64) } else { (144., 12) };
    let scale = edge / f64::from(w.max(h));
    let scaled = |n| (f64::from(n) * scale).round_ties_even().max(1.) as u32;
    let (width, height) = (scaled(w), scaled(h));
    let count = (total - first).min(window);
    let header = json!({
        "width":width, "height":height, "count":count, "first":first, "total":total,
        "fps":fps, "pages":total, "sections":doc.sections, "omitted_images":doc.omitted_images,
    });
    writeln!(output, "{header}")?;
    let mut renderer = CPURenderer::new(composition);
    let mut pixels = vec![0; (width * height) as usize];
    for frame in first..first + count {
        renderer.render(
            frame as f32,
            &mut pixels,
            width,
            height,
            RenderOptions::default(),
        )?;
        // The renderer writes premultiplied 0xAABBGGRR words.
        #[cfg(target_endian = "big")]
        pixels.iter_mut().for_each(|p| *p = p.to_le());
        output.write_all(bytemuck::cast_slice(&pixels))?;
    }
    Ok(())
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let first = args.next().ok_or("Missing frame")?.parse()?;
    let section = args.next().ok_or("Missing animation")?.parse()?;
    let large = match args.next().as_deref() {
        Some("large") => true,
        Some("small") => false,
        _ => return Err("Missing render size".into()),
    };
    let file = kernel_interface::open_content(Path::new("/input"), false)?;
    let doc = document(file, section)?;
    render(doc, first, large, io::stdout().lock())
}
