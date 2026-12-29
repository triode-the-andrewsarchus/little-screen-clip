//! Orthographic block faces share the palette's record indices. For a grid
//! viewed from a fixed octant, a nearer cube overlapping another in projection
//! cannot be behind it on any signed axis. Lexicographic order therefore works
//! for every angle within that octant, with no per-frame depth sort.
use super::{Color32, Rect, Report, Ui, WorkbenchColors, vec2};
use clip_file_formats::inspection::voxel::{Block, Voxel};
use egui::{Mesh, Pos2, Vec2};

pub(super) struct State {
    generation: Option<u64>,
    yaw: f32,
    pitch: f32,
    zoom: f32,
    pan: Vec2,
    cut: i32,
    layer: bool,
    isolate: bool,
    order: Vec<usize>,
    octant: [i32; 3],
}

impl Default for State {
    fn default() -> Self {
        Self {
            generation: None,
            yaw: 0.63,
            pitch: 0.49,
            zoom: 1.,
            pan: Vec2::ZERO,
            cut: i32::MAX,
            layer: false,
            isolate: false,
            order: Vec::new(),
            octant: [1; 3],
        }
    }
}

pub(super) fn strip(ui: &Ui, rect: Rect, voxel: &Voxel, c: WorkbenchColors) {
    let mut model = rect;
    if rect.width() >= 260. && rect.height() >= 34. {
        let (left, right) = rect.split_left_right_at_fraction(0.55);
        model = left;
        let p = ui.painter_at(right);
        let [x, y, z] = std::array::from_fn(|i| voxel.max[i] - voxel.min[i] + 1);
        p.text(
            right.left_center() + vec2(6., -8.),
            egui::Align2::LEFT_CENTER,
            format!("{x} × {y} × {z} · {} states", voxel.colors.len()),
            egui::FontId::proportional(12.),
            c.text_primary,
        );
        for (i, [r, g, b]) in voxel.colors.iter().copied().take(12).enumerate() {
            let pos = right.left_center() + vec2(6. + i as f32 * 15., 3.);
            p.rect_filled(
                Rect::from_min_size(pos, Vec2::splat(13.)),
                2.,
                Color32::from_rgb(r, g, b),
            );
        }
    }
    State::default().paint(ui, model, voxel, c, None, None);
}

