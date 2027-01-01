//! Source properties only. Sorting doesn't create specimens or grade a sample.
use super::*;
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
                out.number(Field::Duration, n)
            }
            if let Some(n) = info.layers {
                out.number(Field::Layers, n)
            }
        }
        Category::Image => image(input, out)?,
        Category::Brushes => out.number(
            Field::BrushCount,
            little_clip_core::brushes::count_brushes(&input.entry.path, input.cancel)?,
        ),
        Category::Font => font(input, out)?,
        Category::ColorProfile => {
            let profile = visual::ProfileHeader::read(&prefix(input.file, 128)?)
                .ok_or("Invalid ICC header")?;
            out.text(Field::ColorSpace, profile.space);
            out.text(Field::DeviceClass, profile.class);
            out.text(Field::Pcs, profile.pcs);
            out.text(Field::Version, profile.version);
        }
        Category::Lut => {
            let bytes = prefix(input.file, 64 << 10)?;
            let grid = reference::CubeHeader::read(&String::from_utf8_lossy(&bytes))
                .ok_or("No 3D LUT header")?;
            out.amount(Field::Grid, grid.n as u64, format!("{}³", grid.n));
            out.text(Field::Title, grid.title);
            out.number(Field::Colors, grid.n.pow(3));
            out.channels(Field::DomainMin, grid.min);
            out.channels(Field::DomainMax, grid.max);
        }
        Category::Palette => palette(input, out)?,
        _ => {}
    }
    Ok(())
}

fn image(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    let (w, h) = match input.ext {
        "ktx" | "ktx2" | "vtf" | "dds" => {
            visual::Texture::dimensions(&prefix(input.file, 148)?, input.ext)?
        }
        "bpg" | "jxr" | "wdp" | "dpx" | "dupx" => {
            inspection::raster_dimensions(input.file, input.ext)?
        }
        "lottie" => little_clip_core::animation::lottie::dimensions(input.file)?,
        "heics" | "heifs" => inspection::paging::sequence_dimensions(input.file, input.cancel)?,
        _ if input.entry.is_photo() => return photo(input.entry, input.file, input.cancel, out),
        _ => return Ok(()),
    };
    out.dimensions(w, h);
    Ok(())
}

fn font(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    let path = &input.entry.path;
    let font = match input.ext {
        "ttf" | "ttc" | "otf" | "otc" | "eot" | "woff" | "woff2" => {
            crate::file_manager::font_strip::info(path, input.file, input.cancel)?
        }
        "sfd" | "pfa" | "pfb" | "afm" | "bdf" => {
            visual::font_info(&prefix(input.file, 256 << 10)?, input.ext, input.cancel)?
        }
        _ => {
            let ext = little_clip_core::file_format::inspection_extension(path);
            visual::font_info(
                &snapshot(input.file, 16 << 20)?,
                ext.as_deref().unwrap_or(input.ext),
                input.cancel,
            )?
        }
    };
    out.text(Field::FontFamily, font.family);
    out.text(Field::Style, font.style);
    for (field, n) in [
        (Field::Weight, font.weight),
        (Field::Glyphs, font.glyphs),
        (Field::Faces, font.faces),
        (Field::Height, font.height),
    ] {
        if let Some(v) = n {
            out.number(field, v)
        }
    }
    Ok(())
}

fn design(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    match input.ext {
        "afphoto" | "afpub" | "afdesign" => {
            let info = inspection::affinity_inventory(input.file)?;
            out.number(Field::Version, info.version);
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
    use little_clip_core::{kra_image, psd_image, xcf_image};
    let info = match ext {
        "psd" => psd_image::inventory(file)?,
        "kra" | "ora" => kra_image::inspect_file(file)?.into(),
        "xcf" => xcf_image::inventory(
            &prefix(file, 1 << 20)?,
            file.metadata().map_err(|e| e.to_string())?.len(),
        )?,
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
