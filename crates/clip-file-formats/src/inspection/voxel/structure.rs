use super::{Block, Report, Visual, Voxel, check, nbt::Tag};
use std::{collections::HashMap, sync::atomic::AtomicBool};

const MAX_CELLS: usize = 8 << 20;
const MAX_DRAWN: usize = 16_384;
const MAX_PALETTE: usize = 4096;

struct Model<'a> {
    palette: HashMap<String, usize>,
    counts: Vec<usize>,
    occupied: HashMap<[i32; 3], usize>,
    step: i32,
    min: [i32; 3],
    max: [i32; 3],
    volume: usize,
    tiles: usize,
    cancel: &'a AtomicBool,
}

pub(super) fn read(root: &Tag<'_>, ext: &str, cancel: &AtomicBool) -> Result<Report, String> {
    let mut model = Model {
        palette: HashMap::new(),
        counts: Vec::new(),
        occupied: HashMap::new(),
        step: 1,
        min: [i32::MAX; 3],
        max: [i32::MIN; 3],
        volume: 0,
        tiles: 0,
        cancel,
    };
    let title = match ext {
        "schematic" => {
            classic(&mut model, root)?;
            "WorldEdit"
        }
        "schem" => {
            sponge(&mut model, root.get("Schematic").unwrap_or(root))?;
            "Sponge"
        }
        "litematic" => {
            let regions = root.field("Regions")?.children();
            if regions.is_empty() || regions.len() > 1024 {
                return Err("Missing or excessive Litematica regions".into());
            }
            for region in regions {
                litematic(&mut model, region)?;
            }
            "Litematica"
        }
        _ => return Err("Unknown structure type".into()),
    };
    model.finish(title)
}

impl Model<'_> {
    fn material(&mut self, name: String) -> Result<usize, String> {
        if name.is_empty() || name.len() > 1024 {
            return Err("Invalid block state name".into());
        }
        if let Some(&index) = self.palette.get(&name) {
            return Ok(index);
        }
        let row = self.counts.len();
        if row == MAX_PALETTE {
            return Err("Too many block states".into());
        }
        self.counts.push(0);
        self.palette.insert(name, row);
        Ok(row)
    }

    fn fill(
        &mut self,
        origin: [i32; 3],
        size: [i32; 3],
        mut next: impl FnMut(usize) -> Result<Option<usize>, String>,
    ) -> Result<(), String> {
        let mut count = 1usize;
        for axis in 0..3 {
            let n = size[axis];
            if n <= 0 || origin[axis].unsigned_abs() > 32_000_000 {
                return Err("Unsupported schematic bounds".into());
            }
            count = count
                .checked_mul(n as usize)
                .filter(|&v| v <= MAX_CELLS - self.volume)
                .ok_or("Schematic exceeds block limit")?;
            self.min[axis] = self.min[axis].min(origin[axis]);
            self.max[axis] = self.max[axis].max(origin[axis] + n - 1);
        }
        self.volume += count;
        let [width, _, length] = size;
        for i in 0..count {
            if i.is_multiple_of(4096) {
                check(self.cancel)?;
            }
            let Some(row) = next(i)? else { continue };
            self.counts[row] += 1;
            let i = i as i32;
            let local = [i % width, i / width / length, i / width % length];
            let key = std::array::from_fn(|a| (origin[a] + local[a]).div_euclid(self.step));
            self.occupied.insert(key, row);
            if self.occupied.len() > MAX_DRAWN {
                self.reduce();
            }
        }
        Ok(())
    }

    // Coarsen spatially, not by skipping a fixed stride of source indices:
    // thin layers stay visible. Pick the first occupied position consistently.
    fn reduce(&mut self) {
        self.step *= 2;
        let mut occupied: Vec<_> = self.occupied.drain().collect();
        occupied.sort_unstable();
        for (pos, row) in occupied {
            self.occupied
                .entry(pos.map(|n| n.div_euclid(2)))
                .or_insert(row);
        }
    }

    fn finish(self, title: &str) -> Result<Report, String> {
        let [x, y, z] = std::array::from_fn(|a| self.max[a] - self.min[a] + 1);
        let mut report = Report::new(format!("Minecraft · {title}"));
        report.summary = format!(
            "{x} × {y} × {z} · {} cells · {} non-air · {} states · {} block entities",
            self.volume,
            self.counts.iter().sum::<usize>(),
            self.counts.len(),
            self.tiles
        );
        if self.step > 1 {
            report.summary += &format!(" · preview grouped into {}³ cells", self.step);
            report.limited = true;
        }
        let mut colors = Vec::new();
        let mut palette: Vec<_> = self.palette.into_iter().collect();
        palette.sort_unstable_by_key(|(_, i)| *i);
        for (name, i) in palette {
            let color = block_color(&name);
            colors.push(color);
            if !report.row(
                &name,
                format!("{} blocks", self.counts[i]),
                format!(
                    "{name}\nPreview color #{:02x}{:02x}{:02x}",
                    color[0], color[1], color[2]
                ),
            ) {
                return Err("Block palette exceeds record budget".into());
            }
        }
        let mut blocks = Vec::new();
        for (&pos, &row) in &self.occupied {
            let mut neighbors = 0;
            for face in 0..6 {
                let mut other = pos;
                other[face / 2] += if face % 2 == 0 { -1 } else { 1 };
                if self.occupied.contains_key(&other) {
                    neighbors |= 1 << face;
                }
            }
            blocks.push(Block {
                pos,
                row,
                neighbors,
            });
        }
        if !blocks.is_empty() {
            blocks.sort_unstable_by_key(|b| b.pos);
            report.visual = Visual::Voxel(Box::new(Voxel {
                generation: fastrand::u64(..),
                blocks,
                colors,
                min: self.min,
                max: self.max,
                step: self.step,
            }));
        } else {
            report.row("Structure", "No occupied blocks", "All cells contain air.");
        }
        Ok(report)
    }
}

