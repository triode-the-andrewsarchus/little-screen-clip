//! KiCad interactive viewer panels for `.kicad_pcb`, `.kicad_sch`, `.kicad_mod`,
//! `.kicad_sym`, `.gbrjob`, and `.kicad_pro`.

use super::{CompanionLink, ViewerState};
use egui::{Color32, Ui, vec2};
use little_clip_core::eda::kicad::{
    GerberJobDocument, KicadFootprintDocument, KicadPcbDocument, KicadProjectDocument,
    KicadSchematicDocument, KicadSymbolEntry, KicadSymbolLibDocument, PcbLayerBucket,
    project::stackup_layer_rgba,
};

pub(super) fn render_pcb_details(ui: &mut Ui, pcb: &KicadPcbDocument, state: &mut ViewerState) {
    let dims = pcb.outline_mm.unwrap_or([
        pcb.bounds_mm[2] - pcb.bounds_mm[0],
        pcb.bounds_mm[3] - pcb.bounds_mm[1],
    ]);
    ui.strong(pcb.imported_from.unwrap_or("KiCad PCB Layout"));
    if pcb.imported_from.is_some() {
        ui.weak("Imported through KiCad · source shows the converted board. Some layers or features may be missing.");
    }
    if pcb.geometry_limited {
        ui.weak("Partial drawing · board geometry exceeded the preview limit.");
    }
    ui.label(format!("Outline: {:.2} × {:.2} mm", dims[0], dims[1]));
    if let Some(t) = pcb.thickness_mm {
        ui.label(format!("Thickness: {t:.2} mm"));
    }
    ui.label(format!(
        "Layers: {} ({} Cu)",
        pcb.layer_count, pcb.copper_layer_count
    ));
    if let Some(count) = pcb.stackup_layer_count {
        ui.label(format!("Stackup: {count} layers"));
    }
    ui.label(format!(
        "Footprints: {} · Nets: {} · Vias: {} · Zones: {}",
        pcb.footprint_count, pcb.net_count, pcb.via_count, pcb.zone_count
    ));
    ui.label(format!(
        "Tracks: {} segs + {} arcs ({:.2} mm)",
        pcb.track_segment_count, pcb.track_arc_count, pcb.track_length_mm
    ));

    ui.separator();
    ui.strong("Layer Visibility");
    for &bucket in &PcbLayerBucket::ALL {
        let mut enabled = state.pcb_layers.contains(&bucket);
        let [r, g, b, _] = bucket.rgba();
        ui.horizontal(|ui| {
            let (swatch, _) = ui.allocate_exact_size(vec2(10.0, 10.0), egui::Sense::hover());
            ui.painter()
                .rect_filled(swatch, 2.0, Color32::from_rgb(r, g, b));
            if ui.checkbox(&mut enabled, bucket.label()).changed() {
                if enabled {
                    state.pcb_layers.insert(bucket);
                } else {
                    state.pcb_layers.remove(&bucket);
                }
            }
        });
    }

    ui.separator();
    ui.horizontal(|ui| {
        ui.label("Filter:");
        ui.text_edit_singleline(&mut state.filter_query);
    });
    let q = state.filter_query.trim().to_ascii_lowercase();

    render_pcb_footprints(ui, pcb, state, &q);

    ui.separator();
    ui.strong(format!("Nets ({})", pcb.net_count));
    for net in pcb
        .nets
        .iter()
        .filter(|net| q.is_empty() || net.name.to_ascii_lowercase().contains(&q))
        .take(150)
    {
        if let Some(id) = net.id {
            ui.label(format!("#{id}  {}", net.name));
        } else {
            ui.label(&net.name);
        }
    }
}

