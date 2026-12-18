use super::super::super::controls::number;
use super::*;
use crate::tools::science::optics::bench::canvas::normalize_angle;
use egui::{ComboBox, Slider};

#[derive(Clone, Copy)]
struct Origin {
    id: usize,
    pos: V,
    angle: f64,
}

#[derive(Default)]
pub(in super::super::super) struct Tuner(Option<Origin>);

impl Tuner {
    fn mirror(&mut self, ui: &mut Ui, p: &mut Project, id: usize) {
        let part = &p.scene[id];
        let zero = Origin {
            id,
            pos: part.pos,
            angle: part.angle,
        };
        let origin = self
            .0
            .filter(|o| {
                o.id == id
                    && (o.pos - part.pos).norm() < 0.1
                    && (normalize_angle(o.angle - part.angle)).abs() < 1.
            })
            .unwrap_or(zero);
        self.0 = Some(origin);
        let axis = part.axis();
        let pitch = p.wave.reference_nm(p.nm);
        let mut travel = (part.pos - origin.pos).dot(&axis) * 1e6;
        let mut tilt = normalize_angle(part.angle - origin.angle).to_radians() * 1e6;
        let prior = (travel, tilt);
        ui.horizontal_wrapped(|ui| {
            ui.strong("Mirror travel");
            if ui
                .small_button("Set zero")
                .on_hover_text(
                    "Use the current position and tilt as the origin of the fine controls.",
                )
                .clicked()
            {
                self.0 = Some(zero);
            }
        });
        ui.add(
            Slider::new(&mut travel, -pitch..=pitch)
                .clamping(egui::SliderClamping::Edits)
                .suffix(" nm")
                .max_decimals(3)
                .text("Normal"),
        );
        ui.horizontal_wrapped(|ui|{
            for (label,delta) in [("−λ/4",-0.25),("+λ/4",0.25)] {
                if ui.button(label).on_hover_text("Move the mirror by a quarter wavelength along its normal. At normal incidence the round trip changes by half a wave.").clicked(){travel+=pitch*delta;}
            }
            if ui.button("Restore").clicked(){travel=0.;tilt=0.;}
        });
        ui.add(
            Slider::new(&mut tilt, -1500.0..=1500.)
                .clamping(egui::SliderClamping::Edits)
                .suffix(" µrad")
                .max_decimals(2)
                .text("Tilt"),
        );
        if prior.0 != travel {
            p.move_component(id, part.pos + axis * ((travel - prior.0) * 1e-6));
        }
        if prior.1 != tilt {
            p.scene[id].angle = normalize_angle(origin.angle + (1e-6 * tilt).to_degrees());
        }
    }
}

fn part_name(p: &Part, id: usize) -> String {
    format!(
        "{} · {}",
        id + 1,
        if p.kind == Source {
            "Source return"
        } else {
            p.name()
        }
    )
}

impl Layout {
    fn ports(&self, ui: &mut Ui, parts: &[Part], s: &mut Options) -> Option<usize> {
        let mut chosen = self.receiver(s.receiver).ok();
        ui.horizontal_wrapped(|ui| {
            ui.strong("Detector");
            for (id, p) in parts.iter().enumerate() {
                if !self.routes.iter().any(|r| r.receiver() == id) {
                    continue;
                }
                if ui
                    .selectable_label(chosen == Some(id), part_name(p, id))
                    .clicked()
                {
                    s.receiver = Some(id);
                    chosen = Some(id);
                    s.arm = 0;
                }
            }
        });
        chosen
    }

