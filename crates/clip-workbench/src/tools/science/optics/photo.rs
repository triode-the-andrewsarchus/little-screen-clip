//! Project the source texture and reference lines through the same radial map.
//! Separate additive RGB passes preserve texture detail as the lens is dragged.
use super::bench::{reset_drag, section};
use super::{CHANNELS, Optics};
use crate::tools::view::value_slider;
use crate::tools::{
    art::{ImageInput, ImageReference},
    history,
    image_view::{Viewport, draw_divider},
    layout, view,
};
use egui::{
    Color32, Mesh, Painter, Pos2, Rect, Sense, Shape, Stroke, TextureId, Ui, Vec2, epaint::Vertex,
    pos2, vec2,
};
use little_clip_ops::creative_fx::RadialLens;

#[derive(Clone, Copy, PartialEq, Default)]
enum Mode {
    #[default]
    Photo,
    Split,
    Grid,
}
#[derive(Default)]
pub(super) struct Photo {
    pub(super) input: ImageInput,
    lens: RadialLens,
    undo: egui::util::undoer::Undoer<RadialLens>,
    mode: Mode,
    overlay: bool,
    view: Viewport,
    pub(super) hovering: bool,
}

impl Optics {
    pub(in super::super) fn poll(
        &mut self,
        ctx: &egui::Context,
        path: Option<std::path::PathBuf>,
        hovered: bool,
    ) {
        self.export.poll(ctx);
        self.bench.poll(ctx, &mut self.photo);
        self.photo.hovering = hovered;
        if let Some(path) = path {
            if self.diagram.index == 2 {
                if self.bench.drop_depth_input(&path) {
                    return;
                }
                if path.extension().is_some_and(|s| {
                    s.eq_ignore_ascii_case("json") || s.eq_ignore_ascii_case("lscbench")
                }) {
                    self.bench.open(ctx, &self.photo, Some(path));
                    return;
                }
                if self.bench.drop_photo(ctx, &path) {
                    return;
                }
            } else {
                if self.diagram.fixed && self.diagram.index != 0 {
                    return;
                }
                self.diagram.index = 0;
            }
            self.photo.input.open(ctx, path);
        }
    }
    pub(super) fn distortion(&mut self, ui: &mut Ui, item: Option<&crate::ClipItem>, height: f32) {
        self.photo.poll_input(ui);
        let width = (ui.available_width() * 0.28).clamp(306., 387.);
        let photo = &mut self.photo;
        let export = &mut self.export;
        layout::split(ui, height, width, |sidebar, canvas| {
            photo.controls(sidebar);
            photo.input.show(canvas, item);
            photo.viewer(canvas, export);
        });
    }
}

impl Photo {
    pub(super) fn poll_input(&mut self, ui: &mut Ui) {
        if self.input.poll(ui, ImageReference::Synth) {
            self.view.fit();
            if self.mode == Mode::Grid {
                self.mode = Mode::Photo;
            }
        }
    }

    pub(super) fn with_barrel() -> Self {
        Self {
            lens: RadialLens {
                k1: -0.22,
                k2: 0.03,
                lateral: 0.012,
                ..RadialLens::default()
            },
            ..Self::default()
        }
    }

    fn distortion_presets(ui: &mut Ui, l: &mut RadialLens) {
        ui.scope(|ui| {
            ui.spacing_mut().button_padding.x = 6.;
            ui.spacing_mut().item_spacing.x = 3.;
            ui.horizontal_wrapped(|ui| {
                for (name, k1, k2) in [
                    ("Straight", 0., 0.),
                    ("Barrel", -0.22, 0.03),
                    ("Pincushion", 0.16, 0.),
                    ("Mustache", -0.18, 0.21),
                ] {
                    let selected =
                        (l.k1, l.k2) == (k1, k2) && (name != "Straight" || l.lateral == 0.);
                    if ui.selectable_label(selected, name).clicked() {
                        l.k1 = k1;
                        l.k2 = k2;
                        if name == "Straight" {
                            l.lateral = 0.;
                        }
                    }
                }
            });
        });
    }