fn render_pcb_footprints(
    ui: &mut Ui,
    pcb: &KicadPcbDocument,
    state: &mut ViewerState,
    query: &str,
) {
    let reset = state
        .pcb_footprint_rows
        .as_ref()
        .is_none_or(|(last, _)| last != query);
    if reset {
        let rows = pcb
            .footprints
            .iter()
            .enumerate()
            .filter_map(|(index, footprint)| {
                let matches = query.is_empty()
                    || [&footprint.ref_des, &footprint.value, &footprint.lib_id]
                        .into_iter()
                        .any(|field| field.to_ascii_lowercase().contains(query));
                matches.then_some(index)
            })
            .collect();
        state.pcb_footprint_rows = Some((query.to_owned(), rows));
    }
    let Some((_, rows)) = &state.pcb_footprint_rows else {
        return;
    };
    ui.strong(format!("Footprints ({})", rows.len()));
    let height = ui.text_style_height(&egui::TextStyle::Body);
    let mut area = egui::ScrollArea::vertical()
        .id_salt("pcb-footprint-rows")
        .min_scrolled_height(0.0)
        .max_height(220.0);
    if reset {
        area = area.vertical_scroll_offset(0.0);
    }
    area.show_rows(ui, height, rows.len(), |ui, visible| {
        for &index in &rows[visible] {
            let fp = &pcb.footprints[index];
            let label = format!(
                "{} · {} ({}) [{} @ {:.1}, {:.1}]",
                fp.ref_des, fp.value, fp.lib_id, fp.layer, fp.pos_mm[0], fp.pos_mm[1]
            );
            ui.add(egui::Label::new(&label).truncate())
                .on_hover_text(label);
        }
    });
}

pub(super) fn render_schematic_details(
    ui: &mut Ui,
    sch: &KicadSchematicDocument,
    state: &mut ViewerState,
) {
    ui.strong(&sch.sheet_title);
    ui.label(format!("Paper: {}", sch.paper));
    if !sch.revision.is_empty() || !sch.company.is_empty() {
        ui.label(format!("Rev {} · {}", sch.revision, sch.company));
    }
    ui.label(format!(
        "Symbols: {} ({} parts, {} power)",
        sch.symbol_count, sch.component_count, sch.power_symbol_count
    ));
    ui.label(format!(
        "Wires: {} · Buses: {} · Junctions: {} · NC: {}",
        sch.wire_count, sch.bus_count, sch.junction_count, sch.no_connect_count
    ));

    if !sch.sheets.is_empty() {
        ui.separator();
        ui.strong(format!("Subsheets ({})", sch.sheets.len()));
        for sheet in &sch.sheets {
            ui.label(format!("{} ({})", sheet.name, sheet.filename));
        }
    }

    ui.separator();
    ui.horizontal(|ui| {
        ui.label("Filter:");
        ui.text_edit_singleline(&mut state.filter_query);
    });
    let q = state.filter_query.trim().to_ascii_lowercase();

    ui.strong(format!("Net Labels ({})", sch.net_labels.len()));
    for label in sch.net_labels.iter().take(200) {
        if !q.is_empty() && !label.name.to_ascii_lowercase().contains(&q) {
            continue;
        }
        ui.label(format!(
            "[{}] {} ({}×)",
            label.kind.label(),
            label.name,
            label.occurrences
        ));
    }

    ui.separator();
    ui.strong(format!("Symbols ({})", sch.symbols.len()));
    for sym in sch.symbols.iter().filter(|s| !s.is_power).take(200) {
        if !q.is_empty()
            && !sym.reference.to_ascii_lowercase().contains(&q)
            && !sym.value.to_ascii_lowercase().contains(&q)
        {
            continue;
        }
        ui.label(format!(
            "{} · {} ({})",
            sym.reference, sym.value, sym.lib_id
        ));
    }

    if !sch.warnings.is_empty() {
        ui.separator();
        ui.strong("Notes");
        for w in &sch.warnings {
            ui.add(egui::Label::new(w).wrap());
        }
    }
}

pub(super) fn render_footprint_details(ui: &mut Ui, fp: &KicadFootprintDocument) {
    let w = (fp.bounds_mm[2] - fp.bounds_mm[0]).max(0.0);
    let h = (fp.bounds_mm[3] - fp.bounds_mm[1]).max(0.0);
    ui.strong(&fp.name);
    ui.label(format!("Layer: {} · Bounds: {w:.2} × {h:.2} mm", fp.layer));
    if !fp.description.is_empty() {
        ui.add(egui::Label::new(&fp.description).wrap());
    }
    if !fp.attributes.is_empty() {
        ui.label(format!("Attributes: {}", fp.attributes.join(", ")));
    }
    if !fp.models_3d.is_empty() {
        ui.separator();
        ui.strong(format!("3D Models ({})", fp.models_3d.len()));
        for model in &fp.models_3d {
            ui.add(egui::Label::new(model).wrap());
        }
    }
    ui.separator();
    ui.strong(format!("Pads ({})", fp.pads.len()));
    for pad in fp.pads.iter().take(256) {
        let drill = pad
            .drill_mm
            .map_or_else(String::new, |[dx, dy]| format!(" Ø{dx:.2}×{dy:.2}"));
        ui.label(format!(
            "#{} {} {} ({:.2}×{:.2} mm{drill})",
            pad.number, pad.pad_type, pad.shape, pad.size_mm[0], pad.size_mm[1]
        ));
    }
}

