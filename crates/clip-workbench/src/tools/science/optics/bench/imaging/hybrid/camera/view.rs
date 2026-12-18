//! Linked sensor views. A pinned point is stored in the source grid,
//! so changing focus or wavelength moves the detector crosshair with it.
use super::super::super::{
    super::{preview, view::plot_bg},
    plots::{AQUA, GOLD},
};
use super::{
    render::{Film, Frame},
    *,
};
use crate::tools::image_view::{Viewport, blink_requested, draw_divider};
use crate::tools::science::optics::bench::{
    data::media::{Exchange, Media},
    light::Stokes,
    polarization,
};
use clip_optics::archive;
use egui::{Color32, Pos2, Rect, Sense, StrokeKind, Vec2, vec2};

#[derive(Default, PartialEq, Clone, Copy)]
enum Layout {
    #[default]
    Compare,
    Split,
    Single,
    Field,
}

pub(super) struct Viewer {
    layout: Layout,
    pub plane: usize,
    left: usize,
    viewport: Viewport,
    scale: f32,
    nodes: bool,
    pick: grid::Pick,
    targets: targets::Targets,
    pub grid: grid::Grid,
}
impl Default for Viewer {
    fn default() -> Self {
        Self {
            layout: Layout::Compare,
            plane: WAVE,
            left: 1,
            viewport: Viewport::default(),
            scale: 1.,
            nodes: false,
            targets: targets::Targets::default(),
            pick: grid::Pick {
                channel: 1,
                uv: [0.5, 0.5],
                outside: None,
            },
            grid: grid::Grid::default(),
        }
    }
}

struct Map {
    area: Rect,
    detector: Detector,
}
impl Map {
    fn point(&self, at: [f64; 2]) -> Pos2 {
        let d = self.detector;
        let [x, y] = std::array::from_fn(|k| {
            ((at[k] - d.center_mm[k]) / (d.pitch_mm * d.size[k] as f64)) as f32
        });
        self.area.lerp_inside(vec2(0.5 - x, 0.5 + y))
    }
    fn physical(&self, pos: Pos2) -> [f64; 2] {
        let d = self.detector;
        let v = (pos - self.area.center()) / self.area.size();
        std::array::from_fn(|k| {
            d.center_mm[k] + f64::from([-v.x, v.y][k]) * d.pitch_mm * d.size[k] as f64
        })
    }
}

fn pixel(d: Detector, position: [f64; 2]) -> Option<[u32; 2]> {
    let [u, v]: [f64; 2] = std::array::from_fn(|k| (position[k] - d.center_mm[k]) / d.pitch_mm);
    let [w, h] = d.size;
    let (x, y) = (w as f64 * 0.5 - u, h as f64 * 0.5 + v);
    (x >= 0. && x < w as f64 && y >= 0. && y < h as f64).then_some([x as u32, y as u32])
}

impl Viewer {
    fn toolbar(&mut self, ui: &mut Ui, film: &Film) {
        ui.horizontal_wrapped(|ui| {
            let compact = ui.available_width() < 530.;
            let choices = [
                (Layout::Compare, "Compare"),
                (Layout::Split, "Split"),
                (Layout::Single, "Detail"),
                (Layout::Field, "PSF grid"),
            ];
            let choose = |ui: &mut Ui, layout: &mut Layout| {
                for (key, label) in choices {
                    ui.selectable_value(layout, key, label);
                }
            };
            if compact {
                egui::ComboBox::from_id_salt("frame-view")
                    .width(102.)
                    .selected_text(choices[self.layout as usize].1)
                    .show_ui(ui, |ui| choose(ui, &mut self.layout));
                ui.menu_button("View", |ui| {
                    self.options(ui, film);
                });
            } else {
                choose(ui, &mut self.layout);
                self.options(ui, film);
            }
        });
        if self.layout == Layout::Split {
            self.plane = WAVE;
        }
        if self.layout != Layout::Field {
            self.grid.suspend();
        }
        if matches!(self.layout, Layout::Single | Layout::Field) {
            ui.horizontal_wrapped(|ui| {
                for (i, label) in VIEWS.iter().enumerate() {
                    ui.selectable_value(&mut self.plane, i, *label);
                }
                if self.layout == Layout::Field {
                    ui.separator();
                    self.grid.controls(ui, film);
                }
            });
        }
    }

