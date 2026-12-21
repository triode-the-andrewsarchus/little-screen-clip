//! Offline orbital geometry and the solar system view.
pub(in crate::file_manager) mod assets;
mod coverage;
mod deep_info;
mod info;
pub(super) mod magnetic;
pub(in crate::file_manager) mod mars;
pub(in crate::file_manager) mod spacecraft;
pub(super) mod surface;
pub(in crate::file_manager) use little_clip_core::geography::trajectory;
mod view;
pub(super) mod world;

pub(super) use info::planet::PlanetGuide;
pub(super) use view::{
    Selection, System, paint_stars,
    small::{Catalog as SmallCatalog, Library as SmallLibrary, shape},
};

pub(in crate::file_manager) use clip_geography::solar::*;

pub(super) trait BodyColor {
    fn color(&self) -> egui::Color32;
}

impl BodyColor for Body {
    fn color(&self) -> eframe::egui::Color32 {
        use eframe::egui::Color32;
        let [r, g, b] = match self.id {
            SUN => [255, 249, 234],
            199 => [186, 178, 171],
            299 => [222, 184, 123],
            EARTH => [118, 173, 248],
            499 => [222, 132, 98],
            599 => [212, 166, 137],
            699 => [225, 200, 151],
            799 => [139, 210, 218],
            899 => [115, 147, 230],
            999 => [206, 172, 154],
            2_090_482 => [175, 177, 182],
            2_050_000 => [185, 148, 126],
            2_225_088 => [159, 106, 87],
            2_090_377 => [195, 121, 92],
            _ if self.kind() == Kind::DwarfPlanet => [171, 185, 207],
            _ => [166, 179, 201],
        };
        Color32::from_rgb(r, g, b)
    }
}