pub(super) fn render_symbol_lib_details(
    ui: &mut Ui,
    lib: &KicadSymbolLibDocument,
    state: &mut ViewerState,
) {
    ui.strong(format!(
        "KiCad Symbol Library ({} symbols)",
        lib.symbols.len()
    ));
    ui.horizontal(|ui| {
        ui.label("Filter:");
        ui.text_edit_singleline(&mut state.filter_query);
    });
    let q = state.filter_query.trim().to_ascii_lowercase();
    render_symbol_list(ui, &lib.symbols, &q, state);

    if let Some(entry) = lib.symbols.get(state.selected_symbol) {
        render_selected_symbol_info(ui, entry, state);
    }
}

fn render_symbol_list(
    ui: &mut Ui,
    symbols: &[KicadSymbolEntry],
    query: &str,
    state: &mut ViewerState,
) {
    for (idx, sym) in symbols.iter().enumerate() {
        if !query.is_empty() && !sym.name.to_ascii_lowercase().contains(query) {
            continue;
        }
        let selected = state.selected_symbol == idx;
        let suffix = sym
            .extends
            .as_deref()
            .map_or_else(String::new, |p| format!(" -> {p}"));
        let label = format!("{} ({} pins){suffix}", sym.name, sym.pins.len());
        if ui.selectable_label(selected, label).clicked() && !selected {
            state.selected_symbol = idx;
            state.selected_unit = sym.units[0];
        }
    }
}

fn render_selected_symbol_info(ui: &mut Ui, entry: &KicadSymbolEntry, state: &mut ViewerState) {
    ui.separator();
    ui.strong(&entry.name);
    if entry.units.len() > 1 {
        ui.horizontal_wrapped(|ui| {
            ui.label("Unit:");
            for &unit in &entry.units {
                if ui
                    .selectable_label(state.selected_unit == unit, format!("{unit}"))
                    .clicked()
                    && state.selected_unit != unit
                {
                    state.selected_unit = unit;
                }
            }
        });
    }
    for (k, v) in &entry.properties {
        if !v.is_empty() {
            ui.label(format!("{k}: {v}"));
        }
    }
    ui.separator();
    ui.strong(format!("Pins ({})", entry.pins.len()));
    for pin in entry.pins.iter().take(128) {
        ui.label(format!(
            "#{} {} [{}] (U{})",
            pin.number, pin.name, pin.pin_type, pin.unit
        ));
    }
}

pub(super) fn render_gbrjob_details(ui: &mut Ui, job: &GerberJobDocument) {
    ui.strong(format!("Gerber Job · {}", job.project_name));
    if let Some([x, y]) = job.board_size_mm {
        ui.label(format!("Board size: {x:.2} × {y:.2} mm"));
    }
    if let Some(layers) = job.layer_count {
        ui.label(format!("Copper layers: {layers}"));
    }
    if let Some(t) = job.board_thickness_mm {
        ui.label(format!("Thickness: {t:.2} mm"));
    }
    ui.label(format!("Surface finish: {}", job.finish));
    if !job.generator.is_empty() {
        ui.label(format!("Generator: {}", job.generator));
    }

    if !job.design_rules.is_empty() {
        ui.separator();
        ui.collapsing("Design rules", |ui| {
            for group in &job.design_rules {
                ui.strong(&group.layers);
                for (name, value) in &group.rules {
                    ui.label(format!("{name}  {value}"));
                }
            }
        });
    }

    if !job.stackup.is_empty() {
        ui.separator();
        ui.strong(format!("Material Stackup ({})", job.stackup.len()));
        for layer in &job.stackup {
            let [r, g, b, _] = stackup_layer_rgba(layer);
            ui.horizontal(|ui| {
                let (swatch, _) = ui.allocate_exact_size(vec2(10.0, 10.0), egui::Sense::hover());
                ui.painter()
                    .rect_filled(swatch, 2.0, Color32::from_rgb(r, g, b));
                let thick = layer
                    .thickness_mm
                    .map_or_else(String::new, |t| format!(" · {t:.3} mm"));
                let mat = if layer.material.is_empty() {
                    String::new()
                } else {
                    format!(" [{}]", layer.material)
                };
                let color = if layer.color.is_empty() {
                    String::new()
                } else {
                    format!(" · {}", layer.color)
                };
                ui.add(
                    egui::Label::new(format!(
                        "{}: {}{}{color}{thick}",
                        layer.name, layer.layer_type, mat
                    ))
                    .wrap(),
                );
            });
        }
    }

    if !job.files.is_empty() {
        ui.separator();
        ui.strong(format!("Layer-to-File Mapping ({})", job.files.len()));
        for f in &job.files {
            ui.add(
                egui::Label::new(format!(
                    "{} -> {} ({})",
                    f.file_function, f.path, f.file_polarity
                ))
                .wrap(),
            );
        }
    }
}

