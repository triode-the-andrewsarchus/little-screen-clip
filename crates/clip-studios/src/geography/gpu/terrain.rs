//! Depth-tested terrain patches and their shared projection uniforms.
use egui_glow::glow::{self, HasContext};
use little_clip_core::geography::basemap::{
    perspective::{EARTH_RADIUS_M, Perspective, coordinates, sphere_distance, unit},
    tiles::{SourceTile, TileId},
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::Arc,
};

#[derive(Clone, Copy)]
pub(super) struct Patch {
    pub source: TileId,
    pub region: TileId,
}

pub(in super::super) struct Surface {
    pub(super) sources: BTreeMap<TileId, Arc<SourceTile>>,
    pub(super) patches: BTreeMap<TileId, Patch>,
    pub(super) zoom: f64,
    pub(in super::super) mesh_step_deg: f64,
    max_radius: f64,
    mesh_sag: f64,
    max_level: u8,
}

impl Surface {
    pub(in super::super) fn new(tiles: impl Iterator<Item = Arc<SourceTile>>, zoom: f64) -> Self {
        Self::for_radius(tiles, zoom, EARTH_RADIUS_M)
    }

    pub(in super::super) fn for_radius(
        tiles: impl Iterator<Item = Arc<SourceTile>>,
        zoom: f64,
        radius_m: f64,
    ) -> Self {
        let sources: BTreeMap<_, _> = tiles.map(|tile| (tile.id, tile)).collect();
        let mut divisions = BTreeSet::new();
        for &tile in sources.keys() {
            let mut parent = tile.parent();
            while let Some(id) = parent {
                if !divisions.insert(id) {
                    break;
                }
                parent = id.parent();
            }
        }
        let mut patches = BTreeMap::new();
        for x in 0..2 {
            cover(
                TileId { level: 0, x, y: 0 },
                None,
                &sources,
                &divisions,
                &mut patches,
            );
        }
        let mesh_step_deg = patches
            .values()
            .map(|p| p.mesh_step(zoom))
            .fold(180.0, f64::min);
        let max_radius = 1.0
            + f64::from(
                sources
                    .values()
                    .filter_map(|tile| tile.elevation_range.map(|range| range[1]))
                    .fold(0.0, f32::max),
            ) / radius_m;
        let largest_cell = patches
            .values()
            .map(|patch| patch.mesh_step(zoom))
            .fold(0.0, f64::max);
        // Every mesh triangle blends three vertices on or above the sphere.
        // Its radial depth is bounded by the largest spherical cell diagonal.
        let mesh_sag = 1.0 - (largest_cell.to_radians() * std::f64::consts::SQRT_2).cos();
        let max_level = patches.keys().map(|p| p.level).max().unwrap_or(0);
        Self {
            sources,
            patches,
            zoom,
            mesh_step_deg,
            max_radius,
            mesh_sag,
            max_level,
        }
    }

    fn patch_at(&self, lat: f64, lon: f64) -> Option<(&Patch, &SourceTile)> {
        let mut id = TileId::at(self.max_level, lat, lon);
        loop {
            if let Some(patch) = self.patches.get(&id) {
                return Some((patch, &self.sources[&patch.source]));
            }
            id = id.parent()?;
        }
    }

    fn relief(&self) -> f64 {
        self.mesh_sag.max(self.max_radius - 1.0)
    }

    pub(in super::super) fn intersects_view(
        &self,
        camera: Perspective,
        lat: f64,
        lon: f64,
        angular_radius: f64,
    ) -> bool {
        camera.intersects_sphere(unit(lat, lon), self.relief() + angular_radius, 24.0)
    }

    pub(super) fn patch_visible(&self, camera: Perspective, patch: &Patch) -> bool {
        let [west, north, side] = patch.region.bounds();
        let center = unit(north - side * 0.5, west + side * 0.5);
        // Bound the full geographic patch and its skirt before drawing its grid.
        camera.intersects_sphere(
            center,
            side.to_radians() + self.relief() + 600.0 / camera.radius_m,
            0.0,
        )
    }

