//! Synchronized image, pupil and detector views. The display transform is
//! inverted at the centers of FFT samples, including the even grid's DC bin.
pub(super) mod axes;
mod diagram;
mod frequency;
use super::super::imaging::plots::{AQUA, GOLD};
use super::{
    display::{Layout, Tile, View},
    editor::Tool,
    process::{Plane, ResultSet},
    *,
};
use egui::{
    Align2, Color32, FontId, PointerButton, Pos2, Rect, Sense, StrokeKind, Vec2, pos2, vec2,
};

#[derive(Clone, Copy)]
struct Map {
    grid: Grid,
    rect: Rect,
}
impl Map {
    fn gesture(self, clip: Rect, response: &egui::Response) -> Option<([f64; 2], [f64; 2])> {
        let cursor = response
            .interact_pointer_pos()
            .or_else(|| response.hover_pos())?;
        if !clip.is_positive()
            || !clip.contains(cursor) && !response.dragged_by(PointerButton::Primary)
        {
            return None;
        }
        let origin = response
            .ctx
            .input(|i| i.pointer.press_origin())
            .unwrap_or(cursor);
        Some((
            self.point(clip.clamp(origin)),
            self.point(clip.clamp(cursor)),
        ))
    }
    fn scale(self) -> f32 {
        self.rect.width() / self.grid.span_mm() as f32
    }
    fn zero(self) -> Pos2 {
        self.rect.center() + Vec2::splat(0.5 * self.rect.width() / self.grid.side() as f32)
    }
    fn pos(self, [x, y]: [f64; 2]) -> Pos2 {
        self.zero() + vec2(x as f32, y as f32) * self.scale()
    }
    fn point(self, p: Pos2) -> [f64; 2] {
        let p = (p - self.zero()) / self.scale();
        [p.x as f64, p.y as f64]
    }
}

fn analyzer(ui: &mut Ui, s: &mut Settings) {
    if !(s.jones_relay() || s.input.independent()) || !s.polarized.analyze {
        return;
    }
    let uniform = s.jones_relay() && s.input != Input::Complex;
    let input = s.polarized.launch;
    let viewing = &mut s.polarized.detector;
    ui.horizontal_wrapped(|ui| {
        ui.add(
            egui::Slider::new(&mut viewing.angle_deg, -180.0..=180.)
                .suffix("°")
                .text("Analyzer"),
        );
        if uniform {
            if ui
                .small_button("Parallel")
                .on_hover_text("Match the incident polarization")
                .clicked()
            {
                *viewing = input;
            }
            if ui
                .small_button("Crossed")
                .on_hover_text("Reject the incident polarization")
                .clicked()
            {
                viewing.angle_deg = input.angle_deg.rem_euclid(180.) - 90.;
                viewing.ellipticity_deg = -input.ellipticity_deg;
            }
        }
        if viewing.ellipticity_deg != 0. {
            ui.weak(format!("Ellipticity {:+.1}°", viewing.ellipticity_deg));
        }
    });
}

impl Lab {
    pub(super) fn show_result(&mut self, ui: &mut Ui, project: &mut Project, height: f32) {
        let start = ui.cursor().top();
        self.toolbar(ui);
        match project.wave.mode {
            Mode::Relay => {
                diagram::draw(ui, &mut project.wave, project.nm);
                analyzer(ui, &mut project.wave);
            }
            Mode::Experiment => self.experiment_strip(ui, &mut project.wave, project.nm),
            Mode::Train => self.train_strip(ui, project),
        }
        let s = &mut project.wave;
        self.status(ui, s);
        let Some(result) = self.job.result.clone() else {
            return;
        };
        if self.panel == Pane::Explore {
            if self.job.exportable(s) {
                self.frequency.tick(ui.ctx(), &result, s);
            } else {
                self.frequency.suspend();
            }
        }
        let views = self.visible(&result);
        let remaining = height - (ui.cursor().top() - start);
        let width = ui.available_width().max(1.);
        let cols = match self.display.layout {
            Layout::Compare => (width / 98.).floor().clamp(1., 3.) as usize,
            Layout::All => (width / 165.).floor().clamp(2., 5.) as usize,
            Layout::Detail => 1,
        };
        let rows = views.len().div_ceil(cols);
        if rows == 0 {
            return;
        }
        let gap = 6.;
        let w = (width + gap) / cols as f32 - gap;
        let h = ((remaining + gap) / rows as f32 - gap)
            .max(if self.display.layout == Layout::Compare {
                92.
            } else {
                135.
            })
            .min(w + 22.);
        let (area, _) =
            ui.allocate_exact_size(vec2(width, (h + gap) * rows as f32 - gap), Sense::hover());
        for (idx, view) in views.into_iter().enumerate() {
            let min = area.min
                + vec2(
                    (idx % cols) as f32 * (w + gap),
                    (idx / cols) as f32 * (h + gap),
                );
            let rect = Rect::from_min_size(min, vec2(w, h));
            if self.panel == Pane::Explore {
                self.frequency_tile(ui, s, &result, view, rect);
            } else if let Some(tile) = result.tile(view) {
                self.draw_tile(ui, s, &result, tile, rect);
            }
        }
    }