    fn options(&mut self, ui: &mut Ui, film: &Film) {
        if film.survey.bands.len() == 3 {
            ui.label("Probe");
            for (i, label) in ["Red", "Green", "Blue"].into_iter().enumerate() {
                ui.selectable_value(&mut self.pick.channel, i, label)
                    .on_hover_text(format!(
                        "Measure at {:.1} nm. The photograph keeps all three channels.",
                        film.survey.bands[i].nm
                    ));
            }
            ui.separator();
        }
        if self.layout == Layout::Split {
            ui.label("Left");
            ui.selectable_value(&mut self.left, 0, "Ray");
            ui.selectable_value(&mut self.left, 1, "Flat phase");
            self.plane = WAVE;
        }
        ui.checkbox(&mut self.nodes, "Field points");
        preview::zoom_controls(ui, "Fit", &mut self.viewport, self.scale);
    }

    pub fn show(&mut self, ui: &mut Ui, frame: &mut Frame, height: f32, ready: bool) {
        self.toolbar(ui, &frame.film);
        let compare = self.layout == Layout::Compare;
        let field = self.layout == Layout::Field;
        let count = if compare {
            3
        } else if field {
            2
        } else {
            1
        };
        let columns = if ui.available_width() >= 520. {
            count
        } else {
            1
        };
        let gap = 5.;
        let [w, h] = frame.film.detector.size;
        let tw = ((ui.available_width() + gap) / columns as f32 - gap).max(1.);
        let aspect = if field { 1.0 } else { h as f32 / w as f32 };
        let th = (tw * aspect + if field { 44. } else { 24. })
            .min((height - 219.).max(165.))
            .max(112.);
        let th = if field { th.max(tw.min(285.)) } else { th };
        let total = vec2(
            ui.available_width().max(1.),
            (th + gap) * (count / columns) as f32 - gap,
        );
        let (outer, _) = ui.allocate_exact_size(total, Sense::hover());
        for i in 0..count {
            let origin = outer.min
                + vec2(
                    (i % columns) as f32 * (tw + gap),
                    (i / columns) as f32 * (th + gap),
                );
            let plane = if compare { i } else { self.plane };
            let rect = Rect::from_min_size(origin, vec2(tw, th));
            if ui.is_rect_visible(rect) {
                ui.push_id(("sensor-plane", i), |ui| {
                    if field && i == 1 {
                        if ready {
                            self.grid.show(ui, &frame.film, rect, plane, &mut self.pick);
                        }
                    } else {
                        self.plane_view(ui, frame, rect, plane, ready)
                    }
                });
            }
        }
        let gesture = if field {
            "select a field pupil to locate it in the image"
        } else if self.layout == Layout::Split {
            "drag divider or pan elsewhere"
        } else {
            "drag to pan"
        };
        ui.weak(format!(
            "Click to probe · scroll to zoom · {gesture} · hold Space for rays"
        ));
    }

    fn plane_view(
        &mut self,
        ui: &mut Ui,
        frame: &mut Frame,
        rect: Rect,
        index: usize,
        ready: bool,
    ) {
        let bar = rect.with_max_y(rect.min.y + 23.);
        let split = self.layout == Layout::Split;
        let title = if split {
            format!("{}   ↔   Diffracted", VIEWS[self.left])
        } else {
            VIEWS[index].into()
        };
        if ui
            .put(bar, egui::Button::selectable(index == self.plane, title))
            .clicked()
        {
            self.plane = index;
        }
        let outer = rect.with_min_y(bar.max.y + 1.);
        let response = ui.interact(outer, ui.scope_id().with("plate"), Sense::click_and_drag());
        let p = ui.painter_at(outer);
        p.rect_filled(outer, 3., plot_bg(ui));
        let detector = frame.film.detector;
        let [w, h] = detector.size;
        let size = vec2(w as f32, h as f32);
        self.scale = (outer.size() / size).min_elem();
        let (area, handle) = self.viewport.navigate(ui, outer, &response, size, split);
        if blink_requested(ui) {
            frame.layers[0].draw(&p, area);
        } else if split {
            let x = handle.center().x;
            frame.layers[self.left].draw(&p.with_clip_rect(outer.with_max_x(x)), area);
            frame.layers[index].draw(&p.with_clip_rect(outer.with_min_x(x)), area);
            draw_divider(&p, outer, handle);
        } else {
            frame.layers[index].draw(&p, area);
        }
        let map = Map { area, detector };
        if ready
            && response.clicked()
            && let Some(pos) = response
                .interact_pointer_pos()
                .filter(|&p| area.contains(p))
        {
            self.plane = index;
            let at = map.physical(pos);
            let inverse = frame.film.survey.band(self.pick.channel).models[WAVE].object_at(at);
            self.pick.outside = inverse.is_none().then_some(at);
            if let Some(uv) = inverse {
                self.pick.uv = uv;
            }
        }
        if ready {
            self.overlay(&p, &frame.film, map);
        }
        if self.plane == index {
            p.rect_stroke(
                outer,
                2.,
                (1., ui.visuals().selection.bg_fill),
                StrokeKind::Inside,
            );
        }
    }

