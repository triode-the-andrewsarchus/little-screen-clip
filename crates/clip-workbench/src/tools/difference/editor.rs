use super::*;
use difference_equation_calc::{
    ast::{Expr, ExprKind, Span},
    document::{ClampingMode, DocumentState, EquationDoc, ParameterDoc},
    parser::parse_equation_str,
    ui::waveforms::TRACE_COLORS,
};
use egui::{Slider, TextEdit};

impl Difference {
    pub(super) fn editor(&mut self, ui: &mut Ui, palette: &AppPalette) {
        let editor_width = ui.available_width();
        ui.horizontal(|ui| {
            ui.strong("Equations");
            let rows = &mut self.doc.state.equations;
            if ui
                .add_enabled(rows.len() < 128, egui::Button::new("+ Add").small())
                .clicked()
            {
                let id = rows.iter().map(|r| r.id).max().unwrap_or(0) + 1;
                rows.push(EquationDoc {
                    id,
                    source: String::new(),
                    color_idx: rows.len(),
                });
            }
            ui.weak("Syntax").on_hover_text(concat!(
                "x[n+1] = r * x[n] * (1 - x[n])\n",
                "Use x[n-1] for delays and cond(test, yes, no) for branches.\n",
                "Same-step references are evaluated in dependency order."
            ));
        });
        let s = &mut self.doc.state;
        let mut remove = None;
        for (i, row) in s.equations.iter_mut().enumerate() {
            ui.push_id(row.id, |ui| {
                ui.horizontal_top(|ui| {
                    let (rect, _) = ui.allocate_exact_size(
                        egui::vec2(4., ui.spacing().interact_size.y),
                        egui::Sense::hover(),
                    );
                    let field = ui.add(
                        TextEdit::multiline(&mut row.source)
                            .desired_rows(1)
                            .font(egui::TextStyle::Monospace)
                            .desired_width((ui.available_width() - 45.).max(80.))
                            .hint_text("x[n+1] = …")
                            .char_limit(8192),
                    );
                    ui.painter().rect_filled(
                        egui::Rect::from_x_y_ranges(rect.x_range(), field.rect.y_range()),
                        2.,
                        crate::tools::view::trace_color(
                            ui,
                            TRACE_COLORS[row.color_idx % TRACE_COLORS.len()],
                        ),
                    );
                    ui.menu_button("…", |ui| {
                        constants(ui, &mut row.source, &mut s.parameters);
                        if ui.button("Remove equation").clicked() {
                            remove = Some(i);
                            ui.close();
                        }
                    })
                    .response
                    .on_hover_text("Adjust constants, create parameters or remove this equation");
                });
            });
        }
        if let Some(i) = remove {
            s.equations.remove(i);
        }
        ui.add_space(6.);
        ui.strong("Initial values");
        ui.horizontal_wrapped(|ui| {
            for row in &s.equations {
                let name = row
                    .source
                    .split(['[', '='])
                    .next()
                    .unwrap_or_default()
                    .trim();
                if name.is_empty() || name.len() > 48 {
                    continue;
                }
                let mut value = s.initial_conditions.get(name).copied().unwrap_or_default();
                if ui
                    .add(
                        DragValue::new(&mut value)
                            .prefix(format!("{name}₀  "))
                            .speed(0.01),
                    )
                    .changed()
                {
                    s.initial_conditions.insert(name.into(), value);
                }
            }
        });
        ui.separator();
        parameters(ui, s, &mut self.parameter, palette, editor_width);
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.label("Display limit");
            ui.selectable_value(&mut s.clamping_mode, ClampingMode::None, "Auto");
            ui.selectable_value(&mut s.clamping_mode, ClampingMode::Unit, "±1");
            let custom = matches!(s.clamping_mode, ClampingMode::Custom(_));
            if ui.selectable_label(custom, "Custom").clicked() && !custom {
                s.clamping_mode = ClampingMode::Custom(2.);
            }
            if let ClampingMode::Custom(v) = &mut s.clamping_mode {
                ui.add(DragValue::new(v).range(0.0001..=1e12).speed(0.01));
            }
        });
    }

    pub(super) fn refresh_project(&mut self) {
        match serde_json::to_value(&self.doc.state).and_then(|mut v| {
            v["sample_rate"] = self.rate.into();
            v["timed_axes"] = self.timed.into();
            serde_json::to_string_pretty(&v)
        }) {
            Ok(json) => {
                self.json = json;
                self.json_edited = false;
                self.import_error = None;
            }
            Err(err) => self.import_error = Some(err.to_string()),
        }
    }

    pub(super) fn project(&mut self, ui: &mut Ui) {
        self.project_files(ui);
        ui.horizontal_wrapped(|ui| {
            if ui.button("Copy JSON").clicked() {
                ui.ctx().copy_text(self.json.clone());
            }
            if ui.button("Load project").clicked() {
                match import(&self.json) {
                    Ok(state) => {
                        self.install_project(state, &self.json.clone());
                        self.page = Page::Equations;
                        self.json_edited = false;
                        self.import_error = None;
                    }
                    Err(e) => self.import_error = Some(e),
                }
            }
            if self.json_edited {
                if ui.button("Discard edits").clicked() {
                    self.refresh_project();
                }
                ui.weak("Draft · Load to replace the current equations.");
            } else {
                ui.weak("Paste a project here and load it to replace the current equations.");
            }
        });
        if let Some(e) = &self.import_error {
            ui.colored_label(ui.visuals().error_fg_color, e);
        }
        ScrollArea::both()
            .id_salt("project_json")
            .min_scrolled_height(0.)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if ui
                    .add(
                        TextEdit::multiline(&mut self.json)
                            .code_editor()
                            .desired_width(f32::INFINITY)
                            .char_limit(524288),
                    )
                    .changed()
                {
                    self.json_edited = true;
                    self.import_error = None;
                }
            });
    }
}