impl State {
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        doc: &Report,
        v: &Voxel,
        height: f32,
        c: WorkbenchColors,
        selected: usize,
    ) -> Option<usize> {
        if self.generation != Some(v.generation) {
            self.reset(v);
        }
        let start = ui.cursor().top();
        let mut choice = selected;
        ui.horizontal_wrapped(|ui| {
            if ui.button("Fit").clicked() {
                self.reset(v);
            }
            if v.min[1] < v.max[1] {
                ui.add(egui::Slider::new(&mut self.cut, v.min[1]..=v.max[1]).text("Y"));
                ui.checkbox(&mut self.layer, "One layer");
            }
            ui.checkbox(&mut self.isolate, "Isolate");
            if let Some(row) = doc.rows.get(selected) {
                egui::ComboBox::from_id_salt("block-palette")
                    .selected_text(row.name.chars().take(24).collect::<String>())
                    .show_ui(ui, |ui| {
                        for (i, ([r, g, b], row)) in
                            v.colors.iter().copied().zip(&doc.rows).enumerate()
                        {
                            ui.horizontal(|ui| {
                                let (rect, _) =
                                    ui.allocate_exact_size(Vec2::splat(12.), egui::Sense::hover());
                                ui.painter()
                                    .rect_filled(rect, 2., Color32::from_rgb(r, g, b));
                                ui.selectable_value(&mut choice, i, &row.name);
                            });
                        }
                    });
            }
            ui.weak("Drag to orbit · right-drag to pan · scroll to zoom");
        });
        let h = (height - (ui.cursor().top() - start)).max(48.);
        let (rect, response) = ui.allocate_exact_size(
            vec2(ui.available_width().max(1.), h),
            egui::Sense::click_and_drag(),
        );
        self.navigate(ui, &response);
        let hit = self.paint(ui, rect, v, c, Some(choice), response.hover_pos());
        if let Some(block) = hit {
            if response.clicked() {
                choice = block.row;
            }
            let [x, y, z] = block.pos.map(|v0| v0 * v.step);
            let name = &doc.rows[block.row].name;
            response.on_hover_text_at_pointer(format!("{name}\nX {x} · Y {y} · Z {z}"));
        }
        (choice != selected).then_some(choice)
    }
    fn reset(&mut self, v: &Voxel) {
        *self = Self {
            generation: Some(v.generation),
            cut: v.max[1],
            ..Self::default()
        };
    }
    fn navigate(&mut self, ui: &Ui, response: &egui::Response) {
        let delta = response.drag_delta();
        if response.dragged_by(egui::PointerButton::Secondary) {
            self.pan += delta;
        } else {
            self.yaw -= delta.x * 0.009;
            self.pitch = (self.pitch + delta.y * 0.009).clamp(-1.56, 1.56);
        }
        if let Some(pointer) = response.hover_pos() {
            let anchor = pointer - response.rect.center();
            let old = self.zoom;
            self.zoom =
                (old * (ui.input(|i| i.smooth_scroll_delta.y) * 0.004).exp()).clamp(0.2, 128.);
            self.pan = anchor - (anchor - self.pan) * (self.zoom / old);
        }
    }
    fn sort(&mut self, v: &Voxel, octant: [i32; 3]) {
        if self.octant != octant {
            self.octant = octant;
            self.order.clear();
            if octant != [1; 3] {
                self.order.extend(0..v.blocks.len());
                self.order.sort_unstable_by_key(|&i| {
                    let [x, y, z] = v.blocks[i].pos;
                    [x * octant[0], y * octant[1], z * octant[2]]
                });
            }
        }
    }
    fn paint<'a>(
        &mut self,
        ui: &Ui,
        rect: Rect,
        v: &'a Voxel,
        c: WorkbenchColors,
        selected: Option<usize>,
        pointer: Option<Pos2>,
    ) -> Option<&'a Block> {
        if !rect.is_positive() {
            return None;
        }
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 4., c.recessed);
        let projection = Projection::new(self, v, rect);
        self.sort(v, projection.sign);
        let mut mesh = Mesh::default();
        let mut hit = None;
        let y = self.cut.div_euclid(v.step);
        let clip = rect.expand(1.5 * projection.axes[0].length().max(projection.axes[2].length()));
        for index in 0..v.blocks.len() {
            let block = &v.blocks[self.order.get(index).copied().unwrap_or(index)];
            if block.pos[1] > y
                || (self.layer && block.pos[1] != y)
                || (self.isolate && selected != Some(block.row))
            {
                continue;
            }
            let center = projection.project(block.pos);
            if !clip.contains(center) {
                continue;
            }
            let mut hidden = if self.isolate { 0 } else { block.neighbors };
            if block.pos[1] == y {
                hidden &= !(1 << 3);
            }
            if self.layer {
                hidden &= !(1 << 2);
            }
            let [r, g, b] = v.colors[block.row];
            let mut color = Color32::from_rgb(r, g, b);
            if selected == Some(block.row) && !self.isolate {
                color = color.lerp_to_gamma(c.accent, 0.32);
            }
            if projection.draw(&mut mesh, center, color, hidden, pointer) {
                hit = Some(block);
            }
        }
        painter.add(egui::Shape::mesh(mesh));
        hit
    }
}

struct Projection {
    axes: [Vec2; 3],
    sign: [i32; 3],
    origin: Pos2,
    offset: [i32; 3],
}