    fn controls(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            history(ui, &mut self.undo, &mut self.lens);
            if ui.button("Reset").clicked() {
                self.lens = RadialLens::default();
            }
        });
        ui.add_space(4.);
        ui.spacing_mut().item_spacing.y = 5.;
        let l = &mut self.lens;
        let dist_dirty = l.k1 != 0. || l.k2 != 0. || l.lateral != 0. || (l.scale - 1.).abs() > 1e-6;
        section(
            ui,
            "optics-photo-distortion",
            "Distortion",
            &format!("k₁ {:+.2} · k₂ {:+.2}", l.k1, l.k2),
            dist_dirty,
            true,
            |ui| {
                Self::distortion_presets(ui, l);
                ui.spacing_mut().slider_width = (ui.available_width() - 96.).max(90.);
                let mut slider = |name: &str, v: &mut f32, default, range| {
                    ui.label(name);
                    value_slider(ui, "−8.888", v, default, |val| {
                        egui::Slider::new(val, range)
                            .fixed_decimals(3)
                            .step_by(0.001)
                    });
                };
                slider("Radial k₁", &mut l.k1, 0., -0.45..=0.45);
                slider("Radial k₂", &mut l.k2, 0., -0.25..=0.25);
                slider("Lateral color", &mut l.lateral, 0., -0.06..=0.06);
                slider("Image scale", &mut l.scale, 1., 0.6..=1.7);
            },
        );
        let center_dirty = (l.center[0] - 0.5).abs() > 1e-4 || (l.center[1] - 0.5).abs() > 1e-4;
        section(
            ui,
            "optics-photo-center",
            "Optical center",
            &format!("{:.1}%, {:.1}%", l.center[0] * 100., l.center[1] * 100.),
            center_dirty,
            true,
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (axis, v) in ["X", "Y"].into_iter().zip(&mut l.center) {
                        let mut percent = *v * 100.;
                        if reset_drag(ui, axis, &mut percent, 50.0, |dv| {
                            dv.speed(0.1).range(0.0..=100.).suffix("%").max_decimals(1)
                        })
                        .changed()
                        {
                            *v = percent / 100.;
                        }
                    }
                    if ui.button("Recenter").clicked() {
                        l.center = [0.5; 2];
                    }
                });
                ui.weak(if self.view.zoom > 1. {
                    "Zoomed >100%: canvas drag pans view (fit to 100% to drag center)"
                } else {
                    "Canvas drag moves center · double-click canvas recenters"
                });
            },
        );
        section(
            ui,
            "optics-photo-diag",
            "Diagnostics",
            if l.invertible() {
                "Invertible"
            } else {
                "Edges clipped"
            },
            false,
            true,
            |ui| {
                if l.invertible() {
                    let delta = 100. * (l.k1 + l.k2);
                    ui.strong(format!("Corner shift    {delta:+.1}%"))
                        .on_hover_text("At the farthest corner, before image scaling.");
                    ui.weak("Lateral color shifts red and blue in opposite directions.");
                } else {
                    ui.strong("Folded edges clipped");
                    ui.weak(
                        "The inner image is preserved. Uncovered pixels export as transparent.",
                    );
                }
                ui.monospace("r′ = r (1 + k₁r² + k₂r⁴)");
            },
        );
    }

    fn viewer(&mut self, ui: &mut Ui, export: &mut crate::tools::art::ToolExport) {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.mode, Mode::Photo, "Photo");
            ui.selectable_value(&mut self.mode, Mode::Split, "Split");
            ui.selectable_value(&mut self.mode, Mode::Grid, "Grid");
            ui.add_enabled(
                self.mode != Mode::Grid,
                egui::Checkbox::new(&mut self.overlay, "Overlay grid"),
            );
            ui.separator();
            if ui.button("Fit").clicked() {
                self.view.fit();
            }
            ui.weak(format!("{:.0}%", self.view.zoom * 100.));
            if let Some(a) = &self.input.art {
                ui.separator();
                let source = a.full.clone();
                let lens = self.lens;
                export.png_export(ui, "lens.png", move |cancel| lens.render(&source, cancel));
                export.export_status(ui, &["png"]);
            }
        });
        let available = (ui.clip_rect().bottom() - ui.cursor().top() - 36.).max(180.);
        let size = vec2(ui.available_width(), available);
        let (outer, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let mode = self.mode;
        let split = mode == Mode::Split;
        let source = self.input.art.as_ref().map_or(vec2(3., 2.), |a| {
            vec2(a.full.width() as f32, a.full.height() as f32)
        });
        let surface = outer.shrink(if mode == Mode::Grid { 16. } else { 4. });
        let zoomed = self.view.zoom > 1.;
        let (image, handle) = self.view.navigate(ui, surface, &response, source, split);
        let visible = image.intersect(surface);
        let blink = crate::tools::image_view::blink_requested(ui);
        if !blink && !zoomed {
            self.place_center(ui, &response, visible, image, split);
        }
        let p = ui.painter_at(outer);
        p.rect_filled(outer, 5., view::plot_bg(ui));
        let picture = Picture {
            p: p.with_clip_rect(visible),
            image,
            lens: self.lens,
            texture: self.input.art.as_ref().map(|a| a.original.id()),
        };
        picture.draw(ui, mode, self.overlay, blink, handle.center().x);
        if split && !blink {
            draw_divider(&p, surface, handle);
        }
        if self.hovering {
            crate::tools::file_input::drop_overlay(ui, outer, "Drop image");
        }
        let action = if split {
            "Drag divider to compare"
        } else if self.view.zoom > 1. {
            "Drag to pan"
        } else {
            "Drag to move optical center"
        };
        ui.weak(format!(
            "{action}   ·   Scroll to zoom   ·   Hold Space for original"
        ));
    }

    fn place_center(
        &mut self,
        ui: &mut Ui,
        response: &egui::Response,
        visible: Rect,
        image: Rect,
        split: bool,
    ) {
        if response.double_clicked() {
            self.lens.center = [0.5; 2];
            return;
        }
        let drag = self.view.zoom == 1. && !split && response.dragged();
        if (response.clicked() || drag)
            && let Some(pos) = response
                .interact_pointer_pos()
                .filter(|p| visible.contains(*p))
        {
            self.lens.center = ((pos - image.min) / image.size()).into();
        }
        if !split && self.view.zoom == 1. && response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        }
    }
}

