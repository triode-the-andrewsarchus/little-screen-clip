use super::*;
use clip_harness::model::ConnectorDef;

fn field(ui: &mut Ui, title: &str, value: &mut String) {
    ui.horizontal(|ui| {
        ui.label(title);
        ui.add(egui::TextEdit::singleline(value).desired_width(ui.available_width()));
    });
}
fn number<T: egui::emath::Numeric>(ui: &mut Ui, title: &str, value: &mut T, max: T) {
    ui.horizontal(|ui| {
        ui.label(title);
        ui.add(egui::DragValue::new(value).range(T::from_f64(0.)..=max));
    });
}
fn choose(ui: &mut Ui, part: &mut String, query: &mut String) -> bool {
    let old = part.clone();
    ui.add(
        egui::TextEdit::singleline(query)
            .hint_text("Family, signal or part number")
            .desired_width(f32::INFINITY),
    );
    let filter = query.to_lowercase();
    ScrollArea::vertical()
        .id_salt("part_picker")
        .max_height(139.)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let mut count = 0;
            for c in connectors() {
                if !filter.is_empty()
                    && !format!("{} {} {}", c.name, c.keywords, c.id)
                        .to_lowercase()
                        .contains(&filter)
                    && !product(c.id, Gender::Plug).is_some_and(|p| {
                        [p.housing, p.mate, p.contact, p.make]
                            .iter()
                            .any(|s| s.to_lowercase().contains(&filter))
                    })
                    && !c
                        .profiles
                        .iter()
                        .any(|p| p.name.to_lowercase().contains(&filter))
                {
                    continue;
                }
                count += 1;
                ui.selectable_value(part, c.id.to_owned(), c.name)
                    .on_hover_text(c.description);
            }
            if count == 0 {
                ui.weak("No matching parts");
            }
        });
    *part != old
}
fn variants(ui: &mut Ui, def: &ConnectorDef, d: &mut Item) {
    let old = d.gender();
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut d.plug, true, def.gender_labels.plug);
        ui.selectable_value(&mut d.plug, false, def.gender_labels.receptacle);
    });
    if old != d.gender() && product(def.id, old).is_some_and(|prod| prod.housing == d.mpn) {
        d.make.clear();
        d.mpn.clear();
        d.contact.clear();
    }
    if def.profiles.len() > 1 {
        egui::ComboBox::from_id_salt("profile")
            .selected_text(def.profile(&d.profile).name)
            .show_ui(ui, |ui| {
                for p in def.profiles {
                    ui.selectable_value(&mut d.profile, p.id.into(), p.name);
                }
            });
    }
}
fn reference(ui: &mut Ui, d: &mut Item) {
    if let Some(p) = product(&d.part, d.gender()) {
        crate::harness::product_details(ui, &p);
        if ui.button("Use this combination").clicked() {
            d.make = p.make.into();
            d.mpn = p.housing.into();
            d.contact = p.contact.into();
        }
    } else {
        ui.weak("Generic geometry · check part drawing");
    }
}
fn connector_settings(ui: &mut Ui, d: &mut Item) {
    ui.label("Match cavity IDs to the part. Changing the profile keeps authored labels.");
    if let Some(def) = d.definition() {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(60., 45.), Sense::hover());
            faces::thumbnail(ui, rect, def, d.gender());
            ui.strong(def.name);
        });
        variants(ui, def, d);
        reference(ui, d);
    }
    ui.collapsing("Bind a different housing", |ui| {
        egui::ComboBox::from_id_salt("housing")
            .selected_text(d.definition().map_or("Unassigned", |c| c.short_name))
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(d.part.is_empty(), "Unassigned")
                    .clicked()
                {
                    d.part.clear();
                    d.profile.clear();
                }
                for def in connectors() {
                    if ui.selectable_label(d.part == def.id, def.name).clicked() {
                        d.part = def.id.into();
                        d.profile = def.profiles[0].id.into();
                        d.plug = def.canonical_gender == Gender::Plug;
                    }
                }
            });
    });
    field(ui, "Mate ID", &mut d.mate);
    field(ui, "Contact", &mut d.contact);
    ui.checkbox(&mut d.required, "All contacts required");
    ui.checkbox(&mut d.splice, "Splice · allow shared terminal");
}
fn cable_settings(ui: &mut Ui, d: &mut Item) {
    field(ui, "Branch", &mut d.route);
    number(ui, "Run (mm)", &mut d.mm, 1_000_000);
    number(ui, "Allowance (mm)", &mut d.slack, 10_000);
    number(ui, "Gauge (AWG)", &mut d.awg, 50);
    number(ui, "Strip (mm)", &mut d.strip, 1000);
    ui.small("Zero leaves a specification unset. Use confirmed tooling dimensions.");
    ui.checkbox(&mut d.pair, "Keep as twisted pair");
    ui.checkbox(&mut d.drain, "Terminate shield at both ends");
}
impl WireEditor {
    pub(super) fn library(&mut self, ui: &mut Ui, m: &Model) {
        let s = &mut self.designer;
        let mut add = None;
        ui.horizontal_wrapped(|ui| {
            for (title, id) in [
                ("Connector", ""),
                ("Cable", "@cable"),
                ("Splice", "@splice"),
                ("Custom", "@custom"),
            ] {
                if ui
                    .selectable_label(
                        if id.is_empty() {
                            !s.part.starts_with('@')
                        } else {
                            s.part == id
                        },
                        title,
                    )
                    .clicked()
                {
                    s.part = id.into();
                    s.template = None;
                    s.designator.clear();
                }
            }
        });
        if !m.build.favorites.is_empty() {
            egui::ComboBox::from_id_salt("library_favorites")
                .selected_text("Project favorites")
                .show_ui(ui, |ui| {
                    for (key, item) in &m.build.favorites {
                        if ui.selectable_label(false, key).clicked() {
                            s.part = if item.part.is_empty() {
                                "@custom".into()
                            } else {
                                item.part.clone()
                            };
                            s.custom_pins = item.pins;
                            s.designator.clear();
                            s.template = Some(item.clone());
                        }
                    }
                });
        }
        let mut item = s.template.clone().unwrap_or_default();
        let prefix = match s.part.as_str() {
            "@cable" => {
                s.cores = s.cores.max(1);
                ui.horizontal(|ui| {
                    ui.label("Conductors");
                    ui.add(egui::DragValue::new(&mut s.cores).range(1..=128));
                });
                ui.checkbox(&mut s.shield, "Separate shield");
                ui.checkbox(&mut s.bundle, "Bundle individual wires");
                cable_settings(ui, &mut item);
                "W"
            }
            "@splice" => {
                item.splice = true;
                ui.label("One common junction. Connect each branch conductor here.");
                "S"
            }
            "@custom" => {
                s.custom_pins = s.custom_pins.max(1);
                ui.horizontal(|ui| {
                    ui.label("Pins");
                    ui.add(egui::DragValue::new(&mut s.custom_pins).range(1..=512));
                });
                item.pins = s.custom_pins;
                field(ui, "Manufacturer", &mut item.make);
                field(ui, "Part no.", &mut item.mpn);
                field(ui, "Contact", &mut item.contact);
                "J"
            }
            _ => {
                if choose(ui, &mut s.part, &mut s.query) {
                    let def = find_connector(&s.part).unwrap();
                    item = Item::physical(def, def.canonical_gender, def.profiles[0].id);
                }
                let Some(def) = find_connector(&s.part) else {
                    return;
                };
                variants(ui, def, &mut item);
                let (rect, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 155.), Sense::hover());
                faces::draw_connector(
                    ui,
                    rect,
                    def,
                    def.profile(&item.profile),
                    &faces::RenderOptions {
                        gender: item.gender(),
                        ..Default::default()
                    },
                );
                reference(ui, &mut item);
                if !item.mpn.is_empty() {
                    ui.small(format!("Selected {}", item.mpn));
                }
                "J"
            }
        };
        if s.designator.is_empty() {
            s.designator = next_name(m.editable.harness(), prefix);
        }
        field(ui, "ID", &mut s.designator);
        if ui.button("Place on canvas").clicked() {
            let cable = s.part == "@cable";
            add = Some(Change::Place {
                name: std::mem::take(&mut s.designator),
                item: item.clone(),
                cores: if cable { s.cores } else { 0 },
                shield: s.shield,
                bundle: s.bundle,
            });
            s.camera.fitted = false;
            s.tab = Tab::Design;
            s.narrow = false;
        }
        s.template = Some(item);
        if let Some(action) = add {
            self.queue(action);
        }
    }
    pub(super) fn properties(&mut self, ui: &mut Ui, m: &Model) {
        let Some(e) = self.selected else {
            ui.label("Select a block or terminal first.");
            return;
        };
        let h = m.editable.harness();
        let name = owner(h, e);
        let cable = matches!(e, Endpoint::Cable { .. });
        let d = self
            .designer
            .draft
            .get_or_insert_with(|| (name.to_owned(), m.build.items[name].clone()));
        if d.0 != name {
            *d = (name.to_owned(), m.build.items[name].clone());
        }
        let d = &mut d.1;
        ui.heading(name);
        if cable {
            cable_settings(ui, d);
        } else {
            if let Endpoint::Pin { connector, pin } = e {
                pin_role(
                    ui,
                    d,
                    &h.connectors[connector].pins[pin].id,
                    &m.report.names[&e],
                );
            }
            connector_settings(ui, d);
        }
        order_details(ui, d);
        let save = ui.button("Apply properties").clicked();
        let favorite = !cable && ui.button("Save to project favorites").clicked();
        if save || favorite {
            let mut value = d.clone();
            self.save_build(|b| {
                if favorite {
                    value.position = None;
                    value.mate.clear();
                    if let Endpoint::Connector(i) | Endpoint::Pin { connector: i, .. } = e {
                        value.pins = h.connectors[i].pins.len() as u16;
                    }
                    let key = if value.mpn.is_empty() {
                        name
                    } else {
                        &value.mpn
                    };
                    b.favorites.insert(key.into(), value);
                } else {
                    b.items.insert(name.into(), value);
                }
            });
            return;
        }
        ui.separator();
        if self.designer.confirm_remove {
            ui.label("Remove the entire isolated component?");
            if ui.button(format!("Remove {name}")).clicked() {
                self.select(None);
                self.queue(Change::Remove {
                    name: name.into(),
                    cable,
                });
            }
            if ui.button("Keep").clicked() {
                self.designer.confirm_remove = false;
            }
        } else if ui.button("Remove part…").clicked() {
            self.designer.confirm_remove = true;
        }
    }
}

