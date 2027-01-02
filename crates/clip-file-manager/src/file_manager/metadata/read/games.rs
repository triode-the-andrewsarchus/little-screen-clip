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

pub(super) fn chess(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    let bytes = snapshot(input.file, 4 << 20)?;
    let game = clip_file_formats::inspection::chess_inventory(&bytes, input.cancel)?;
    let tag = |key: &str| {
        game.tags
            .get(key)
            .copied()
            .filter(|v| !v.is_empty() && *v != "?")
    };
    for (field, key) in [
        (Field::WhitePlayer, "White"),
        (Field::BlackPlayer, "Black"),
        (Field::Tournament, "Event"),
        (Field::Eco, "ECO"),
    ] {
        if let Some(text) = tag(key) {
            out.text(field, text.replace("\\\"", "\"").replace("\\\\", "\\"));
        }
    }
    for (field, key) in [(Field::WhiteElo, "WhiteElo"), (Field::BlackElo, "BlackElo")] {
        if let Some(elo) = tag(key).and_then(|s| s.parse::<u32>().ok()) {
            out.number(field, elo);
        }
    }
    if let Some(result) = game.result {
        out.text(Field::GameResult, result);
    }
    if let Some(plies) = game.plies {
        out.number(Field::Plies, plies);
    }
    if let Some(date) = tag("EventDate")
        .and_then(pgn_date)
        .or_else(|| tag("Date").and_then(pgn_date))
    {
        out.text(Field::EventDate, date);
    }
    Ok(())
}

fn pgn_date(value: &str) -> Option<String> {
    let mut parts = value.split('.');
    let year = parts.next()?.parse::<u16>().ok()?;
    let mut shown = format!("{year:04}");
    let Some(month) = parts
        .next()
        .and_then(|s| s.parse::<u32>().ok())
        .filter(|n| (1..=12).contains(n))
    else {
        return Some(shown);
    };
    shown.push_str(&format!("-{month:02}"));
    if let Some(day) = parts.next().and_then(|s| s.parse::<u32>().ok())
        && chrono::NaiveDate::from_ymd_opt(year.into(), month, day).is_some()
    {
        shown.push_str(&format!("-{day:02}"));
    }
    Some(shown)
}