    fn overlay(&self, p: &egui::Painter, film: &Film, map: Map) {
        let atlas = &film.survey.band(self.pick.channel).models[WAVE];
        if self.nodes {
            for spot in atlas.spots().iter().flatten() {
                let pos = map.point(spot.position());
                p.circle_stroke(pos, 3.5, (3., Color32::BLACK));
                p.circle_stroke(pos, 3.5, (1.6, AQUA));
            }
        }
        if let Some(q) = self.pick.outside.or_else(|| atlas.position(self.pick.uv)) {
            let pos = map.point(q);
            for d in [Vec2::X, Vec2::Y] {
                let points = [pos - d * 7., pos + d * 7.];
                p.line_segment(points, (3.5, Color32::BLACK));
                p.line_segment(points, (1.6, GOLD));
            }
        }
    }
    pub fn readout(
        &mut self,
        ui: &mut Ui,
        frame: &Frame,
        s: &mut FrameSpec,
        z: &mut f64,
    ) -> Option<Action> {
        let film = &frame.film;
        if let Some(at) = self.pick.outside {
            self.sample(ui, frame, at);
            ui.weak(
                "Outside the projected source. Diffraction tails may still illuminate this pixel.",
            );
            return None;
        }
        let survey = &film.survey;
        let band = survey.band(self.pick.channel);
        let atlas = &band.models[WAVE];
        let q = atlas.position(self.pick.uv)?;
        let [x, y] = std::array::from_fn(|k| (self.pick.uv[k] - 0.5) * survey.object[k]);
        let action = ui.horizontal_wrapped(|ui| {
            ui.label(format!(
                "Object  {x:+.3}, {y:+.3} mm   →   Plate  {:+.3}, {:+.3} mm",
                q[0], q[1]
            )).on_hover_text("Inverse of the selected wavelength’s distortion map. Many source points can contribute light here.");
            let inspect = ui.small_button(format!("Inspect {:.1} nm PSF",band.nm)).clicked();
            if ui.small_button("Crop here").clicked() {
                s.crop=true;
                s.offset=q;
            }
            let plan = if survey.key.polarized {
                None
            } else {
                let (point,mtf) = self.grid.target(film,&self.pick,self.layout==Layout::Field);
                self.targets.controls(ui,point,mtf,survey.key.side)
            };
            inspect.then(||Action::Inspect(V::new(x,y),band.nm)).or(plan)
        }).inner;
        let n = atlas.side();
        let knot = self.pick.knot(n);
        let (u, v) = (knot % n, knot / n);
        ui.horizontal_wrapped(|ui| {
            if let (Some(info), Some(spot)) = (&band.fields[knot], &atlas.spots()[knot]) {
                ui.weak(format!(
                    "Nearest pupil ({}, {})   ·   {:.1}% through   ·   RMS {:.3} µm   ·   sampled Strehl {:.3}",
                    u + 1,
                    v + 1,
                    spot.power() * 100.,
                    info.profile.stats.rms_um, info.profile.strehl
                ));
                if let Some(best) = info.focus_mm.filter(|v| v.abs() <= 30.)
                    && ui
                        .small_button(format!("Focus here {best:+.5} mm"))
                        .on_hover_text("Minimize RMS wavefront error at the nearest sampled pupil")
                        .clicked()
                {
                    *z = best;
                }
            } else {
                ui.weak("The nearest measured pupil is blocked.");
            }
        });
        self.sample(ui, frame, q);
        action
    }