fn order_details(ui: &mut Ui, d: &mut Item) {
    field(ui, "Make", &mut d.make);
    field(ui, "Part no.", &mut d.mpn);
    egui::ComboBox::from_id_salt("accessory")
        .selected_text(if d.accessory.is_empty() {
            "Add accessory"
        } else {
            &d.accessory
        })
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut d.accessory, String::new(), "None");
            for &a in ACCESSORIES {
                ui.selectable_value(&mut d.accessory, a.into(), a);
            }
        });
    if !d.accessory.is_empty() {
        field(ui, "Item", &mut d.accessory);
        d.quantity = d.quantity.max(1);
        number(ui, "Quantity", &mut d.quantity, 10000);
    }
    ui.add(
        egui::TextEdit::multiline(&mut d.note)
            .desired_rows(2)
            .hint_text("Crimp, assembly or tooling notes"),
    );
}

fn pin_role(ui: &mut Ui, d: &mut Item, id: &PinId, title: &str) {
    use clip_harness::model::PinRole::{self, *};
    let key = format!("{id:?}");
    let mut role = d.roles.get(&key).copied();
    egui::ComboBox::from_label(title)
        .selected_text(role.map_or("Profile role", PinRole::label))
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut role, None, "Profile role");
            for value in [
                PowerPos, PowerNeg, Ground, Data, DiffPos, DiffNeg, Clock, AudioHot, AudioCold,
                Control, Shield, NcKey,
            ] {
                ui.selectable_value(&mut role, Some(value), value.label());
            }
        });
    if let Some(r) = role {
        d.roles.insert(key, r);
    } else {
        d.roles.remove(&key);
    }
}