struct Picture {
    p: Painter,
    image: Rect,
    lens: RadialLens,
    texture: Option<TextureId>,
}

impl Picture {
    fn draw(&self, ui: &Ui, mode: Mode, overlay: bool, blink: bool, divider: f32) {
        let frame = self.image;
        let is_photo = mode != Mode::Grid && self.texture.is_some();
        let (before, after) = if blink {
            (self.p.clone(), None)
        } else if mode == Mode::Split {
            (
                self.p.with_clip_rect(frame.with_max_x(divider)),
                Some(self.p.with_clip_rect(frame.with_min_x(divider))),
            )
        } else {
            (self.p.with_clip_rect(Rect::NOTHING), Some(self.p.clone()))
        };
        if let Some(tex) = self.texture.filter(|_| is_photo) {
            self.p.rect_filled(frame, 0., Color32::BLACK);
            if mode == Mode::Split || blink {
                before.image(
                    tex,
                    frame,
                    Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                    Color32::WHITE,
                );
            }
            if let Some(p) = &after {
                self.warp(p, tex);
            }
        }
        if !is_photo || overlay {
            self.reference_lines(ui, is_photo, after.as_ref());
        }
        if !blink && (mode != Mode::Split) {
            let pos = frame.min + Vec2::from(self.lens.center) * frame.size();
            for (w, c) in [(3., Color32::BLACK), (1., Color32::WHITE)] {
                self.p.circle_stroke(pos, 6., (w, c));
                for axis in [Vec2::X, Vec2::Y] {
                    self.p
                        .line_segment([pos - axis * 10., pos + axis * 10.], (w, c));
                }
            }
        }
    }

