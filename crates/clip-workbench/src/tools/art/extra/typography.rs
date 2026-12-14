use super::*;
use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use little_clip_core::{
    CommandRequest, file_source::read_file_snapshot, font_assets::GRAPHVIZ_FONT_BYTES,
};
use little_clip_render::fontdue::{Font, FontSettings};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Face {
    name: String,
    path: Option<PathBuf>,
    index: u32,
}

fn list(_: (), cancel: &AtomicBool) -> Result<Vec<Face>, String> {
    let mut faces: Vec<_> = [("Arimo", 1), ("Cousine", 5), ("Tinos", 9)]
        .into_iter()
        .map(|(name, index)| Face {
            name: format!("{name} · bundled"),
            path: None,
            index,
        })
        .collect();
    let Ok(output) = CommandRequest::new("fc-list")
        .args(["-f", r"%{family[0]}\t%{style[0]}\t%{index}\t%{file}\n"])
        .timeout(Duration::from_secs(8))
        .max_output_bytes(4 * 1024 * 1024)
        .die_with_parent()
        .run_cancellable(cancel)
    else {
        return Ok(faces);
    };
    if !output.status.success() || output.stdout_truncated {
        return Ok(faces);
    }
    faces.extend(
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| {
                let mut parts = line.splitn(4, '\t');
                let name = format!("{} · {}", parts.next()?, parts.next()?);
                let index = parts.next()?.parse::<u32>().ok()?;
                let path = PathBuf::from(parts.next()?);
                // Fontdue reads the base design only. Don't advertise named variable instances.
                (index < 65536 && path.is_absolute()).then_some(Face {
                    name,
                    path: Some(path),
                    index,
                })
            }),
    );
    faces[3..].sort();
    faces.dedup();
    Ok(faces)
}
fn load(face: Face, _: &AtomicBool) -> Result<Arc<Font>, String> {
    let bytes;
    let (data, index) = if let Some(path) = face.path {
        bytes = read_file_snapshot(&path, 32 * 1024 * 1024)?;
        (&bytes[..], face.index)
    } else {
        (GRAPHVIZ_FONT_BYTES[face.index as usize], 0)
    };
    Font::from_bytes(
        data,
        FontSettings {
            collection_index: index,
            ..Default::default()
        },
    )
    .map(Arc::new)
    .map_err(|s| s.to_string())
}
#[derive(Clone)]
struct Sample {
    font: Arc<Font>,
    text: String,
    size: u16,
    tracking: i32,
    kerning: bool,
    width: usize,
    ctx: Context,
}
impl PartialEq for Sample {
    fn eq(&self, b: &Self) -> bool {
        Arc::ptr_eq(&self.font, &b.font)
            && self.text == b.text
            && self.size == b.size
            && self.width == b.width
            && self.tracking == b.tracking
            && self.kerning == b.kerning
    }
}
struct Preview {
    texture: TextureHandle,
    missing: Vec<char>,
    length: f32,
    lines: usize,
    clipped: bool,
}
fn place_glyph(image: &mut ColorImage, mask: &[u8], stride: usize, x: i64, y: i64) {
    for (i, opacity) in mask.iter().copied().enumerate() {
        let px = (x + (i % stride) as i64) as usize;
        let py = (y + (i / stride) as i64) as usize;
        if px < image.size[0] && py < image.size[1] {
            let old = image[(px, py)].a();
            image[(px, py)] = Color32::from_white_alpha(old.max(opacity));
        }
    }
}
fn render(sample: Sample, cancel: &AtomicBool) -> Result<Preview, String> {
    let Sample {
        font,
        text,
        size,
        tracking,
        kerning,
        width,
        ctx,
    } = sample;
    let size = f32::from(size);
    let mut missing: Vec<_> = text
        .chars()
        .filter(|c| !c.is_control() && font.lookup_glyph_index(*c) == 0)
        .collect();
    missing.sort();
    missing.dedup();
    let (mut pen, mut previous, mut longest) = (4.0f32, None, 0.0f32);
    let spacing = (size * 1.4).ceil() as usize;
    let mut lines = 1;
    let max_lines = (720 / spacing).clamp(1, 6);
    let mut image = ColorImage::filled([width, max_lines * spacing], Color32::TRANSPARENT);
    let mut clipped = false;
    for c in text.chars() {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        if c == '\r' {
            continue;
        }
        let m = font.metrics(c, size);
        if m.width > 1024 || m.height > 1024 {
            return Err("Oversized glyph bounds".into());
        }
        if kerning && let Some(prev) = previous {
            pen += font.horizontal_kern(prev, c, size).unwrap_or(0.);
        }
        if c == '\n' || pen + m.advance_width > width as f32 - 4. {
            if lines >= max_lines {
                clipped = true;
                break;
            }
            pen = 4.;
            lines += 1;
            previous = None;
            if c == '\n' {
                continue;
            }
        }
        let (_, mask) = font.rasterize(c, size);
        let x = pen.round() as i64 + i64::from(m.xmin);
        let y = ((lines - 1) * spacing) as i64 + i64::from(size as u16)
            - i64::from(m.ymin)
            - m.height as i64;
        place_glyph(&mut image, &mask, m.width, x, y);
        pen += m.advance_width;
        longest = longest.max(pen - 4.);
        pen += tracking as f32;
        previous = Some(c);
    }
    image.size[1] = spacing * lines;
    image.pixels.truncate(width * image.size[1]);
    image.source_size.y = image.size[1] as f32;
    Ok(Preview {
        texture: ctx.load_texture("font sample", image, TextureOptions::LINEAR),
        missing,
        length: longest,
        lines,
        clipped,
    })
}
#[derive(Default)]
struct Specimen {
    font: Cache<Face, Arc<Font>>,
    sample: Cache<Sample, Preview>,
}
pub(super) struct Studio {
    faces: Cache<(), Vec<Face>>,
    specimens: [Specimen; 2],
    selected: [usize; 2],
    active: usize,
    query: String,
    text: String,
    size: u16,
    tracking: i32,
    kerning: bool,
}
impl Default for Studio {
    fn default() -> Self {
        Self {
            faces: Cache::default(),
            specimens: Default::default(),
            selected: [0, 2],
            active: 0,
            query: String::new(),
            text: "The five boxing wizards jump quickly. 0123456789".into(),
            size: 44,
            tracking: 0,
            kerning: true,
        }
    }
}
impl Studio {
    pub(super) fn show(&mut self, ui: &mut Ui, height: f32) {
        let Some(faces) = self.faces.get(ui, false, (), list) else {
            ui.spinner();
            return;
        };
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.text)
                    .char_limit(512)
                    .desired_width((ui.available_width() * 0.45).max(230.))
                    .hint_text("Type a specimen"),
            );
            ui.add(egui::Slider::new(&mut self.size, 10..=138).suffix(" px"));
            ui.add(
                egui::DragValue::new(&mut self.tracking)
                    .range(-8..=30)
                    .prefix("Tracking ")
                    .suffix(" px"),
            );
            ui.checkbox(&mut self.kerning, "Kerning");
        });
        ui.separator();
        ui.horizontal_top(|ui| {
            let width = (ui.available_width() * 0.32).clamp(210., 400.);
            ui.allocate_ui_with_layout(
                vec2(width, (height - 58.).max(245.)),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Choose");
                        choices(ui, &mut self.active, &["Face A", "Face B"]);
                    });
                    ui.add(
                        egui::TextEdit::singleline(&mut self.query)
                            .desired_width(width - 6.)
                            .hint_text("Family or style"),
                    );
                    let query = self.query.to_lowercase();
                    let visible: Vec<_> = faces
                        .iter()
                        .enumerate()
                        .filter(|(_, f)| query.is_empty() || f.name.to_lowercase().contains(&query))
                        .collect();
                    ui.weak(format!("{} faces", visible.len()));
                    egui::ScrollArea::vertical()
                        .id_salt("faces")
                        .max_height((height - 154.).max(195.))
                        .show_rows(ui, 27., visible.len(), |ui, rows| {
                            for i in rows {
                                let (index, f) = visible[i];
                                if ui
                                    .add_sized(
                                        [width - 15., 27.],
                                        egui::Button::selectable(
                                            index == self.selected[self.active],
                                            &f.name,
                                        )
                                        .truncate()
                                        .frame_when_inactive(false),
                                    )
                                    .on_hover_text(&f.name)
                                    .clicked()
                                {
                                    self.selected[self.active] = index;
                                }
                            }
                        });
                },
            );
            ui.vertical(|ui| {
                for (i, view) in self.specimens.iter_mut().enumerate() {
                    let face = &faces[self.selected[i]];
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .selectable_label(i == self.active, if i == 0 { "A" } else { "B" })
                            .clicked()
                        {
                            self.active = i;
                        }
                        ui.strong(&face.name);
                        if ui.button("Copy name").clicked() {
                            ui.ctx()
                                .copy_text(face.name.split(" · ").next().unwrap_or("").into());
                        }
                    });
                    let Some(font) = view.font.get(ui, false, face.clone(), load).cloned() else {
                        ui.spinner();
                        continue;
                    };
                    let sample = Sample {
                        font: font.clone(),
                        text: self.text.clone(),
                        size: self.size,
                        tracking: self.tracking,
                        kerning: self.kerning,
                        width: ui.available_width().clamp(100., 2048.) as usize,
                        ctx: ui.ctx().clone(),
                    };
                    let Some(result) = view.sample.get(ui, false, sample, render) else {
                        ui.spinner();
                        continue;
                    };
                    ui.add(egui::Image::new(&result.texture).tint(ui.visuals().text_color()));
                    ui.weak(format!(
                        "{} mapped characters · {} lines · {:.1} px widest line",
                        font.chars().len(),
                        result.lines,
                        result.length
                    ));
                    if result.clipped {
                        ui.weak("Preview truncated · coverage checks the whole sample");
                    }
                    if result.missing.is_empty() {
                        ui.label("All sample characters available");
                    } else {
                        ui.colored_label(
                            ui.visuals().warn_fg_color,
                            format!(
                                "Missing {} · {}",
                                result.missing.len(),
                                result
                                    .missing
                                    .iter()
                                    .take(16)
                                    .map(|c| format!("{c} U+{:04X}", *c as u32))
                                    .collect::<Vec<_>>()
                                    .join("  ")
                            ),
                        );
                    }
                    ui.separator();
                }
                ui.weak(
                    "Outline preview · individual glyphs, no fallback or complex script shaping",
                );
            });
        });
    }
}