    fn sample(&self, patch: &Patch, tile: &SourceTile, lat: f64, lon: f64) -> [f64; 3] {
        let [west, north, _] = patch.region.bounds();
        let steps = patch.steps(self.zoom) as f64;
        let step = patch.mesh_step(self.zoom);
        let grid = [(lon - west).rem_euclid(360.0) / step, (north - lat) / step]
            .map(|v| v.clamp(0.0, steps));
        let [x, y] = grid.map(|v| v.floor().min(steps - 1.0));
        let (u, v) = (grid[0] - x, grid[1] - y);
        let vertices = if u + v <= 1.0 {
            [(x, y, 1.0 - u - v), (x + 1.0, y, u), (x, y + 1.0, v)]
        } else {
            [
                (x, y + 1.0, 1.0 - u),
                (x + 1.0, y, 1.0 - v),
                (x + 1.0, y + 1.0, u + v - 1.0),
            ]
        };
        let mut point = [0.0; 3];
        let [source_west, source_north, source_side] = tile.id.bounds();
        for (x, y, weight) in vertices {
            let (lat, lon) = (north - step * y, west + step * x);
            let uv = [
                (lon - source_west) / source_side,
                (source_north - lat) / source_side,
            ];
            let meters = tile.height_uv(uv).unwrap_or(0.0).max(0.0);
            let normal = unit(lat, lon);
            for axis in 0..3 {
                point[axis] += normal[axis] * (1.0 + meters / EARTH_RADIUS_M) * weight;
            }
        }
        point
    }

    pub(in super::super) fn project(
        &self,
        camera: Perspective,
        lat: f64,
        lon: f64,
    ) -> Option<([f32; 2], [f64; 3])> {
        let (patch, tile) = self.patch_at(lat, lon)?;
        let point = self.sample(patch, tile, lat, lon);
        Some((camera.project_position(point)?, point))
    }

    pub(in super::super) fn occluded(&self, eye: [f64; 3], target: [f64; 3]) -> bool {
        let delta: [f64; 3] = std::array::from_fn(|i| target[i] - eye[i]);
        let distance = length(delta);
        let ray = delta.map(|v| v / distance);
        let mut traveled = if length(eye) <= self.max_radius {
            0.0
        } else if let Some(entry) = sphere_distance(eye, ray, self.max_radius) {
            entry
        } else {
            return false;
        };
        let clearance = 1.5 / EARTH_RADIUS_M;
        let minimum_step = (distance - traveled) / 768.0;
        while traveled < distance - clearance {
            let position = std::array::from_fn(|axis| eye[axis] + ray[axis] * traveled);
            let (lat, lon) = coordinates(position);
            let radial_distance = length(position);
            let step = if let Some((patch, tile)) = self.patch_at(lat, lon) {
                let top = tile
                    .elevation_range
                    .map_or(0.0, |r| f64::from(r[1]).max(0.0));
                let ray = radial_distance + clearance;
                if ray < 1.0 + top / EARTH_RADIUS_M
                    && ray < length(self.sample(patch, tile, lat, lon))
                {
                    return true;
                }
                patch.mesh_step(self.zoom)
            } else {
                self.mesh_step_deg
            };
            // Sample within the local mesh cells, with a cap on work along
            // very shallow rays. Longitude cells narrow toward the poles.
            let step = step.to_radians() * 0.4 * lat.to_radians().cos().max(0.025);
            traveled += step.max(minimum_step);
        }
        false
    }
}

fn length(v: [f64; 3]) -> f64 {
    v.iter().map(|x| x * x).sum::<f64>().sqrt()
}

fn cover(
    region: TileId,
    fallback: Option<TileId>,
    loaded: &BTreeMap<TileId, Arc<SourceTile>>,
    divisions: &BTreeSet<TileId>,
    result: &mut BTreeMap<TileId, Patch>,
) {
    let source = loaded.contains_key(&region).then_some(region).or(fallback);
    if divisions.contains(&region) {
        for y in 0..2 {
            for x in 0..2 {
                cover(
                    TileId {
                        level: region.level + 1,
                        x: region.x * 2 + x,
                        y: region.y * 2 + y,
                    },
                    source,
                    loaded,
                    divisions,
                    result,
                );
            }
        }
    } else if let Some(source) = source {
        result.insert(region, Patch { source, region });
    }
}

impl Patch {
    pub fn steps(self, zoom: f64) -> u32 {
        if zoom >= 64.0 && self.source.level >= 8 {
            128
        } else {
            32
        }
    }

    fn mesh_step(self, zoom: f64) -> f64 {
        self.region.bounds()[2] / f64::from(self.steps(zoom))
    }

    pub fn uv(&self) -> [f32; 3] {
        let scale = 1u32 << (self.region.level - self.source.level);
        let span = 1.0 / scale as f32;
        [
            (self.region.x % scale) as f32 * span,
            (self.region.y % scale) as f32 * span,
            span,
        ]
    }
}