pub(super) fn import(text: &str) -> Result<DocumentState, String> {
    let mut s: DocumentState = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if !(10..=16384).contains(&s.sample_count)
        || s.equations.len() > 128
        || s.parameters.len() > 128
        || s.sweep_config.steps > 512
    {
        return Err("Use 10–16,384 samples, up to 128 equations and parameters, and at most 512 sweep steps.".into());
    }
    if s.parameters.iter().any(|p| p.min >= p.max || p.step <= 0.)
        || s.selection
            .is_some_and(|(a, b)| a > b || b >= s.sample_count)
    {
        return Err("Check the selection and parameter ranges.".into());
    }
    for (i, row) in s.equations.iter_mut().enumerate() {
        row.id = i as u64 + 1;
    }
    Ok(s)
}

fn parameters(
    ui: &mut Ui,
    s: &mut DocumentState,
    name: &mut String,
    palette: &AppPalette,
    editor_width: f32,
) {
    ui.strong("Parameters");
    // Base every row on the original panel width. A long equation or
    // parameter name must not push the value and range controls offscreen.
    let label_width = 60.;
    let track_width = (editor_width - label_width - 165.).clamp(48., 170.);
    let mut remove = None;
    for (i, p) in s.parameters.iter_mut().enumerate() {
        ui.push_id(i, |ui| {
            ui.horizontal(|ui| {
                ui.add_sized(
                    [label_width, ui.spacing().interact_size.y],
                    egui::Label::new(egui::RichText::new(&p.name).monospace()).truncate(),
                )
                .on_hover_text(&p.name);
                ui.spacing_mut().slider_width = track_width;
                // The default slider rounds to the step even on an idle frame.
                // Keep generated coefficients exact until the user edits them.
                ui.add(
                    Slider::new(&mut p.value, p.min..=p.max)
                        .clamping(egui::SliderClamping::Edits)
                        .step_by(p.step),
                )
                .on_hover_text(p.value.to_string());
                ui.menu_button("Range", |ui| {
                    let max_step = (p.max - p.min).min(1e10);
                    p.step = p.step.min(max_step);
                    ui.label("Minimum");
                    ui.add(
                        DragValue::new(&mut p.min)
                            .range(f64::MIN..=p.max - p.step)
                            .speed(p.step),
                    );
                    ui.label("Maximum");
                    ui.add(
                        DragValue::new(&mut p.max)
                            .range(p.min + p.step..=f64::MAX)
                            .speed(p.step),
                    );
                    ui.label("Step");
                    ui.add(
                        DragValue::new(&mut p.step)
                            .range(1e-10_f64.min(max_step)..=max_step)
                            .speed(0.001),
                    );
                    p.value = p.value.clamp(p.min, p.max);
                    if ui.button("Remove parameter").clicked() {
                        remove = Some(i);
                        ui.close();
                    }
                });
            });
        });
    }
    if let Some(i) = remove {
        s.parameters.remove(i);
    }
    ui.horizontal(|ui| {
        let edit = ui.add(
            TextEdit::singleline(name)
                .hint_text("Parameter name")
                .char_limit(32)
                .desired_width(160.),
        );
        let valid = s.parameters.len() < 128
            && name.starts_with(|c: char| c.is_ascii_alphabetic())
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            && !s.parameters.iter().any(|p| p.name == *name)
            && !matches!(name.as_str(), "n" | "pi" | "tau" | "e" | "PI" | "TAU" | "E");
        if ui
            .add_enabled(
                valid,
                clip_ui::buttons::ButtonRole::Secondary.button("Add", palette),
            )
            .clicked()
            || valid && edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
        {
            s.parameters.push(ParameterDoc {
                name: std::mem::take(name),
                value: 1.,
                min: 0.,
                max: 4.,
                step: 0.001,
            });
        }
    });
    if !s
        .parameters
        .iter()
        .any(|p| p.name == s.sweep_config.parameter_name)
        && let Some(p) = s.parameters.first()
    {
        s.sweep_config.parameter_name = p.name.clone();
        s.sweep_config.min_val = p.min;
        s.sweep_config.max_val = p.max;
    }
}