    fn reference_lines(&self, ui: &Ui, is_photo: bool, after: Option<&Painter>) {
        let frame = self.image;
        grid(
            &self.p,
            frame,
            RadialLens::default(),
            if is_photo {
                Color32::from_white_alpha(70)
            } else {
                view::plot_grid(ui)
            },
            0.,
        );
        if let Some(p) = after {
            for (ink, channel) in CHANNELS {
                let stroke = if self.lens.lateral == 0. {
                    if is_photo {
                        Color32::WHITE
                    } else {
                        ui.visuals().text_color()
                    }
                } else if is_photo {
                    ink
                } else {
                    view::trace_color(ui, ink)
                };
                grid(p, frame, self.lens, stroke, channel);
                if self.lens.lateral == 0. {
                    break;
                }
            }
        }
    }

    fn warp(&self, p: &Painter, tex: TextureId) {
        let l = self.lens;
        if l.k1 == 0. && l.k2 == 0. && l.lateral == 0. && l.scale == 1. {
            p.image(
                tex,
                self.image,
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                Color32::WHITE,
            );
            return;
        }
        if l.lateral == 0. {
            p.add(self.mesh(tex, Color32::WHITE, 0.));
        } else {
            for (tint, ch) in [
                (Color32::RED, 1.),
                (Color32::GREEN, 0.),
                (Color32::BLUE, -1.),
            ] {
                p.add(self.mesh(tex, tint.additive(), ch));
            }
        }
    }

    fn mesh(&self, tex: TextureId, color: Color32, channel: f32) -> Mesh {
        let size = self.image.size();
        let map = self.lens.projection(size.x, size.y);
        if self.lens.visible_radius(channel) < 1. {
            return self.clipped_mesh(tex, color, channel);
        }
        // Keep interpolation error subpixel at fit, even for the fourth-order term.
        let steps = |len: f32| ((len * 6.).sqrt().ceil() as u32).clamp(16, 190);
        let (nx, ny) = (steps(size.x), steps(size.y));
        let mut mesh = Mesh::with_texture(tex);
        mesh.vertices.reserve(((nx + 1) * (ny + 1)) as usize);
        mesh.indices.reserve((nx * ny * 6) as usize);
        for y in 0..=ny {
            for x in 0..=nx {
                let uv = pos2(x as f32 / nx as f32, y as f32 / ny as f32);
                let [u, v] = map.project(size.x * uv.x, size.y * uv.y, channel);
                mesh.vertices.push(Vertex {
                    pos: self.image.min + vec2(u, v),
                    uv,
                    color,
                });
                if x > 0 && y > 0 {
                    let i = y * (nx + 1) + x;
                    mesh.indices.extend_from_slice(&[
                        i - nx - 2,
                        i - nx - 1,
                        i,
                        i - nx - 2,
                        i,
                        i - 1,
                    ]);
                }
            }
        }
        mesh
    }

    // Stop each ray at the first radial turning point or the source edge.
    // Including rays through the corners keeps the straight edges precise.
    fn clipped_mesh(&self, tex: TextureId, color: Color32, channel: f32) -> Mesh {
        let size = self.image.size();
        let center = size * Vec2::from(self.lens.center);
        let map = self.lens.projection(size.x, size.y);
        let radius = map.clip_radius(channel);
        let segments = ((radius.sqrt().ceil() as usize) * 2).clamp(28, 94);
        let mut rays: Vec<_> = (0..4 * segments)
            .map(|i| {
                if i % segments == 0 {
                    return [Vec2::X, Vec2::Y, -Vec2::X, -Vec2::Y][i / segments];
                }
                Vec2::angled(std::f32::consts::FRAC_PI_2 * i as f32 / segments as f32)
            })
            .collect();
        for corner in [Vec2::ZERO, size * Vec2::X, size, size * Vec2::Y] {
            let v = corner - center;
            if v.length_sq() > 0. {
                rays.push(v.normalized());
            }
        }
        rays.sort_by(|a, b| a.angle().total_cmp(&b.angle()));
        let mut mesh = Mesh::with_texture(tex);
        let cols = rays.len() as u32;
        let rows = segments as u32;
        mesh.vertices.reserve(((rows + 1) * cols) as usize);
        mesh.indices.reserve((6 * rows * cols) as usize);
        let bound = |d: f32, c: f32, max: f32| match d {
            x if x > 0. => (max - c) / x,
            x if x < 0. => -c / x,
            _ => f32::INFINITY,
        };
        for (col, d) in rays.iter().enumerate() {
            let distance = radius
                .min(bound(d.x, center.x, size.x))
                .min(bound(d.y, center.y, size.y));
            let end = *d * distance;
            let next = (col as u32 + 1) % cols;
            for row in 0..=rows {
                let point = center + end * (row as f32 / rows as f32);
                let uv = (point / size).clamp(Vec2::ZERO, Vec2::splat(1.)).to_pos2();
                let pos = self.image.min + Vec2::from(map.project(point.x, point.y, channel));
                mesh.vertices.push(Vertex { pos, uv, color });
                if row > 0 {
                    let a = col as u32 * (rows + 1) + row;
                    let b = next * (rows + 1) + row;
                    mesh.indices
                        .extend_from_slice(&[a - 1, a, b, a - 1, b, b - 1]);
                }
            }
        }
        mesh
    }
}

