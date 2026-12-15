//! Vented and sealed loudspeakers. The acoustic model, the assembly and
//! fabrication templates consume the same resolved cabinet dimensions.
mod acoustics;
mod build;
mod cabinet;
mod chart;
mod design;
mod geometry;
mod inspector;
mod interior;
mod preview;
mod projects;
mod render;
mod simulation;
#[cfg(test)]
mod tests;
mod units;

use super::view;
use crate::tools::{art::ToolExport, history, layout};
use acoustics::{Curve, Model};
use chart::{Charts, Curves};
use design::{MAX_DRIVERS, Project, Size};
use egui::{Color32, DragValue, RichText, Ui, util::undoer::Undoer, vec2};
use geometry::Geometry;
use inspector::Section;
use preview::Preview;
use units::Units;

#[derive(Clone, Copy, Default, PartialEq)]
enum Page {
    #[default]
    Design,
    Interior,
    Graphs,
    Build,
}

#[derive(Default)]
pub(super) struct Cabinet {
    project: Project,
    saved: Option<Project>,
    undo: Undoer<Project>,
    section: Section,
    page: Page,
    units: Units,
    keep_box: bool,
    charts: Charts,
    editor: interior::Editor,
    settings: simulation::Settings,
    current: simulation::Simulation,
    comparison: simulation::Simulation,
    preview: Preview,
    front: build::Front,
    import: projects::Import,
    switch_error: Option<&'static str>,
    pub(super) export: ToolExport,
}

/// All consumers use the same snapshot. Dragging a control updates the
/// remaining panes together, without transient stale warnings or templates.
struct Study {
    size: Size,
    body: Geometry,
    curve: std::sync::Arc<Curve>,
    status: Option<String>,
    faults: Vec<String>,
}
impl Study {
    fn summary(&self, ui: &mut Ui, u: Units) {
        let s = self.size;
        let c = &self.curve;
        let g = &self.body;
        ui.spacing_mut().item_spacing.y = 3.;
        ui.spacing_mut().interact_size.y = 18.;
        let accent = ui.visuals().hyperlink_color;
        ui.label(
            RichText::new(format!("{} net", u.volume(s.net)))
                .size(24.)
                .color(accent)
                .strong(),
        )
        .on_hover_text("Net air volume after driver baskets, ducts and bracing");
        ui.strong(u.dimensions(&[g.width, g.height, g.depth]))
            .on_hover_text("Outside width × height × depth");
        ui.separator();
        let hz =
            |v: Option<f64>| v.map_or_else(|| "Outside range".to_owned(), |n| format!("{n:.1} Hz"));
        if s.fb > 0. {
            read(ui, "Nominal Fb", hz(Some(s.fb)));
            read(ui, "Port length", u.length(s.length));
        } else {
            read(ui, "Fc", hz(Some(c.model.fc)));
            read(ui, "Qtc", format!("{:.3}", c.model.qtc));
        }
        read(ui, "−3 dB", hz(c.f3));
        read(ui, "−10 dB", hz(c.f10));
        ui.separator();
        read(ui, "Peak travel", u.length(c.peak));
        if s.fb > 0. {
            read(ui, "Port speed", format!("{:.1} m/s", c.speed));
        }
        read(ui, "Minimum Z", format!("{:.2} Ω", c.minimum));
    }

    fn advisories(&self, ui: &mut Ui, p: &Project) {
        let c = &self.curve;
        let g = &self.body;
        let warn = ui.visuals().warn_fg_color;
        if let Some(error) = self.faults.first() {
            ui.colored_label(warn, error);
        } else if p.vented && g.rear_gap(false) < p.vent.equivalent_diameter() {
            ui.colored_label(warn, "Less than one port diameter of free space.");
        }
        if c.peak > p.driver.xmax {
            ui.colored_label(warn, format!("Xmax limit ≈ {:.1} W", c.excursion_power()))
                .on_hover_text("Peak travel exceeds Xmax. This is the estimated maximum input over 5–300 Hz based on excursion alone.");
        }
        if c.speed > acoustics::SPEED * 0.05 {
            ui.colored_label(warn, format!("Port noise · Mach {:.3}", c.speed / acoustics::SPEED))
                .on_hover_text("Check a larger port area and flares. Mach 0.05 is a screening threshold, not a prediction of audible noise.");
        }
    }
}

fn read(ui: &mut Ui, label: &str, value: String) {
    ui.horizontal(|ui| {
        ui.weak(label);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.strong(value);
        });
    });
}

