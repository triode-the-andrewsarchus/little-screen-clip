use super::*;
use clip_optics::archive::{Origin, Samples};
use egui::{Align2, Color32, DragValue, FontId, Rect, Sense, Slider, Stroke, StrokeKind, vec2};

const GOLD: Color32 = Color32::from_rgb(255, 200, 99);

impl Lab {
    pub(super) fn controls(&mut self, ui: &mut Ui, map: Option<&Arc<Map>>, save: &mut ToolExport) {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.tab, Tab::Focus, "Refocus");
            ui.selectable_value(&mut self.tab, Tab::Setup, "Views");
            ui.selectable_value(&mut self.tab, Tab::Save, "Export");
        });
        ui.separator();
        if self.tab != Tab::Setup
            && let Some(e) = &self.loader.error
        {
            ui.colored_label(ui.visuals().warn_fg_color, e);
        }
        match self.tab {
            Tab::Focus => self.focus_controls(ui),
            Tab::Setup => self.setup(ui, map),
            Tab::Save => self.export(ui, save),
        }
        if let Some(e) = &self.pipeline.error {
            ui.colored_label(ui.visuals().warn_fg_color, e);
        }
    }

    fn focus_controls(&mut self, ui: &mut Ui) {
        if self.views.demo == Demo::Calibrated {
            ui.strong("Two resolution charts");
            ui.label("Focus the orange or blue spokes. Drag along a stripe in the parallax plot to measure its depth.");
            ui.horizontal_wrapped(|ui| {
                for (z, title) in [(10., "Near +10"), (0., "Zero"), (-10., "Far −10")] {
                    if ui
                        .selectable_value(&mut self.focus.z_mm, z, title)
                        .clicked()
                    {
                        self.canvas.point = if z < 0. { [0.77, 0.67] } else { [0.23, 0.33] };
                    }
                }
            });
        } else {
            ui.strong("Digital refocusing");
            self.provenance(ui);
            ui.label("Positive depth moves toward the camera. Select a point in the image, then follow its track below.");
        }
        let a = self.views.array;
        let max = match a.plane {
            Plane::Pupil { distance_mm: d } => 0.3 * d,
            Plane::Slopes => self.views.complete.as_ref().map_or(50., |s| {
                s.pitch_mm() * f64::from(s.size()[0]) / a.step[0] / 6.
            }),
        }
        .min(1e6);
        ui.add(
            Slider::new(&mut self.focus.z_mm, -max..=max)
                .suffix(" mm")
                .clamping(egui::SliderClamping::Edits)
                .text("Depth"),
        );
        ui.separator();
        self.aperture(ui);
        self.grid(ui, false);
        self.pupil_status(ui);
        ui.checkbox(&mut self.focus.irradiance,"Integrate projected solid angle")
            .on_hover_text("Off gives mean radiance. On estimates irradiance using each view’s solid angle, including the cosine of incidence.");
        if self.views.demo == Demo::Calibrated {
            ui.weak("Synthetic · orthogonal ellipses · 140 mm pupil distance");
            let ready = self.ready();
            if ui.add_enabled(ready,egui::Button::new("Build 1:1 camera"))
            .on_hover_text("Replace the current layout with a 70 mm thin lens 140 mm from the source. All angular views feed its entrance. Adjust the detector for focus.").clicked(){
                self.request_apply(Action::Camera);
            }
        } else if ui.small_button("Try the two-depth target").clicked() {
            self.open_demo();
        }
        if ui.button("Load or calibrate views…").clicked() {
            self.tab = Tab::Setup;
        }
    }

    fn aperture(&mut self, ui: &mut Ui) {
        ui.strong("Synthetic aperture");
        let a = self.views.array;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.focus.aperture, Aperture::All, "All");
            ui.selectable_value(
                &mut self.focus.aperture,
                Aperture::View(self.selected),
                "One view",
            );
            if ui
                .selectable_label(matches!(self.focus.aperture, Aperture::Disk { .. }), "Disk")
                .clicked()
            {
                self.focus.aperture = Aperture::Disk {
                    center: a.center,
                    radius: 1.35 * a.step[0].max(a.step[1]),
                };
            }
        });
        if let Aperture::Disk { radius, .. } = &mut self.focus.aperture {
            let [w, h] = a.count;
            let extent = ((w as f64 - 1.) * a.step[0]).hypot((h as f64 - 1.) * a.step[1]);
            let units = if a.plane == Plane::Slopes { "" } else { " mm" };
            ui.add(
                Slider::new(radius, 0.0..=extent)
                    .text("Radius")
                    .suffix(units),
            );
            ui.weak("Drag the aperture across the cameras.");
        } else {
            ui.weak("Click or drag to look through one camera.");
        }
    }

    fn pupil_status(&self, ui: &mut Ui) {
        let a = self.views.array;
        let Ok(p) = Projection::new(a, self.focus) else {
            return;
        };
        let d = usize::from(self.canvas.vertical);
        let pixels = p.shift_per_view_mm[d] / self.views.pitch;
        ui.label(format!(
            "{} of {} views · {pixels:+.2} px per step",
            p.taps.len(),
            a.views()
        ));
        if pixels.abs() > 1. && p.taps.len() > 1 {
            ui.weak("Sparse angles can leave repeated edges away from focus.");
        }
    }

    fn provenance(&self, ui: &mut Ui) {
        if let Some(f) = self.views.slots.iter().flatten().next() {
            let [w, h] = f.size();
            let source = match (f.samples(), f.origin()) {
                (Samples::RadianceRgb32, _) => "RGB · assumed unpolarized",
                (_, Origin::MeasuredLinear) => "Measured I, Q, U · V assumed zero",
                (_, Origin::MeasuredFull) => "Measured I, Q, U, V",
                (_, Origin::Estimated) => "Estimated Stokes planes",
                (_, Origin::Painted) => "Painted Stokes planes",
                (_, Origin::Generated) => "Simulated Stokes planes",
            };
            ui.label(format!("{w} × {h} per view · {source}"));
        }
    }

    fn export(&mut self, ui: &mut Ui, save: &mut ToolExport) {
        ui.strong("All angular views");
        self.provenance(ui);
        ui.label("The light field keeps the original linear samples, view positions, pitch and polarization origin.");
        self.views.exchange(ui, save);
        ui.separator();
        ui.strong("Focus plane");
        let ready = self.pipeline.ready(self.views.revision, self.focus);
        let Some(p) = &self.pipeline.shown else {
            return;
        };
        if let Ok(s) = &self.views.complete
            && s.size() != p.plane.map.size
        {
            let [w, h] = s.size();
            if ui
                .add_enabled(ready, egui::Button::new(format!("Build {w} × {h}")))
                .clicked()
            {
                self.pipeline.native = true;
            }
            ui.weak("Currently exporting preview pixels. Using the plane in the bench automatically builds the original size.");
        }
        ui.add_enabled_ui(ready, |ui| {
            let (view, angle) = (self.view, self.angle);
            let map = p.plane.map.clone();
            map.exchange(ui, save, "refocus.lscstokes");
            save.png_export(ui, "refocus.png", move |_| Ok(map.image(view, angle)));
        });
        ui.label("The Stokes file retains both polarizations before the virtual analyzer. The PNG shows the current display.");
    }
}

