//! Offline basemap assets, raster and vector sampling, and map projection.

mod assets;
mod camera;
pub mod hgt;
pub mod land_cover;
pub mod perspective;
#[cfg(test)]
mod profile;
mod rasters;
mod river_masks;
mod rivers;
pub(super) use rivers::dbf;
mod shading;
mod spatial_grid;
pub mod storage;
pub mod tiles;
mod vectors;

pub use assets::{
    AssetStatus, BasemapAssets, ElevationSampler, ElevationSource, HgtStore, SrtmTile,
    parse_hgt_name,
};
pub use camera::{
    GlobeCamera, MAX_MAP_ZOOM, MIN_MAP_ZOOM, ProjectionMode, choose_contour_interval_m, wrap_lon,
    wrap_lon_delta,
};
pub use rasters::{
    CogDemPyramid, EquirectTexture, GlobalDemGrid, GlobalLandCoverGrid, LandCoverClass,
    Ne2FullSampler,
};
pub use river_masks::GrwlMaskStore;
pub use rivers::{GrwlSegment, GrwlSummaryIndex, HydroRiversIndex, RiverSegment};
pub use shading::{BasemapStyle, hypsometric_color, oilslick_color};
pub use vectors::{
    BorderLine, CityPoint, LakePolygon, RoadLine, WaterPolygon, parse_borders_geojson,
    parse_cities_geojson, parse_gshhg_b, parse_lakes_geojson, parse_roads_geojson,
};
