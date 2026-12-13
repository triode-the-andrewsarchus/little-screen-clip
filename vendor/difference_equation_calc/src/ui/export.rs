use crate::ast::Equation;
use crate::codegen::c::{generate_c_code, generate_c_standalone_runner};
use crate::codegen::python::{generate_python_code, generate_python_standalone_runner};
use crate::codegen::rust::{generate_rust_code, generate_rust_standalone_runner};
use crate::codegen::SystemModel;
use crate::document::DocumentState;
use crate::sim::SimulationResult;
use std::sync::{Arc, Weak};

use egui::{Color32, RichText, ScrollArea, Ui};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodegenLanguage {
    C,
    Rust,
    Python,
    CsvData,
}

#[derive(Debug, Clone)]
pub struct ExportState {
    pub language: CodegenLanguage,
    pub standalone_runner: bool,
    copied_until: f64,
    source: Weak<SimulationResult>,
    output: Option<Result<String, String>>,
}

impl Default for ExportState {
    fn default() -> Self {
        Self {
            language: CodegenLanguage::C,
            standalone_runner: false,
            copied_until: 0.,
            source: Weak::new(),
            output: None,
        }
    }
}

fn generate(
    language: CodegenLanguage,
    standalone: bool,
    doc: &DocumentState,
    equations: &[Equation],
    sim: &SimulationResult,
) -> Result<String, String> {
    if language == CodegenLanguage::CsvData {
        let names = equations
            .iter()
            .map(|e| e.target_var.clone())
            .collect::<Vec<_>>();
        return Ok(sim.to_csv(&names));
    }
    let model = SystemModel::from_equations(
        equations,
        &doc.initial_conditions,
        &doc.get_parameters_map(),
    )
    .map_err(|e| e.to_string())?;
    match (language, standalone) {
        (CodegenLanguage::C, false) => generate_c_code(&model),
        (CodegenLanguage::C, true) => generate_c_standalone_runner(&model, doc.sample_count),
        (CodegenLanguage::Rust, false) => generate_rust_code(&model),
        (CodegenLanguage::Rust, true) => generate_rust_standalone_runner(&model, doc.sample_count),
        (CodegenLanguage::Python, false) => generate_python_code(&model),
        (CodegenLanguage::Python, true) => {
            generate_python_standalone_runner(&model, doc.sample_count)
        }
        (CodegenLanguage::CsvData, _) => unreachable!(),
    }
    .map_err(|e| e.to_string())
}

pub fn render_export(
    ui: &mut Ui,
    state: &mut ExportState,
    doc: &DocumentState,
    equations: &[Equation],
    sim: &Arc<SimulationResult>,
) {
    let previous = (state.language, state.standalone_runner);
    // Top Controls Bar
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Format:").strong());

        let languages = [
            (CodegenLanguage::C, "C (C99 / DSP)"),
            (CodegenLanguage::Rust, "Rust"),
            (CodegenLanguage::Python, "Python"),
            (CodegenLanguage::CsvData, "CSV Data Table"),
        ];

        for (lang, label) in languages {
            if ui.selectable_label(state.language == lang, label).clicked() {
                state.language = lang;
            }
        }

        if state.language != CodegenLanguage::CsvData {
            ui.separator();
            ui.checkbox(&mut state.standalone_runner, "Standalone Runner (main)");
        }

        ui.separator();

        // The host publishes a new simulation for each model revision.
        if previous != (state.language, state.standalone_runner)
            || state.source.as_ptr() != Arc::as_ptr(sim)
        {
            state.source = Arc::downgrade(sim);
            state.output = Some(generate(
                state.language,
                state.standalone_runner,
                doc,
                equations,
                sim,
            ));
            state.copied_until = 0.;
        }
        let now = ui.input(|i| i.time);
        if let Some(Ok(code)) = &state.output {
            if ui.button("Copy").clicked() {
                ui.ctx().copy_text(code.clone());
                state.copied_until = now + 2.;
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_secs(2));
            }
            if now < state.copied_until {
                ui.weak("Copied");
            }
        }
    });

    ui.add_space(6.0);

    // Code / Data Display Box
    let Some(code_result) = &state.output else {
        return;
    };
    match code_result {
        Ok(code) => {
            ScrollArea::both()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let mut code_str = code.as_str();
                    ui.add(
                        egui::TextEdit::multiline(&mut code_str)
                            .font(egui::TextStyle::Monospace)
                            .desired_width(f32::INFINITY)
                            .code_editor(),
                    );
                });
        }
        Err(err_msg) => {
            ui.colored_label(
                Color32::from_rgb(255, 100, 100),
                format!("Export Error: {err_msg}"),
            );
        }
    }
}
