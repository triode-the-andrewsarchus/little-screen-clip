use super::{Document, Focus, Ui, WorkbenchColors, visual};
use crate::system::{
    model::{Outcome, Value},
    strip::draw_fields,
};
use egui::{Rect, RichText, vec2};

const METRICS: &[&str] = &[
    "Logical CPUs shown",
    "Cores shown",
    "Packages shown",
    "Common flags",
];

pub(super) fn strip(ui: &mut Ui, rect: Rect, doc: &Document, c: WorkbenchColors) -> bool {
    let cells = METRICS
        .iter()
        .filter_map(|&key| Some((key, doc.reading(key)?.to_owned(), c.text_primary)))
        .collect::<Vec<_>>();
    draw_fields(ui, rect, &cells, c);
    !cells.is_empty()
}

pub(super) fn inspector(ui: &mut Ui, doc: &Document, c: WorkbenchColors, focus: &mut Focus) {
    if doc.reading("Logical CPUs shown").is_none() {
        ui.label("Processor details unavailable for this kernel view.");
        return;
    }
    visual::panel(ui, c, |ui| {
        ui.heading(
            doc.reading("Processor model")
                .unwrap_or("Processor records"),
        );
        ui.horizontal_wrapped(|ui| {
            for key in ["Vendor", "Microcode", "Address sizes", "Architecture"] {
                if let Some(value) = doc.reading(key) {
                    ui.weak(key);
                    if ui.link(value).clicked() {
                        focus.query = key.into();
                    }
                }
            }
        });
        let readings = METRICS
            .iter()
            .filter_map(|&key| {
                let query = match key {
                    "Common flags" => "flags",
                    "Cores shown" | "Packages shown" => " · core ",
                    "Logical CPUs shown" => "Processor IDs",
                    _ => key,
                };
                Some((key, doc.reading(key)?, query))
            })
            .collect::<Vec<_>>();
        visual::metrics(ui, c, focus, &readings);
    });
    if let Some(flags) = doc.reading("Flags on every shown CPU") {
        ui.add_space(4.);
        visual::panel(ui, c, |ui| features(ui, doc, focus, flags));
    }
    ui.add_space(4.);
    visual::panel(ui, c, |ui| core_map(ui, doc, focus));
}

fn features(ui: &mut Ui, doc: &Document, focus: &mut Focus, flags: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.strong("Features shared by these CPUs");
        if ui.link("All flags").clicked() {
            focus.query = "flags".into();
        }
    });
    let common = flags
        .split_whitespace()
        .collect::<std::collections::BTreeSet<_>>();
    ui.horizontal_wrapped(|ui| {
        for name in [
            "sse4_2",
            "avx",
            "avx2",
            "avx512f",
            "fma",
            "amx_tile",
            "neon",
            "asimd",
            "sve",
            "sve2",
            "aes",
            "sha_ni",
            "vmx",
            "svm",
            "hypervisor",
        ] {
            if common.contains(name)
                && ui
                    .small_button(RichText::new(name).monospace())
                    .on_hover_text("Show matching processor flags")
                    .clicked()
            {
                focus.query = name.into();
            }
        }
    });
    if let Some(other) = doc.reading("Flags on some CPUs") {
        ui.weak("Varies by processor · reporting CPUs / shown CPUs");
        ui.label(other);
    }
    ui.collapsing("Full shared flag list", |ui| {
        ui.label(flags);
    });
}

fn core_map(ui: &mut Ui, doc: &Document, focus: &mut Focus) {
    if doc.reading("Cores shown").is_none() {
        ui.strong("Logical CPU IDs");
        ui.label(doc.reading("Processor IDs").unwrap_or("—"));
        ui.weak("The report does not give a package and core for every CPU.");
        return;
    }
    ui.strong("Logical CPUs by core");
    let mut packages = std::collections::BTreeMap::<_, Vec<_>>::new();
    for f in doc
        .facts
        .iter()
        .filter(|f| f.outcome == Outcome::Observed && !f.retained)
    {
        if let Some(Value::Core { package, core, ids }) = &f.semantic {
            packages.entry(*package).or_default().push((core, ids, f));
        }
    }
    let width = ui.available_width();
    let columns = (width / 125.).floor().max(1.) as usize;
    let spacing = ui.spacing().item_spacing.x;
    let size = vec2((width + spacing) / columns as f32 - spacing - 0.5, 47.);
    for (package, cores) in packages {
        ui.label(format!("Package {package}"));
        ui.horizontal_wrapped(|ui| {
            for (core, ids, f) in cores {
                let caption = format!(
                    "Core {core}\n{} {}",
                    if ids.len() == 1 { "CPU" } else { "CPUs" },
                    f.display_value()
                );
                if ui
                    .add_sized(size, egui::Button::new(&caption).wrap())
                    .on_hover_text(&caption)
                    .clicked()
                {
                    focus.query.clone_from(&f.label);
                }
            }
        });
    }
}
