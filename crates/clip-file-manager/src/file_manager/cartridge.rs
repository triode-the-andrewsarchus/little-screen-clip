//! Read-only cartridge strips and header inspector. No emulation, catalog
//! lookup or full-ROM reads. Only ordinary local previews may look for art.
mod shell;

use super::{
    media::{PreviewData, PreviewPayload},
    shelf::preview::{Ready, upload_texture},
};
use crate::{icons::Icon, shell::StudioShell, ui_appearance::WorkbenchColors};
use clip_file_formats::cartridge::{Document, Platform, platform_name};
use egui::{Align2, Color32, Rect, TextureHandle, Ui, pos2, vec2};
use little_clip_core::{
    ImageThumbnail,
    eda::CompanionScope,
    file_inventory::format_size,
    file_source::{FileSource, open_regular_file},
    item::{image_reader, raster_preview_limits},
    palette::AppPalette,
};
use std::{
    io::Read,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub(super) struct Summary {
    platform: Platform,
    title: String,
    facts: Vec<(&'static str, String)>,
    warning: Option<String>,
}
impl Summary {
    pub(super) fn heap_bytes(&self) -> usize {
        self.title.capacity()
            + self.warning.as_ref().map_or(0, String::capacity)
            + self.facts.capacity() * size_of::<(&str, String)>()
            + self.facts.iter().map(|(_, v)| v.capacity()).sum::<usize>()
    }
}

struct Artwork {
    image: ImageThumbnail,
    source: String,
    sampling: egui::TextureOptions,
}

fn sidecar(path: &Path, cancel: &AtomicBool, edge: u32) -> Option<Artwork> {
    // Check a fixed set of exact sibling names. Never enumerate a directory
    // or interpret any path bytes in the cartridge as a sibling reference.
    const MAX_BYTES: u64 = 8 * 1024 * 1024;
    for extension in ["png", "jpg", "jpeg", "webp"] {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let candidate = path.with_extension(extension);
        let Ok(mut file) = open_regular_file(&candidate, false) else {
            continue;
        };
        let source = FileSource::capture_file(&file).ok()?;
        if source.observed_size() > MAX_BYTES {
            return None;
        }
        let mut bytes = Vec::new();
        (&mut file)
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() as u64 > MAX_BYTES || cancel.load(Ordering::Relaxed) {
            return None;
        }
        if !matches!(
            image::guess_format(&bytes),
            Ok(image::ImageFormat::Png | image::ImageFormat::Jpeg | image::ImageFormat::WebP)
        ) {
            return None;
        }
        let mut reader = image_reader(&bytes, None).ok()?;
        let mut limits = raster_preview_limits();
        limits.max_alloc = Some(48 * 1024 * 1024);
        limits.max_image_width = Some(4096);
        limits.max_image_height = Some(4096);
        reader.limits(limits);
        let image = reader.decode().ok()?.thumbnail(edge, edge).to_rgba8();
        source.check_file(&file).ok()?;
        return Some(Artwork {
            image: ImageThumbnail::from_rgba(image),
            source: candidate.file_name()?.to_string_lossy().into_owned(),
            sampling: egui::TextureOptions::LINEAR,
        });
    }
    None
}

fn read(
    path: &Path,
    cancel: &AtomicBool,
    scope: CompanionScope,
    edge: u32,
) -> Result<(Document, Option<Artwork>), String> {
    let mut doc = Document::read(path, cancel)?;
    let art = if scope == CompanionScope::Local {
        sidecar(path, cancel, edge)
    } else {
        None
    };
    let art = art.or_else(|| {
        doc.icon.take().map(|image| Artwork {
            image,
            source: "DS banner icon".into(),
            sampling: egui::TextureOptions::NEAREST,
        })
    });
    if cancel.load(Ordering::Relaxed) {
        return Err("Cartridge inspection cancelled".into());
    }
    Ok((doc, art))
}

fn title(path: &Path, doc: &Document) -> String {
    if doc.title.is_empty() {
        path.file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    } else {
        doc.title.clone()
    }
}

pub(super) fn load(path: &Path, token: &AtomicBool, scope: CompanionScope) -> PreviewData {
    let mut data = PreviewData::new(String::new(), "Cartridge".into(), Icon::Dice);
    match read(path, token, scope, 128) {
        Ok((doc, art)) => {
            data.title = title(path, &doc);
            data.detail = platform_name(doc.platform).into();
            data.image = art.map(|a| a.image);
            data.payload = PreviewPayload::Cartridge(Arc::new(Summary {
                platform: doc.platform,
                title: data.title.clone(),
                facts: doc.facts,
                warning: doc.notices.into_iter().next(),
            }));
        }
        Err(error) => data.detail = error,
    }
    data
}

pub(super) fn paint_icon(ui: &Ui, rect: Rect, path: &Path, ready: Option<&Ready>) {
    let Some(platform) = ready
        .and_then(|r| r.data.cartridge())
        .map(|s| s.platform)
        .or_else(|| Platform::for_path(path))
    else {
        return;
    };
    shell::paint(
        &ui.painter_at(rect),
        rect,
        platform,
        ready.and_then(|r| r.texture.as_ref()),
    );
}

pub(super) fn show_list(
    ui: &Ui,
    strip: Rect,
    path: &Path,
    ready: Option<&Ready>,
    colors: WorkbenchColors,
) {
    if strip.width() < 30. || strip.height() < 12. {
        return;
    }
    ui.painter().rect_filled(strip, 4., colors.recessed);
    let bounds = strip.shrink(4.);
    let width = (bounds.height() * 1.7).min(bounds.width() * 0.33);
    let icon = Rect::from_min_size(bounds.min, vec2(width, bounds.height()));
    paint_icon(ui, icon, path, ready);
    let area = Rect::from_min_max(pos2(icon.right() + 9., bounds.top()), bounds.max);
    let Some(summary) = ready.and_then(|r| r.data.cartridge()) else {
        ui.painter_at(area).text(
            area.left_center(),
            Align2::LEFT_CENTER,
            ready.map_or("Reading cartridge header…", |r| r.data.detail.as_str()),
            egui::TextStyle::Body.resolve(ui.style()),
            colors.text_secondary,
        );
        return;
    };
    let cells = ((area.width() - 175.) / 130.).floor().clamp(0., 4.) as usize;
    let cells = cells.min(summary.facts.len());
    let title_width = if cells == 0 {
        area.width()
    } else {
        (area.width() * 0.35).clamp(170., 350.)
    };
    let left = Rect::from_min_size(area.min, vec2(title_width - 5., area.height()));
    let secondary = summary
        .warning
        .as_deref()
        .unwrap_or_else(|| platform_name(summary.platform));
    let color = if summary.warning.is_some() {
        colors.warning
    } else {
        colors.accent
    };
    cell(ui, left, secondary, &summary.title, color, colors);
    if cells == 0 {
        return;
    }
    let stride = (area.width() - title_width) / cells as f32;
    for (index, (name, value)) in summary.facts.iter().take(cells).enumerate() {
        let x = area.left() + title_width + stride * index as f32;
        let rect = Rect::from_min_size(pos2(x, bounds.top()), vec2(stride, bounds.height()));
        ui.painter().vline(
            x,
            rect.shrink(5.).y_range(),
            egui::Stroke::new(1.0_f32, colors.border),
        );
        cell(
            ui,
            rect.shrink2(vec2(10., 0.)),
            name,
            value,
            colors.text_secondary,
            colors,
        );
    }
}

fn cell(ui: &Ui, rect: Rect, name: &str, value: &str, label: Color32, colors: WorkbenchColors) {
    let painter = ui.painter_at(rect);
    let small = egui::TextStyle::Small.resolve(ui.style());
    let body = egui::TextStyle::Body.resolve(ui.style());
    let mut anchor = rect.left_center();
    if rect.height() >= small.size + body.size + 4. {
        painter.text(
            anchor - vec2(0., 1.),
            Align2::LEFT_BOTTOM,
            name,
            small,
            label,
        );
        anchor.y += body.size * 0.6;
    }
    painter.text(
        anchor,
        Align2::LEFT_CENTER,
        value,
        body,
        colors.text_primary,
    );
}

pub(super) struct Viewer {
    doc: Document,
    title: String,
    filename: String,
    art: Option<Artwork>,
    texture: Option<TextureHandle>,
    source: Option<String>,
    header: String,
    show_header: bool,
}

impl Viewer {
    pub fn load(path: &Path, cancel: &AtomicBool, scope: CompanionScope) -> Result<Self, String> {
        let (doc, art) = read(path, cancel, scope, 512)?;
        let header = header_text(&doc);
        let source = art.as_ref().map(|a| a.source.clone());
        Ok(Self {
            title: title(path, &doc),
            filename: path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            doc,
            art,
            texture: None,
            source,
            header,
            show_header: false,
        })
    }
    pub fn ui(&mut self, ui: &mut Ui, close: &mut bool, palette: &AppPalette) {
        if let Some(art) = self.art.take() {
            self.texture = Some(upload_texture(
                ui.ctx(),
                "cartridge-label",
                &art.image,
                art.sampling,
            ));
        }
        StudioShell::new("Cartridge", Icon::Dice, palette, close)
            .with_badge(platform_name(self.doc.platform), None)
            .render_header(ui, |ui| {
                clip_ui::buttons::choice(ui, &mut self.show_header, true, "Header bytes");
                clip_ui::buttons::choice(ui, &mut self.show_header, false, "Details");
            });
        let colors = WorkbenchColors::from_palette(palette);
        let wide = ui.available_width() >= 760.;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .min_scrolled_height(0.)
            .id_salt("cartridge-inspector")
            .show(ui, |ui| {
                if wide {
                    ui.columns(2, |columns| {
                        self.artwork(&mut columns[0], colors);
                        self.inspect(&mut columns[1], colors);
                    });
                } else {
                    self.artwork(ui, colors);
                    self.inspect(ui, colors);
                }
            });
    }

    fn artwork(&self, ui: &mut Ui, colors: WorkbenchColors) {
        let width = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(
            vec2(width, (width * 0.82).clamp(140., 420.)),
            egui::Sense::hover(),
        );
        ui.painter().rect_filled(rect, 6., colors.recessed);
        shell::paint(
            &ui.painter_at(rect),
            rect.shrink(16.),
            self.doc.platform,
            self.texture.as_ref(),
        );
        ui.vertical_centered(|ui| {
            if let Some(source) = &self.source {
                ui.weak(format!("Label art · {source}"));
            } else {
                ui.weak("Illustrative label · no artwork loaded");
            }
        });
    }

    fn inspect(&self, ui: &mut Ui, colors: WorkbenchColors) {
        ui.heading(&self.title);
        ui.weak(&self.filename);
        ui.separator();
        for warning in &self.doc.notices {
            ui.colored_label(colors.warning, warning);
        }
        if self.show_header {
            ui.label("Original file order · hexadecimal offsets");
            egui::ScrollArea::horizontal()
                .id_salt("dump-header")
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(egui::RichText::new(&self.header).monospace())
                            .extend()
                            .selectable(true),
                    );
                });
        } else {
            egui::Grid::new("cartridge-metadata")
                .striped(true)
                .spacing(vec2(18., 8.))
                .show(ui, |ui| {
                    ui.weak("File size");
                    ui.label(format!(
                        "{} · {} bytes",
                        format_size(self.doc.bytes),
                        self.doc.bytes
                    ));
                    ui.end_row();
                    for (key, value) in &self.doc.facts {
                        ui.weak(*key);
                        ui.add(egui::Label::new(value).selectable(true));
                        ui.end_row();
                    }
                    ui.weak("Header excerpt");
                    ui.monospace(format!(
                        "0x{:X} · {} bytes",
                        self.doc.header_offset,
                        self.doc.header.len()
                    ));
                    ui.end_row();
                });
            ui.separator();
            ui.weak("Header inspection only. This does not verify the full dump.");
        }
    }
}

