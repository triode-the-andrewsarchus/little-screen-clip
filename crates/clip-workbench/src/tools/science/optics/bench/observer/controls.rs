use super::*;
use egui::Color32;

impl Viewer {
    pub(super) fn tabs(&mut self, ui: &mut Ui) {
        let on_panel = self.settings.panel.is_some();
        let eye = self.settings.pupil.shape == Shape::Eye;
        for (label, ocular) in [("Telescope", false), ("Human eye", true)] {
            if ui
                .selectable_label(!on_panel && eye == ocular, label)
                .clicked()
            {
                if let Some((input, exposure)) = self.before_panel.take() {
                    self.settings.input = input;
                    self.settings.exposure = exposure;
                }
                self.settings.panel = None;
                if ocular != eye {
                    let s = &mut self.settings;
                    s.pupil = if ocular {
                        Pupil {
                            shape: Shape::Eye,
                            opening: 0.45,
                            lashes: true,
                            ..Pupil::default()
                        }
                    } else {
                        Settings::default().pupil
                    };
                    s.field_deg = if ocular { 3. } else { 0.001 };
                    s.reset_exposure();
                }
            }
        }
        if ui.selectable_label(on_panel, "Pixel microscope").clicked() && !on_panel {
            self.before_panel = Some((self.settings.input, self.settings.exposure));
            self.navigator = None;
            if self.current()
                && let Some(o) = &self.output
            {
                self.previous = Some(o.image.pixels.clone());
                self.settings.input = Input::Previous;
            }
            self.settings.panel = Some(Panel::Stripe);
            self.settings.pitch = Panel::Stripe.pitch_um();
            self.settings.exposure = 0.;
        }
    }

    fn navigate(&mut self, ui: &mut Ui, (w, h): (u32, u32)) {
        if self.navigator.as_ref().map(|v| v.0) != Some(self.settings.input) {
            let src = self.source().unwrap_or_else(|| render::lights(512));
            // A bounded point-sampled overview avoids decoding or resizing
            // the full photograph again during a drag.
            let scale = (192. / w.max(h) as f64).min(1.);
            let size = [w, h].map(|n| (n as f64 * scale).round().max(1.) as u32);
            let thumb = RgbaImage::from_fn(size[0], size[1], |x, y| {
                src.pixel(x * w / size[0], y * h / size[1])
            });
            self.navigator = Some((self.settings.input, Picture::new(ui.ctx(), thumb)));
        }
        let Some((_, picture)) = &self.navigator else {
            return;
        };
        let r = picture.show(ui, vec2(ui.available_width(), 128.));
        if (r.clicked() || r.dragged())
            && let Some(pos) = r.interact_pointer_pos()
        {
            let fit = *Settings::zoom_limits([w, h]).start();
            if self.settings.zoom <= fit {
                self.settings.zoom = 32f64.max(fit);
            }
            let local = (pos - r.rect.min) / r.rect.size();
            self.settings.center = [local.x, local.y].map(|v| v.clamp(0., 1.) as f64);
        }
        let [x, y] = self.settings.center;
        let point = r.rect.min + vec2(x as f32, y as f32) * r.rect.size();
        let extent = r.rect.size() / vec2(w as f32, h as f32) * (512. / self.settings.zoom as f32);
        ui.painter_at(r.rect).rect_stroke(
            egui::Rect::from_center_size(point, extent.max(vec2(4., 4.))),
            0.,
            (1.5, Color32::YELLOW),
            egui::StrokeKind::Middle,
        );
        r.on_hover_text("Click or drag to position the microscope");
    }