    fn visible(&self, r: &ResultSet) -> Vec<View> {
        use View::*;
        if self.panel == Pane::Explore {
            return if self.display.layout == Layout::Detail {
                vec![self.display.focus]
            } else {
                vec![
                    Input,
                    Filtered,
                    Recombined,
                    Selected,
                    Remainder,
                    Interference,
                ]
            };
        }
        match self.display.layout {
            Layout::Detail => vec![if r.tile(self.display.focus).is_some() {
                self.display.focus
            } else {
                Output
            }],
            Layout::Compare if r.vector => {
                let second = if r.tile(Second).is_some() {
                    Second
                } else {
                    Spatial
                };
                let last = if r.experiment == Some(Demo::Stress) {
                    Polarization
                } else if r.tile(SecondPhase).is_some() {
                    SecondPhase
                } else {
                    DetectorLog
                };
                vec![Input, Intermediate, Output, IntermediatePhase, second, last]
            }
            Layout::Compare => self.relay_views(r),
            Layout::All => r.tiles.iter().map(|t| t.view).collect(),
        }
    }

    fn relay_views(&self, r: &ResultSet) -> Vec<View> {
        use View::*;
        let spectrum = self.display.spectrum;
        let plane = if r.tile(spectrum).is_some() {
            spectrum
        } else {
            Log
        };
        let drawing = self.panel == Pane::Object
            || (self.panel == Pane::Measure && self.display.focus.plane() == Plane::Transparency);
        let [a, b, c] = if drawing && r.tile(Transparency).is_some() {
            [Transparency, SheetPhase, Difference]
        } else if r.patterned.is_some() {
            [
                if r.tile(OutputPhase).is_some() {
                    OutputPhase
                } else {
                    Mask
                },
                PupilAxes,
                if r.axis_drawing() {
                    Polarization
                } else {
                    Circular
                },
            ]
        } else {
            [Mask, MaskPhase, Difference]
        };
        let diagnostic = if self.display.compare_error && r.uncertainty.is_some() {
            SamplingError
        } else {
            c
        };
        vec![Input, plane, Output, a, b, diagnostic]
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        if self.panel == Pane::Explore {
            self.frequency_toolbar(ui);
            return;
        }
        let compact = ui.available_width() < 540.;
        let d = &mut self.display;
        ui.horizontal_wrapped(|ui| {
            for (layout, title) in [
                (Layout::Compare, "Compare"),
                (Layout::All, if compact { "All" } else { "All planes" }),
                (Layout::Detail, "Detail"),
            ] {
                ui.selectable_value(&mut d.layout, layout, title);
            }
            if !compact {
                d.plane_picker(ui, self.job.result.as_deref());
            }
            if ui.small_button("Fit").clicked() {
                d.object.fit();
                d.frequency.fit();
                d.other.fit();
            }
            ui.toggle_value(&mut self.job.paused, "Pause");
        });
        if compact {
            ui.horizontal_wrapped(|ui| d.plane_picker(ui, self.job.result.as_deref()));
        }
    }