#[derive(Default)]
pub(super) struct ProjectPreviews {
    loading: Option<
        crate::file_manager::preview_job::Task<Vec<Option<little_clip_core::ImageThumbnail>>>,
    >,
    images: Option<Vec<Option<egui::TextureHandle>>>,
}

impl ProjectPreviews {
    pub(super) fn ui(&mut self, ui: &mut Ui, links: &[CompanionLink]) -> Option<CompanionLink> {
        if links.is_empty() {
            ui.label("No matching local board or schematic found.");
            return None;
        }
        self.update(ui.ctx(), links);
        let mut requested = None;
        ui.columns(links.len(), |columns| {
            for (index, (ui, link)) in columns.iter_mut().zip(links).enumerate() {
                let name = link
                    .source
                    .path()
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy();
                let width = ui.available_width().min(680.0);
                let height = (width * 0.64).clamp(140.0, 420.0);
                let label = format!("{} · {name}", link.format.label());
                let texture = self
                    .images
                    .as_ref()
                    .and_then(|images| images.get(index))
                    .and_then(Option::as_ref);
                let image_clicked = if let Some(texture) = texture {
                    let response = ui.add(egui::Button::image(
                        egui::Image::from_texture(texture)
                            .fit_to_exact_size(vec2(
                                (width - 10.0).max(1.0),
                                (height - 8.0).max(1.0),
                            ))
                            .maintain_aspect_ratio(true),
                    ));
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::Button,
                            ui.is_enabled(),
                            format!("Open {} preview", link.format.label()),
                        )
                    });
                    response.on_hover_text(&label).clicked()
                } else {
                    ui.add_sized(
                        vec2(width, height),
                        egui::Button::new(if self.images.is_some() {
                            "Open file"
                        } else {
                            "Loading preview…"
                        }),
                    )
                    .clicked()
                };
                if ui.link(label).clicked() || image_clicked {
                    requested = Some(link.clone());
                }
            }
        });
        ui.separator();
        requested
    }

    fn update(&mut self, ctx: &egui::Context, links: &[CompanionLink]) {
        if self.images.is_some() {
            return;
        }
        if let Some(task) = &self.loading {
            if let Some(result) = task.poll() {
                self.loading = None;
                if !matches!(result, Err(little_clip_core::jobs::JobError::QueueFull)) {
                    self.images = Some(
                        result
                            .unwrap_or_default()
                            .into_iter()
                            .map(|image| {
                                image.map(|image| {
                                    crate::file_manager::shelf::preview::upload_texture(
                                        ctx,
                                        "KiCad project preview",
                                        &image,
                                        egui::TextureOptions::LINEAR,
                                    )
                                })
                            })
                            .collect(),
                    );
                }
            }
        } else {
            let sources: Vec<_> = links.iter().map(|link| link.source.clone()).collect();
            self.loading = Some(crate::file_manager::preview_job::Task::start_unbounded(
                little_clip_core::BackgroundJobs::global(),
                move |cancel| {
                    sources
                        .iter()
                        .map(|source| {
                            let (doc, observed) = little_clip_core::eda::read_document_with_source(
                                source.path(),
                                cancel,
                            )
                            .ok()?;
                            if &observed != source {
                                return None;
                            }
                            let image = match doc {
                                little_clip_core::eda::Document::KicadSchematic(sheet) => {
                                    sheet.render_content_thumbnail([680, 424], cancel)
                                }
                                doc => doc.render_thumbnail([680, 424], cancel),
                            }
                            .ok()?;
                            source.check().ok()?;
                            Some(image)
                        })
                        .collect()
                },
            ));
        }
        if self.images.is_none() {
            ctx.request_repaint_after(crate::file_manager::read_job::RASTER_REPAINT);
        }
    }
}

