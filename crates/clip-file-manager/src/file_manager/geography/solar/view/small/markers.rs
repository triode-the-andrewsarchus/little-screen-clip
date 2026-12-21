//! Marker visibility, picking and the interactive orbit chart legend.
use super::{Catalog, Population, Positions, Projection};
use egui::{Color32, Pos2, Rect, Stroke};

const POPULATIONS: [Population; 8] = [
    Population::MainBelt,
    Population::JupiterTrojan,
    Population::Comet,
    Population::OtherTno,
    Population::Classical,
    Population::Resonant,
    Population::Scattering,
    Population::Detached,
];

#[derive(Clone, Copy)]
pub(in crate::file_manager::geography::solar::view) struct MarkerLayers {
    asteroids: bool,
    kuiper: bool,
    pub(super) other: bool,
    modeled: bool,
    enabled: [bool; POPULATIONS.len()],
}

impl Default for MarkerLayers {
    fn default() -> Self {
        Self {
            asteroids: true,
            kuiper: false,
            other: false,
            modeled: false,
            enabled: [true; POPULATIONS.len()],
        }
    }
}

impl MarkerLayers {
    pub(super) fn active(&self) -> bool {
        self.asteroids || self.kuiper || self.other
    }

    pub(super) fn position_count(&self, catalog: &Catalog) -> usize {
        if self.kuiper && self.modeled {
            catalog.belt.len() + catalog.additional.len()
        } else if self.other || self.kuiper {
            catalog.modeled_start
        } else {
            catalog.belt.len()
        }
    }

    fn includes(&self, population: Population) -> bool {
        match population {
            Population::MainBelt => self.asteroids,
            Population::JupiterTrojan | Population::Comet => self.other,
            Population::Classical
            | Population::Resonant
            | Population::Scattering
            | Population::Detached
            | Population::OtherTno => self.kuiper,
        }
    }

    fn visible(&self, population: Population, modeled: bool) -> bool {
        self.includes(population) && self.enabled[population as usize] && (!modeled || self.modeled)
    }

    pub fn overlays(&mut self, ui: &mut egui::Ui) {
        ui.checkbox(&mut self.asteroids, "Asteroid Belt")
            .on_hover_text("Main-belt asteroid markers");
        ui.checkbox(&mut self.kuiper, "Kuiper Belt").on_hover_text(
            "Known trans-Neptunian objects · add the modeled population in the legend",
        );
        ui.checkbox(&mut self.other, "Other Small Bodies")
            .on_hover_text("Jupiter Trojans and comets");
    }

    pub fn legend(&mut self, ui: &egui::Ui, painter: &egui::Painter, scale_bar: Rect) {
        if !self.active() {
            return;
        }
        let layers = *self;
        let entries = POPULATIONS
            .into_iter()
            .filter(|&population| layers.includes(population));
        let count = entries.clone().count() + usize::from(self.kuiper);
        let (bounds, columns) = legend_bounds(painter.clip_rect(), scale_bar, count);
        let cell_width = (bounds.width() - 8.0) / columns as f32;
        let cell = |index: usize| {
            let row = index / columns;
            let col = index % columns;
            Rect::from_min_size(
                bounds.min
                    + egui::vec2(4.0 + col as f32 * cell_width, 4.0 + row as f32 * LEGEND_ROW),
                egui::vec2(cell_width, LEGEND_ROW),
            )
        };
        painter.rect_filled(bounds, 4.0, Color32::from_black_alpha(165));
        for (index, population) in entries.enumerate() {
            let enabled = &mut self.enabled[population as usize];
            legend_toggle(
                ui,
                painter,
                cell(index),
                population.label(),
                Some(marker_color(population)),
                enabled,
            );
        }
        if self.kuiper {
            legend_toggle(
                ui,
                painter,
                cell(count - 1),
                "Modeled population",
                None,
                &mut self.modeled,
            )
            .on_hover_ui(|ui| {
                ui.small("Faint markers show a sample of the inferred population.");
                ui.small("CFEPS L7 classical and resonant · H₍g₎ ≤ 8.5");
                ui.small("OSSOS XXIX detached · H₍r₎ < 8.66");
                ui.small("Illustrative scattering population · H₍r₎ < 8.66");
            });
        }
    }

    pub(super) fn project(
        &self,
        catalog: &Catalog,
        snapshot: &Positions,
        selected: Option<usize>,
        projection: Projection,
        rect: Rect,
    ) -> (egui::Mesh, Vec<(Pos2, usize)>) {
        let mut mesh = egui::Mesh::default();
        let mut pickable = Vec::new();
        for (index, (body, &position)) in catalog.iter().zip(&snapshot.points).enumerate() {
            let modeled = index >= catalog.modeled_start;
            if Some(index) == selected || !self.visible(body.population, modeled) {
                continue;
            }
            let point = projection.project(position).0;
            if !rect.contains(point) {
                continue;
            }
            let opacity = if modeled { 0.27 } else { 0.70 };
            let radius = if body.population == Population::Comet {
                1.6
            } else {
                0.8
            };
            mesh.add_colored_rect(
                Rect::from_center_size(point, egui::Vec2::splat(2.0 * radius)),
                marker_color(body.population).gamma_multiply(opacity),
            );
            if !modeled {
                pickable.push((point, index));
            }
        }
        (mesh, pickable)
    }
}

const LEGEND_ROW: f32 = 21.0;