pub(super) unsafe fn uniforms(
    gl: &glow::Context,
    program: glow::Program,
    pose: Option<Perspective>,
) {
    // SAFETY: the renderer owns this active program and current context.
    unsafe {
        let loc = |name| gl.get_uniform_location(program, name);
        gl.uniform_1_i32(loc("u_perspective").as_ref(), i32::from(pose.is_some()));
        if let Some(camera) = pose {
            gl.uniform_1_f32(loc("u_body_radius_m").as_ref(), camera.radius_m as f32);
            gl.uniform_3_f32_slice(loc("u_eye").as_ref(), &camera.eye.map(|v| v as f32));
            let basis = camera.axes.map(|axis| axis.map(|v| v as f32));
            gl.uniform_matrix_3_f32_slice(loc("u_view_axes").as_ref(), false, basis.as_flattened());
            gl.uniform_2_f32_slice(loc("u_half_fov").as_ref(), &camera.half_fov());
            let near = (0.015 * camera.altitude()).clamp(1e-7, 0.03);
            gl.uniform_1_f32(loc("u_near").as_ref(), near as f32);
        }
    }
}

pub(super) fn grid(steps: usize, skirts: bool, vertices: &mut Vec<f32>) -> std::ops::Range<i32> {
    let start = vertices.len() as i32 / 3;
    let mut triangle_pair = |point: &dyn Fn(usize, usize) -> [f32; 3]| {
        for (x, y) in [(0, 0), (1, 0), (0, 1), (0, 1), (1, 0), (1, 1)] {
            vertices.extend(point(x, y));
        }
    };
    let uv = |coordinate| coordinate as f32 / steps as f32;
    for y in 0..steps {
        for x in 0..steps {
            triangle_pair(&|dx, dy| [uv(x + dx), uv(y + dy), 0.0]);
        }
    }
    if skirts {
        for i in 0..steps {
            for side in [0.0, 1.0] {
                triangle_pair(&|x, y| [uv(i + x), side, y as f32]);
                triangle_pair(&|x, y| [side, uv(i + x), y as f32]);
            }
        }
    }
    start..vertices.len() as i32 / 3
}

const PAGE_COUNT: usize = 96;
const MIN_TABLE_WIDTH: usize = 512;
const MAX_TABLE_WIDTH: usize = 8192;

type PageTableEntry = [u32; 4];

fn select_dem_tiles(ids: impl Iterator<Item = TileId>) -> BTreeSet<TileId> {
    ids.take(PAGE_COUNT).collect()
}

fn page_table_width(patches: usize, limit: usize) -> usize {
    patches
        .saturating_mul(2)
        .clamp(MIN_TABLE_WIDTH, limit)
        .next_power_of_two()
}

fn page_table(
    surface: &Surface,
    pages: &HashMap<TileId, usize>,
    width: usize,
) -> Vec<PageTableEntry> {
    let mut entries = vec![[0; 4]; width];
    let mask = width - 1;
    // Preserve a vacant slot at the storage limit so misses can still stop early.
    for patch in surface.patches.values().take(mask) {
        let tile = patch.region;
        let key = ((u32::from(tile.level) << 24) | (tile.y << 12) | tile.x) + 1;
        let hash = key.wrapping_mul(2_654_435_761);
        let start = (hash ^ (hash >> 16)) as usize & mask;
        let Some(slot) = (0..width)
            .map(|offset| (start + offset) & mask)
            .find(|&slot| entries[slot][0] == 0)
        else {
            break;
        };
        entries[slot] = [
            key,
            pages.get(&patch.source).map_or(0, |page| *page as u32 + 1),
            u32::from(patch.source.level),
            patch.steps(surface.zoom),
        ];
    }
    entries
}

/// A bounded copy of visible DEMs, shared by vector vertices across tile boundaries.
#[derive(Default)]
pub(super) struct HeightAtlas {
    textures: Option<[glow::Texture; 2]>,
    source: u64,
    pages: HashMap<TileId, usize>,
    table_width: usize,
    table_limit: usize,
}

