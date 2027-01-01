//! Summary reads do not evaluate toolpaths, read textures or sample motion.
mod cad;
use super::*;
use clip_file_formats::{gcode, inspection};
use little_clip_core::model3d;

pub(super) fn read(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    match input.family {
        Category::Scene => scene(input, out)?,
        Category::Cad => cad::read(input, out)?,
        Category::Material => {
            let library = model3d::materials::inventory(input.file)?;
            out.number(Field::Materials, library.materials);
            out.number(Field::Textures, library.textures);
            appearance(&library.first, out);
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

fn scene(mut input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    if matches!(input.ext, "sog" | "spz" | "splat") {
        let (points, degree) =
            little_clip_scene::splat_header(input.file, input.ext).map_err(|e| e.to_string())?;
        out.number(Field::Points, points);
        let packed = input.ext != "splat";
        splats(&mut input, packed, degree, out);
        out.text(Field::MediaFormat, input.ext.to_ascii_uppercase());
        return Ok(());
    }
    let h = model3d::inventory(&input.entry.path, input.file, input.cancel)?;
    if input.ext == "blend"
        && input.wants(&[Field::ViewportLevels, Field::RenderLevels])
        && let Some([levels, render]) =
            little_clip_core::blend_image::subdivision_levels(input.file, input.cancel)
    {
        out.number(Field::ViewportLevels, levels);
        out.number(Field::RenderLevels, render);
    }
    if matches!(input.ext, "stl" | "obj")
        && let Some(n) = h.triangles
    {
        mesh(&mut input, n, out);
    }
    if let Some(packed) = h.splat_packed {
        splats(&mut input, packed, h.sh_degree, out);
    }
    if matches!(input.ext, "las" | "laz") {
        sample_survey(&mut input, out);
    }
    scene_fields(h, out);
    Ok(())
}

fn scene_fields(h: model3d::Inventory, out: &mut Summary) {
    out.text(Field::MediaFormat, h.format);
    out.text(Field::Units, &h.units);
    out.text(Field::Topology, h.topology);
    if let Some(crs) = h.crs {
        out.text(Field::Crs, crs)
    }
    out.text(Field::UpAxis, h.up);
    out.text(Field::Handedness, h.handed);
    if let Some(d) = h.dimensions {
        dimensions(out, d)
    }
    if let Some(bytes) = h.texture_bytes {
        out.bytes(Field::TextureRam, bytes)
    }
    for (key, value) in [
        (Field::Rigged, h.rigged),
        (Field::VertexColors, h.colors),
        (Field::Tangents, h.tangents),
    ] {
        if let Some(b) = value {
            out.flag(key, b)
        }
    }
    out.text(Field::Version, h.version);
    if let Some(m) = h.first_material {
        appearance(&m, out);
    }
    for (key, value) in [
        (Field::Vertices, h.vertices),
        (Field::Faces, h.faces),
        (Field::Triangles, h.triangles),
        (Field::Nodes, h.nodes),
        (Field::Textures, h.textures),
        (Field::Clips, h.clips),
        (Field::Duration, h.duration_ms),
        (Field::MorphTargets, h.morphs),
        (Field::UvSets, h.uv_sets),
        (Field::LevelCount, h.lod),
        (Field::Objects, h.objects),
        (Field::Points, h.points),
        (Field::FirstReturns, h.first_returns),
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
}

fn appearance(m: &model3d::materials::Appearance, out: &mut Summary) {
    out.text(Field::FirstMaterial, &m.name);
    out.text(Field::ShadingModel, &m.shading);
    for (key, value) in [
        (Field::Roughness, m.roughness),
        (Field::Shininess, m.shininess),
        (Field::Metalness, m.metalness),
        (Field::Emission, m.emission),
        (Field::Opacity, m.opacity),
        (Field::Ior, m.ior),
        (Field::Transmission, m.transmission),
        (Field::Subsurface, m.subsurface),
        (Field::Clearcoat, m.coat),
        (Field::CoatRoughness, m.coat_roughness),
        (Field::Sheen, m.sheen),
        (Field::SheenRoughness, m.sheen_roughness),
        (Field::Anisotropy, m.anisotropy),
        (Field::AnisotropyAngle, m.rotation_rad),
        (Field::Specular, m.specular),
        (Field::BumpScale, m.bump_scale),
        (Field::HeightGain, m.height_gain),
        (Field::AoStrength, m.ao_strength),
    ] {
        if let Some(v) = value {
            out.measurement(key, f64::from(v), v.to_string());
        }
    }
    for (key, value) in [
        (Field::EmissiveColor, m.emissive),
        (Field::BaseColor, m.albedo),
        (Field::ScatterColor, m.scatter_color),
        (Field::ScatterRadius, m.scatter_radius),
        (Field::SheenColor, m.sheen_color),
        (Field::SpecularColor, m.specular_color),
    ] {
        if let Some(v) = value
            && v.iter().all(|x| x.is_finite())
        {
            out.channels(key, v);
        }
    }
    for (key, value) in [
        (Field::NormalMap, m.normal),
        (Field::HeightMap, m.height),
        (Field::TwoSided, m.two_sided),
    ] {
        if let Some(v) = value {
            out.flag(key, v);
        }
    }
}

fn dimensions(out: &mut Summary, [x, y, z]: [f64; 3]) {
    for (key, n) in [
        (Field::SpanX, x),
        (Field::SpanY, y),
        (Field::SpanZ, z),
        (Field::BoxVolume, x * y * z),
        (Field::Longest, x.max(y).max(z)),
    ] {
        out.measurement(key, n, format!("{n:.4}"));
    }
}

fn mesh(input: &mut Input<'_>, triangles: u64, out: &mut Summary) {
    let inspect = [
        Field::ClosedEdges,
        Field::NonManifold,
        Field::OpenEdges,
        Field::Degenerate,
        Field::Flipped,
        Field::SelfCrossing,
        Field::SurfaceArea,
        Field::SolidVolume,
        Field::CentroidX,
        Field::CentroidY,
        Field::CentroidZ,
    ];
    if !input.wants(&inspect) {
        return;
    }
    let Some(d) = model3d::diagnostics(
        input.file,
        input.ext,
        triangles,
        input.wants(&[Field::SelfCrossing]),
        input.cancel,
    ) else {
        return;
    };
    dimensions(out, d.dimensions);
    out.flag(Field::ClosedEdges, d.closed);
    out.number(Field::OpenEdges, d.boundary);
    out.number(Field::NonManifold, d.non_manifold);
    out.number(Field::Degenerate, d.degenerate);
    if let Some(n) = d.flipped {
        out.number(Field::Flipped, n)
    }
    if let Some(n) = d.self_crossing {
        out.number(Field::SelfCrossing, n)
    }
    out.measurement(Field::SurfaceArea, d.area, format!("{:.5}", d.area));
    if let Some(v) = d.volume {
        out.measurement(Field::SolidVolume, v, format!("{v:.5}"))
    }
    if let Some(p) = d.centroid {
        for (key, x) in [Field::CentroidX, Field::CentroidY, Field::CentroidZ]
            .into_iter()
            .zip(p)
        {
            out.measurement(key, x, format!("{x:.5}"))
        }
    }
}

fn splats(input: &mut Input<'_>, packed: bool, degree: Option<u8>, out: &mut Summary) {
    out.flag(Field::PackedSplat, packed);
    if let Some(n) = degree {
        out.number(Field::ShDegree, n)
    }
    if !input.wants(Field::SPLAT_STATS) {
        return;
    }
    let Some(s) = model3d::splat_stats(input.file, input.ext, input.cancel) else {
        return;
    };
    out.channels(Field::MeanRgb, s.mean_rgb);
    out.measurement(
        Field::MeanAlpha,
        s.mean_alpha,
        format!("{:.1}%", s.mean_alpha * 100.),
    );
    for (key, value) in [
        (Field::SplatRadius, s.radius.into()),
        (Field::MeanRadius, s.mean_radius),
        (Field::MedianRadius, s.median_radius),
        (Field::MinScale, s.min_scale.into()),
        (Field::MaxScale, s.max_scale.into()),
    ] {
        out.measurement(key, value, format!("{value:.5}"))
    }
    if let Some(d) = s.density {
        out.measurement(Field::PointDensity, d, format!("{d:.3}"))
    }
}

fn sample_survey(input: &mut Input<'_>, out: &mut Summary) {
    if !input.wants(Field::SURVEY_STATS) {
        return;
    }
    let Ok(stats) = model3d::survey_stats(input.file, input.cancel) else {
        return;
    };
    out.number(Field::SurveyCount, stats.count);
    out.number(Field::MinIntensity, stats.intensity[0]);
    out.number(Field::MaxIntensity, stats.intensity[1]);
    out.measurement(
        Field::MeanIntensity,
        stats.mean_intensity,
        format!("{:.2}", stats.mean_intensity),
    );
    if let Some([lo, hi]) = stats.timed {
        for (key, t) in [
            (Field::GpsMinimum, lo),
            (Field::GpsMaximum, hi),
            (Field::GpsSpan, hi - lo),
        ] {
            out.measurement(key, t, format!("{t:.3} s"));
        }
    }
    for (key, n, d) in [
        (Field::FirstShare, stats.first, stats.valid_returns),
        (Field::LastShare, stats.last, stats.valid_returns),
        (Field::GroundShare, stats.ground, stats.count),
        (Field::TallPlants, stats.high_vegetation, stats.count),
        (Field::BuildingsShare, stats.buildings, stats.count),
    ] {
        if d > 0 {
            let percent = n as f64 * 100. / d as f64;
            out.measurement(key, percent, format!("{percent:.2}%"))
        }
    }
}
