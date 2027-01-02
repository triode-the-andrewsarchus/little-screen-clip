use super::*;
use clip_file_formats::inspection::levels;
pub(super) fn world(entry: &Entry, cancel: &AtomicBool) -> ResultSummary {
    let mut marker = entry.open_world_marker()?;
    let mut info = levels::inventory(&mut marker, "dat", cancel).unwrap_or_default();
    let world = little_clip_core::minecraft::World::open(&entry.path, cancel)?;
    if info.title.is_empty() {
        info.title = world.title
    }
    if info.minecraft.dimensions.is_empty() {
        info.minecraft.dimensions = world
            .dimensions
            .iter()
            .map(|d| d.name)
            .collect::<Vec<_>>()
            .join(", ");
    }
    info.regions = Some(world.dimensions.iter().map(|d| d.positions().count()).sum());
    entry.open_world_marker()?;
    let mut out = Summary::default();
    publish(info, &mut out);
    Ok(out)
}
pub(super) fn read(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    let info = levels::inventory(input.file, input.ext, input.cancel)?;
    if info.engine == "Source"
        && let Some(bytes) = input.entry.game_companion_bytes()
        && let Some((regions, area)) =
            levels::navigation(&bytes, input.entry.size_bytes, input.cancel)
    {
        out.number(Field::NavAreas, regions);
        out.measurement(Field::NavSurface, area, format!("≈{area:.1} u²"));
    }
    if input.ext == "godot"
        && let Some(bytes) = input.entry.game_companion_bytes()
        && let Some(platforms) = levels::export_platforms(&bytes)
    {
        out.text(Field::Platforms, platforms);
    }
    publish(info, out);
    Ok(())
}
fn publish(info: levels::Properties, out: &mut Summary) {
    out.text(Field::MediaFormat, info.format);
    out.text(Field::Title, info.title);
    out.text(Field::Version, info.version);
    out.text(Field::GameEngine, info.engine);
    out.text(Field::EngineVersion, info.engine_version);
    out.text(Field::RootNode, info.root_node);
    let map = info.map;
    out.text(Field::ShaderName, map.shader);
    out.text(Field::SurfaceProp, map.surface);
    if let Some(scale) = map.lightmap_scale {
        out.number(Field::LightmapScale, scale);
    }
    if let Some(lit) = map.baked {
        out.flag(Field::BakedLights, lit);
    }
    let mc = info.minecraft;
    out.text(Field::GameMode, mc.mode);
    out.text(Field::Generator, mc.generator);
    out.text(Field::WorldDimensions, mc.dimensions);
    out.text(Field::MinEngine, mc.min_engine);
    out.text(Field::PackId, mc.pack_uuid);
    out.text(Field::PackVersion, mc.pack_version);
    if let Some(seed) = mc.seed {
        out.integer(Field::Seed, seed);
    }
    for (field, value) in [
        (Field::Resources, info.resources),
        (Field::Dependencies, info.dependencies),
        (Field::Plugins, info.plugins),
        (Field::Entities, info.entities),
        (Field::Vertices, info.vertices),
        (Field::Faces, info.faces),
        (Field::Regions, info.regions),
        (Field::Chunks, info.chunks),
        (Field::Maps, info.maps),
        (Field::GameGraphics, info.graphics),
        (Field::GameSounds, info.sounds),
        (Field::Models, info.models),
        (Field::BrushCount, map.brushes),
        (Field::PhysicsSolids, map.solids),
        (Field::CollisionHulls, map.hulls),
        (Field::BlockPalette, mc.palette),
        (Field::BlockVolume, mc.blocks),
        (Field::BlockEntities, mc.block_entities),
    ] {
        if let Some(n) = value {
            out.number(field, n)
        }
    }
    if let Some(shape) = info.shape {
        out.shape(&shape)
    }
    for (field, coord) in [Field::SpawnX, Field::SpawnZ].into_iter().zip(info.spawn) {
        if let Some(x) = coord {
            out.measurement(field, f64::from(x), x.to_string())
        }
    }
    if let Some(n) = info.unpacked {
        out.bytes(Field::Unpacked, n)
    }
}
