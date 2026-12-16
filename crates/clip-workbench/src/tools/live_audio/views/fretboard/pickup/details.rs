use super::*;

fn selected(ui: &Ui) -> String {
    ui.data(|d| d.get_temp(egui::Id::unique("fretboard-details")))
        .unwrap_or_default()
}
fn choose(ui: &Ui, name: &str) {
    let next = if selected(ui) == name {
        String::new()
    } else {
        name.to_owned()
    };
    ui.data_mut(|d| d.insert_temp(egui::Id::unique("fretboard-details"), next));
}

pub(super) fn toggle(ui: &mut Ui, name: &str) {
    let open = selected(ui) == name;
    if ui
        .selectable_label(open, if open { "▴" } else { "▾" })
        .accessible_name(format!("{name} pickup settings"))
        .on_hover_text(format!("{name} pickup · placement, magnets and winding"))
        .clicked()
    {
        choose(ui, name)
    }
}

impl Rig {
    pub(super) fn details(&mut self, ui: &mut Ui, site: Site) {
        let selected = selected(ui);
        let prior = ui.scope_id().with("open-detail");
        let changed = ui.data_mut(|d| {
            let old = d.get_temp::<String>(prior);
            d.insert_temp(prior, selected.clone());
            old != Some(selected.clone())
        });
        let name = selected.as_str();
        if name.is_empty() {
            return;
        }
        let panel = egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.strong(format!("{name} settings"));
                if ui.button("Done").clicked() {
                    choose(ui, name);
                }
            });
            let mut spacing = self.spacing(site.layout);
            let (pickup, color) = match name {
                "Neck" => (&mut self.neck, AQUA),
                "Middle" => (&mut self.middle, MIDDLE),
                _ => (&mut self.bridge, GOLD),
            };
            if pickup.kind == 0 {
                ui.weak("Select a pickup type to edit its settings.");
                return;
            }
            let mut edit = |ui: &mut Ui, pickup: &mut Pickup| {
                ui.horizontal_wrapped(|ui| {
                    number(ui, "Angle", &mut pickup.angle, -30.0..=30.0, "°")
                        .on_hover_text("Positive moves the treble end toward the bridge");
                    if pickup.kind == 4 {
                        number(ui, "Stagger", &mut pickup.split_mm, -40.0..=40.0, " mm")
                            .on_hover_text("Negative reverses the two coil halves");
                    }
                    if number(ui, "Course spacing", &mut spacing, 6.0..=25.0, " mm")
                        .on_hover_text("Shared bridge spacing between course centers")
                        .changed()
                    {
                        self.spacing_mm = Some(spacing);
                    }
                });
                pickup.plan(ui, site, spacing, color);
            };
            if ui.available_width() >= 965. {
                ui.columns(2, |cols| {
                    edit(&mut cols[0], pickup);
                    pickup.coil.controls(&mut cols[1], pickup.kind);
                });
            } else {
                edit(ui, pickup);
                pickup.coil.controls(ui, pickup.kind);
            }
        });
        if changed {
            panel.response.scroll_to_me(None);
        }
    }
}

fn number(
    ui: &mut Ui,
    name: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    unit: &str,
) -> egui::Response {
    let speed = (*range.end() - *range.start()) / 500.;
    let stacked = !ui.layout().main_dir().is_horizontal();
    let digits = if stacked { "88888.888" } else { "−8888.888" };
    ui.horizontal(|ui| {
        let label = if stacked {
            ui.add_sized([120., 25.], egui::Label::new(name).halign(egui::Align::Min))
        } else {
            ui.label(name)
        };
        ui.add(
            egui::DragValue::new(value)
                .min_size(number_size(ui, &format!("{digits}{unit}")))
                .range(range)
                .speed(speed)
                .suffix(unit)
                .max_decimals(3),
        )
        .labelled_by(label.id)
    })
    .inner
}

impl Harness {
    pub(super) fn gear(&mut self, ui: &mut Ui, name: &str) {
        let title = format!("{name} circuit");
        let button = ui.button("▾").accessible_name(&title).on_hover_text(&title);
        dynamics::popover(&button, &title, 270., |ui| {
            if name == "Tone" {
                number(ui, "Tone pot", &mut self.tone_k, 10.0..=2000., " kΩ");
                number(ui, "Tone capacitor", &mut self.cap_nf, 1.0..=220., " nF");
            } else {
                number(ui, "Volume pot", &mut self.volume_k, 10.0..=2000., " kΩ");
                number(ui, "Cable", &mut self.cable_pf, 0.0..=3000., " pF");
                number(ui, "Amp input", &mut self.input_k, 10.0..=10000., " kΩ");
            }
            if ui.button(format!("Reset {name} circuit")).clicked() {
                let d = Self::default();
                if name == "Tone" {
                    self.tone_k = d.tone_k;
                    self.cap_nf = d.cap_nf;
                } else {
                    self.volume_k = d.volume_k;
                    self.cable_pf = d.cable_pf;
                    self.input_k = d.input_k;
                }
            }
        });
    }
}

impl Coil {
    fn controls(&mut self, ui: &mut Ui, kind: usize) {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.active, false, "Passive");
            ui.selectable_value(&mut self.active, true, "Active");
            if self.active {
                number(ui, "Preamp", &mut self.boost, -12.0..=24., " dB");
            }
            if ui.button("Reset coil").clicked() {
                *self = Self::typical(kind);
            }
        });
        ui.horizontal_wrapped(|ui| {
            number(ui, "Gap", &mut self.height, 0.5..=12., " mm")
                .on_hover_text("Distance from pole to string");
            number(ui, "Magnetic pull", &mut self.pull, 0.0..=10., " N/m").on_hover_text(
                "Estimated force gradient at a 2.5 mm gap, including when deselected",
            );
        });
        ui.horizontal_wrapped(|ui|{
            let old=self.turns;
            ui.label("Turns");
            if ui.add(egui::DragValue::new(&mut self.turns).min_size(number_size(ui,"88888")).range(500..=30000).speed(20)).on_hover_text("Total series turns. Changing turns estimates resistance and inductance. Enter measured values afterward.").changed(){
                let ratio=self.turns as f32/old as f32;
                self.resistance=(self.resistance*ratio).clamp(0.1,40.);
                self.inductance=(self.inductance*ratio*ratio).clamp(0.01,25.);
            }
            number(ui,"DC resistance",&mut self.resistance,0.1..=40.," kΩ");
        });
        ui.horizontal_wrapped(|ui| {
            number(ui, "Inductance", &mut self.inductance, 0.01..=25., " H");
            number(
                ui,
                "Coil capacitance",
                &mut self.capacitance,
                5.0..=1000.,
                " pF",
            );
        });
    }
}