    fn sample(&self, ui: &mut Ui, frame: &Frame, q: [f64; 2]) {
        let film = &frame.film;
        let Some([u, v]) = pixel(film.detector, q) else {
            ui.weak("Projected point falls outside this detector window.");
            return;
        };
        let [r, g, b] = frame.visible[self.plane][(u, v)].0;
        ui.monospace(format!(
            "{} ({u}, {v}) · linear RGB  {r:.5}  {g:.5}  {b:.5}",
            VIEWS[self.plane]
        ));
        let Signal::Stokes(plate) = &film.views[self.plane].signal else {
            return;
        };
        let channel = self.pick.channel;
        let nm = film.survey.band(channel).nm;
        let p = plate.map.pixels[(v * plate.map.size[0] + u) as usize];
        let state = p.state((film.survey.bands.len() == 3).then_some(channel));
        let [i, q, u, v] = state;
        let light = Stokes { i, q, u, v };
        ui.collapsing("Detector polarization", |ui| {
            ui.label(format!("{nm:.1} nm · before analyzer · plate S/P frame"));
            polarization::state(ui, light);
            if let Some(a) = frame.analyzer {
                ui.label(format!("Through analyzer {:.6}", a.basis().analyze(state)));
            }
            if i > 0. {
                polarization::graphics(ui, light, None);
            }
        });
    }

    pub fn export(&mut self, ui: &mut Ui, frame: &Frame, save: &mut ToolExport) -> Option<Action> {
        let index = self.plane;
        let mut action = None;
        ui.horizontal_wrapped(|ui|{
            ui.strong(VIEWS[index]).on_hover_text("PNG follows display exposure. TIFF preserves unclipped linear intensities. Both include the chosen analyzer.");
            let pixels=frame.layers[index].pixels.clone();
            save.png_export(ui,"hybrid.png",move |_|Ok((*pixels).clone()));
            let rgb=frame.visible[index].clone();
            save.bytes_export(ui,"hybrid-linear.tiff",move |_|data::tiff(&rgb));
            let picture=frame.film.picture(index);
            let label=if let Signal::Stokes(plate) = &picture.signal {
                let map=plate.map.clone();
                let bytes=map.pixels.len()*archive::Samples::StokesRgb32.stride()+archive::MAX_PREFIX;
                Media::Stokes.offer(ui, save, "hybrid.lscstokes", bytes, move ||map.encode());
                ui.weak("Before analyzer");
                "Send Stokes to 4f"
            } else { "Send to 4f" };
            if ui.add_enabled((0.001..=1000.).contains(&picture.span_mm),egui::Button::new(label))
                .on_disabled_hover_text("The wave editor accepts detector widths of 0.001–1000 mm.")
                .on_hover_text("Replace the 4f input with these linear samples as independent emitters. Keep the physical pitch, wavelengths and current mask. Adaptive masks require a coherent source.").clicked(){
                action=Some(Action::Transfer(picture));
            }
        });
        save.export_status(
            ui,
            &["hybrid.png", "hybrid-linear.tiff", "hybrid.lscstokes"],
        );
        action
    }
}

pub(super) fn power(ui: &mut Ui, frame: &Frame, index: usize) {
    let view = &frame.film.views[index];
    ui.collapsing("Power by wavelength",|ui|{
            for (flux,b) in view.flux.iter().zip(&frame.film.survey.bands){
                ui.label(format!("{:.1} nm · incident {:.5} · through {:.5} · clipped by kernel {:.5} · on sensor {:.5} · collected {:.5}",b.nm,flux.incident,flux.transmitted,flux.truncated,flux.landed,flux.collected));
                if flux.transmitted>0. && frame.film.key.optics.polarized {
                    let residual=100.*flux.integration_error/flux.transmitted;
                    let correction=100.*flux.polarization_adjustment/flux.transmitted;
                    let text=format!("Integration residual {residual:+.5}% · polarization correction {correction:.5}%");
                    let color=if residual.abs().max(correction)>0.01 {ui.visuals().warn_fg_color} else {ui.visuals().weak_text_color()};
                    ui.colored_label(color,text).on_hover_text("Relative to transmitted power before the analyzer. The correction removes polarized power above I. Refine the pupil or sensor integration grid if either number is large.");
                }
            }
            ui.weak("Relative source units × mm² before the common entrance-area and plate exposure. A finite detector and inactive pixel area reduce the collected power.");
        });
}