fn dimensions(tag: &Tag<'_>) -> Result<[i32; 3], String> {
    Ok([
        tag.field("Width")?.number()?,
        tag.field("Height")?.number()?,
        tag.field("Length")?.number()?,
    ])
}

fn tiles(tag: &Tag<'_>) -> usize {
    tag.get("BlockEntities")
        .or_else(|| tag.get("TileEntities"))
        .map_or(0, |t| t.children().len())
}

/// Shared legacy ID and metadata reader. Twelve ID bits plus four data bits
/// fit in a fixed 8 KiB set, including air, regardless of schematic volume.
struct Classic<'a> {
    blocks: &'a [u8],
    data: Option<&'a [u8]>,
    high: Option<&'a [u8]>,
}
impl<'a> Classic<'a> {
    fn parse(root: &Tag<'a>, size: [i32; 3]) -> Result<Self, String> {
        let blocks = root.field("Blocks")?.array(7)?;
        let data = root.get("Data").map(|t| t.array(7)).transpose()?;
        let high = root.get("AddBlocks").map(|t| t.array(7)).transpose()?;
        if size.iter().any(|n| *n <= 0)
            || size.iter().map(|&n| i128::from(n)).product::<i128>() != blocks.len() as i128
            || data.is_some_and(|d| d.len() != blocks.len())
            || high.is_some_and(|h| h.len() != blocks.len().div_ceil(2))
        {
            return Err("Mismatched schematic arrays".into());
        }
        Ok(Self { blocks, data, high })
    }
    fn state(&self, i: usize) -> (u16, u8) {
        let upper = self.high.map_or(0, |h| (h[i / 2] >> (4 * (i % 2))) & 15);
        let id = u16::from(self.blocks[i]) | u16::from(upper) << 8;
        (id, self.data.map_or(0, |d| d[i] & 15))
    }
    fn palette_size(&self, cancel: &AtomicBool) -> Result<usize, String> {
        let mut seen = [0u64; 1024];
        for i in 0..self.blocks.len() {
            if i.is_multiple_of(4096) {
                check(cancel)?;
            }
            let (id, damage) = self.state(i);
            let key = usize::from(id) * 16 + usize::from(damage);
            seen[key / 64] |= 1 << (key % 64);
        }
        Ok(seen.into_iter().map(|v| v.count_ones() as usize).sum())
    }
}
fn classic(m: &mut Model<'_>, root: &Tag<'_>) -> Result<(), String> {
    let size = dimensions(root)?;
    let source = Classic::parse(root, size)?;
    let mut palette = HashMap::new();
    for i in 0..source.blocks.len().min(MAX_CELLS) {
        if i.is_multiple_of(4096) {
            check(m.cancel)?;
        }
        let (id, meta) = source.state(i);
        if id != 0
            && let std::collections::hash_map::Entry::Vacant(item) = palette.entry((id, meta))
        {
            let label = legacy_name(id);
            item.insert(m.material(format!("{label} · {id}:{meta}"))?);
        }
    }
    m.tiles = tiles(root);
    m.fill([0; 3], size, |i| Ok(palette.get(&source.state(i)).copied()))
}