fn header_text(doc: &Document) -> String {
    use std::fmt::Write;
    let mut text = String::new();
    for (n, chunk) in doc.header.chunks(8).enumerate() {
        let at = doc.header_offset + n as u64 * 8;
        let _ = write!(text, "{at:08X}  ");
        for b in chunk {
            let _ = write!(text, "{b:02X} ");
        }
        text.push(' ');
        for b in chunk {
            text.push(if b.is_ascii_graphic() {
                *b as char
            } else {
                '.'
            });
        }
        text.push('\n');
    }
    text
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn cartridge_labels_respect_source_only_and_symlink_guards() {
        let dir = tempfile::tempdir().unwrap();
        let rom = dir.path().join("Harbor.nes");
        let mut bytes = vec![0u8; 16 + 16384];
        bytes[..5].copy_from_slice(b"NES\x1a\x01");
        std::fs::write(&rom, bytes).unwrap();
        let image = dir.path().join("Harbor.png");
        image::RgbaImage::from_pixel(4, 4, image::Rgba([63, 123, 221, 255]))
            .save(&image)
            .unwrap();
        let cancel = AtomicBool::new(false);
        let restricted = load(&rom, &cancel, CompanionScope::SourceOnly);
        assert!(restricted.image.is_none());
        let local = load(&rom, &cancel, CompanionScope::Local);
        assert_eq!(local.cartridge().unwrap().title, "Harbor");
        assert_eq!(
            &local.image.unwrap().premultiplied_rgba[..4],
            &[63, 123, 221, 255]
        );
        let other = dir.path().join("Other.png");
        std::fs::rename(&image, &other).unwrap();
        symlink(other, &image).unwrap();
        assert!(load(&rom, &cancel, CompanionScope::Local).image.is_none());
        assert!(Viewer::load(&rom, &AtomicBool::new(true), CompanionScope::Local).is_err());
    }

    #[test]
    fn cartridge_icons_and_inspector_draw_without_art_or_rom_payloads() {
        let dir = tempfile::tempdir().unwrap();
        let rom = dir.path().join("Ridge.z64");
        let mut bytes = [0; 64];
        bytes[..4].copy_from_slice(&[0x80, 0x37, 0x12, 0x40]);
        std::fs::write(&rom, bytes).unwrap();
        let mut viewer =
            Viewer::load(&rom, &AtomicBool::new(false), CompanionScope::SourceOnly).unwrap();
        assert!(viewer.header.contains("80 37 12 40"));
        let ctx = egui::Context::default();
        let palette = AppPalette::default();
        for header in [true, false] {
            viewer.show_header = header;
            let frame = clip_ui::test_support::run_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(900., 640.))),
                    ..Default::default()
                },
                |ctx| {
                    ctx.root_ui(|ui| {
                        for (i, ext) in [
                            "nes", "sfc", "gb", "gbc", "gba", "nds", "n64", "gen", "gg", "sms",
                        ]
                        .iter()
                        .enumerate()
                        {
                            let rect =
                                Rect::from_min_size(pos2(i as f32 * 46., 0.), vec2(42., 42.));
                            paint_icon(ui, rect, &rom.with_extension(ext), None);
                        }
                        ui.add_space(50.);
                        viewer.ui(ui, &mut false, &palette);
                    });
                },
            );
            assert!(frame.shapes.len() > 50);
        }
    }
}