    pub(super) fn inputs(&mut self, ui: &mut Ui) {
        ui.strong("Snapshot");
        let before = self.settings.input;
        let fitted = self.settings.panel.is_some()
            && self.settings.zoom
                <= *Settings::zoom_limits(
                    self.source()
                        .map_or([512; 2], |p| p.pixels.dimensions().into()),
                )
                .start();
        let s = &mut self.settings;
        ui.horizontal_wrapped(|ui| {
            for (i, label, available) in [
                (Input::Lights, "Point lights", true),
                (Input::Photo, "Source photo", self.photo.is_some()),
                (Input::Detector, "Rendered image", self.detector.is_some()),
                (
                    Input::Previous,
                    "Observer image",
                    self.previous.is_some() && s.panel.is_some(),
                ),
            ] {
                if available && ui.selectable_value(&mut s.input, i, label).changed() {
                    s.center = [0.5; 2];
                    s.reset_exposure();
                }
            }
        });
        if self.detector.is_none() {
            ui.weak(
                "Finish a plate or wave preview and reopen Observer to use the rendered image.",
            );
        }
        if s.panel.is_some() {
            let dims = self.source().map_or((512, 512), |p| p.pixels.dimensions());
            ui.label(format!("{} × {} addressable pixels", dims.0, dims.1));
            if fitted && self.settings.input != before {
                self.settings.zoom = *Settings::zoom_limits(dims.into()).start();
            }
            self.navigate(ui, dims);
            self.settings.zoom_controls(ui, dims.into());
        }
    }
}

impl Settings {
    pub(super) fn reset_exposure(&mut self) {
        self.exposure = match (self.input, self.pupil.shape) {
            _ if self.panel.is_some() => 0.,
            (Input::Lights, Shape::Eye) => 4.,
            (Input::Lights, _) => 8.,
            _ => 0.,
        };
    }

    pub(super) fn controls(&mut self, ui: &mut Ui) {
        ui.separator();
        if let Some(panel) = self.panel {
            self.panel_controls(ui, panel);
        } else {
            if self.pupil.shape == Shape::Eye {
                self.eye_controls(ui);
            } else {
                self.mirror_controls(ui);
            }
            ui.add(Slider::new(&mut self.pupil.angle_deg, -180.0..=180.).text("Rotation °"));
            ui.checkbox(&mut self.normalize, "Compensate aperture loss");
            ui.checkbox(&mut self.log, "Logarithmic spot");
            ui.checkbox(&mut self.broadband, "Broadband · 15 wavelengths")
                .on_hover_text("Five samples in each 80 nm band. Slower, with smoother fringes.");
        }
        ui.separator();
        ui.add(Slider::new(&mut self.exposure, -4.0..=12.).text("EV"));
        ui.horizontal_wrapped(|ui| {
            ui.label("Grid");
            for n in [256, 512, 1024] {
                ui.selectable_value(&mut self.resolution, n, n.to_string());
            }
        });
        ui.weak("Display RGB snapshot. Save PNG exports this view without changing the detector.");
    }

    fn zoom_limits([w, h]: [u32; 2]) -> std::ops::RangeInclusive<f64> {
        let fit = 512. / f64::from(w.max(h).max(1));
        fit..=256f64.max(fit * 2.)
    }

    fn zoom_controls(&mut self, ui: &mut Ui, dims: [u32; 2]) {
        let limits = Self::zoom_limits(dims);
        let fit = *limits.start();
        ui.horizontal(|ui| {
            if ui.button("Fit display").clicked() {
                self.zoom = fit;
                self.center = [0.5; 2];
            }
            if ui
                .button("Inspect")
                .on_hover_text("Show 16 logical pixels across")
                .clicked()
            {
                self.zoom = 32f64.max(fit);
            }
        });
        let mut ratio = self.zoom / fit;
        if ui
            .add(
                Slider::new(&mut ratio, 1.0..=*limits.end() / fit)
                    .logarithmic(true)
                    .text("Zoom ×"),
            )
            .changed()
        {
            self.zoom = ratio * fit;
        }
        self.zoom = self.zoom.clamp(fit, *limits.end());
        if self.zoom <= fit {
            self.center = [0.5; 2];
        }
        ui.checkbox(&mut self.average, "Average fine detail")
            .on_hover_text("Use 12 samples per output pixel when emitters get small. Leave off to see aliasing and moiré.");
    }