fn is_air(name: &str) -> bool {
    matches!(
        name.strip_prefix("minecraft:").unwrap_or(name),
        "air" | "void_air" | "cave_air"
    )
}

fn sponge(m: &mut Model<'_>, root: &Tag<'_>) -> Result<(), String> {
    let group = root.get("Blocks").unwrap_or(root);
    let mut palette = HashMap::new();
    for t in group.field("Palette")?.children() {
        let row = if is_air(&t.name) {
            None
        } else {
            Some(m.material(t.name.clone())?)
        };
        if palette.insert(t.number()?, row).is_some() {
            return Err("Duplicate Sponge palette ID".into());
        }
    }
    let mut bytes = group
        .get("Data")
        .or_else(|| group.get("BlockData"))
        .ok_or("Missing Sponge block data")?
        .array(7)?
        .iter();
    m.tiles = tiles(group);
    m.fill([0; 3], dimensions(root)?, |_| {
        let id = varint(&mut bytes)?;
        palette
            .get(&id)
            .copied()
            .ok_or_else(|| "Unknown Sponge block ID".into())
    })?;
    if bytes.next().is_some() {
        return Err("Excess Sponge block data".into());
    }
    Ok(())
}

fn xyz(t: &Tag<'_>) -> Result<[i32; 3], String> {
    Ok([
        t.field("x")?.number()?,
        t.field("y")?.number()?,
        t.field("z")?.number()?,
    ])
}

fn region_bounds(region: &Tag<'_>) -> Result<([i32; 3], [i32; 3]), String> {
    let mut origin = xyz(region.field("Position")?)?;
    let mut size = xyz(region.field("Size")?)?;
    for (n, x) in size.iter_mut().zip(&mut origin) {
        if *n < 0 {
            *x = x.checked_add(*n + 1).ok_or("Invalid region offset")?;
            *n = n.checked_abs().ok_or("Invalid region size")?;
        }
    }
    Ok((origin, size))
}

fn litematic(m: &mut Model<'_>, region: &Tag<'_>) -> Result<(), String> {
    let (origin, size) = region_bounds(region)?;
    let palette = litematic_palette(m, region)?;
    let bits = palette.len().max(2).next_power_of_two().ilog2().max(2) as usize;
    let data = region.field("BlockStates")?.array(12)?;
    m.tiles += tiles(region);
    m.fill(origin, size, |i| {
        let id = packed(data, bits, i)?;
        palette
            .get(id)
            .copied()
            .ok_or_else(|| "Unknown Litematica block ID".into())
    })
}

// Texture-independent material hints. Preserve the full state as the row label.
fn block_color(name: &str) -> [u8; 3] {
    let state = name.to_ascii_lowercase();
    for (hint, rgb) in [
        ("water", [56, 129, 206]),
        ("lava", [239, 104, 34]),
        ("sand", [228, 207, 156]),
        ("grass", [112, 166, 79]),
        ("leaves", [72, 135, 86]),
        ("dirt", [136, 97, 72]),
        ("stone", [138, 143, 156]),
        ("brick", [182, 99, 76]),
        ("gold", [246, 194, 71]),
        ("glass", [146, 215, 230]),
        ("oak", [182, 145, 101]),
        ("planks", [186, 154, 100]),
        ("log", [126, 93, 61]),
        ("snow", [230, 240, 245]),
        ("quartz", [223, 217, 203]),
    ] {
        if state.contains(hint) {
            return rgb;
        }
    }
    let [r, g, b, _] = crc32fast::hash(name.as_bytes()).to_le_bytes();
    [r, g, b].map(|n| 68 + n / 2)
}

fn legacy_name(id: u16) -> &'static str {
    match id {
        1 => "Stone",
        2 => "Grass",
        3 => "Dirt",
        4 => "Cobblestone",
        5 => "Planks",
        7 => "Bedrock",
        8 | 9 => "Water",
        10 | 11 => "Lava",
        12 => "Sand",
        17 => "Log",
        18 => "Leaves",
        20 => "Glass",
        35 => "Wool",
        41 => "Gold",
        45 => "Bricks",
        _ => "Block",
    }
}

