//! Source properties only. Sorting doesn't create specimens or grade a sample.
use super::*;
use clip_file_formats::{inspection::visual, reference};

pub(super) fn read(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    match input.family {
        Category::Image | Category::Layered if input.entry.is_photo() => {
            photo(input.entry, input.file, input.cancel, out)?
        }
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
        Category::Palette => {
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
        }
        _ => {}
    }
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