    fn status(&self, ui: &mut Ui, s: &Settings) {
        if let Some(reason) = &self.job.error {
            ui.colored_label(ui.visuals().error_fg_color, reason);
            if self.job.result.is_some() {
                ui.weak("Showing the last successful calculation.");
            }
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if self.job.paused {
                ui.strong("Paused");
            } else if self.job.busy {
                ui.spinner();
                ui.label(if self.job.result.is_some() {
                    "Updating · previous frame"
                } else {
                    "Propagating…"
                });
            } else if self.job.draft {
                ui.label("Interactive preview");
            }
            if let Some(r) = &self.job.result {
                r.summary(ui);
            }
        });
        if ui.available_width() >= 540. && s.mode == Mode::Relay && s.averaged() {
            let legend = if s.phase_sampling() {
                "Phase sampling · mean power in each plane · error estimated before the analyzer."
            } else if s.input.independent() {
                "Independent emitters · uniform mean Fourier intensity before the mask · Stokes before the viewing analyzer."
            } else {
                "Independent modes · mean power in each plane · phase belongs to the optical elements and transfer function."
            };
            ui.weak(legend);
        }
        if self.link_error.is_some() && self.panel != Pane::Optics {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Section unlinked · see Optics for details",
            );
        }
    }

    pub(super) fn draw_tile(
        &mut self,
        ui: &mut Ui,
        s: &mut Settings,
        r: &ResultSet,
        t: &Tile,
        rect: Rect,
    ) {
        if !ui.is_rect_visible(rect) {
            return;
        }
        let view = t.view;
        let (map, clip, response) = self.display.frame(ui, r, t, rect, s.padding);
        let p = ui.painter_at(clip);
        if let Some((origin, pos)) = map.gesture(clip, &response) {
            let idx = display::nearest(map.grid, pos);
            let primary = response.dragged_by(PointerButton::Primary);
            if response.clicked() || primary {
                self.display.focus = view;
                self.display.sample = Some((view, map.grid.xy(idx)));
                ui.ctx().request_repaint();
            }
            if primary {
                self.drag_plane(s, r, view, map.grid, origin, pos);
            }
            let tool = self.drawing_tool(view, s);
            if tool != Tool::Inspect {
                self.edit_mask(&response, s, map, origin, pos);
            } else if response.double_clicked() {
                self.display.layout = Layout::Detail;
                self.panel = Pane::Measure;
            }
            if !primary {
                r.hover(response, view, idx, s, self.panel);
            }
        }
        self.overlays(&p, view, map, s, r);
    }

    fn drawing_tool(&self, view: View, s: &Settings) -> Tool {
        match self.panel {
            Pane::Measure => Tool::Inspect,
            Pane::Object if view.object() => self.object.editor.tool,
            Pane::Object => Tool::Inspect,
            _ if axes::steerable(s, view) => Tool::Inspect,
            _ if view.fourier() => self.editor.tool,
            _ => Tool::Inspect,
        }
    }

    fn drag_plane(
        &mut self,
        s: &mut Settings,
        r: &ResultSet,
        view: View,
        g: Grid,
        origin: [f64; 2],
        pos: [f64; 2],
    ) {
        if self.panel == Pane::Measure && view == View::PupilAxes {
            return;
        }
        if self.panel == Pane::Measure {
            self.display.profile.drag(view, g, origin, pos);
        } else if axes::steerable(s, view) {
            axes::drag(s, origin, pos);
        } else if self.panel != Pane::Object
            && view == View::Input
            && !r.vector
            && s.coherence() > 0.
        {
            // The padding is computational space outside the illuminated object.
            let half = 0.5 * s.width_mm;
            let [a, b] = [origin, pos].map(|q| q.map(|v| v.clamp(-half, half)));
            if a == b {
                return;
            }
            self.peak = 0;
            self.panel = Pane::Mask;
            s.patch = Some(Region {
                center_mm: std::array::from_fn(|i| 0.5 * (a[i] + b[i])),
                size_mm: std::array::from_fn(|i| (a[i] - b[i]).abs().max(g.pitch_mm())),
            });
        }
    }

    fn edit_mask(
        &mut self,
        resp: &egui::Response,
        s: &mut Settings,
        map: Map,
        origin: [f64; 2],
        pos: [f64; 2],
    ) {
        if self.panel != Pane::Object && self.editor.tool == Tool::Plate {
            self.move_image(resp, s, origin, pos, 9. / f64::from(map.scale()));
            return;
        }
        let (editor, mask) = if self.panel == Pane::Object {
            (&mut self.object.editor, &mut s.object_mask)
        } else {
            (&mut self.editor, &mut s.mask)
        };
        let pitch = map.grid.pitch_mm();
        let button = PointerButton::Primary;
        if resp.drag_started_by(button) {
            editor.begin(mask, origin, pitch);
        }
        if resp.dragged_by(button) || resp.drag_stopped_by(button) {
            editor.update(mask, pos, pitch);
        }
        if resp.clicked() {
            editor.begin(mask, pos, pitch);
        }
        if resp.double_clicked() {
            editor.finish();
        }
        if resp.hovered() && editor.tool == Tool::Draw {
            let p = resp
                .ctx
                .layer_painter(resp.layer_id)
                .with_clip_rect(resp.rect);
            let radius = (editor.pen.radius_mm as f32 * map.scale()).clamp(2., 2000.);
            p.circle_stroke(map.pos(pos), radius, (1., AQUA));
        }
    }

    fn texture_guides(&self, p: &egui::Painter, map: Map, s: &Settings, r: &ResultSet) {
        if let Some(scan) = &r.cache.texture
            && s.patch == Some(scan.region)
            && s.relay.model == Model::Ideal
        {
            for (i, &peak) in scan.peaks.iter().enumerate().rev() {
                let active = i == self.peak;
                let (radius, stroke) = if active {
                    (7., (1.8, GOLD))
                } else {
                    (4., (1., AQUA.gamma_multiply(0.72)))
                };
                for order in s.orders(r.central_nm, peak) {
                    let pos = map.pos(order);
                    p.circle_stroke(pos, radius, stroke);
                    if active || scan.peaks.len() <= 3 || map.rect.width() > 350. {
                        p.text(
                            pos + vec2(radius, -radius),
                            Align2::LEFT_BOTTOM,
                            i + 1,
                            FontId::monospace(11.),
                            stroke.1,
                        );
                    }
                }
            }
        }
    }

    fn fourier_guides(&self, p: &egui::Painter, map: Map, s: &Settings, r: &ResultSet) {
        if let Some((plate, size)) = self.active_plate(s) {
            let corners = plate.corners(size).map(|q| map.pos(q));
            p.add(egui::Shape::closed_line(corners.to_vec(), (1.4, AQUA)));
            for corner in corners {
                p.circle_filled(corner, 3.5, GOLD);
            }
            p.circle_stroke(map.pos(plate.center_mm), 5., (1.5, GOLD));
        }
        self.texture_guides(p, map, s, r);
        if matches!(self.editor.tool, Tool::Center | Tool::Radius) && s.mask.preset != Preset::Clear
        {
            let radius = s.mask.radius_mm as f32 * map.scale();
            if radius < 1e5 {
                p.circle_stroke(map.pos(s.mask.center_mm), radius, (1., AQUA));
            }
        }
        Self::drawing_guides(p, map, &self.editor, &s.mask);
    }

    fn drawing_guides(p: &egui::Painter, map: Map, editor: &editor::Editor, mask: &Mask) {
        if let Some(stroke) = editor.selected.and_then(|i| mask.strokes.get(i))
            && matches!(editor.tool, Tool::Move | Tool::Draw)
        {
            let points = &stroke.points;
            if stroke.shape == clip_optics::mask::paint::Shape::Polygon {
                for pair in points.windows(2) {
                    p.line_segment([map.pos(pair[0]), map.pos(pair[1])], (1., AQUA));
                }
            }
            for &point in points.iter().step_by(points.len().div_ceil(20).max(1)) {
                p.circle_filled(map.pos(point), 1.8, AQUA);
            }
        }
    }
    fn overlays(&self, p: &egui::Painter, view: View, map: Map, s: &Settings, r: &ResultSet) {
        if self.panel != Pane::Object
            && !r.vector
            && s.coherence() > 0.
            && view.plane() == Plane::Object
            && let Some(patch) = s.patch
        {
            let [w, h] = patch.size_mm;
            let rect = Rect::from_center_size(
                map.pos(patch.center_mm),
                vec2(w as f32, h as f32) * map.scale(),
            );
            p.rect_stroke(rect, 0., (1.5, GOLD), StrokeKind::Inside);
        }
        if view == View::PupilAxes {
            axes::overlay(p, map, r);
        } else if self.panel == Pane::Object && view.object() {
            Self::drawing_guides(p, map, &self.object.editor, &s.object_mask);
        } else if view.fourier() && self.panel != Pane::Object {
            self.fourier_guides(p, map, s, r);
        }
        if self.panel == Pane::Measure {
            self.measurements(p, view, map);
        }
    }
    fn measurements(&self, p: &egui::Painter, view: View, map: Map) {
        if view != View::PupilAxes
            && let Some(ends) = self.display.profile.ends(view, map.grid)
        {
            let points = ends.map(|at| map.pos(at));
            p.line_segment(points, (1.3, AQUA));
            for (point, label) in points.into_iter().zip(["A", "B"]) {
                p.circle_stroke(point, 4., (1.4, AQUA));
                p.text(
                    point + vec2(5., -6.),
                    Align2::LEFT_BOTTOM,
                    label,
                    FontId::monospace(12.),
                    AQUA,
                );
            }
        }
        if let Some(i) = self.display.probe(view, map.grid) {
            let pos = map.pos(map.grid.xy(i));
            p.line_segment([pos - Vec2::X * 6., pos + Vec2::X * 6.], (1., GOLD));
            p.line_segment([pos - Vec2::Y * 6., pos + Vec2::Y * 6.], (1., GOLD));
        }
    }
}

