//! Placement and painting of offline map labels.
pub(crate) use clip_geography::detail::*;
use little_clip_core::geography::basemap::{GlobeCamera, tiles::TileId};
use std::{collections::BTreeSet, sync::Arc};
const MAX_VIEW_LABELS: usize = 72;
const LABEL_COLUMNS: usize = 6;
const LABEL_ROWS: usize = 4;
#[derive(Clone, Copy)]
pub(super) struct LabelLayers {
    pub cities: bool,
    pub detailed: bool,
}

impl LabelLayers {
    fn shows(self, class: Class, roads: bool) -> bool {
        match class {
            Class::City | Class::Town => self.cities,
            Class::Neighborhood => self.detailed,
            _ => self.detailed && roads,
        }
    }
}

pub(super) fn paint_labels(
    ui: &egui::Ui,
    rect: egui::Rect,
    camera: GlobeCamera,
    tiles: &[(TileId, Arc<Tile>)],
    layers: LabelLayers,
    roads: bool,
    draped: Option<super::map_camera::Draped<'_>>,
) {
    let painter = ui.painter_at(rect);
    let mut placed = Vec::with_capacity(MAX_VIEW_LABELS);
    let mut names = BTreeSet::new();
    for (settlements, _) in [(true, layers.cities), (false, layers.detailed)]
        .into_iter()
        .filter(|&(_, enabled)| enabled)
    {
        let candidates = tiles
            .iter()
            .flat_map(|(_, tile)| tile.labels.iter().take(256))
            .filter(|label| {
                (label.class >= Class::Town) == settlements
                    && layers.shows(label.class, roads)
                    && camera.zoom >= label.min_zoom()
            });
        let mut cells = label_cells(rect, camera, draped, candidates).map(|mut cell| {
            cell.sort_by(|a, b| a.label.placement_order(b.label));
            cell.into_iter()
        });
        // Each populated part of the viewport gets a turn before a denser
        // part can claim extra labels. Empty cells leave their share available.
        loop {
            let before = placed.len();
            for cell in &mut cells {
                cell.find(|label| label.paint(&painter, rect, &mut placed, &mut names, draped));
                if placed.len() == MAX_VIEW_LABELS {
                    return;
                }
            }
            if before == placed.len() {
                break;
            }
        }
    }
}

struct VisibleLabel<'a> {
    label: &'a Label,
    center: egui::Pos2,
    anchor: Option<super::map_camera::Anchor>,
}

fn label_cells<'a>(
    rect: egui::Rect,
    camera: GlobeCamera,
    draped: Option<super::map_camera::Draped<'_>>,
    labels: impl Iterator<Item = &'a Label>,
) -> [Vec<VisibleLabel<'a>>; LABEL_COLUMNS * LABEL_ROWS] {
    let project = |[lon, lat]: [f32; 2]| {
        camera
            .project(f64::from(lat), f64::from(lon), rect.width(), rect.height())
            .map(|[x, y]| rect.min + egui::vec2(x, y))
    };
    let inner = rect.shrink(12.0);
    let mut cells = std::array::from_fn(|_| Vec::new());
    for label in labels {
        let (center, anchor) = if let Some(draped) = draped {
            let [lon, lat] = label.a;
            let [end_lon, end_lat] = label.b;
            let delta = little_clip_core::geography::basemap::wrap_lon_delta(
                f64::from(end_lon) - f64::from(lon),
            );
            let Some(anchor) = draped.anchor(
                f64::from(lat).midpoint(f64::from(end_lat)),
                f64::from(lon) + delta * 0.5,
            ) else {
                continue;
            };
            (
                rect.min + egui::vec2(anchor.pixel[0], anchor.pixel[1]),
                Some(anchor),
            )
        } else {
            let (Some(a), Some(b)) = (project(label.a), project(label.b)) else {
                continue;
            };
            (a.lerp(b, 0.5), None)
        };
        if inner.contains(center) {
            let x = ((center.x - rect.left()) * LABEL_COLUMNS as f32 / rect.width()) as usize;
            let y = ((center.y - rect.top()) * LABEL_ROWS as f32 / rect.height()) as usize;
            let index = y.min(LABEL_ROWS - 1) * LABEL_COLUMNS + x.min(LABEL_COLUMNS - 1);
            cells[index].push(VisibleLabel {
                label,
                center,
                anchor,
            });
        }
    }
    cells
}