fn legend_bounds(view: Rect, scale_bar: Rect, count: usize) -> (Rect, usize) {
    let available = view.shrink(10.0);
    let columns = if count > 1 && available.width() >= 318.0 {
        2
    } else {
        1
    };
    let width = (155.0 * columns as f32 + 8.0).min(available.width());
    let height = count.div_ceil(columns) as f32 * LEGEND_ROW + 8.0;
    let size = egui::vec2(width, height);
    let mut corner = available.right_bottom();
    if corner.x - width < scale_bar.right() + 8.0 {
        corner.y = scale_bar.top() - 8.0;
    }
    (Rect::from_min_size(corner - size, size), columns)
}

fn legend_toggle(
    ui: &egui::Ui,
    painter: &egui::Painter,
    cell: Rect,
    label: &str,
    color: Option<Color32>,
    enabled: &mut bool,
) -> egui::Response {
    let id = ui.make_persistent_id(("small-body-legend", label));
    let mut response = ui
        .interact(
            cell.intersect(painter.clip_rect()),
            id,
            egui::Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.clicked() {
        *enabled = !*enabled;
        response.mark_changed();
        ui.ctx().request_repaint();
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), *enabled, label)
    });
    if response.hovered() || response.has_focus() {
        painter.rect_filled(cell, 3.0, Color32::from_white_alpha(28));
    }
    let center = cell.left_center() + egui::vec2(10.0, 0.0);
    if let Some(color) = color {
        let fill = if *enabled {
            color
        } else {
            Color32::TRANSPARENT
        };
        painter.circle(center, 3.5, fill, Stroke::new(1.0, color));
    } else {
        let control = Rect::from_center_size(center, egui::Vec2::splat(10.0));
        painter.rect_stroke(
            control,
            2.0,
            Stroke::new(1.0, Color32::LIGHT_GRAY),
            egui::StrokeKind::Inside,
        );
        if *enabled {
            painter.rect_filled(control.shrink(2.0), 1.0, Color32::LIGHT_BLUE);
        }
    }
    painter.text(
        center + egui::vec2(10.0, 0.0),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(11.5),
        if *enabled {
            Color32::from_rgb(244, 246, 250)
        } else {
            Color32::from_gray(158)
        },
    );
    response
}

pub(super) fn marker_color(population: Population) -> Color32 {
    let [r, g, b] = match population {
        Population::MainBelt => [200, 164, 121],
        Population::JupiterTrojan => [238, 175, 87],
        Population::Classical => [111, 178, 224],
        Population::Resonant => [183, 136, 242],
        Population::Scattering => [232, 131, 188],
        Population::Detached => [175, 188, 249],
        Population::OtherTno => [122, 168, 201],
        Population::Comet => [148, 231, 208],
    };
    Color32::from_rgb(r, g, b)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legend_tracks_layers_and_toggles_only_the_clicked_population() {
        use egui_kittest::{Harness, kittest::Queryable};
        let mut harness = Harness::builder()
            .with_size(egui::vec2(840.0, 440.0))
            .build_ui_state(
                |ui, state: &mut MarkerLayers| {
                    state.overlays(ui);
                    let (rect, response) =
                        ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
                    let painter = ui.painter_at(rect);
                    let scale = super::super::super::orbit_scale_bar(&painter, rect, 100.0);
                    state.legend(ui, &painter, scale);
                    assert!(!response.clicked(), "legend click leaked to the map");
                },
                MarkerLayers::default(),
            );
        harness.get_by_label("Main belt");
        assert!(harness.state().visible(Population::MainBelt, false));
        assert!(!harness.state().visible(Population::JupiterTrojan, false));
        assert!(!harness.state().visible(Population::Classical, false));
        harness.get_by_label("Asteroid Belt").click();
        harness.run();
        assert!(harness.query_by_label("Main belt").is_none());
        harness.get_by_label("Kuiper Belt").click();
        harness.run();
        assert!(harness.state().visible(Population::Classical, false));
        assert!(!harness.state().visible(Population::Classical, true));
        harness.get_by_label("Modeled population").click();
        harness.run();
        assert!(harness.query_by_label("Main belt").is_none());
        harness.get_by_label("Classical Kuiper Belt").click();
        harness.run();
        assert!(!harness.state().visible(Population::Classical, true));
        assert!(harness.state().visible(Population::Resonant, true));
        harness.get_by_label("Other Small Bodies").click();
        harness.run();
        harness.get_by_label("Comet");
        assert!(harness.state().visible(Population::JupiterTrojan, false));
        assert!(!harness.state().visible(Population::Classical, false));
        harness.get_by_label("Classical Kuiper Belt").click();
        harness.run();
        for modeled in [true, false] {
            assert!(harness.state().visible(Population::Classical, modeled));
        }
    }

    #[test]
    fn legend_clears_the_orbit_scale_in_narrow_and_wide_views() {
        for width in [280.0, 410.0, 1000.0] {
            let view = Rect::from_min_size(Pos2::ZERO, egui::vec2(width, 420.0));
            let scale = Rect::from_min_size(
                view.left_bottom() + egui::vec2(10.0, -46.0),
                egui::vec2(220.0, 36.0),
            );
            let (legend, _) = legend_bounds(view, scale, 9);
            assert!(!scale.intersects(legend));
            assert!(view.contains_rect(legend));
            assert_eq!(legend.right(), view.right() - 10.0);
        }
    }
}