impl HeightAtlas {
    /// # Safety
    /// The renderer must keep its owning GL context and the given program current.
    /// Pixel uploads require client memory unpacking with no buffer, skips or
    /// custom row or image strides configured.
    pub unsafe fn bind(
        &mut self,
        gl: &glow::Context,
        program: glow::Program,
        source: u64,
        surface: &Surface,
    ) -> Result<bool, String> {
        use little_clip_core::geography::basemap::tiles::PADDED_EDGE;
        // SAFETY: the renderer owns the active program, context and atlas.
        unsafe {
            let loc = |name| gl.get_uniform_location(program, name);
            gl.uniform_1_i32(loc("u_terrain_dem").as_ref(), 6);
            gl.uniform_1_i32(loc("u_terrain_pages").as_ref(), 7);
            let dimension = PADDED_EDGE as i32;
            let [dem, table] = self.initialize(gl, dimension)?;
            if self.source != source {
                self.pages.clear();
                self.source = source;
            }
            let visible = select_dem_tiles(
                surface
                    .sources
                    .values()
                    .filter(|tile| !tile.elevation.is_empty())
                    .map(|tile| tile.id),
            );
            self.pages.retain(|id, _| visible.contains(id));
            let mut used = [false; PAGE_COUNT];
            for page in self.pages.values() {
                used[*page] = true;
            }
            gl.active_texture(glow::TEXTURE6);
            gl.bind_texture(glow::TEXTURE_2D_ARRAY, Some(dem));
            let mut updates = 0;
            for tile in surface
                .sources
                .values()
                .filter(|tile| visible.contains(&tile.id))
            {
                if updates == 8 {
                    break;
                }
                if self.pages.contains_key(&tile.id) {
                    continue;
                }
                let Some(page) = used.iter().position(|&taken| !taken) else {
                    break;
                };
                if tile.elevation.len() != PADDED_EDGE * PADDED_EDGE * 2 {
                    return Err("Terrain elevation page has invalid dimensions".into());
                }
                let bytes = super::float_bytes(&tile.elevation);
                gl.tex_sub_image_3d(
                    glow::TEXTURE_2D_ARRAY,
                    0,
                    0,
                    0,
                    page as i32,
                    dimension,
                    dimension,
                    1,
                    glow::RG,
                    glow::FLOAT,
                    glow::PixelUnpackData::Slice(Some(bytes)),
                );
                used[page] = true;
                self.pages.insert(tile.id, page);
                updates += 1;
            }
            let error = gl.get_error();
            if error != glow::NO_ERROR {
                return Err(format!("Terrain height atlas update failed ({error:#x})"));
            }
            if self.pages.len() < visible.len() {
                gl.active_texture(glow::TEXTURE0);
                return Ok(true);
            }
            let width =
                page_table_width(surface.patches.len(), self.table_limit).max(self.table_width);
            let entries = page_table(surface, &self.pages, width);
            self.upload_page_table(gl, table, &entries)?;
            gl.uniform_1_i32(loc("u_dem_level").as_ref(), i32::from(surface.max_level));
            gl.uniform_1_f32(loc("u_drape_step").as_ref(), surface.mesh_step_deg as f32);
            gl.uniform_1_f32(loc("u_drape_relief").as_ref(), surface.relief() as f32);
            gl.active_texture(glow::TEXTURE0);
            Ok(false)
        }
    }

