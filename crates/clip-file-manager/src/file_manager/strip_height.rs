//! Strip height tiers and side-by-side card packing for List view rows.
use little_clip_core::{catalog_metadata::CatalogEntryStatus, diagram::Format as DiagramFormat};

pub(super) const STANDARD_HEIGHT: f32 = super::VIDEO_ROW_HEIGHT;
pub(super) const CARD_GAP: f32 = 8.0;
pub(super) const CARD_MIN_WIDTH: f32 = 220.0;
pub(super) const MAX_SIDE_BY_SIDE: usize = 3;
pub(super) const MIN_PACKED_UNITS: u8 = 4;
pub(super) const MAX_PACKED_UNITS: u8 = 6;
const TALL_NARROW_MAX_ASPECT: f32 = 0.72;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum StripHeight {
    #[default]
    Standard,
    Double,
    Triple,
    Quadruple,
}

impl StripHeight {
    pub(super) const fn multiplier(self) -> f32 {
        match self {
            Self::Standard => 1.0,
            Self::Double => 2.0,
            Self::Triple => 3.0,
            Self::Quadruple => 4.0,
        }
    }

    pub(super) const fn pixels(self) -> f32 {
        STANDARD_HEIGHT * self.multiplier()
    }

    pub(super) const fn for_diagram(format: DiagramFormat) -> Self {
        match format {
            DiagramFormat::Mermaid
            | DiagramFormat::Graphviz
            | DiagramFormat::D2
            | DiagramFormat::Bpmn
            | DiagramFormat::Excalidraw
            | DiagramFormat::Drawio
            | DiagramFormat::Plantuml
            | DiagramFormat::Structurizr
            | DiagramFormat::Wireviz
            | DiagramFormat::Tikz
            | DiagramFormat::Umlet
            | DiagramFormat::Seqdiag
            | DiagramFormat::Actdiag
            | DiagramFormat::Rackdiag => Self::Triple,
            DiagramFormat::Pikchr
            | DiagramFormat::Svgbob
            | DiagramFormat::Lini
            | DiagramFormat::Nomnoml
            | DiagramFormat::Dbml
            | DiagramFormat::Erd
            | DiagramFormat::Goat
            | DiagramFormat::Ditaa
            | DiagramFormat::Vega
            | DiagramFormat::VegaLite
            | DiagramFormat::Blockdiag
            | DiagramFormat::Nwdiag
            | DiagramFormat::Packetdiag
            | DiagramFormat::Bytefield
            | DiagramFormat::Symbolator => Self::Double,
            DiagramFormat::Wavedrom | DiagramFormat::Math | DiagramFormat::MathInline => {
                Self::Standard
            }
        }
    }
}

