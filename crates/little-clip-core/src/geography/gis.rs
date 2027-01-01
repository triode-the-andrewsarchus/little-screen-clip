//! Offline feature datasets. Keep feature indices stable even when the geometry
//! is missing or the projection cannot be shown on a geographic basemap.
mod geopackage;
mod osm;
mod shape;
#[cfg(test)]
mod tests;
mod wkb;

pub(super) use geopackage::parse as geopackage;
pub(super) use osm::parse as osm;
pub(super) use shape::{parse as shape, shape_path};

use super::{Document, Kind, MAX_BYTES, MAX_PATHS, MAX_POINTS, Point, RawFeature, clip, prepare};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::atomic::{AtomicBool, Ordering},
};

type Import<T> = Result<T, String>;
type Attributes = Vec<(String, String)>;

pub(super) fn check(token: &AtomicBool) -> Import<()> {
    if token.load(Ordering::Relaxed) {
        return Err("Map import cancelled".into());
    }
    Ok(())
}

#[derive(Default)]
struct Dataset {
    features: Vec<RawFeature>,
    layers: BTreeMap<String, Vec<usize>>,
    epsg: BTreeSet<i32>,
    notes: Vec<String>,
    paths: usize,
    points: usize,
    text: usize,
}

impl Dataset {
    fn add(&mut self, layer: &str, feature: RawFeature) -> bool {
        self.paths += feature.paths.len();
        self.points += feature.paths.iter().map(Vec::len).sum::<usize>();
        self.text += feature.name.len()
            + feature
                .properties
                .iter()
                .map(|(k, v)| k.len() + v.len() + 48)
                .sum::<usize>();
        if self.features.len() >= MAX_PATHS
            || self.points > MAX_POINTS
            || self.paths > MAX_PATHS
            || self.text > 8 << 20
        {
            self.notes
                .push("The preview reached its feature, position or attribute budget.".into());
            return false;
        }
        self.layers
            .entry(layer.to_owned())
            .or_default()
            .push(self.features.len());
        self.features.push(feature);
        true
    }

    fn finish(self, title: String) -> Import<Document> {
        let mut doc = prepare(title, self.features, self.notes)?;
        doc.layers = self.layers.into_iter().collect();
        doc.source_epsg = self.epsg.into_iter().collect();
        Ok(doc)
    }
}

fn feature(label: String, properties: Attributes) -> RawFeature {
    let name = properties
        .iter()
        .find(|(key, value)| key.eq_ignore_ascii_case("name") && !value.trim().is_empty())
        .map(|(_, v)| clip(v, 256))
        .unwrap_or(label);
    RawFeature {
        name,
        kind: Kind::Empty,
        paths: Vec::new(),
        properties,
        time_range: None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Projection {
    Geographic,
    WebMercator,
}

impl Projection {
    fn position(self, x: f64, y: f64, elevation: Option<f64>) -> Import<Point> {
        const R: f64 = 6378137.;
        let (lon, lat) = match self {
            Self::Geographic => (x, y),
            Self::WebMercator => {
                if y.abs() > 20_048_967. {
                    return Err("Outside Web Mercator range".into());
                }
                ((x / R).to_degrees(), (y / R).sinh().atan().to_degrees())
            }
        };
        if !(-180.00000001..=180.00000001).contains(&lon) || !(-90.0..=90.0).contains(&lat) {
            return Err("Coordinates outside longitude or latitude range".into());
        }
        Ok(Point {
            lon: lon.clamp(-180., 180.),
            lat,
            elevation: elevation.filter(|z| z.is_finite()),
            time: String::new(),
            radiation: None,
        })
    }
}
