//! Workbench adapter. Files uses the same editor with its text session.
pub mod faces;
use crate::{diagram_preview::GraphicalUpdate, text_editor_wireviz::WireEditor};
use little_clip_core::palette::AppPalette;

#[derive(Default)]
pub struct Maker(Box<WireEditor>);
impl Maker {
    pub fn busy(&self) -> bool {
        self.0.busy()
    }
    pub fn suspend(&mut self) {
        self.0.suspend();
    }
    pub fn poll(&mut self, ctx: &egui::Context, source: &str) -> Option<String> {
        match self.0.poll(ctx, source) {
            Some(GraphicalUpdate::Changed(s)) => Some(s),
            _ => None,
        }
    }
    pub fn show(&mut self, ui: &mut egui::Ui, source: &str, palette: &AppPalette) {
        self.0.design(ui, source, palette);
    }
}

/// Catalogue facts for both the bench reference and the part picker.
pub fn product_details(ui: &mut egui::Ui, p: &clip_harness::parts::Product) {
    ui.strong(format!("{}  {}", p.make, p.housing));
    ui.label(format!("Mates with {} · {}", p.mate, p.mounting));
    if !p.contact.is_empty() {
        ui.label(format!("Contact {}", p.contact));
    }
    if let Some((a, b)) = p.awg {
        ui.small(format!("Contact range {a}–{b} AWG"));
    }
    if !p.fitting.is_empty() {
        ui.small(format!("Lock {}", p.fitting));
    }
    ui.hyperlink_to("Manufacturer drawing / data", p.source);
}
