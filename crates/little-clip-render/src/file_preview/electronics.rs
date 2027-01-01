//! Passive previews of content-identified design imports.

use super::{Preview, Summary};
use little_clip_core::eda::{self, CompanionScope, Document};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

#[cfg(test)]
mod tests;

pub(super) fn candidate(path: &Path) -> bool {
    // The ordinary EDA route already handles SPICE and Micro-Cap .cir files.
    eda::EdaFormat::extension_hint(path).is_none() && eda::import_candidate(path)
}

pub(super) fn load(path: &Path, cancel: &AtomicBool) -> Option<Preview> {
    // Several imports share extensions with generic text, archives and LTspice.
    if !eda::is_import_path(path, cancel) {
        return None;
    }
    let document = eda::read_document_scoped(path, CompanionScope::SourceOnly, cancel).ok()?;
    let is_index = match &document {
        Document::Drawing(drawing) => drawing.units == "rows",
        Document::SpiceNetlist(netlist) => netlist.no_circuit_reason().is_some(),
        _ => false,
    };
    if !is_index && let Ok(image) = document.render_thumbnail([320, 220], cancel) {
        return Some(Preview::thumbnail(image));
    }
    if cancel.load(Ordering::Relaxed) {
        return None;
    }

    let summary = match &document {
        Document::Drawing(drawing) => {
            let mut summary = Summary::new(drawing.name, &drawing.title);
            for (label, value) in drawing.details.iter().take(6) {
                summary.row(label, value);
            }
            if drawing.details.is_empty() {
                summary.row("Drawing", drawing.summary_line());
            }
            summary
        }
        Document::SpiceNetlist(netlist) => {
            let mut summary = Summary::new(document.format().label(), &netlist.title);
            summary.row("Elements", netlist.component_count.to_string());
            summary.row("Nodes", netlist.node_count.to_string());
            summary.row("Subcircuits", netlist.subcircuits.len().to_string());
            summary.row("Models", netlist.models.len().to_string());
            if let Some(model) = netlist.models.first() {
                summary.row("First model", &model.name);
            }
            if let Some(analysis) = netlist.analyses.first() {
                summary.row("Analysis", analysis);
            }
            summary
        }
        _ => {
            let details = document.strip_summary();
            let mut summary = Summary::new(details.format.label(), details.headline);
            summary.row("Design", details.specs);
            summary
        }
    };
    Some(Preview::Summary(summary))
}