impl ResultSet {
    fn spectrum_choice(&self, view: View) -> bool {
        match view {
            View::Mask | View::MaskPhase => self.patterned.is_some(),
            View::PupilAxes => false,
            _ => view.fourier(),
        }
    }

    fn hover(&self, response: egui::Response, view: View, idx: usize, s: &Settings, panel: Pane) {
        response.on_hover_ui_at_pointer(|ui| {
            ui.label(self.title(view));
            controls::readout(ui, self, view, idx, s);
            if view == View::PupilAxes {
                ui.weak(if panel == Pane::Measure {
                    "Click to pin the local polarization."
                } else {
                    axes::hint(s)
                });
            } else if panel == Pane::Measure {
                ui.weak("Click to probe · select Ruler and drag to measure");
            } else if panel == Pane::Object {
                if view.object() {
                    ui.weak("Edit the sheet here · scroll to zoom · middle drag to pan");
                }
            } else if view.fourier() {
                ui.weak("Edit here · scroll to zoom · middle drag to pan");
            } else if view == View::Input && !self.vector && s.coherence() > 0. {
                ui.weak("Drag to identify a texture.");
            }
        });
    }

    fn summary(&self, ui: &mut Ui) {
        let side = self
            .plane(Plane::Output)
            .map_or(0, |v| v.field().grid().side());
        let component = if self.p_component { "P" } else { "S" };
        let ratio = if self.vector {
            format!("{component} phase")
        } else if self.jones_relay && !self.coherent {
            format!("{:+.3}× · Jones modes", self.magnification)
        } else if self.jones_relay {
            format!("{:+.3}× · Jones · {component} phase", self.magnification)
        } else {
            format!("{:+.3}×", self.magnification)
        };
        ui.weak(format!("{side}² · {:.0} nm · {ratio} · {} ms",self.central_nm,self.millis))
                    .on_hover_text("A negative ratio inverts both axes. The difference view uses the inverted, scaled input. Scroll to zoom and drag the middle button to pan.");
        if let Some(uncertainty) = &self.uncertainty {
            uncertainty.summary(ui);
        }
        if self.reanalyzed {
            ui.weak("Reused detector").on_hover_text("Only the analyzer and display were recomputed. Complex amplitudes and Stokes data are unchanged.");
        }
        if let Some(ratio) = self.strehl {
            ui.weak(format!("Strehl {ratio:.3}"))
                .on_hover_text("Brightest sampled pixel relative to the flat-phase peak with the same pupil amplitude. A peak between samples can lower this value.");
        }
        if !self.warnings.is_empty() {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                if self.warnings.len() == 1 {
                    "1 sampling warning".into()
                } else {
                    format!("{} sampling warnings", self.warnings.len())
                },
            )
            .on_hover_text(self.warnings.join("\n"));
        }
    }
}