fn grid(p: &Painter, frame: Rect, lens: RadialLens, ink: Color32, channel: f32) {
    let size = frame.size();
    let map = lens.projection(size.x, size.y);
    let cell = (size.max_elem() / 14.).max(1.);
    for vertical in [false, true] {
        let count = ((if vertical { size.x } else { size.y }) / cell)
            .round()
            .max(2.) as usize;
        for i in 0..=count {
            let t = i as f32 / count as f32;
            let [fixed, along] = if vertical { [0, 1] } else { [1, 0] };
            let center = Vec2::from(lens.center);
            let offset = (t - center[fixed]) * size[fixed];
            let remaining = map.clip_radius(channel).powi(2) - offset * offset;
            if remaining <= 0. {
                continue;
            }
            let reach = remaining.sqrt() / size[along];
            let range = (center[along] - reach).max(0.)..=(center[along] + reach).min(1.);
            let points = (0..=100)
                .map(|i| {
                    let s = egui::lerp(range.clone(), i as f32 / 100.);
                    let pos = size * if vertical { vec2(t, s) } else { vec2(s, t) };
                    frame.min + Vec2::from(map.project(pos.x, pos.y, channel))
                })
                .collect();
            p.add(Shape::line(points, Stroke::new(1.25, ink)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipped_mesh_follows_the_inner_disk_including_centers_on_an_edge() {
        let image = Rect::from_min_size(pos2(51., 38.), vec2(911., 453.));
        for center in [[0.5, 0.5], [0., 0.], [1., 0.55], [0.13, 0.8]] {
            let lens = RadialLens {
                center,
                k1: -0.45,
                k2: -0.25,
                lateral: 0.06,
                scale: 1.4,
            };
            let painter =
                Painter::new(egui::Context::default(), egui::LayerId::background(), image);
            let picture = Picture {
                p: painter,
                image,
                lens,
                texture: None,
            };
            let map = lens.projection(image.width(), image.height());
            for ch in [-1., 0., 1.] {
                let mesh = picture.mesh(TextureId::default(), Color32::WHITE, ch);
                assert!(mesh.is_valid());
                let limit = map.clip_radius(ch);
                for v in &mesh.vertices {
                    let coord = v.uv.to_vec2() * image.size();
                    let radius = (coord - Vec2::from(center) * image.size()).length();
                    assert!(radius <= limit + 0.001);
                    let expected = image.min + Vec2::from(map.project(coord.x, coord.y, ch));
                    assert!(v.pos.distance(expected) < 0.001);
                }
                for ids in mesh.indices.as_chunks::<3>().0 {
                    let [a, b, c] = ids.map(|i| mesh.vertices[i as usize].pos);
                    let area = (b - a).x * (c - a).y - (b - a).y * (c - a).x;
                    assert!(area > -0.015, "triangle folded by {area} at {center:?}");
                }
            }
        }
    }
}