    fn panel_controls(&mut self, ui: &mut Ui, panel: Panel) {
        ui.strong("Emitter layout");
        ui.horizontal_wrapped(|ui| {
            for (p, label) in [
                (Panel::Stripe, "RGB stripe"),
                (Panel::Bgr, "BGR"),
                (Panel::Diamond, "Diamond RGBG"),
                (Panel::Quattron, "Sharp RGBY"),
                (Panel::Wrgb, "OLED RWBG"),
                (Panel::Shadow, "CRT dots"),
                (Panel::Slot, "CRT slots"),
                (Panel::Grille, "CRT grille"),
                (Panel::Green, "Green CRT"),
                (Panel::Amber, "Amber CRT"),
            ] {
                if ui.selectable_label(panel == p, label).clicked() {
                    self.panel = Some(p);
                    self.pitch = p.pitch_um();
                }
            }
        });
        let mono = matches!(panel, Panel::Green | Panel::Amber);
        if !mono {
            ui.add(Slider::new(&mut self.fill, 0.4..=1.).text("Aperture scale"));
        }
        if matches!(panel, Panel::Quattron | Panel::Wrgb) {
            let label = if panel == Panel::Quattron {
                "Yellow share"
            } else {
                "White share"
            };
            ui.add(Slider::new(&mut self.fourth, 0.0..=1.).text(label));
        }
        if panel.crt() {
            ui.add(Slider::new(&mut self.beam_width, 0.25..=2.).text("Beam FWHM"));
            if !mono {
                ui.add(Slider::new(&mut self.repeats, 0.5..=3.).text("Triads / pixel"));
            }
        }
        ui.add(Slider::new(&mut self.pitch, 10.0..=600.).text("Pitch µm"));
        ui.collapsing("Fine position", |ui| {
            for (pos, label) in self.center.iter_mut().zip(["Center X", "Center Y"]) {
                ui.add(Slider::new(pos, 0.0..=1.).text(label).fixed_decimals(4));
            }
            if ui.button("Recenter").clicked() {
                self.center = [0.5; 2];
            }
        });
        ui.weak("Drag to pan. Scroll to zoom. Pitches, shapes and drive models are illustrative.");
        ui.weak(match panel {
            Panel::Diamond => "Shared red and blue diamonds with one green oval per pixel.",
            Panel::Quattron => "Quattron-style stripes. The yellow stripe takes a share of the common red and green signal.",
            Panel::Wrgb => "Red, white, blue, green. White takes a share of the common RGB signal.",
            Panel::Shadow => "Staggered triangular phosphor dots. Horizontal pitch is 0.866 times diagonal dot pitch.",
            Panel::Slot => "Elongated phosphor slots. Adjacent triplets are offset by half a slot period.",
            Panel::Grille => "Continuous phosphor stripes behind a vertical aperture grille.",
            Panel::Amber | Panel::Green => "Single-color phosphor driven by linear luminance.",
            _ => "Three vertical stripes per pixel.",
        });
        if panel.crt() {
            ui.weak("Beam width is measured in raster lines. Pitch is the horizontal mask repeat or the monochrome raster spacing.");
        }
    }

    fn eye_controls(&mut self, ui: &mut Ui) {
        let p = &mut self.pupil;
        ui.strong("Retinal image");
        ui.horizontal_wrapped(|ui| {
            for (name, fraction) in [("Open eye", 1.), ("Squint", 0.16), ("Narrow slit", 0.055)] {
                if ui.button(name).clicked() {
                    p.opening = fraction;
                }
            }
        });
        ui.add(Slider::new(&mut p.diameter_mm, 1.5..=8.).text("Pupil mm"));
        ui.add(Slider::new(&mut p.opening, 0.035..=1.).text("Lid opening"));
        ui.checkbox(&mut p.lashes, "Upper lashes");
        ui.add(Slider::new(&mut p.focus_d, -4.0..=4.).text("Defocus D"));
        ui.add(Slider::new(&mut p.cylinder_d, -3.0..=3.).text("Cylinder D"));
        ui.add(Slider::new(&mut p.axis_deg, 0.0..=180.).text("Axis °"));
        ui.add(Slider::new(&mut p.spherical_um, -0.5..=0.5).text("Spherical µm"));
        ui.add(
            Slider::new(&mut self.field_deg, 0.5..=35.)
                .logarithmic(true)
                .text("Field width °"),
        );
        ui.checkbox(&mut self.field_stop, "Illustrative field outline");
        ui.weak("On-axis diffraction with curved lids. The optional silhouette is a framing guide. This omits neural processing, tear motion and off-axis aberrations.");
    }

