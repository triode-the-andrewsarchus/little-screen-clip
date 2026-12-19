use super::super::{
    super::imaging::plots::{AQUA, Chart, GOLD},
    controls::Units,
};
use super::*;
use egui::Slider;

impl Lab {
    pub(in super::super) fn explore_controls(
        &mut self,
        ui: &mut Ui,
        project: &mut Project,
        save: &mut ToolExport,
        assets: &Assets,
    ) {
        let current = self.job.current(project, assets);
        let s = &mut project.wave;
        let nm = s.reference_nm(project.nm);
        let freq = &mut self.frequency;
        ui.strong("Where does the detail come from?");
        ui.weak(format!("Select on Filtered. The probe follows the mask at {nm:.1} nm. The actual filter stays in place."));
        freq.aperture(ui, s, nm);
        ui.separator();
        freq.mix.controls(ui);
        freq.measure(ui);

        if let Some((_, msg)) = &freq.error {
            ui.colored_label(ui.visuals().error_fg_color, msg);
        } else if !freq.current {
            ui.weak("Updating spectral selection…");
        }

        let focus = self.display.focus;
        let view = if focus.contribution() {
            focus
        } else {
            View::Recombined
        };
        let exact = current && freq.exact(self.job.result.as_ref());
        if let Some(t) = freq.tile(view) {
            ui.add_enabled_ui(exact, |ui| {
                ui.weak(format!("Display copy · {}", view.name()));
                ui.horizontal_wrapped(|ui| {
                    if ui.small_button("Copy").clicked() {
                        ui.ctx()
                            .copy_image(egui::ColorImage::from_rgba_unmultiplied(
                                [t.grid.side(); 2],
                                &t.pixels,
                            ));
                    }
                    let pixels = t.pixels.clone();
                    save.png_export(ui, "frequency-contribution.png", move |_| {
                        Ok((*pixels).clone())
                    });
                });
            });
        }
        ui.collapsing("Replace Fourier mask",|ui|{
            ui.weak("Install just this opening or its inverse. This replaces the current Fourier mask and its drawings. The phase preview stays separate.");
            ui.horizontal_wrapped(|ui|{
                for (block,name) in [(false,"Keep region"),(true,"Block region")] {
                    if ui.button(name).clicked(){
                        s.mask=freq.window.mask(block);
                        s.image_mask=ImageMask::Off;
                        self.editor=Default::default();
                        self.panel=Pane::Mask;
                        self.display.focus=View::Log;
                    }
                }
            });
        });
    }
}

impl Mix {
    fn controls(&mut self, ui: &mut Ui) {
        ui.strong("Recombine");
        ui.add(Slider::new(&mut self.phase, -180.0..=180.).text("Phase °"));
        ui.add(Slider::new(&mut self.gain, 0.0..=1.).text("Amplitude"));
        ui.horizontal_wrapped(|ui| {
            for (phase, name) in [(0., "Original"), (90., "+90°"), (180., "Invert")] {
                if ui.small_button(name).clicked() {
                    self.phase = phase;
                    self.gain = 1.;
                }
            }
            if ui.small_button("Remove").clicked() {
                self.gain = 0.;
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(AQUA, "+ Constructive");
            ui.colored_label(GOLD, "− Destructive");
        });
        ui.add(Slider::new(&mut self.exposure,-6.0..=14.).text("Display EV")).on_hover_text(
            "Common scale across the two isolated images, signed cross term and recombination. The isolated views show the original components before attenuation.");
    }
}

impl Session {
    fn exact(&self, frame: Option<&Arc<ResultSet>>) -> bool {
        let (Some(frame), Some(r)) = (frame, &self.reading) else {
            return false;
        };
        self.current
            && r.request.matches(&Request {
                source: Arc::downgrade(frame),
                window: self.window,
                mix: self.mix,
            })
    }

    fn aperture(&mut self, ui: &mut Ui, s: &Settings, nm: f64) {
        let w = &mut self.window;
        ui.horizontal_wrapped(|ui| {
            for (shape, name) in [
                (Shape::Disk, "Spot"),
                (Shape::Pair, "Pair"),
                (Shape::Annulus, "Ring"),
                (Shape::Rectangle, "Box"),
            ] {
                ui.selectable_value(&mut w.shape, shape, name);
            }
        });
        let direction = if s.coherence() == 0. {
            [0., 0.]
        } else {
            s.illumination.center
        };
        w.origin = direction.map(|v| v * 0.001 * s.relay.lenses[0].focal(nm));
        ui.horizontal_wrapped(|ui| {
            if ui.small_button("Center").clicked() {
                w.center = w.origin;
            }
            if ui.small_button("Half size").clicked() {
                w.scale(0.5);
            }
            if ui.small_button("Double size").clicked() {
                w.scale(2.);
            }
        });
        ui.collapsing("Position and size", |ui| {
            let units = Units::picker(ui, &mut self.spatial, s.relay, nm);
            units.coordinate(ui, &mut w.center);
            let rect = w.shape == Shape::Rectangle;
            units.length(
                ui,
                if rect { "Half width" } else { "Radius" },
                &mut w.radius,
                false,
            );
            if rect || w.shape == Shape::Annulus {
                units.length(
                    ui,
                    if rect { "Height" } else { "Band width" },
                    &mut w.width,
                    false,
                );
            }
            units.length(ui, "Feather", &mut w.feather, true);
        });
    }

    fn measure(&mut self, ui: &mut Ui) {
        let Some(r) = &self.reading else {
            return;
        };
        let Some(t) = r.tiles.first() else {
            return;
        };
        let g = t.grid;
        let i = display::nearest(g, self.probe.unwrap_or([0.; 2]));
        let [x, y] = g.xy(i);
        let terms = r.samples[i];
        ui.separator();
        ui.label(format!("Detector ({x:+.3}, {y:+.3}) mm"));
        ui.weak("Click any result to move this probe. Drag the curve to change phase.");
        if terms.selected + terms.remainder > 0. {
            self.mix.fringes(ui, terms);
        } else {
            ui.weak("Dark point · no interference");
        }
        for warning in &r.warnings {
            ui.colored_label(ui.visuals().warn_fg_color, warning);
        }
    }
}

impl Mix {
    fn fringes(&mut self, ui: &mut Ui, v: Contribution) {
        let intensity: Vec<_> = (0..=120)
            .map(|n| {
                let phase = (n as f64 * 3. - 180.).to_radians();
                v.intensity(C::from_polar(self.gain, phase))
            })
            .collect();
        let chart = Chart {
            title: "Intensity vs phase",
            x: "°",
            range: [-180., 180.],
            cursor: Some(self.phase),
            lines: vec![(GOLD, "", intensity)],
        };
        if let Some(angle) = chart.draw_scrub(ui, 140.) {
            self.phase = angle;
        }
        let weight = self.weight();
        let a = v.selected * weight.norm_sqr();
        let b = v.remainder;
        ui.monospace(format!("I₁ {a:.4}   I₂ {b:.4}"));
        ui.monospace(format!(
            "Cross {:+.4}  I {:.4}",
            v.interference(weight),
            v.intensity(weight)
        ));
        let attenuated = Contribution {
            selected: a,
            remainder: b,
            mutual: v.mutual * self.gain,
        };
        if let Some(contrast) = attenuated.visibility() {
            ui.label(format!("Visibility {:.1}%", contrast * 100.));
        }
    }
}

impl Window {
    fn scale(&mut self, f: f64) {
        self.radius = (self.radius * f).clamp(1e-7, 1e4);
        self.width = (self.width * f).clamp(1e-7, 1e4);
    }
}