impl Lab {
    fn setup(&mut self, ui: &mut Ui, map: Option<&Arc<Map>>) {
        ui.strong("Registered views");
        ui.label("Each image samples the same reference plane from a different position. The array runs left to right, then down.");
        self.imports(ui, map);
        ui.add_enabled_ui(!self.loader.busy(),|ui|{
            self.history_controls(ui);
            if self.views.demo != Demo::None {
                ui.weak("Loading a single view replaces the target and starts a new array at the selected slot.");
            }
            ui.checkbox(&mut self.sheet,"Split RGB contact sheet")
                .on_hover_text("One photograph containing the complete array, with no borders or gaps.");
            ui.checkbox(&mut self.linear,"Integer pixels are already linear")
                .on_hover_text("Otherwise decode sRGB first. Floating-point and RAW samples always use linear light.");
            self.calibration(ui);
            self.grid(ui,true);
            let [cols,_]=self.views.array.count;
            let i=self.selected;
            ui.label(format!("Next view · column {} · row {}",i%cols+1,i/cols+1));
            ui.horizontal_wrapped(|ui|{
                if ui.add_enabled(self.views.slots[i].is_some(),egui::Button::new("Remove view").small()).clicked() {
                    let previous = self.snapshot();
                    self.views.slots[i]=None;
                    self.changed(previous,None);
                }
                if ui.small_button("New empty array").clicked() {
                    let previous = self.snapshot();
                    self.views.slots.fill(None);
                    self.selected=0;
                    self.changed(previous,None);
                }
                if ui.small_button("Try target").clicked(){self.open_demo();}
            });
        });
        self.provenance(ui);
        ui.weak("Drop an RGB photograph, a .lscstokes map or a complete .lsclight file. Supply already rectified views with matched exposures.");
        if self.views.array.count.contains(&1) {
            ui.weak("One row or column assumes constant radiance in the unsampled direction.");
        }
    }

