//! Summary reads do not evaluate toolpaths, read textures or sample motion.
use super::*;
use clip_file_formats::{gcode, inspection};
use little_clip_core::model3d;

pub(super) fn read(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    match input.family {
        Category::Scene => scene(input, out)?,
        Category::Material => {
            let library = model3d::materials::inventory(input.file)?;
            out.number(Field::Materials, library.materials);
            out.number(Field::Textures, library.textures);
            out.text(Field::FirstMaterial, library.name);
            for (key, value) in [
                (Field::Shininess, library.shininess),
                (Field::Roughness, library.roughness),
            ] {
                if let Some(value) = value {
                    out.measurement(key, f64::from(value), value.to_string());
                }
            }
        }
        Category::Motion => {
            let h = model3d::motion_header(&prefix(input.file, 512 << 10)?)?;
            out.number(Field::Frames, h.frames);
            out.number(Field::Joints, h.joints);
            out.number(Field::Channels, h.channels);
            let fps = f64::from(h.fps);
            out.measurement(Field::Fps, fps, format!("{fps:.2} fps"));
            out.number(
                Field::Duration,
                (h.frames as f64 * 1000. / fps).round() as u64,
            );
        }
        Category::Laser => {
            let info =
                inspection::lightburn::inventory(&snapshot(input.file, 8 << 20)?, input.cancel)?;
            out.number(Field::Layers, info.layers);
            out.number(Field::EnabledLayers, info.enabled);
            out.number(Field::Engraving, info.engraving);
            out.number(Field::Vectors, info.paths);
            out.number(Field::Bitmaps, info.images);
        }
        Category::Fabrication => print_job(input, out)?,
        _ => {}
    }
    Ok(())
}

fn print_job(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    let (layers, height, seconds) = if matches!(input.ext, "gco" | "gcode") {
        let job = gcode::inventory(input.file)?;
        out.text(Field::Slicer, job.slicer);
        out.text(Field::Printer, job.printer);
        out.text(Field::Filament, job.material);
        (job.layers, job.height_mm, job.seconds)
    } else {
        let h = inspection::resin_inventory(input.file, input.ext)?;
        out.dimensions(h.width, h.height);
        if h.exposure > 0. {
            out.measurement(
                Field::Exposure,
                h.exposure.into(),
                format!("{} s", h.exposure),
            );
        }
        (
            Some(h.layers),
            Some(h.height_mm),
            Some(u64::from(h.seconds)),
        )
    };
    if let Some(n) = layers {
        out.number(Field::Layers, n)
    }
    if let Some(h) = height {
        out.measurement(Field::LayerHeight, h.into(), format!("{h} mm"))
    }
    if let Some(s) = seconds.filter(|s| *s > 0) {
        out.amount(
            Field::PrintTime,
            s,
            format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60),
        );
    }
    Ok(())
}

fn scene(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    if matches!(input.ext, "sog" | "spz" | "splat") {
        let points =
            little_clip_scene::point_count(input.file, input.ext).map_err(|e| e.to_string())?;
        out.number(Field::Points, points);
        out.text(Field::MediaFormat, input.ext.to_ascii_uppercase());
        return Ok(());
    }
    let h = model3d::inventory(&input.entry.path, input.file, input.cancel)?;
    out.text(Field::MediaFormat, h.format);
    out.text(Field::Version, h.version);
    for (key, value) in [
        (Field::Vertices, h.vertices),
        (Field::Faces, h.faces),
        (Field::Objects, h.objects),
        (Field::Points, h.points),
        (Field::Cameras, h.cameras),
        (Field::Scans, h.scans),
        (Field::Photos, h.images),
        (Field::Materials, h.materials),
        (Field::Joints, h.joints),
    ] {
        if let Some(n) = value {
            out.number(key, n)
        }
    }
    Ok(())
}