pub(super) const fn is_inherently_tall_narrow(format: DiagramFormat) -> bool {
    matches!(
        format,
        DiagramFormat::Rackdiag | DiagramFormat::Seqdiag | DiagramFormat::Actdiag
    )
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct StripProfile {
    pub(super) height: StripHeight,
    pub(super) tall_narrow_format: Option<DiagramFormat>,
}

impl StripProfile {
    pub(super) const STANDARD: Self = Self {
        height: StripHeight::Standard,
        tall_narrow_format: None,
    };

    pub(super) fn from_path_hint(entry: &super::filesystem::Entry) -> Self {
        if entry
            .catalog_status
            .and_then(CatalogEntryStatus::special_kind)
            .is_some()
        {
            return Self::STANDARD;
        }
        if entry.is_minecraft() {
            return Self {
                height: StripHeight::Quadruple,
                tall_narrow_format: None,
            };
        }
        if entry.document_format() == Some(super::document_format::Format::JsonCanvas) {
            return Self {
                height: StripHeight::Triple,
                tall_narrow_format: None,
            };
        }
        if entry.document_format() == Some(super::document_format::Format::Flowgraph) {
            return Self {
                height: StripHeight::Double,
                tall_narrow_format: None,
            };
        }
        if entry.regular_file
            && let Some(format) = DiagramFormat::from_path(&entry.path)
        {
            return Self {
                height: StripHeight::for_diagram(format),
                tall_narrow_format: is_inherently_tall_narrow(format).then_some(format),
            };
        }
        Self::STANDARD
    }

    pub(super) fn from_text_path_hint(path: &std::path::Path) -> Self {
        if let Some(format) = DiagramFormat::from_path(path) {
            return Self {
                height: StripHeight::for_diagram(format),
                tall_narrow_format: is_inherently_tall_narrow(format).then_some(format),
            };
        }
        Self::STANDARD
    }

    pub(super) fn from_ready(ready: &super::shelf::preview::Ready) -> Self {
        if ready.data.rendered_diagram
            && let Some(diagram) = ready
                .data
                .document
                .as_ref()
                .and_then(|document| document.diagram.as_ref())
        {
            if matches!(
                diagram.format,
                DiagramFormat::Wavedrom | DiagramFormat::Math | DiagramFormat::MathInline
            ) {
                return Self::STANDARD;
            }
            let tall_narrow = match ready
                .texture
                .as_ref()
                .map(|texture| texture.resolution_vec2())
            {
                Some(size) if size.x > 0.0 && size.y > 0.0 => {
                    (size.x / size.y) <= TALL_NARROW_MAX_ASPECT
                }
                _ => is_inherently_tall_narrow(diagram.format),
            };
            let height = if tall_narrow {
                StripHeight::Triple
            } else {
                StripHeight::for_diagram(diagram.format)
            };
            return Self {
                height,
                tall_narrow_format: tall_narrow.then_some(diagram.format),
            };
        }
        if ready
            .data
            .document
            .as_ref()
            .is_some_and(|document| document.workflow.is_some())
        {
            return Self {
                height: StripHeight::Double,
                tall_narrow_format: None,
            };
        }
        Self::STANDARD
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ListLayoutMetrics {
    pub(super) max_side_by_side: usize,
    pub(super) packed_units: u8,
}

impl Default for ListLayoutMetrics {
    fn default() -> Self {
        Self {
            max_side_by_side: MAX_SIDE_BY_SIDE,
            packed_units: MIN_PACKED_UNITS,
        }
    }
}

impl ListLayoutMetrics {
    pub(super) fn from_viewport(size: egui::Vec2, grouped: bool) -> Self {
        let usable_w = (size.x - 16.0).max(0.0);
        let max_side_by_side = ((usable_w + CARD_GAP) / (CARD_MIN_WIDTH + CARD_GAP))
            .floor()
            .clamp(1.0, MAX_SIDE_BY_SIDE as f32) as usize;
        let pinned = if grouped {
            super::ui::GROUP_HEADER_HEIGHT
        } else {
            0.0
        };
        let usable_h = (size.y - pinned).max(0.0);
        let packed_units = (usable_h / STANDARD_HEIGHT)
            .floor()
            .clamp(MIN_PACKED_UNITS as f32, MAX_PACKED_UNITS as f32)
            as u8;
        Self {
            max_side_by_side,
            packed_units,
        }
    }

    pub(super) fn packed_height(self) -> f32 {
        f32::from(self.packed_units) * STANDARD_HEIGHT
    }
}

pub(super) fn pack_run(len: usize, max_cols: usize) -> Vec<usize> {
    let max_cols = max_cols.min(MAX_SIDE_BY_SIDE);
    if len <= 1 || max_cols <= 1 {
        return vec![1; len];
    }
    let mut chunks = Vec::new();
    let mut rem = len;
    if max_cols == 2 {
        while rem > 0 {
            let take = rem.min(2);
            chunks.push(take);
            rem -= take;
        }
        return chunks;
    }
    while rem > 0 {
        let take = if rem == 4 { 2 } else { rem.min(3) };
        chunks.push(take);
        rem -= take;
    }
    chunks
}

pub(super) const INLINE_MASONRY_PAD: f32 = 6.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ListRow {
    pub(super) entries: std::ops::Range<usize>,
    pub(super) group: Option<super::sorting::Category>,
    pub(super) side_by_side: bool,
    pub(super) masonry: bool,
}

impl ListRow {
    /// Distance from the start of this row to its first entry.
    pub(super) fn content_offset(&self) -> f32 {
        let heading = self.group.map_or(0.0, |_| super::ui::GROUP_HEADER_HEIGHT);
        heading
            + if self.masonry {
                INLINE_MASONRY_PAD
            } else {
                0.0
            }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_manager::{
        filesystem::Entry, media::PreviewData, shelf::preview::Ready, text_strip,
    };
    use crate::icons::Icon;
    use little_clip_core::{
        catalog_metadata::{CatalogEntryStatus, CatalogSpecialKind},
        diagram::Format as DiagramFormat,
    };
    use std::{path::PathBuf, sync::atomic::AtomicBool};

    fn entry(name: &str, directory: bool) -> Entry {
        Entry {
            path: PathBuf::from(format!("/tmp/{name}")),
            name: name.into(),
            directory,
            minecraft_world: None,
            regular_file: !directory,
            system: None,
            typescript: false,
            recognized_format: None,
            symlink: false,
            hidden: false,
            size: "1 B".into(),
            size_bytes: 1,
            modified: String::new(),
            modified_time: None,
            created_time: None,
            warning: None,
            catalog_status: None,
            revision: 1,
            identity: None,
        }
    }

    fn ready_from_file(
        name: &str,
        contents: &str,
        rendered_diagram: bool,
        size: [usize; 2],
    ) -> Ready {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        std::fs::write(&path, contents).unwrap();
        let doc = text_strip::load(&path, &AtomicBool::new(false)).unwrap();
        let mut data = PreviewData::new(String::new(), doc.language.clone(), Icon::Text);
        data.rendered_diagram = rendered_diagram;
        data.document = Some(doc);
        let mut ready = Ready::new(data);
        if rendered_diagram && size[0] > 0 && size[1] > 0 {
            let ctx = egui::Context::default();
            let image = egui::ColorImage::filled(size, egui::Color32::WHITE);
            ready.texture = Some(ctx.load_texture("diagram", image, Default::default()));
        }
        ready
    }

    #[test]
    fn strip_height_pixels_and_diagram_tiers_match_spec() {
        assert_eq!(StripHeight::Standard.pixels(), 108.0);
        assert_eq!(StripHeight::Double.pixels(), 216.0);
        assert_eq!(StripHeight::Triple.pixels(), 324.0);
        assert_eq!(StripHeight::Quadruple.pixels(), 432.0);

        for format in [
            DiagramFormat::Rackdiag,
            DiagramFormat::Mermaid,
            DiagramFormat::Graphviz,
            DiagramFormat::D2,
            DiagramFormat::Bpmn,
            DiagramFormat::Excalidraw,
            DiagramFormat::Drawio,
            DiagramFormat::Plantuml,
            DiagramFormat::Structurizr,
            DiagramFormat::Wireviz,
            DiagramFormat::Tikz,
            DiagramFormat::Umlet,
            DiagramFormat::Seqdiag,
            DiagramFormat::Actdiag,
        ] {
            assert_eq!(StripHeight::for_diagram(format), StripHeight::Triple);
        }

        for format in [
            DiagramFormat::Pikchr,
            DiagramFormat::Svgbob,
            DiagramFormat::Lini,
            DiagramFormat::Nomnoml,
            DiagramFormat::Dbml,
            DiagramFormat::Erd,
            DiagramFormat::Goat,
            DiagramFormat::Ditaa,
            DiagramFormat::Vega,
            DiagramFormat::VegaLite,
            DiagramFormat::Blockdiag,
            DiagramFormat::Nwdiag,
            DiagramFormat::Packetdiag,
            DiagramFormat::Bytefield,
            DiagramFormat::Symbolator,
        ] {
            assert_eq!(StripHeight::for_diagram(format), StripHeight::Double);
        }

        for format in [
            DiagramFormat::Wavedrom,
            DiagramFormat::Math,
            DiagramFormat::MathInline,
        ] {
            assert_eq!(StripHeight::for_diagram(format), StripHeight::Standard);
        }
    }

    #[test]
    fn path_hint_profiles_classify_minecraft_diagrams_canvas_and_flowgraphs() {
        let mut world = entry("world", true);
        world.minecraft_world = Some(42);
        assert_eq!(
            StripProfile::from_path_hint(&world),
            StripProfile {
                height: StripHeight::Quadruple,
                tall_narrow_format: None,
            }
        );

        assert_eq!(
            StripProfile::from_path_hint(&entry("level.dat", false)).height,
            StripHeight::Quadruple
        );
        assert_eq!(
            StripProfile::from_path_hint(&entry("r.0.0.mca", false)).height,
            StripHeight::Quadruple
        );
        assert_eq!(
            StripProfile::from_path_hint(&entry("board.canvas", false)),
            StripProfile {
                height: StripHeight::Triple,
                tall_narrow_format: None,
            }
        );
        assert_eq!(
            StripProfile::from_path_hint(&entry("flow.grc", false)),
            StripProfile {
                height: StripHeight::Double,
                tall_narrow_format: None,
            }
        );
        assert_eq!(
            StripProfile::from_path_hint(&entry("rack.rackdiag", false)),
            StripProfile {
                height: StripHeight::Triple,
                tall_narrow_format: Some(DiagramFormat::Rackdiag),
            }
        );
        assert_eq!(
            StripProfile::from_path_hint(&entry("arch.mermaid", false)),
            StripProfile {
                height: StripHeight::Triple,
                tall_narrow_format: None,
            }
        );
        assert_eq!(
            StripProfile::from_path_hint(&entry("chart.vl.json", false)),
            StripProfile {
                height: StripHeight::Double,
                tall_narrow_format: None,
            }
        );

        let mut special = entry("pipe.mermaid", false);
        special.catalog_status = Some(CatalogEntryStatus::MetadataOnly(CatalogSpecialKind::Fifo));
        assert_eq!(
            StripProfile::from_path_hint(&special),
            StripProfile::STANDARD
        );
    }

    #[test]
    fn ready_profiles_handle_aspect_ratios_fallbacks_and_workflows() {
        let tall = ready_from_file("sample.pikchr", "box \"A\"\n", true, [200, 400]);
        assert_eq!(
            StripProfile::from_ready(&tall),
            StripProfile {
                height: StripHeight::Triple,
                tall_narrow_format: Some(DiagramFormat::Pikchr),
            }
        );

        let wide = ready_from_file("sample.pikchr", "box \"A\"\n", true, [600, 300]);
        assert_eq!(
            StripProfile::from_ready(&wide),
            StripProfile {
                height: StripHeight::Double,
                tall_narrow_format: None,
            }
        );

        let wide_timing = ready_from_file(
            "sample.wavedrom",
            r#"{"signal":[{"name":"clk","wave":"p.."}]}"#,
            true,
            [200, 400],
        );
        assert_eq!(
            StripProfile::from_ready(&wide_timing),
            StripProfile::STANDARD
        );

        let failed = ready_from_file("sample.mermaid", "graph TD\nA-->B\n", false, [0, 0]);
        assert_eq!(StripProfile::from_ready(&failed), StripProfile::STANDARD);

        let workflow = ready_from_file(
            "workflow.json",
            r#"{"nodes":[{"id":1,"type":"KSampler","pos":[0,0]},{"id":2,"type":"SaveImage","pos":[240,0]}],"links":[[1,1,0,2,0,"LATENT"]]}"#,
            false,
            [0, 0],
        );
        assert!(workflow.data.document.as_ref().unwrap().workflow.is_some());
        assert_eq!(
            StripProfile::from_ready(&workflow),
            StripProfile {
                height: StripHeight::Double,
                tall_narrow_format: None,
            }
        );
    }

    #[test]
    fn layout_metrics_and_pack_run_adapt_to_viewport() {
        let narrow = ListLayoutMetrics::from_viewport(egui::vec2(400.0, 350.0), false);
        assert_eq!(narrow.max_side_by_side, 1);
        assert_eq!(narrow.packed_units, 4);
        assert_eq!(narrow.packed_height(), 432.0);

        let medium = ListLayoutMetrics::from_viewport(egui::vec2(520.0, 560.0), false);
        assert_eq!(medium.max_side_by_side, 2);
        assert_eq!(medium.packed_units, 5);
        assert_eq!(medium.packed_height(), 540.0);

        let wide_grouped = ListLayoutMetrics::from_viewport(egui::vec2(900.0, 720.0), true);
        assert_eq!(wide_grouped.max_side_by_side, 3);
        assert_eq!(wide_grouped.packed_units, 6);
        assert_eq!(wide_grouped.packed_height(), 648.0);

        assert_eq!(pack_run(1, 3), vec![1]);
        assert_eq!(pack_run(2, 3), vec![2]);
        assert_eq!(pack_run(3, 3), vec![3]);
        assert_eq!(pack_run(4, 3), vec![2, 2]);
        assert_eq!(pack_run(5, 3), vec![3, 2]);
        assert_eq!(pack_run(6, 3), vec![3, 3]);
        assert_eq!(pack_run(7, 3), vec![3, 2, 2]);
        assert_eq!(pack_run(8, 3), vec![3, 3, 2]);
        assert_eq!(pack_run(5, 2), vec![2, 2, 1]);
        assert_eq!(pack_run(3, 1), vec![1, 1, 1]);
    }
}