    pub(super) fn changed(&mut self, previous: history::Snapshot, gesture: Option<egui::Id>) {
        if self.views.demo != Demo::None {
            self.views.demo = if self.views.slots.iter().any(Option::is_some) {
                Demo::Edited
            } else {
                Demo::None
            };
        }
        self.views.refresh();
        self.remember(previous, gesture);
        self.focus = Focus::default();
        self.canvas = Default::default();
    }

    fn calibration(&mut self, ui: &mut Ui) {
        let mut a = self.views.array;
        let mut pitch = self.views.pitch;
        ui.horizontal_wrapped(|ui| {
            ui.label("Columns × rows");
            for k in 0..2 {
                let max = (225 / a.count[1 - k]).min(41);
                let min = if a.count[1 - k] == 1 { 2 } else { 1 };
                ui.add(DragValue::new(&mut a.count[k]).range(min..=max));
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("View positions");
            if ui
                .selectable_label(matches!(a.plane, Plane::Pupil { .. }), "Pupil")
                .clicked()
                && a.plane == Plane::Slopes
            {
                a.plane = Plane::Pupil { distance_mm: 140. };
                a.center = a.center.map(|s| s * 140.);
                a.step = a.step.map(|s| s * 140.);
            }
            if ui
                .selectable_label(a.plane == Plane::Slopes, "Slopes")
                .clicked()
                && let Plane::Pupil { distance_mm: d } = a.plane
            {
                a.plane = Plane::Slopes;
                a.center = a.center.map(|x| x / d);
                a.step = a.step.map(|x| x / d);
            }
        });
        let slopes = a.plane == Plane::Slopes;
        if let Plane::Pupil { distance_mm } = &mut a.plane {
            ui.horizontal_wrapped(|ui| {
                ui.label("Pupil distance");
                ui.add(
                    DragValue::new(distance_mm)
                        .range(0.01..=1e6)
                        .speed(0.25)
                        .suffix(" mm"),
                );
            });
        } else {
            ui.weak("Orthographic views use dx/dz and dy/dz.");
        }
        let (unit, speed, max) = if slopes {
            ("", 0.0001, 10.)
        } else {
            (" mm", 0.05, 1e6)
        };
        for (name, pair, lo) in [
            ("Spacing", &mut a.step, 1e-9),
            ("Center", &mut a.center, -max),
        ] {
            ui.horizontal_wrapped(|ui| {
                ui.label(name);
                for (s, v) in ["x ", "y "].into_iter().zip(pair.iter_mut()) {
                    ui.add(
                        DragValue::new(v)
                            .range(lo..=max)
                            .speed(speed)
                            .prefix(s)
                            .suffix(unit),
                    );
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Reference pitch");
            ui.add(
                DragValue::new(&mut pitch)
                    .range(1e-8..=1e4)
                    .speed(0.0001)
                    .suffix(" mm/px"),
            );
        });
        self.recalibrate(a, pitch, ui.ctx().dragged_id());
    }
}

impl Lab {
    fn grid(&mut self, ui: &mut Ui, edit: bool) {
        let a = self.views.array;
        let [cols, rows] = a.count;
        let extent = ui.available_width().min(270.);
        let max_height = if ui.clip_rect().height() < 610. {
            102.
        } else {
            174.
        };
        let cell = (extent / cols as f32)
            .min(max_height / rows as f32)
            .min(42.);
        let (rect, hit) = ui.allocate_exact_size(
            vec2(extent, cell * rows as f32 + 12.),
            Sense::click_and_drag(),
        );
        let paint = ui.painter_at(rect);
        paint.rect_filled(rect, 5., view::plot_bg(ui));
        let area = Rect::from_center_size(rect.center(), vec2(cols as f32, rows as f32) * cell);
        if let Some(pos) = hit
            .interact_pointer_pos()
            .filter(|_| hit.dragged() || hit.clicked())
        {
            self.select_position((pos - area.min) / cell, edit);
        }
        let center = |x: f32, y: f32| area.min + cell * vec2(x + 0.5, y + 0.5);
        self.draw_positions(ui, &paint, cell, edit, center);
        if !edit && let Aperture::Disk { center: at, radius } = self.focus.aperture {
            let first = a.position(0);
            let off = |k: usize| ((at[k] - first[k]) / a.step[k]) as f32;
            let r = |k: usize| cell * (radius / a.step[k]) as f32;
            paint.add(egui::epaint::EllipseShape::stroke(
                center(off(0), off(1)),
                vec2(r(0), r(1)),
                Stroke::new(1.8, GOLD),
            ));
        }
        if let Some(p) = hit.hover_pos().filter(|p| area.contains(*p)) {
            let x = ((p.x - area.left()) / cell) as usize;
            let y = ((p.y - area.top()) / cell) as usize;
            let index = y.min(rows - 1) * cols + x.min(cols - 1);
            let [u, v] = a.position(index);
            let units = if a.plane == Plane::Slopes {
                "slope"
            } else {
                "mm"
            };
            hit.on_hover_text(format!("View {} · ({u:+.4}, {v:+.4}) {units}", index + 1));
        }
    }

    fn select_position(&mut self, q: egui::Vec2, edit: bool) {
        let a = self.views.array;
        let [cols, rows] = a.count;
        let x = q.x.clamp(0.5, cols as f32 - 0.5);
        let y = q.y.clamp(0.5, rows as f32 - 0.5);
        let i = y as usize * cols + x as usize;
        if !edit && let Aperture::Disk { center, .. } = &mut self.focus.aperture {
            let [u, v] = a.position(0);
            *center = [
                u + f64::from(x - 0.5) * a.step[0],
                v + f64::from(y - 0.5) * a.step[1],
            ];
        } else {
            self.selected = i;
            if !edit {
                self.focus.aperture = Aperture::View(i);
            }
        }
    }

    fn draw_positions(
        &self,
        ui: &Ui,
        paint: &egui::Painter,
        cell: f32,
        edit: bool,
        center: impl Fn(f32, f32) -> egui::Pos2,
    ) {
        let a = self.views.array;
        let cols = a.count[0];
        for i in 0..a.views() {
            let xy = center((i % cols) as f32, (i / cols) as f32);
            let active = if edit {
                self.selected == i
            } else {
                self.focus.aperture.includes(a, i)
            };
            let fill = if self.views.slots[i].is_none() {
                Color32::from_gray(57)
            } else if active {
                ui.visuals().selection.bg_fill
            } else {
                Color32::from_rgb(44, 76, 101)
            };
            let tile = Rect::from_center_size(xy, vec2(cell * 0.84, cell * 0.84));
            paint.rect_filled(tile, cell * 0.16, fill);
            if edit && active {
                paint.rect_stroke(tile, 2., Stroke::new(2., GOLD), StrokeKind::Inside);
            }
            if cell > 24. {
                let text = if self.views.slots[i].is_some() {
                    (i + 1).to_string()
                } else {
                    "+".into()
                };
                let ink = if !edit && active {
                    ui.visuals().selection.stroke.color
                } else {
                    Color32::WHITE
                };
                paint.text(xy, Align2::CENTER_CENTER, text, FontId::monospace(12.), ink);
            }
        }
    }
}