// Use the parsed ranges so delays and digits in identifiers stay intact.
fn literals(expr: &Expr, out: &mut Vec<(Span, f64)>) {
    match &expr.kind {
        ExprKind::Literal(v) => out.push((expr.span, *v)),
        ExprKind::Binary { left, right, .. } => {
            literals(left, out);
            literals(right, out);
        }
        ExprKind::Unary { expr, .. } => literals(expr, out),
        ExprKind::Call { args, .. } => args.iter().for_each(|a| literals(a, out)),
        ExprKind::Cond {
            condition,
            true_val,
            false_val,
        } => {
            for node in [condition, true_val, false_val] {
                literals(node, out);
            }
        }
        _ => {}
    }
}

fn constants(ui: &mut Ui, source: &mut String, params: &mut Vec<ParameterDoc>) {
    let Ok(eq) = parse_equation_str(source) else {
        return;
    };
    let mut numbers = vec![];
    literals(&eq.rhs, &mut numbers);
    if numbers.is_empty() {
        return;
    }
    ui.strong("Constants");
    let mut replacement = None;
    ScrollArea::vertical().max_height(250.).show(ui, |ui| {
        for (span, mut v) in numbers {
            ui.horizontal(|ui| {
                let step = (v.abs() * 0.01).max(0.001);
                if ui
                    .add(DragValue::new(&mut v).speed(step).range(0.0..=f64::MAX))
                    .changed()
                {
                    replacement = Some((span, v.to_string()));
                }
                if ui
                    .add_enabled(params.len() < 128, egui::Button::new("Make parameter"))
                    .clicked()
                {
                    let mut i = 1;
                    while params.iter().any(|p| p.name == format!("p{i}")) {
                        i += 1;
                    }
                    let name = format!("p{i}");
                    let limit = (v.abs() * 2.).max(1.);
                    params.push(ParameterDoc {
                        name: name.clone(),
                        value: v,
                        min: -limit,
                        max: limit,
                        step,
                    });
                    replacement = Some((span, name));
                    ui.close();
                }
            });
        }
    });
    if let Some((span, text)) = replacement {
        source.replace_range(span.start..span.end, &text);
    }
    ui.separator();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn displaying_filter_parameters_preserves_exact_coefficients() {
        let mut calc = Difference::default();
        calc.apply_filter();
        let before = calc.doc.state.get_parameters_map();
        let palette = crate::ui_appearance::palette(crate::WorkbenchAppearance::Dark);
        let _ = clip_ui::test_support::run_frame(
            &egui::Context::default(),
            egui::RawInput::default(),
            |ctx| {
                ctx.root_ui(|ui| calc.editor(ui, &palette));
            },
        );
        assert_eq!(before, calc.doc.state.get_parameters_map());
    }
    #[test]
    fn constants_exclude_delays_and_variable_digits() {
        let src = "y2[n+1] = 0.25*x[n-3] + sin(2.5*n)";
        let mut nums = vec![];
        literals(&parse_equation_str(src).unwrap().rhs, &mut nums);
        assert_eq!(
            nums.iter()
                .map(|(r, _)| &src[r.start..r.end])
                .collect::<Vec<_>>(),
            ["0.25", "2.5"]
        );
    }
    #[test]
    fn presets_round_trip_and_out_of_bounds_selections_are_rejected() {
        for p in ALL_PRESETS {
            let s = (p.state_builder)();
            let json = serde_json::to_string(&s).unwrap();
            let loaded = import(&json).unwrap_or_else(|e| panic!("{} {e}", p.name));
            assert_eq!(loaded.equations.len(), s.equations.len());
        }
        let mut s = DocumentState::default();
        s.selection = Some((0, s.sample_count));
        assert!(import(&serde_json::to_string(&s).unwrap()).is_err());
    }
}
