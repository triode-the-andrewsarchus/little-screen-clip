//! Bounded, world-aligned raster detail for the visible EDA viewport.
use little_clip_core::jobs::task::AsyncSlot;

use super::*;
use crate::file_manager::read_job::{KeyedJob, poll_matching};

const TILE_SIDE: u32 = 1024;
const MAX_TILES: usize = 48;

pub(in crate::file_manager) struct TileCache<K, Image, Texture> {
    pub(in crate::file_manager) pending: KeyedJob<K, Image>,
    visible: Vec<K>,
    cache: std::collections::VecDeque<(K, Result<Texture, String>)>,
}

impl<K, Image, Texture> Default for TileCache<K, Image, Texture> {
    fn default() -> Self {
        Self {
            pending: None,
            visible: Vec::new(),
            cache: Default::default(),
        }
    }
}

impl<K: Clone + PartialEq + Send + 'static, Image: Send + 'static, Texture>
    TileCache<K, Image, Texture>
{
    pub(in crate::file_manager) fn update(
        &mut self,
        ctx: &egui::Context,
        wanted: Vec<K>,
        compatible: impl Fn(&K, &K) -> bool,
        render: impl FnOnce(K, &AtomicBool) -> Result<Image, String> + Send + 'static,
        upload: impl FnOnce(&egui::Context, Image) -> Texture,
    ) {
        self.visible = wanted;
        self.cache.retain(|(key, _)| {
            self.visible
                .first()
                .is_some_and(|wanted| compatible(key, wanted))
        });

        if let Some(AsyncSlot { key, .. }) = &self.pending {
            let key = key.clone();
            match poll_matching(ctx, &mut self.pending, |key| self.visible.contains(key)) {
                Poll::Pending => return,
                Poll::Ready(Some(image)) => {
                    self.cache
                        .push_back((key, image.map(|image| upload(ctx, image))));
                }
                Poll::Ready(None) => {}
            }
        }

        while self.cache.len() > MAX_TILES {
            let retired = self
                .cache
                .iter()
                .position(|(key, _)| !self.visible.contains(key));
            self.cache.remove(retired.unwrap_or(0));
        }

        if let Some(key) = self
            .visible
            .iter()
            .find(|wanted| !self.cache.iter().any(|(key, _)| key == *wanted))
        {
            let work = key.clone();
            self.pending = Some(AsyncSlot::new(
                key.clone(),
                Task::start_unbounded(BackgroundJobs::global(), move |cancelled| {
                    render(work, cancelled)
                }),
            ));
            ctx.request_repaint_after(RASTER_REPAINT);
        }
    }

    pub(in crate::file_manager) fn visible(
        &self,
    ) -> impl Iterator<Item = (&K, &Result<Texture, String>)> {
        self.cache
            .iter()
            .filter_map(|(key, texture)| self.visible.contains(key).then_some((key, texture)))
    }
}

pub(in crate::file_manager) fn detail_regions(
    rect: Rect,
    mapping: &RasterMapping,
    base_scale: f32,
    dpr: f32,
) -> Vec<RasterRegion> {
    if !rect.is_positive() || base_scale * dpr <= 1.0 {
        return Vec::new();
    }
    let ppm = mapping.points_per_mm[0];
    let wanted = ppm * f64::from(dpr);
    if !wanted.is_finite() || wanted <= 0.0 {
        return Vec::new();
    }
    // Quantize in half octaves to preserve adjacent tiles across nearby zooms.
    let mut density_step = (2.0 * wanted.log2()).ceil();
    let y_down = mapping.points_per_mm[1] > 0.0;
    let direction = if y_down { 1.0 } else { -1.0 };
    let top = mapping.world(rect.left_top());
    let bottom = mapping.world(rect.right_bottom());

    loop {
        let density = 2.0_f64.powf(density_step / 2.0);
        if density <= ppm / f64::from(base_scale) {
            return Vec::new();
        }
        let span = f64::from(TILE_SIDE) / density;
        let start = [(top[0] / span).floor(), (top[1] * direction / span).floor()];
        let end = [
            (bottom[0] / span).ceil(),
            (bottom[1] * direction / span).ceil(),
        ];
        let counts = [end[0] - start[0], end[1] - start[1]];
        if counts
            .iter()
            .any(|count| !count.is_finite() || *count <= 0.0)
        {
            return Vec::new();
        }
        if counts[0] * counts[1] <= MAX_TILES as f64 {
            let mut regions = Vec::new();
            for row in 0..counts[1] as usize {
                for column in 0..counts[0] as usize {
                    regions.push(RasterRegion {
                        origin: [
                            (start[0] + column as f64) * span,
                            (start[1] + row as f64) * span * direction,
                        ],
                        size: [TILE_SIDE; 2],
                        pixels_per_mm: density,
                        y_down,
                    });
                }
            }
            regions.sort_by(|a, b| {
                let distance = |region| {
                    rect.center()
                        .distance_sq(mapping.region_rect(region).center())
                };
                distance(*a).total_cmp(&distance(*b))
            });
            return regions;
        }
        // Bound resident textures even on exceptionally large canvases.
        density_step -= 1.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_hidpi_tiles_cover_the_clipped_view_and_share_world_keys_after_pan() {
        let view = Rect::from_min_size(pos2(120.0, 40.0), vec2(2340.0, 940.0));
        let drawn = Rect::from_center_size(view.center(), vec2(8000.0, 4000.0));
        let bounds = [-80.0, -40.0, 80.0, 40.0];
        let mapping = RasterMapping::new(drawn, [1600, 800], bounds, true).unwrap();
        let tiles = detail_regions(view, &mapping, 5.0, 2.0);
        let coverage = tiles.iter().fold(Rect::NOTHING, |union, tile| {
            union.union(mapping.region_rect(*tile))
        });
        assert!(coverage.expand(0.01).contains_rect(view));
        assert!(
            tiles
                .iter()
                .all(|tile| tile.pixels_per_mm >= 2.0 * mapping.points_per_mm[0])
        );
        assert!(tiles.len() > 1 && tiles.len() <= MAX_TILES);

        let moved =
            RasterMapping::new(drawn.translate(vec2(1.0, 0.0)), [1600, 800], bounds, true).unwrap();
        let panned = detail_regions(view, &moved, 5.0, 2.0);
        assert!(panned.iter().any(|tile| tiles.contains(tile)));
    }
}