    fn mirror_controls(&mut self, ui: &mut Ui) {
        let p = &mut self.pupil;
        ui.strong("Entrance pupil");
        ui.horizontal_wrapped(|ui| {
            for (shape, label, d, obstruction) in [
                (Shape::Clear, "Clear", 2400., 0.),
                (Shape::Round, "Hubble-like", 2400., 0.33),
                (Shape::Segments, "Webb-like", 6500., 0.12),
                (Shape::Survey, "Roman-like", 2400., 0.31),
            ] {
                if ui.selectable_label(p.shape == shape, label).clicked() {
                    *p = Pupil {
                        shape,
                        diameter_mm: d,
                        obstruction,
                        ..Pupil::default()
                    };
                }
            }
        });
        ui.add(
            Slider::new(&mut p.diameter_mm, 25.0..=10000.)
                .logarithmic(true)
                .text("Diameter mm"),
        );
        if p.shape != Shape::Clear {
            ui.add(Slider::new(&mut p.obstruction, 0.0..=0.85).text("Secondary / D"));
            ui.add(
                Slider::new(&mut p.strut, 0.0..=0.06)
                    .text("Strut / D")
                    .fixed_decimals(4),
            );
        }
        if p.shape == Shape::Segments {
            ui.add(
                Slider::new(&mut p.gap, 0.0..=0.05)
                    .text("Gap / D")
                    .fixed_decimals(4),
            );
            let mut id = p.segment + 1;
            ui.add(Slider::new(&mut id, 1..=18).text("Segment"));
            p.segment = id - 1;
            ui.checkbox(&mut p.missing, "Remove selected segment");
            ui.add_enabled(
                !p.missing,
                Slider::new(&mut p.piston_nm, -550.0..=550.).text("Piston nm"),
            );
            ui.weak("Click a hexagon. A mirror shift adds twice its height to the light path.");
        }
        ui.collapsing("Custom outline and surface", |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut p.sides, 0, "Uncut");
                for n in 3..=12 {
                    ui.selectable_value(&mut p.sides, n, n.to_string());
                }
            });
            ui.weak("Sides of an inscribed stop. Surface height in µm relative to ideal focus, normalized on the full disk. Reflection doubles the path change.");
            for (height, name) in p.surface.0.iter_mut().zip(clip_optics::pupil::LABELS).skip(1) {
                ui.add(Slider::new(height, -0.5..=0.5).fixed_decimals(3).text(name));
            }
            if ui.button("Reset surface").clicked() {
                p.surface = Default::default();
            }
        });
        let mut seconds = self.field_deg * 3600.;
        if ui
            .add(
                Slider::new(&mut seconds, 0.5..=4000.)
                    .logarithmic(true)
                    .text("Field width ″"),
            )
            .changed()
        {
            self.field_deg = seconds / 3600.;
        }
        if ui.button("Sample at λ / 3D").clicked() {
            self.field_deg = (0.00055 * self.resolution as f64 / (3. * p.diameter_mm)).to_degrees();
        }
        ui.weak("Ideal focus with illustrative outlines and supports. The angular scale depends on the actual diameter and wavelength.");
    }

    pub(super) fn view(&mut self, ui: &mut Ui, out: &Output, height: f32) {
        let w = ui.available_width().max(40.);
        ui.label(&out.report);
        if !out.warning.is_empty() {
            ui.colored_label(ui.visuals().warn_fg_color, &out.warning);
        }
        let size = vec2(w, (height - 72.).max(160.));
        if let (Some(pupil), Some(spot)) = (&out.pupil, &out.spot) {
            let wide = w >= 600.;
            let side = if wide {
                (w * 0.32).min((height - 140.).max(300.) / 2.)
            } else {
                (w * 0.45).min((height * 0.33).max(130.))
            }
            .min(340.);
            let row = egui::Layout::left_to_right(egui::Align::Min);
            let column = egui::Layout::top_down(egui::Align::Min);
            let (outer, inner) = if wide { (row, column) } else { (column, row) };
            ui.with_layout(outer, |ui| {
                ui.with_layout(inner, |ui| {
                    if wide {
                        ui.set_width(side);
                    }
                    ui.vertical(|ui| {
                        ui.label("Pupil · phase");
                        let r = pupil.show(ui, vec2(side, side));
                        self.pick_segment(ui, &r);
                    });
                    ui.vertical(|ui| {
                        ui.label("Point response");
                        spot.show(ui, vec2(side, side));
                    });
                });
                let available = if wide {
                    vec2(ui.available_width(), size.y)
                } else {
                    vec2(w, (size.y - side - 38.).max(220.))
                };
                out.image.show(ui, available);
            });
        } else {
            let r = out.image.show(ui, size);
            self.pan_zoom(ui, r, out.source_size);
        }
    }

    fn pan_zoom(&mut self, ui: &Ui, r: egui::Response, source_size: [u32; 2]) {
        if r.hovered() {
            let dy = ui
                .ctx()
                .input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y));
            if dy != 0.
                && let Some(pos) = r.hover_pos()
            {
                let offset = (pos - r.rect.center()) / r.rect.size();
                let limits = Self::zoom_limits(source_size);
                let old = self.zoom;
                self.zoom = (old * (0.005 * dy as f64).exp()).clamp(*limits.start(), *limits.end());
                for ((center, d), n) in self
                    .center
                    .iter_mut()
                    .zip([offset.x, offset.y])
                    .zip(source_size)
                {
                    let delta = 512. * d as f64 * (1. / old - 1. / self.zoom) / n as f64;
                    *center = (*center + delta).clamp(0., 1.);
                }
                if self.zoom <= *limits.start() {
                    self.center = [0.5; 2];
                }
            }
        }
        if r.dragged() && self.zoom > *Self::zoom_limits(source_size).start() {
            let delta = r.drag_delta() * 512. / (self.zoom as f32 * r.rect.width());
            for ((x, d), n) in self
                .center
                .iter_mut()
                .zip([delta.x, delta.y])
                .zip(source_size)
            {
                *x = (*x - d as f64 / n as f64).clamp(0., 1.);
            }
        }
    }

    fn pick_segment(&mut self, ui: &Ui, r: &egui::Response) {
        if self.pupil.shape != Shape::Segments {
            return;
        }
        let (s, c) = self.pupil.angle_deg.to_radians().sin_cos();
        let segment_at = |pos: egui::Pos2| {
            let q = (pos - r.rect.center()) / r.rect.width();
            let (x, y) = (q.x as f64, q.y as f64);
            clip_optics::observer::segment_at(x * c + y * s, y * c - x * s, self.pupil.gap)
        };
        if r.clicked()
            && let Some(pos) = r.interact_pointer_pos()
            && let Some(i) = segment_at(pos)
        {
            self.pupil.segment = i;
        }
        let hovered = r.hover_pos().and_then(segment_at);
        if let Some(i) = hovered {
            if i != self.pupil.segment {
                let [x, y] = clip_optics::observer::segment_center(i);
                let pos = r.rect.center()
                    + vec2((x * c - y * s) as f32, (y * c + x * s) as f32) * r.rect.width();
                ui.painter().circle_stroke(
                    pos,
                    r.rect.width() * 0.052,
                    (1.5, Color32::from_white_alpha(190)),
                );
            }
            r.clone()
                .on_hover_text(format!("Segment {} · Click to select", i + 1));
        }
        let [x, y] = clip_optics::observer::segment_center(self.pupil.segment);
        let pos =
            r.rect.center() + vec2((x * c - y * s) as f32, (y * c + x * s) as f32) * r.rect.width();
        ui.painter().circle_stroke(
            pos,
            r.rect.width() * 0.052,
            (2., Color32::from_rgb(240, 155, 40)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fit_includes_the_long_axis_in_either_orientation() {
        for dims in [[4032, 3024], [1024, 8192], [512, 512], [1, 1]] {
            let limits = Settings::zoom_limits(dims);
            let width = 512. / limits.start();
            assert!((width - f64::from(dims[0].max(dims[1]))).abs() < 1e-8);
            assert!(limits.end() > limits.start());
        }
    }
}