    fn path<'a>(&'a self, ui: &mut Ui, scene: &[Part], s: &mut Setup) -> Option<&'a Route> {
        let opts = &mut s.folded;
        let receiver = self.ports(ui, scene, opts)?;
        let paths = self
            .routes
            .iter()
            .filter(|r| r.receiver() == receiver)
            .collect::<Vec<_>>();
        opts.arm = opts.arm.min(paths.len() - 1);
        ui.horizontal_wrapped(|ui| {
            if paths.len() > 1 {
                ui.label("Arm");
                for i in 0..paths.len() {
                    ui.selectable_value(&mut opts.arm, i, (i + 1).to_string());
                }
            }
        });
        let route = paths[opts.arm];
        let label = |i: usize| {
            let step = route.0[i - 1];
            let mut name = part_name(&scene[step.id], step.id);
            if step.reflect {
                name.push_str(" · R");
            }
            format!("{i} › {name}")
        };
        s.station = s.station.clamp(1, route.0.len());
        let title = ui.strong("Edit encounter");
        ComboBox::from_id_salt("fold-step")
            .width(ui.available_width().min(255.))
            .selected_text(label(s.station))
            .show_ui(ui, |ui| {
                for i in 1..=route.0.len() {
                    ui.selectable_value(&mut s.station, i, label(i));
                }
            })
            .response
            .labelled_by(title.id);
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut opts.inspect, false, "Arrivals");
            ui.selectable_value(&mut opts.inspect, true, "Before / after");
        });
        Some(route)
    }
}

fn edit_part(ui: &mut Ui, p: &mut Part) {
    let lo = p.min_half();
    number(ui, "Half size", &mut p.half, lo..=500., " mm", 0.005);
    match p.kind {
        Splitter => {
            ui.add(Slider::new(&mut p.light.split, 0.0..=1.).text("Reflectance"));
        }
        Thin => {
            number(ui, "Focal length", &mut p.focal, 5.0..=2000., " mm", 0.25);
            ui.checkbox(&mut p.negative, "Diverging");
        }
        Polarizer | Retarder | Rotator | PolarSplit => {
            ui.add(
                Slider::new(&mut p.light.axis, -180.0..=180.)
                    .suffix("°")
                    .text("Axis"),
            );
            if p.kind == PolarSplit {
                ui.checkbox(&mut p.finish.project_splitter, "Project physical axis");
            }
            if p.kind == Retarder && p.light.thickness_um == 0. && p.light.stress.is_none() {
                number(
                    ui,
                    "Retardance",
                    &mut p.light.delay,
                    0.0..=4000.,
                    " nm",
                    0.5,
                );
            }
        }
        _ => {}
    }
}

impl Lab {
    pub(in super::super) fn folded_controls(&mut self, ui: &mut Ui, p: &mut Project) {
        ui.weak("Replace the Section layout · Undo restores it");
        ui.horizontal_wrapped(|ui| {
            for (label, example) in [
                ("Michelson", Example::Michelson),
                ("Mach–Zehnder", Example::MachZehnder),
            ] {
                if ui.button(label).clicked() {
                    self.layout_example = Some(example);
                }
            }
        });
        let layout = match Layout::new(&p.scene) {
            Ok(v) => v,
            Err(reason) => {
                ui.colored_label(ui.visuals().warn_fg_color, reason);
                return;
            }
        };
        ui.separator();
        let Some(route) = layout.path(ui, &p.scene, &mut p.wave.train) else {
            return;
        };
        let id = route.0[p.wave.train.station - 1].id;
        if p.scene[id].kind == Flat {
            self.tuner.mirror(ui, p, id);
        }
        edit_part(ui, &mut p.scene[id]);
        ui.separator();
        let c = &mut p.wave.train.folded.coherence;
        ui.strong("Path coherence");
        ui.add(Slider::new(&mut c.overlap, 0.0..=1.).text("Overlap"));
        number(ui, "Length", &mut c.length_um, 0.0..=1e8, " µm", 0.02);
        ui.weak(
            "Zero length keeps full temporal coherence. Each path still carries its polarization.",
        );
        ui.collapsing("Source and path assumptions",|ui|{
            self.train_source(ui,&mut p.wave,&p.scene[layout.source]);
            ui.weak("A beam visits planes hit by its center. Tilt within 10 mrad, apart from reflectors and splitters. Arrival delays use free space. Straight-train formula screens are inactive. Probes sample without absorbing light.");
        });
    }
}