impl Cabinet {
    pub(super) fn show(&mut self, ui: &mut Ui, height: f32) {
        ui.spacing_mut().item_spacing = vec2(7., 6.);
        ui.spacing_mut().button_padding = vec2(8., 3.);
        ui.spacing_mut().interact_size.y = 30.;
        let top = ui.cursor().top();
        self.header(ui);
        ui.separator();
        let remaining = height - (ui.cursor().top() - top) - 2.;
        let width = (ui.available_width() * 0.275).clamp(298., 410.);
        layout::split(ui, remaining, width, |left, right| {
            if self.page == Page::Interior {
                self.settings.spatial = true;
                self.editor
                    .controls(left, &mut self.project, self.settings, self.units);
            } else {
                self.inspector(left);
            }
            self.editor.sync(right, self.project, self.settings);
            match self.current.study(right, self.project, self.settings) {
                Ok(study) => self.workspace(right, remaining, &study),
                Err(error) => {
                    right.colored_label(right.visuals().warn_fg_color, error);
                    if right.button("Edit cabinet").clicked() {
                        self.page = Page::Design;
                    }
                    if right.button("Clear interior").clicked() {
                        self.project.interior = Default::default();
                    }
                }
            }
        });
        if self.import.hovering {
            let area = egui::Rect::from_min_size(
                egui::pos2(ui.min_rect().left(), top),
                vec2(ui.available_width(), height),
            );
            crate::tools::file_input::drop_overlay(ui, area, "Drop speaker project (.json)");
        }
    }