fn varint(bytes: &mut std::slice::Iter<'_, u8>) -> Result<i32, String> {
    let mut id = 0;
    for shift in (0..32).step_by(7) {
        let &b = bytes.next().ok_or("Truncated Sponge block data")?;
        if shift == 28 && b > 7 {
            break;
        }
        id |= i32::from(b & 127) << shift;
        if b < 128 {
            return Ok(id);
        }
    }
    Err("Invalid Sponge VarInt".into())
}

fn litematic_palette(m: &mut Model<'_>, region: &Tag<'_>) -> Result<Vec<Option<usize>>, String> {
    let mut palette = Vec::new();
    for t in region.field("BlockStatePalette")?.children() {
        let name = t
            .field("Name")?
            .text()
            .ok_or("Invalid Litematica block name")?;
        let row = if is_air(name) {
            None
        } else {
            let mut state = name.to_owned();
            if let Some(properties) = t.get("Properties") {
                for p in properties.children() {
                    state += &format!(" {}={}", p.name, p.value());
                    if state.len() > 1024 {
                        return Err("Block properties exceed limit".into());
                    }
                }
            }
            Some(m.material(state)?)
        };
        palette.push(row);
    }
    Ok(palette)
}

fn packed(data: &[u8], bits: usize, i: usize) -> Result<usize, String> {
    let word = |i: usize| -> Result<u64, String> {
        let bytes = data
            .get(i * 8..i * 8 + 8)
            .ok_or("Truncated Litematica block data")?;
        Ok(u64::from_be_bytes(bytes.try_into().unwrap()))
    };
    let bit = i * bits;
    let shift = bit % 64;
    let mut id = word(bit / 64)? >> shift;
    if shift + bits > 64 {
        id |= word(bit / 64 + 1)? << (64 - shift);
    }
    let id = (id as usize) & ((1 << bits) - 1);
    Ok(id)
}

pub(super) fn inventory(
    root: &Tag<'_>,
    ext: &str,
    cancel: &AtomicBool,
) -> Result<super::Properties, String> {
    let data = root.get("Schematic").unwrap_or(root);
    let mut out = super::Properties {
        format: match ext {
            "schem" => "Sponge",
            "litematic" => "Litematica",
            _ => "WorldEdit",
        },
        ..Default::default()
    };
    if ext == "litematic" {
        let regions = root.field("Regions")?.children();
        out.regions = Some(regions.len());
        let meta = root.get("Metadata");
        out.title = meta
            .and_then(|m| m.get("Name")?.text())
            .unwrap_or_default()
            .into();
        out.shape = meta
            .and_then(|m| xyz(m.get("EnclosingSize")?).ok())
            .map(|s| s.map(|v| v.unsigned_abs() as usize))
            .or_else(|| enclosing_shape(regions));
        out.entities = Some(regions.iter().map(entities).sum());
        out.minecraft.block_entities = Some(regions.iter().map(tiles).sum());
        out.minecraft.palette = regions
            .iter()
            .map(|r| Some(r.get("BlockStatePalette")?.children().len()))
            .sum();
    } else {
        let size = dimensions(data)?;
        if size.iter().all(|n| *n > 0) {
            out.shape = Some(size.map(|n| n as usize))
        }
        let group = data
            .get("Blocks")
            .filter(|b| b.get("Palette").is_some())
            .unwrap_or(data);
        out.entities = Some(entities(data));
        out.minecraft.block_entities = Some(tiles(group));
        out.minecraft.palette = if ext == "schematic" {
            Some(Classic::parse(data, size)?.palette_size(cancel)?)
        } else {
            group.get("Palette").map(|p| p.children().len())
        };
    }
    out.minecraft.blocks = out
        .shape
        .and_then(|[x, y, z]| x.checked_mul(y)?.checked_mul(z))
        .filter(|n| *n > 0);
    Ok(out)
}

/// EnclosingSize is optional. A region can extend backwards from its origin.
fn enclosing_shape(regions: &[Tag<'_>]) -> Option<[usize; 3]> {
    if regions.is_empty() || regions.len() > 1024 {
        return None;
    }
    let mut lo = [i64::MAX; 3];
    let mut hi = [i64::MIN; 3];
    for region in regions {
        let (origin, size) = region_bounds(region).ok()?;
        for i in 0..3 {
            lo[i] = lo[i].min(i64::from(origin[i]));
            hi[i] = hi[i].max(i64::from(origin[i]) + i64::from(size[i]));
        }
    }
    Some(std::array::from_fn(|i| (hi[i] - lo[i]) as usize))
}

fn entities(tag: &Tag<'_>) -> usize {
    tag.get("Entities").map_or(0, |t| t.children().len())
}
