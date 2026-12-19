//! Edit a candidate spectrum separately so incomplete text never changes a ray.
use super::super::imaging::plots::{AQUA, Chart, GOLD};
use clip_optics::fresnel::dispersion::{Curve, Medium, NOBLE_METALS, Source};
use egui::{TextEdit, Ui};

#[derive(Clone)]
struct Draft {
    applied: Option<Curve>,
    input: Source,
    result: Result<Curve, String>,
    probe: Option<f64>,
}

fn formula(medium: Medium) -> Source {
    let (n, k) = match medium {
        Medium::Dielectric => ("1.48 + 4200/nm^2", "2e-6*exp(-((nm-450)/50)^2)"),
        Medium::Opaque => ("0.45", "3*nm/550"),
        Medium::Film => ("1.36 + 5000/nm^2", "0"),
    };
    Source::Formula {
        n: n.into(),
        k: k.into(),
    }
}

fn table(medium: Medium) -> Source {
    Source::Table(
        match medium {
            Medium::Opaque => NOBLE_METALS[0].1,
            _ => "nm\tn\tk\n380\t1.53\t0\n550\t1.51\t0\n780\t1.50\t0",
        }
        .into(),
    )
}

fn caption(source: &Source) -> &'static str {
    match source {
        Source::Formula { .. } => "Formula",
        Source::Table(text) => NOBLE_METALS
            .iter()
            .find(|(_, s)| text == s)
            .map_or("Table", |v| v.0),
    }
}

fn edit(ui: &mut Ui, input: &mut Source, medium: Medium) {
    ui.horizontal_wrapped(|ui| {
        let is_table = matches!(input, Source::Table(_));
        if ui.selectable_label(!is_table, "Formula").clicked() && is_table {
            *input = formula(medium);
        }
        if ui.selectable_label(is_table, "Table").clicked() && !is_table {
            *input = table(medium);
        }
        if medium != Medium::Dielectric {
            for (name, text) in NOBLE_METALS {
                if ui
                    .small_button(name)
                    .on_hover_text("Johnson & Christy, 1972 · room temperature")
                    .clicked()
                {
                    *input = Source::Table(text.into());
                }
            }
        }
    });
    match input {
        Source::Formula { n, k } => {
            ui.weak("Use nm for wavelength. Sampled every 1 nm.");
            for (label, text) in [("n", n), ("κ", k)] {
                ui.horizontal(|ui| {
                    let name = ui.label(label);
                    ui.add(TextEdit::singleline(text).desired_width(ui.available_width()))
                        .labelled_by(name.id);
                });
            }
        }
        Source::Table(text) => {
            let name = ui.label("Paste ascending nm, n and optional κ");
            egui::ScrollArea::vertical()
                .max_height(128.)
                .show(ui, |ui| {
                    ui.add(
                        TextEdit::multiline(text)
                            .desired_rows(4)
                            .desired_width(ui.available_width())
                            .code_editor(),
                    )
                    .labelled_by(name.id);
                });
            ui.weak("Comma, tab or space columns. Linear interpolation.");
        }
    }
}

fn preview(ui: &mut Ui, c: &Curve, medium: Medium, probe: &mut Option<f64>, nm: f64) {
    let [a, b] = c.range_nm();
    if a > 380. || b < 780. {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            format!("Holding endpoint values outside {a}–{b} nm."),
        );
    }
    let (n, k): (Vec<_>, Vec<_>) = (380..=780)
        .map(|i| {
            let nm = i as f64;
            let z = c.at(nm);
            (
                z.re,
                if medium == Medium::Dielectric {
                    c.transmission(nm, 10.)
                } else {
                    z.im
                },
            )
        })
        .unzip();
    let second = if medium == Medium::Dielectric {
        "T at 10 mm"
    } else {
        "κ"
    };
    let graph = Chart {
        title: "Optical constants",
        x: "nm",
        range: [380., 780.],
        cursor: Some(probe.unwrap_or(nm)),
        lines: vec![(AQUA, "n", n), (GOLD, second, k)],
    };
    if let Some(at) = graph.draw_scrub(ui, 148.) {
        *probe = Some(at);
    }
    let at = probe.unwrap_or(nm);
    let z = c.at(at);
    ui.horizontal_wrapped(|ui| {
        ui.label(format!("{at:.1} nm   n {:.5}   κ {:.4e}", z.re, z.im));
        if probe.is_some() && ui.small_button("Follow λ").clicked() {
            *probe = None;
        }
    });
    if medium == Medium::Dielectric {
        ui.weak("Real refraction with weak bulk loss. Tint multiplies transmission separately.");
    }
}

impl Draft {
    fn new(applied: Option<Curve>, medium: Medium) -> Self {
        let input = applied
            .as_ref()
            .map_or_else(|| formula(medium), |v| v.source().clone());
        let result = Curve::new(input.clone());
        Self {
            applied,
            input,
            result,
            probe: None,
        }
    }

    fn show(&mut self, ui: &mut Ui, medium: Medium, nm: f64) {
        let old = self.input.clone();
        edit(ui, &mut self.input, medium);
        if self.input != old {
            self.result = Curve::new(self.input.clone());
        }
        let candidate = self
            .result
            .as_ref()
            .map_err(Clone::clone)
            .and_then(|c| c.check(medium).map(|()| c));
        match candidate {
            Ok(c) => {
                preview(ui, c, medium, &mut self.probe, nm);
                if ui
                    .add_enabled(
                        self.applied.as_ref() != Some(c),
                        egui::Button::new("Apply spectrum"),
                    )
                    .clicked()
                {
                    self.applied = Some(c.clone());
                }
            }
            Err(e) => {
                ui.colored_label(ui.visuals().warn_fg_color, e);
            }
        }
        if self.applied.is_some() {
            let reset = match medium {
                Medium::Dielectric => "Return to glass selector",
                Medium::Opaque => "Return to three samples",
                Medium::Film => "Return to constant layer",
            };
            if ui.button(reset).clicked() {
                self.applied = None;
            }
        }
    }
}

pub(in super::super) fn constants(ui: &mut Ui, medium: Medium, slot: &mut Option<Curve>, nm: f64) {
    let label = slot.as_ref().map_or_else(
        || "Optical constants".to_owned(),
        |c| format!("Optical constants · {}", caption(c.source())),
    );
    egui::CollapsingHeader::new(label)
        .id_salt("nk")
        .show(ui, |ui| {
            let id = ui.make_persistent_id("spectral-draft");
            let mut draft = ui
                .data(|d| d.get_temp::<Draft>(id))
                .filter(|d| d.applied == *slot)
                .unwrap_or_else(|| Draft::new(slot.clone(), medium));
            draft.show(ui, medium, nm);
            *slot = draft.applied.clone();
            ui.data_mut(|d| d.insert_temp(id, draft));
        });
}