impl Projection {
    fn new(view: &State, v: &Voxel, rect: Rect) -> Self {
        let (sy, cy) = view.yaw.sin_cos();
        let (sp, cp) = view.pitch.sin_cos();
        let sign = [sy, sp, cy].map(|n| if n < 0. { -1 } else { 1 });
        let mut axes = [vec2(cy, sy * sp), vec2(0., -cp), vec2(-sy, cy * sp)];
        let offset = v.min.map(|n| n.div_euclid(v.step));
        let span: [f32; 3] =
            std::array::from_fn(|i| (v.max[i].div_euclid(v.step) - offset[i] + 1) as f32);
        let extent = (0..3).fold(Vec2::ZERO, |sum, i| sum + axes[i].abs() * span[i]);
        let scale = (rect.size() / extent).min_elem() * view.zoom * 0.9;
        let mut origin = rect.center() + view.pan;
        for i in 0..3 {
            axes[i] *= scale;
            origin -= axes[i] * ((span[i] - 1.) * 0.5);
        }
        Self {
            axes,
            sign,
            origin,
            offset,
        }
    }
    fn project(&self, pos: [i32; 3]) -> Pos2 {
        let mut point = self.origin;
        for (i, value) in pos.into_iter().enumerate() {
            point += self.axes[i] * (value - self.offset[i]) as f32;
        }
        point
    }
    fn draw(
        &self,
        mesh: &mut Mesh,
        center: Pos2,
        color: Color32,
        hidden: u8,
        pointer: Option<Pos2>,
    ) -> bool {
        let mut hovered = false;
        for axis in 0..3 {
            let face = axis * 2 + usize::from(self.sign[axis] > 0);
            if hidden & (1 << face) != 0 {
                continue;
            }
            let mid = center + self.axes[axis] * (0.5 * self.sign[axis] as f32);
            let a = self.axes[(axis + 1) % 3] * 0.5;
            let b = self.axes[(axis + 2) % 3] * 0.5;
            let shade = [0.74, 1., 0.88][axis];
            let color = color.lerp_to_gamma(Color32::BLACK, 1. - shade);
            let start = mesh.vertices.len() as u32;
            for point in [mid - a - b, mid + a - b, mid + a + b, mid - a + b] {
                mesh.colored_vertex(point, color);
            }
            mesh.add_triangle(start, start + 1, start + 2);
            mesh.add_triangle(start, start + 2, start + 3);
            if let Some(p) = pointer {
                let det = a.dot(b.rot90()).abs();
                let d = p - mid;
                hovered |=
                    det > 0. && d.dot(b.rot90()).abs() <= det && d.dot(a.rot90()).abs() <= det;
            }
        }
        hovered
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Visual, fixture};
    use super::*;

    #[test]
    fn orbit_pick_and_cutaway_share_palette_rows() {
        let report = fixture("voxel/arch.schem");
        let Visual::Voxel(v) = &report.visual else {
            panic!()
        };
        let mut state = State::default();
        state.reset(v);
        let c = WorkbenchColors::from_palette(&little_clip_core::palette::AppPalette::default());
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(480., 320.));
        let ctx = egui::Context::default();
        ctx.run_ui(egui::RawInput::default(), |ui| {
            for yaw in [0.6, 2.1, 4.1, 5.4] {
                state.yaw = yaw;
                // Looking down from each quadrant, the crown is the topmost material.
                state.pitch = 1.45;
                let point = Projection::new(&state, v, rect).project([5, 6, 2]);
                let hit = state.paint(ui, rect, v, c, None, Some(point)).unwrap();
                assert_eq!(hit.pos, [5, 6, 2]);
                assert_eq!(report.rows[hit.row].name, "minecraft:gold_block");
            }
            state.cut = 0;
            state.layer = true;
            let point = Projection::new(&state, v, rect).project([5, 0, 2]);
            let hit = state.paint(ui, rect, v, c, None, Some(point)).unwrap();
            assert_eq!(hit.pos, [5, 0, 2]);
            assert_eq!(report.rows[hit.row].name, "minecraft:grass_block");
        })
        .drop_without_applying_deltas();
        let output = ctx.run_ui(Default::default(), |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(480., 76.), egui::Sense::hover());
            strip(ui, rect, v, c);
            state.show(ui, &report, v, 240., c, 0);
        });
        assert!(!output.shapes.is_empty());
        output.drop_without_applying_deltas();
    }
}
