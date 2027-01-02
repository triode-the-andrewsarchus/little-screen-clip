//! Source properties only. Sorting doesn't create specimens or grade a sample.
use super::*;
mod animation;
mod font;
mod layers;
mod photo;
mod raster;
use clip_file_formats::{
    inspection::{self, visual},
    reference,
};

pub(super) fn read(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    match input.family {
        Category::Layered | Category::PageLayout | Category::VectorDesign => design(input, out)?,
        Category::Sprite => {
            let info = reference::sprite::inventory(input.file, input.cancel)?;
            out.dimensions(info.width, info.height);
            out.number(Field::Frames, info.frames);
            if let Some(n) = info.duration_ms {
                animation::timing(out, info.frames as u64, n as f64 / 1000.)
            }
            if let Some(n) = info.layers {
                out.number(Field::Layers, n)
            }
        }
        Category::Image => image(input, out)?,
        Category::Brushes => {
            let (count, engine) =
                little_clip_core::brushes::inventory(&input.entry.path, input.cancel)?;
            out.number(Field::BrushCount, count);
            out.text(Field::BrushEngine, engine);
        }
        Category::Font => font::read(input, out)?,
        Category::ColorProfile => {
            let bytes = prefix(input.file, 2 << 20)?;
            if let Some(name) = visual::ProfileHeader::description(&bytes) {
                out.text(Field::Icc, name);
            }
            let profile = visual::ProfileHeader::read(&bytes).ok_or("Invalid ICC header")?;
            out.text(Field::ColorSpace, profile.space);
            out.text(Field::DeviceClass, profile.class);
            out.text(Field::Pcs, profile.pcs);
            out.text(Field::Version, profile.version);
        }
        Category::Lut => {
            let bytes = prefix(input.file, 64 << 10)?;
            lut(&String::from_utf8_lossy(&bytes), out)?;
        }
        Category::Palette => palette(input, out)?,
        _ => {}
    }
    Ok(())
}

pub(super) fn embroidery(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    let design = little_clip_core::embroidery::inventory(input.file, input.ext, input.cancel)?;
    let [w, h] = design.size_mm();
    out.number(Field::Stitches, design.stitches);
    out.number(Field::ThreadChanges, design.thread_changes);
    out.measurement(Field::PatternWidth, w, format!("{w:.1} mm"));
    out.measurement(Field::PatternHeight, h, format!("{h:.1} mm"));
    out.measurement(
        Field::ThreadLength,
        design.thread_m,
        format!("{:.3} m", design.thread_m),
    );
    if let Some(stops) = design.stops {
        out.number(Field::Stops, stops);
    }
    Ok(())
}

fn image(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    let (w, h) = match input.ext {
        "ktx" | "ktx2" | "vtf" | "dds" => {
            // A VTF resource directory can span 4096 eight-byte entries.
            let limit = if input.ext == "vtf" {
                80 + 4096 * 8
            } else {
                148
            };
            let info = visual::Texture::inventory(&prefix(input.file, limit)?, input.ext)?;
            photo::texture(&Default::default(), &input.entry.path, out);
            out.number(Field::Mipmaps, info.levels);
            out.text(Field::TextureFormat, info.encoding);
            out.text(Field::TextureTarget, info.target);
            out.number(
                if info.frames {
                    Field::Frames
                } else {
                    Field::Layers
                },
                info.layers,
            );
            info.dimensions
        }
        "bpg" | "jxr" | "wdp" | "dpx" | "dupx" => {
            inspection::raster_dimensions(input.file, input.ext)?
        }
        "lottie" => animation::lottie(input.file, out)?,
        "heics" | "heifs" => {
            let seq = inspection::paging::sequence_info(input.file, input.cancel)?;
            out.flag(Field::Alpha, seq.alpha);
            if let Some((n, sec)) = seq.timing {
                animation::timing(out, n, sec)
            }
            seq.dimensions
        }
        "svg" | "svgz" => svg(input, out)?,
        _ if input.entry.is_photo() => return photo::read(input, out),
        _ => return Ok(()),
    };
    out.dimensions(w, h);
    Ok(())
}

fn svg(input: Input<'_>, out: &mut Summary) -> Result<(u32, u32), String> {
    use little_clip_core::svg_image;
    let data = prefix(input.file, 4 << 20)?;
    if input.entry.size_bytes == data.len() as u64
        && let Some(info) = svg_image::inventory(&data)
    {
        if let Some(b) = info.view_box {
            out.text(Field::ViewBox, b)
        }
        out.number(Field::Objects, info.objects);
        out.number(Field::Paths, info.paths);
        out.number(Field::Fonts, info.fonts);
        out.number(Field::RasterImages, info.images);
        out.flag(Field::Stylesheet, info.css);
    }
    Ok(svg_image::dimensions(&data).unwrap_or_default())
}

