//! Bounded document and patch parsers used by Files. Source admission,
//! shared media primitives and cheap file classification stay in core.
pub mod archive_preview;
pub mod audacity;
pub mod bases;
pub mod calendar;
pub mod canvas;
pub mod cartridge;
pub mod character_card;
pub use character_card::png_text_field;
pub mod ebook;
pub mod email;
pub mod gcode;
pub mod html_preview;
pub mod inspection;
pub mod jupyter;
pub mod license;
pub mod reference;
pub mod vcv;
pub mod workflow;

// Permit a standard external doctype without resolving it. Preflight rejects
// custom entities and bounds tree depth before materializing the document.
fn xml(bytes: &[u8]) -> Result<roxmltree::Document<'_>, String> {
    little_clip_core::xml_content::validate(bytes, 100_000, 128)?;
    let text = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
    roxmltree::Document::parse_with_options(
        text,
        roxmltree::ParsingOptions {
            allow_dtd: true,
            nodes_limit: 100_000,
            ..Default::default()
        },
    )
    .map_err(|e| format!("Invalid XML: {e}"))
}