    /// # Safety
    /// The caller keeps the context owning `table` current through the upload.
    /// The context must unpack client memory with default strides/skips and no
    /// pixel buffer. The table width must be supported by this context.
    unsafe fn upload_page_table(
        &mut self,
        gl: &glow::Context,
        table: glow::Texture,
        entries: &[PageTableEntry],
    ) -> Result<(), String> {
        let width = entries.len();
        // SAFETY: a slice of four-u32 arrays is contiguous and all of the
        // bytes are initialized. The byte view borrows entries until upload
        // returns. Each texel consumes exactly four u32 values.
        let bytes = unsafe {
            std::slice::from_raw_parts(entries.as_ptr().cast(), std::mem::size_of_val(entries))
        };
        // SAFETY: the caller keeps the owning context current. Width was
        // limited by MAX_TEXTURE_SIZE, and the slice covers all RGBA texels.
        unsafe {
            gl.active_texture(glow::TEXTURE7);
            gl.bind_texture(glow::TEXTURE_2D, Some(table));
            let pixels = glow::PixelUnpackData::Slice(Some(bytes));
            if width != self.table_width {
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA32UI as i32,
                    width as i32,
                    1,
                    0,
                    glow::RGBA_INTEGER,
                    glow::UNSIGNED_INT,
                    pixels,
                );
            } else {
                gl.tex_sub_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    0,
                    0,
                    width as i32,
                    1,
                    glow::RGBA_INTEGER,
                    glow::UNSIGNED_INT,
                    pixels,
                );
            }
            let error = gl.get_error();
            if error != glow::NO_ERROR {
                return Err(format!("Terrain page table upload failed ({error:#x})"));
            }
        }
        self.table_width = width;
        Ok(())
    }

    unsafe fn initialize(
        &mut self,
        gl: &glow::Context,
        dimension: i32,
    ) -> Result<[glow::Texture; 2], String> {
        if let Some(textures) = self.textures {
            return Ok(textures);
        }
        // SAFETY: storage sizes match the atlas updates and the owning context is current.
        unsafe {
            let max_width = usize::try_from(gl.get_parameter_i32(glow::MAX_TEXTURE_SIZE))
                .unwrap_or(0)
                .min(MAX_TABLE_WIDTH);
            if max_width < MIN_TABLE_WIDTH {
                return Err("OpenGL cannot allocate the minimum terrain page table".into());
            }
            let dem = gl.create_texture()?;
            let table = gl
                .create_texture()
                .inspect_err(|_| gl.delete_texture(dem))?;
            gl.active_texture(glow::TEXTURE6);
            gl.bind_texture(glow::TEXTURE_2D_ARRAY, Some(dem));
            gl.tex_image_3d(
                glow::TEXTURE_2D_ARRAY,
                0,
                glow::RG32F as i32,
                dimension,
                dimension,
                PAGE_COUNT as i32,
                0,
                glow::RG,
                glow::FLOAT,
                glow::PixelUnpackData::Slice(None),
            );
            gl.active_texture(glow::TEXTURE7);
            gl.bind_texture(glow::TEXTURE_2D, Some(table));
            for (target, filter) in [
                (glow::TEXTURE_2D_ARRAY, glow::LINEAR),
                (glow::TEXTURE_2D, glow::NEAREST),
            ] {
                gl.active_texture(if target == glow::TEXTURE_2D_ARRAY {
                    glow::TEXTURE6
                } else {
                    glow::TEXTURE7
                });
                for parameter in [glow::TEXTURE_MIN_FILTER, glow::TEXTURE_MAG_FILTER] {
                    gl.tex_parameter_i32(target, parameter, filter as i32);
                }
                for parameter in [glow::TEXTURE_WRAP_S, glow::TEXTURE_WRAP_T] {
                    gl.tex_parameter_i32(target, parameter, glow::CLAMP_TO_EDGE as i32);
                }
            }
            let error = gl.get_error();
            if error != glow::NO_ERROR {
                gl.delete_texture(dem);
                gl.delete_texture(table);
                return Err(format!(
                    "Terrain height atlas allocation failed ({error:#x})"
                ));
            }
            self.textures = Some([dem, table]);
            self.table_limit = 1usize << max_width.ilog2();
            self.table_width = 0;
            Ok([dem, table])
        }
    }

    pub unsafe fn destroy(&mut self, gl: &glow::Context) {
        if let Some(textures) = self.textures.take() {
            // SAFETY: the renderer owns the textures and their current context.
            unsafe {
                for texture in textures {
                    gl.delete_texture(texture);
                }
            }
        }
    }
}

#[cfg(test)]
mod atlas_tests {
    use super::*;

    #[test]
    fn page_tables_grow_past_the_previous_limit_and_keep_a_vacant_slot() {
        let mut surface = Surface::new(std::iter::empty(), 10.0);
        surface.patches = (0..700)
            .map(|i| {
                let id = TileId {
                    level: 5,
                    x: i % 64,
                    y: i / 64,
                };
                (
                    id,
                    Patch {
                        source: id,
                        region: id,
                    },
                )
            })
            .collect();

        let pages = HashMap::new();
        let width = page_table_width(surface.patches.len(), MAX_TABLE_WIDTH);
        assert_eq!(width, 2048);
        let entries = page_table(&surface, &pages, width);
        assert_eq!(entries.iter().filter(|entry| entry[0] != 0).count(), 700);

        let entries = page_table(&surface, &pages, MIN_TABLE_WIDTH);
        assert_eq!(entries.iter().filter(|entry| entry[0] == 0).count(), 1);
    }

    #[test]
    fn only_admitted_dem_tiles_contribute_to_pending_work() {
        let ids = (0..120).map(|y| TileId { level: 7, x: 0, y });
        let admitted = select_dem_tiles(ids.clone());
        assert_eq!(admitted.len(), PAGE_COUNT);
        assert_eq!(admitted, ids.take(PAGE_COUNT).collect());
    }
}