impl display::Display {
    fn plane_picker(&mut self, ui: &mut Ui, result: Option<&ResultSet>) {
        if let Some(r) = result
            && self.layout != Layout::All
            && (!r.vector || self.layout == Layout::Detail)
        {
            let pick = if self.layout == Layout::Compare {
                &mut self.spectrum
            } else {
                &mut self.focus
            };
            let prior = *pick;
            let picker_label = ui.label("View");
            egui::ComboBox::from_id_salt("view")
                .selected_text(r.title(*pick))
                .show_ui(ui, |ui| {
                    for tile in &r.tiles {
                        if self.layout == Layout::Detail || r.spectrum_choice(tile.view) {
                            ui.selectable_value(pick, tile.view, r.title(tile.view));
                        }
                    }
                })
                .response
                .labelled_by(picker_label.id);
            if prior != *pick {
                self.focus = *pick;
            }
            if self.layout == Layout::Compare && r.uncertainty.is_some() {
                ui.toggle_value(&mut self.compare_error, "Error map")
                    .on_hover_text("Show the estimated error in the lower right. Turn off to restore the previous comparison.");
            }
        }
        ui.checkbox(&mut self.show_padding, "Padding");
    }

    fn frame(
        &mut self,
        ui: &mut Ui,
        r: &ResultSet,
        t: &Tile,
        rect: Rect,
        padding: usize,
    ) -> (Map, Rect, egui::Response) {
        let view = t.view;
        let label = rect.with_max_y(rect.top() + 21.);
        let outer = rect.with_min_y(label.bottom());
        let id = ui.scope_id().with(("field", view as u8));
        let title = ui.interact(label, id.with("title"), Sense::click());
        if title.clicked() {
            self.focus = view;
            self.layout = if self.layout == Layout::Detail {
                Layout::Compare
            } else {
                Layout::Detail
            };
        }
        let response = ui.interact(outer, id, Sense::click_and_drag());
        let bg = ui.visuals().faint_bg_color;
        let fg = if self.focus == view {
            ui.visuals().selection.stroke.color
        } else {
            ui.visuals().text_color()
        };
        ui.painter().rect_filled(rect, 4., bg);
        if self.focus == view {
            ui.painter()
                .rect_filled(label, 4., ui.visuals().selection.bg_fill);
        }
        let caption = if label.width() < 128. {
            view.short().unwrap_or_else(|| r.title(view))
        } else {
            r.title(view)
        };
        ui.painter_at(label).text(
            label.left_center() + vec2(5., 0.),
            Align2::LEFT_CENTER,
            caption,
            FontId::proportional(12.),
            fg,
        );
        title.on_hover_text(format!("{} · Toggle large view", r.title(view)));
        let p = ui.painter_at(outer);
        p.rect_filled(outer, 0., Color32::from_rgb(13, 15, 21));
        let image = view.object() || view.plane() == Plane::Output;
        let viewport = if view.fourier() {
            &mut self.frequency
        } else if image {
            &mut self.object
        } else {
            &mut self.other
        };
        let mut frame = viewport.edit(ui, outer, &response, Vec2::splat(t.grid.side() as f32));
        let clip = outer.intersect(frame);
        if !self.show_padding && image && (!r.vector || view.plane() == Plane::Object) {
            frame = Rect::from_center_size(frame.center(), frame.size() * padding as f32);
        }
        let map = Map {
            grid: t.grid,
            rect: frame,
        };
        let p = ui.painter_at(clip);
        p.image(
            t.texture.id(),
            frame,
            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
            Color32::WHITE,
        );
        if self.focus == view {
            ui.painter().rect_stroke(
                rect,
                4.,
                (1., ui.visuals().selection.bg_fill),
                StrokeKind::Inside,
            );
        }
        (map, clip, response)
    }
}

#[test]
fn texture_gestures_ignore_padding_and_inspection_never_crops_the_input() {
    let mut lab = Lab::default();
    let frame = ResultSet::default();
    let mut s = Settings {
        samples: 64,
        padding: 4,
        width_mm: 1000.,
        ..Default::default()
    };
    let grid = s.grid(550.).unwrap();
    let edge = [-1400., -1200.];
    lab.drag_plane(&mut s, &frame, View::Input, grid, edge, [-900., -650.]);
    assert!(s.patch.is_none());
    lab.drag_plane(&mut s, &frame, View::Input, grid, edge, [210., 1000.]);
    let patch = s.patch.unwrap();
    assert_eq!(patch.center_mm, [-145., 0.]);
    assert_eq!(patch.size_mm, [710., 1000.]);
    assert!(s.valid());
    lab.panel = Pane::Measure;
    lab.drag_plane(&mut s, &frame, View::Input, grid, [-100.; 2], [200.; 2]);
    assert_eq!(s.patch, Some(patch));
}