pub(super) fn render_project_details(ui: &mut Ui, proj: &KicadProjectDocument) {
    ui.strong(format!("KiCad Project · {}", proj.project_name));
    if let Some(v) = proj.meta_version {
        ui.label(format!("Schema version: {v}"));
    }
    let rules = [
        ("Min track width", proj.min_track_width_mm),
        ("Min clearance", proj.min_clearance_mm),
        ("Min via diameter", proj.min_via_diameter_mm),
        ("Copper to edge", proj.copper_edge_clearance_mm),
    ];
    for (name, value) in rules {
        if let Some(value) = value {
            ui.label(format!("{name}: {value:.3} mm"));
        }
    }
    if !proj.design_rules.is_empty() {
        ui.collapsing("All board rules", |ui| {
            for (name, value) in &proj.design_rules {
                ui.label(format!("{name} = {value}"));
            }
        });
    }
    ui.label(format!(
        "Pinned libraries: {} symbol, {} footprint",
        proj.pinned_symbol_libs, proj.pinned_footprint_libs
    ));

    if !proj.net_classes.is_empty() {
        ui.separator();
        ui.strong(format!("Net Classes ({})", proj.net_classes.len()));
        for nc in &proj.net_classes {
            let [clr, trk, via, drill] = [
                nc.clearance_mm,
                nc.track_width_mm,
                nc.via_diameter_mm,
                nc.via_drill_mm,
            ]
            .map(|value| value.map_or_else(|| "—".into(), |v| format!("{v:.3}")));
            ui.label(format!(
                "{} · clearance {clr} · track {trk} · via {via} · drill {drill} mm",
                nc.name
            ));
        }
    }

    if !proj.text_vars.is_empty() {
        ui.separator();
        ui.strong("Text Variables");
        for (k, v) in &proj.text_vars {
            ui.label(format!("{k} = {v}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{fmt::Write, sync::atomic::AtomicBool};

    use egui_kittest::{Harness, kittest::Queryable};

    use super::*;

    #[test]
    fn pcb_footprint_filter_searches_rows_after_two_hundred() {
        let mut source = String::from("(kicad_pcb");
        for index in 1..=201 {
            write!(
                source,
                r#"(footprint "Review:R" (layer "F.Cu") (at 1 2) (property "Reference" "R{index:03}") (property "Value" "Fixture"))"#
            )
            .unwrap();
        }
        source.push(')');
        let pcb = KicadPcbDocument::parse(source.as_bytes(), &AtomicBool::new(false)).unwrap();
        let mut harness = Harness::builder()
            .with_size(vec2(310.0, 260.0))
            .with_max_steps(24)
            .build_ui_state(
                move |ui, (state, query): &mut (ViewerState, String)| {
                    render_pcb_footprints(ui, &pcb, state, query);
                },
                (ViewerState::new(Vec::new()), String::new()),
            );
        harness.run();
        assert!(harness.query_by_label("Footprints (201)").is_some());
        assert!(harness.query_by_label_contains("R001 · Fixture").is_some());
        assert!(harness.query_by_label_contains("R201 · Fixture").is_none());

        harness.get_by_label_contains("R001 · Fixture").hover();
        harness.event(clip_ui::test_support::scroll(vec2(0.0, -25_000.0)));
        harness.run();
        assert!(harness.query_by_label_contains("R201 · Fixture").is_some());

        harness.event(egui::Event::PointerGone);
        harness.state_mut().1 = "r201".into();
        harness.run();
        assert!(harness.query_by_label("Footprints (1)").is_some());
        assert!(harness.query_by_label_contains("R201 · Fixture").is_some());
    }
}