fn lut(text: &str, out: &mut Summary) -> Result<(), String> {
    for line in text.lines().take(100) {
        let Some((name, value)) = line
            .trim()
            .strip_prefix('#')
            .and_then(|s| s.split_once([':', '=']))
        else {
            continue;
        };
        let field = match name.trim().to_ascii_lowercase().as_str() {
            "input" | "input space" | "input color space" | "input colorspace" | "input gamma" => {
                Field::LutInput
            }
            "output" | "output space" | "output color space" | "output colorspace"
            | "output gamma" => Field::LutOutput,
            _ => continue,
        };
        out.text(field, value);
    }
    if let Some(grid) = reference::CubeHeader::read(text) {
        out.text(Field::LutType, "3D");
        out.amount(Field::Grid, grid.n as u64, format!("{}³", grid.n));
        out.text(Field::Title, grid.title);
        out.number(Field::Colors, grid.n.pow(3));
        out.channels(Field::DomainMin, grid.min);
        out.channels(Field::DomainMax, grid.max);
    } else {
        let n = text
            .lines()
            .flat_map(|s| s.trim().strip_prefix("LUT_1D_SIZE "))
            .find_map(|s| s.trim().parse::<u32>().ok())
            .filter(|n| (2..=65536).contains(n))
            .ok_or("Missing LUT header")?;
        out.text(Field::LutType, "1D");
        out.number(Field::Grid, n);
        out.number(Field::Colors, n);
    }
    Ok(())
}

fn design(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    match input.ext {
        "afphoto" | "afpub" | "afdesign" => {
            let info = inspection::affinity_inventory(input.file)?;
            out.text(Field::Version, info.version.to_string());
            out.number(Field::Revision, info.revision);
            if let Some(t) = info.timestamp {
                out.timestamp(Field::Saved, t)
            }
        }
        "drm" => out.number(
            Field::Blocks,
            inspection::artwork::dreams_blocks(input.file, input.entry.size_bytes)?,
        ),
        _ if input.family == Category::Layered => layers(input.file, input.ext, input.cancel, out)?,
        _ => layout(
            inspection::artwork::layout_info(input.file, input.ext, input.cancel)?,
            out,
        ),
    }
    Ok(())
}

pub(super) fn layers(
    file: &mut File,
    ext: &str,
    cancel: &AtomicBool,
    out: &mut Summary,
) -> Result<(), String> {
    let info = match ext {
        "psd" | "kra" | "ora" | "xcf" => layers::metadata(file, ext, out)?,
        _ => inspection::layer_inventory(file, ext, cancel)?,
    };
    if let Some((w, h)) = info.dimensions {
        out.dimensions(w, h)
    }
    if let Some(n) = info.layers {
        out.number(Field::Layers, n)
    }
    if let Some(n) = info.depth {
        out.number(Field::ColorDepth, n)
    }
    // OpenRaster uses the document format as the viewer's fallback label.
    if info.color_mode != "OpenRaster" {
        out.text(Field::ColorSpace, info.color_mode);
    }
    Ok(())
}

fn layout(info: inspection::artwork::LayoutInfo, out: &mut Summary) {
    for (field, count) in [
        (Field::Pages, info.pages),
        (Field::Artboards, info.artboards),
        (Field::Components, info.components),
        (Field::LayoutFonts, info.fonts),
        (Field::Swatches, info.swatches),
        (Field::Styles, info.styles),
        (Field::Spreads, info.spreads),
        (Field::Frames, info.frames),
        (Field::Layers, info.layers),
        (Field::Paths, info.paths),
        (Field::Objects, info.objects),
        (Field::DrawingRecords, info.records),
        (Field::Links, info.links),
    ] {
        if let Some(n) = count {
            out.number(field, n)
        }
    }
    out.text(Field::Title, info.title);
    out.text(Field::Version, info.version);
    if let Some(size) = info.paper_points {
        for (field, pts) in [Field::PaperWidth, Field::PaperHeight]
            .into_iter()
            .zip(size)
        {
            if pts > 0. {
                out.measurement(field, pts, format!("{pts:.1} pt"))
            }
        }
    }
}

fn palette(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    let bytes = snapshot(input.file, 4 << 20)?;
    let colors = reference::swatches(input.ext, &bytes)?;
    let count = colors.len();
    if count == 4096 {
        out.amount(Field::Colors, 4096, "4096+".into())
    } else {
        out.number(Field::Colors, count)
    }
    out.text(Field::MediaFormat, input.ext.to_ascii_uppercase());
    if bytes.starts_with(b"GIMP Palette")
        && let Some(name) = String::from_utf8_lossy(&bytes)
            .lines()
            .take(16)
            .find_map(|s| s.strip_prefix("Name:"))
    {
        out.text(Field::Title, name);
    }
    Ok(())
}