    fn header(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            if history(ui, &mut self.undo, &mut self.project) {
                self.switch_error = None;
            }
            if ui
                .button("Reset")
                .on_hover_text("Reset this design and keep the pinned comparison")
                .clicked()
            {
                self.project = Project::default();
                self.front = Default::default();
                self.switch_error = None;
            }
            ui.separator();
            let p = &mut self.project;
            ui.selectable_value(&mut p.vented, false, "Sealed");
            ui.selectable_value(&mut p.vented, true, "Vented");
            ui.separator();
            ui.label("Woofers");
            let mut n = p.count;
            let step = if p.opposed { 2 } else { 1 };
            if ui.add_enabled(n > step, egui::Button::new("−")).clicked() {
                n -= step;
            }
            ui.add(DragValue::new(&mut n).range(step..=MAX_DRIVERS))
                .accessible_name("Woofer count");
            if ui
                .add_enabled(n < MAX_DRIVERS, egui::Button::new("+"))
                .clicked()
            {
                n += step;
            }
            if n != p.count {
                p.set_count(n, !self.keep_box && !p.fixed);
            }
            if p.count > 1 {
                inspector::wiring_control(ui, p);
            }
            ui.add_enabled_ui(!p.fixed, |ui| {
                let mut scale = !self.keep_box && !p.fixed;
                if ui
                    .checkbox(&mut scale, "Scale box")
                    .on_hover_text(
                        "Scale net volume and port count with woofer count, then fit the baffle.",
                    )
                    .on_disabled_hover_text("Fixed dimensions preserve the current box.")
                    .changed()
                {
                    self.keep_box = !scale;
                }
            });
            ui.separator();
            ui.selectable_value(&mut self.units, Units::Metric, "mm · L");
            ui.selectable_value(&mut self.units, Units::Imperial, "in · ft³");
        });
    }

    fn workspace(&mut self, ui: &mut Ui, height: f32, study: &Study) {
        let top = ui.cursor().top();
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.page, Page::Design, "Design");
            if ui
                .selectable_value(&mut self.page, Page::Interior, "Interior")
                .changed()
            {
                self.preview.cutaway();
                self.settings.spatial = true;
            }
            ui.selectable_value(&mut self.page, Page::Graphs, "Graphs");
            ui.selectable_value(&mut self.page, Page::Build, "Baffle & cuts");
            ui.separator();
            if ui
                .button(if self.saved.is_some() {
                    "Repin"
                } else {
                    "Pin design"
                })
                .on_hover_text("Keep this design on the graphs while editing")
                .clicked()
            {
                self.saved = Some(self.project);
            }
            if let Some(saved) = self.saved {
                if ui
                    .button("Swap")
                    .on_hover_text("Exchange the current and pinned designs")
                    .clicked()
                {
                    self.saved = Some(std::mem::replace(&mut self.project, saved));
                    ui.ctx().request_repaint();
                }
                if ui.button("Clear pin").clicked() {
                    self.saved = None;
                }
                let label = if saved.vented { "vented" } else { "sealed" };
                if let Ok(s) = saved.size() {
                    ui.colored_label(
                        view::trace_color(ui, Color32::from_rgb(255, 180, 85)),
                        format!("{} × {label} · {}", saved.count, self.units.volume(s.net)),
                    );
                }
            }
        });
        if self.page == Page::Interior {
            return self.interior_page(ui, height - (ui.cursor().top() - top) - 2., study);
        }
        if self.page == Page::Build {
            return self.build(ui, height - (ui.cursor().top() - top) - 2., study);
        }
        let pinned = self
            .saved
            .and_then(|p| self.comparison.study(ui, p, self.settings).ok());
        let complete = study.status.is_none();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().interact_size.y = 23.;
            ui.spacing_mut().slider_width = 90.;
            self.settings.controls(ui);
            study.caption(ui);
            if let Some(reason) = pinned.as_ref().and_then(|s| s.status.as_ref()) {
                ui.weak(format!("Pinned · {reason}"));
            }
        });
        let h = height - (ui.cursor().top() - top) - 2.;
        let curves = Curves {
            current: &study.curve,
            proposed: false,
            pinned: pinned
                .as_ref()
                .filter(|s| complete && s.status.is_none())
                .map(|s| s.curve.as_ref()),
            complete,
        };
        match self.page {
            Page::Interior => unreachable!(),
            Page::Build => self.build(ui, h, study),
            Page::Graphs => {
                self.charts.show(ui, &curves, h - 27., false);
                let note = if study.curve.modes.is_empty() {
                    "Infinite baffle · 1 m · uniform chamber pressure"
                } else {
                    "Free field · far-field SPL referenced to 1 m · excludes room gain, panel vibration and compression"
                };
                ui.weak(note);
            }
            Page::Design => {
                self.overview(ui, h, study);
                self.charts.show(ui, &curves, (h * 0.355).max(188.), true);
            }
        }
    }
    fn overview(&mut self, ui: &mut Ui, h: f32, study: &Study) {
        let upper = (h - (h * 0.355).max(188.) - ui.spacing().item_spacing.y).max(270.);
        let width = ui.available_width();
        let info = (width * 0.30).clamp(225., 354.);
        let u = self.units;
        let gap = ui.spacing().item_spacing.x;
        if width < 640. {
            self.preview.show(ui, &study.body, upper);
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!("{} net", u.volume(study.size.net)));
                ui.separator();
                ui.label(u.dimensions(&[study.body.width, study.body.height, study.size.depth]));
                if self.project.vented {
                    ui.label(format!("Port {}", u.length(study.size.length)));
                }
            });
            study.advisories(ui, &self.project);
            ui.collapsing("Acoustic details", |ui| study.summary(ui, u));
            return;
        }
        ui.horizontal_top(|ui| {
            let plan_w = if width > 1400. && upper > 420. {
                (width - info) * 0.41
            } else {
                0.
            };
            let view_w = width - info - gap - if plan_w > 0. { plan_w + gap } else { 0. };
            let layout = egui::Layout::top_down(egui::Align::Min);
            ui.allocate_ui_with_layout(vec2(view_w, upper), layout, |ui| {
                self.preview.show(ui, &study.body, upper)
            });
            if plan_w > 0. {
                ui.allocate_ui_with_layout(vec2(plan_w, upper), layout, |ui| {
                    ui.horizontal(|ui| {
                        ui.strong(if study.body.opposed {
                            "Baffle layout"
                        } else {
                            "Front baffle"
                        });
                        if ui.button("Edit dimensions").clicked() {
                            self.page = Page::Build;
                        }
                    });
                    self.front
                        .draw(ui, &mut self.project, &study.body, u, upper - 36.);
                });
            }
            ui.allocate_ui_with_layout(vec2(info, upper), layout, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("analysis")
                    .min_scrolled_height(0.)
                    .max_height(upper)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        view::panel(ui, |ui| {
                            study.summary(ui, u);
                            study.advisories(ui, &self.project);
                            if upper >= 510. {
                                self.breakdown(ui, study);
                            }
                        });
                    });
            });
        });
    }

    fn breakdown(&self, ui: &mut Ui, study: &Study) {
        let m = &study.curve.model;
        let u = self.units;
        ui.separator();
        ui.strong("Internal volume");
        read(ui, "Gross", u.volume(study.size.gross));
        read(ui, "Woofers", u.volume(study.size.drivers));
        read(ui, "Ducts", u.volume(study.size.vents));
        if study.size.braces > 0. {
            read(ui, "Bracing", u.volume(study.size.braces));
        }
        if study.size.panels > 0. {
            read(ui, "Interior panels", u.volume(study.size.panels));
        }
        read(ui, "Other", u.volume(self.project.extra));
        ui.separator();
        ui.strong("Array");
        read(ui, "Input", format!("{:.1} V RMS", m.input_rms));
        read(ui, "DC load", format!("{:.2} Ω", m.impedance_dc));
        read(
            ui,
            "Per driver",
            format!("{:.1} W", m.power / m.drivers as f64),
        );
        ui.separator();
        ui.strong("Derived per driver");
        read(ui, "Moving mass", format!("{:.2} g", m.moving_mass * 1000.));
        read(ui, "BL", format!("{:.2} T·m", m.bl));
        read(ui, "Mechanical Q", format!("{:.2}", m.qms));
    }
}