impl<'a> VisibleLabel<'a> {
    fn paint(
        &self,
        painter: &egui::Painter,
        rect: egui::Rect,
        placed: &mut Vec<egui::Rect>,
        names: &mut BTreeSet<&'a str>,
        draped: Option<super::map_camera::Draped<'_>>,
    ) -> bool {
        use egui::{Align2, Color32, FontId, vec2};
        if names.contains(self.label.text.as_str()) {
            return false;
        }
        let place = self.label.class.is_place();
        let (color, size, align, offset, background) = if place {
            (
                Color32::from_rgb(238, 236, 224),
                12.5,
                Align2::LEFT_CENTER,
                vec2(5.0, 0.0),
                157,
            )
        } else {
            (
                Color32::from_rgb(238, 230, 210),
                10.5,
                Align2::CENTER_CENTER,
                vec2(0.0, -4.0),
                130,
            )
        };
        let galley =
            painter.layout_no_wrap(self.label.text.clone(), FontId::proportional(size), color);
        let bounds = align.anchor_size(self.center + offset, galley.size());
        let padded = bounds.expand2(vec2(4.0, 2.0));
        if !rect.contains_rect(padded) || placed.iter().any(|r| r.intersects(padded)) {
            return false;
        }
        // Only spend a terrain ray on labels that can actually be placed.
        if draped
            .zip(self.anchor)
            .is_some_and(|(view, anchor)| !view.unobscured(anchor))
        {
            return false;
        }
        painter.rect_filled(padded, 2.0, Color32::from_black_alpha(background));
        painter.galley(bounds.min, galley, color);
        if place {
            painter.circle_filled(self.center, 2.0, color);
        }
        placed.push(padded);
        names.insert(self.label.text.as_str());
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dense_tiles_leave_room_for_names_in_the_rest_of_the_view() {
        use egui::{Pos2, Rect, vec2};
        use little_clip_core::geography::basemap::ProjectionMode;

        let rect = Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 960.0));
        let camera = GlobeCamera {
            center_lat: 0.0,
            center_lon: 0.0,
            zoom: 700.0,
            mode: ProjectionMode::Map2D,
            orbit: Default::default(),
        };
        let label = |x, y, class, text| {
            let (lat, lon) = camera.unproject(x, y, rect.width(), rect.height()).unwrap();
            Label {
                class,
                text,
                a: [lon as f32, lat as f32],
                b: [lon as f32, lat as f32],
            }
        };
        let west = (0..96)
            .map(|i| {
                label(
                    55.0 + (i % 12) as f32 * 48.0,
                    55.0 + (i / 12) as f32 * 55.0,
                    Class::Neighborhood,
                    format!("N{i}"),
                )
            })
            .collect();
        let east = [
            (950.0, 200.0, Class::Town, "East Town"),
            (1100.0, 455.0, Class::Rail, "East Railway"),
            (1310.0, 705.0, Class::Primary, "East Road"),
        ];
        let tile = |x, labels| {
            (
                TileId {
                    level: LEVEL,
                    x,
                    y: 0,
                },
                Arc::new(Tile {
                    batches: Vec::new(),
                    labels,
                }),
            )
        };
        let tiles = [
            tile(0, west),
            tile(
                1,
                east.iter()
                    .map(|&(x, y, class, name)| label(x, y, class, name.into()))
                    .collect(),
            ),
        ];
        let ctx = egui::Context::default();
        let output = clip_ui::test_support::run_frame(
            &ctx,
            egui::RawInput {
                screen_rect: Some(rect),
                ..Default::default()
            },
            |ctx| {
                ctx.root_ui(|ui| {
                    paint_labels(
                        ui,
                        rect,
                        camera,
                        &tiles,
                        LabelLayers {
                            cities: true,
                            detailed: true,
                        },
                        true,
                        None,
                    );
                });
            },
        );
        let names: BTreeSet<_> = output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text.galley.text()),
                _ => None,
            })
            .collect();
        assert_eq!(names.len(), MAX_VIEW_LABELS);
        for (_, _, _, name) in east {
            assert!(names.contains(name), "Missing {name}");
        }
    }

    #[test]
    fn city_and_detailed_names_are_independent() {
        for cities in [false, true] {
            for detailed in [false, true] {
                let layers = LabelLayers { cities, detailed };
                assert_eq!(layers.shows(Class::City, true), cities);
                assert_eq!(layers.shows(Class::Town, true), cities);
                assert_eq!(layers.shows(Class::Neighborhood, false), detailed);
                assert_eq!(layers.shows(Class::Primary, true), detailed);
                assert_eq!(layers.shows(Class::Rail, true), detailed);
                assert!(!layers.shows(Class::Primary, false));
            }
        }
    }
}
