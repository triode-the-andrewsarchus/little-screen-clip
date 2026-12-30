//! Keep the source editor intact while inspecting the topology captured at open.
use super::{navigation::Plane, reference};
use crate::ui_appearance::WorkbenchColors;
use clip_file_formats::workflow::Graph;
use little_clip_core::palette::AppPalette;

pub(super) struct Workflow {
    graph: Graph,
    active: bool,
    plane: Plane,
}
impl Workflow {
    pub fn new(graph: Graph) -> Self {
        Self {
            graph,
            active: true,
            plane: Default::default(),
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, palette: &AppPalette, close: &mut bool) -> bool {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.active, true, "ComfyUI workflow")
                .on_hover_text("Graph as loaded, read only");
            ui.selectable_value(&mut self.active, false, "Original file");
            if self.active {
                ui.separator();
                if ui.button("Fit").clicked() {
                    self.plane = Plane::default();
                }
                if self.graph.limited {
                    ui.colored_label(ui.visuals().warn_fg_color, "Partial graph · showing");
                }
                ui.weak(format!(
                    "{} nodes · {} links · Drag to pan, scroll to zoom",
                    self.graph.nodes.len(),
                    self.graph.edges.len()
                ));
                if ui.button("Close").clicked() {
                    *close = true;
                }
            }
        });
        if self.active {
            let (clip, rect) = self.plane.region(ui, ui.available_size());
            ui.scope(|ui| {
                ui.shrink_clip_rect(clip);
                reference::graph(
                    ui,
                    rect.shrink(4.),
                    &self.graph,
                    WorkbenchColors::from_palette(palette),
                );
            });
        }
        self.active
    }
}
