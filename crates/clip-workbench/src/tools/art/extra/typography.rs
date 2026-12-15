mod rendering;
use super::*;
use crate::tools::view::{number_size, value_slider};
use crate::tools::{layout, view};
use egui::{Context, TextureHandle};
use little_clip_core::{
    CommandRequest, file_source::read_file_snapshot, font_assets::GRAPHVIZ_FONT_BYTES,
};
use little_clip_render::fontdue::{Font, FontSettings};
use std::borrow::Cow;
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
struct Loaded {
    data: Cow<'static, [u8]>,
    index: u32,
    raster: Font,
}
fn load(face: Face, _: &AtomicBool) -> Result<Arc<Loaded>, String> {
    let (data, index) = if let Some(path) = face.path {
        (
            Cow::Owned(read_file_snapshot(&path, 32 * 1024 * 1024)?),
            face.index,
        )
    } else {
        (Cow::Borrowed(GRAPHVIZ_FONT_BYTES[face.index as usize]), 0)
    };
    let raster = Font::from_bytes(
        data.as_ref(),
        FontSettings {
            collection_index: index,
            ..Default::default()
        },
    )
    .map_err(|e| e.to_string())?;
    Ok(Arc::new(Loaded {
        data,
        index,
        raster,
    }))
}

#[derive(Clone, Copy, PartialEq)]
struct Style {
    size: u16,
    tracking: i32,
    kerning: bool,
    ligatures: bool,
}
impl Default for Style {
    fn default() -> Self {
        Self {
            size: 44,
            tracking: 0,
            kerning: true,
            ligatures: true,
        }
    }
}

#[derive(Clone)]
struct Sample {
    font: Arc<Loaded>,
    text: String,
    style: Style,
    width: usize,
    scale: f32,
    ctx: Context,
}
impl PartialEq for Sample {
    fn eq(&self, b: &Self) -> bool {
        Arc::ptr_eq(&self.font, &b.font)
            && self.text == b.text
            && self.style == b.style
            && self.width == b.width
            && self.scale == b.scale
    }
}
struct Preview {
    texture: TextureHandle,
    missing: Vec<char>,
    length: f32,
    lines: usize,
    clipped: bool,
}
#[derive(Default)]
struct Specimen {
    font: Cache<Face, Arc<Loaded>>,
    sample: Cache<Sample, Preview>,
}

const PRESETS: &[(&str, &str)] = &[
    (
        "Pangram",
        "The five boxing wizards jump quickly. 0123456789",
    ),
    (
        "Alphabet",
        "ABCDEFGHIJKLMNOPQRSTUVWXYZ abcdefghijklmnopqrstuvwxyz",
    ),
    (
        "Numbers",
        "0123456789   $39.95   18:42   1/2   75%   +23.06",
    ),
    (
        "Kerning",
        "AVATAR   To   Wa   Ty   VA   YO   ffi   fi   fl   office",
    ),
    ("Code", "0O oO 1Il | [] {} <> (a != b) => [1, 2, 3]"),
    (
        "Accents",
        "Café   São Paulo   façade   Ångström   naïve   Łódź",
    ),
];

pub(super) struct Studio {
    faces: Cache<(), Vec<Face>>,
    specimens: [Specimen; 2],
    selected: [usize; 2],
    active: usize,
    query: String,
    text: String,
    style: Style,
}
impl Default for Studio {
    fn default() -> Self {
        Self {
            faces: Cache::default(),
            specimens: Default::default(),
            selected: [0, 2],
            active: 0,
            query: String::new(),
            text: PRESETS[0].1.into(),
            style: Style::default(),
        }
    }
}
impl Studio {
    fn controls(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 182.).max(128.);
            ui.add(
                egui::TextEdit::singleline(&mut self.text)
                    .char_limit(512)
                    .desired_width(w)
                    .hint_text("Type a sample to compare…"),
            );
            egui::ComboBox::from_id_salt("sample_text")
                .width(157.)
                .selected_text("Sample text")
                .show_ui(ui, |ui| {
                    for &(title, text) in PRESETS {
                        if ui.selectable_label(self.text == text, title).clicked() {
                            self.text = text.to_owned();
                        }
                    }
                });
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Size");
            ui.spacing_mut().slider_width = (ui.available_width() * 0.22).clamp(100., 355.);
            value_slider(
                ui,
                "888 px",
                egui::Slider::new(&mut self.style.size, 10..=138).suffix(" px"),
            );
            ui.add(
                egui::DragValue::new(&mut self.style.tracking)
                    .min_size(number_size(ui, "Tracking −88 px"))
                    .range(-8..=30)
                    .prefix("Tracking ")
                    .suffix(" px"),
            );
            ui.checkbox(&mut self.style.kerning, "Kerning");
            ui.checkbox(&mut self.style.ligatures, "Ligatures");
            if ui.button("Reset").clicked() {
                self.style = Style::default();
            }
        });
    }

    pub(super) fn show(&mut self, ui: &mut Ui, height: f32) {
        let top = ui.cursor().top();
        self.controls(ui);
        ui.add_space(9.);
        let h = height - (ui.cursor().top() - top) - 3.;
        let Some(faces) = self.faces.get(ui, false, (), list) else {
            ui.spinner();
            return;
        };
        let width = (ui.available_width() * 0.27).clamp(224., 420.);
        layout::split(ui, h, width, |left, main| {
            chooser(
                left,
                faces,
                &mut self.query,
                &mut self.active,
                &mut self.selected,
            );
            for (i, specimen) in self.specimens.iter_mut().enumerate() {
                let face = &faces[self.selected[i]];
                let stroke = if self.active == i {
                    egui::Stroke::new(1.5, main.visuals().selection.bg_fill)
                } else {
                    main.visuals().widgets.noninteractive.bg_stroke
                };
                main.push_id(i, |ui| {
                    let card = egui::Frame::new()
                        .stroke(stroke)
                        .corner_radius(7)
                        .inner_margin(12)
                        .fill(ui.visuals().faint_bg_color)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.set_min_height(((h - 16.) * 0.5 - 28.).clamp(138., 292.));
                            if specimen.title(ui, i, face, self.active == i) {
                                self.active = i;
                            }
                            specimen.draw(ui, face, &self.text, self.style)
                        });
                    if card.inner {
                        self.active = i;
                    }
                });
                main.add_space(6.);
            }
        });
    }
}

fn chooser(
    ui: &mut Ui,
    faces: &[Face],
    query: &mut String,
    active: &mut usize,
    selected: &mut [usize; 2],
) {
    ui.horizontal(|ui| {
        ui.strong("Set font");
        choices(ui, active, &["A", "B"]);
    });
    ui.add(
        egui::TextEdit::singleline(query)
            .desired_width(f32::INFINITY)
            .hint_text("Filter family or style"),
    );
    let q = query.to_lowercase();
    let visible: Vec<_> = faces
        .iter()
        .enumerate()
        .filter(|(_, f)| q.is_empty() || f.name.to_lowercase().contains(&q))
        .collect();
    if visible.is_empty() {
        ui.weak("No fonts match this filter.");
        return;
    }
    ui.weak(format!("{} faces", visible.len()));
    ui.spacing_mut().interact_size.y = 30.;
    ui.spacing_mut().item_spacing.y = 2.;
    egui::ScrollArea::vertical()
        .id_salt(("font_list", *active, query.as_str()))
        .max_height((ui.clip_rect().bottom() - ui.cursor().top() - 3.).max(100.))
        .show_rows(ui, 30., visible.len(), |ui, rows| {
            for i in rows {
                let (index, face) = visible[i];
                let button = egui::Button::selectable(selected[*active] == index, &face.name)
                    .min_size(vec2((ui.available_width() - 14.).max(90.), 30.))
                    .truncate()
                    .right_text(if index == selected[1 - *active] {
                        ["B", "A"][*active]
                    } else {
                        ""
                    });
                if ui.add(button).on_hover_text(&face.name).clicked() {
                    selected[*active] = index;
                }
            }
        });
}

impl Specimen {
    fn title(&self, ui: &mut Ui, i: usize, face: &Face, active: bool) -> bool {
        ui.horizontal(|ui| {
            let selected = ui
                .selectable_label(active, if i == 0 { "A" } else { "B" })
                .clicked();
            let w = (ui.available_width() - 135.).max(70.);
            let title = view::aligned(
                ui,
                w,
                32.,
                egui::Label::new(egui::RichText::new(&face.name).strong())
                    .truncate()
                    .sense(egui::Sense::click()),
            )
            .on_hover_text(&face.name);
            view::copy(
                ui,
                "Copy name",
                face.name.split(" · ").next().unwrap_or(&face.name),
            );
            selected || title.clicked()
        })
        .inner
    }
    fn draw(&mut self, ui: &mut Ui, face: &Face, text: &str, style: Style) -> bool {
        let Some(font) = self.font.get(ui, false, face.clone(), load).cloned() else {
            if self.font.is_pending() {
                ui.spinner();
            }
            return false;
        };
        let scale = ui.ctx().pixels_per_point().clamp(1., 2.);
        let sample = Sample {
            font: font.clone(),
            text: text.to_string(),
            style,
            scale,
            width: (ui.available_width() * scale).clamp(100., 4096.) as usize,
            ctx: ui.ctx().clone(),
        };
        let Some(result) = self.sample.get(ui, false, sample, rendering::render) else {
            if self.sample.is_pending() {
                ui.weak("Updating…");
            }
            return false;
        };
        ui.add_space(5.);
        let clicked = ui
            .add(
                egui::Image::new(&result.texture)
                    .fit_to_exact_size(result.texture.size_vec2() / scale)
                    .tint(ui.visuals().text_color())
                    .sense(egui::Sense::click()),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked();
        ui.horizontal_wrapped(|ui| {
            let plural = if result.lines == 1 { "" } else { "s" };
            ui.weak(format!(
                "{:.1} px  ·  {} line{plural}  ·  {} mapped characters",
                result.length,
                result.lines,
                font.raster.chars().len()
            ))
            .on_hover_text("Width of the longest line. Glyphs come from this face alone.");
            if result.clipped {
                ui.weak("Preview truncated");
            }
        });
        if !result.missing.is_empty() {
            let examples = result
                .missing
                .iter()
                .take(12)
                .map(|ch| format!("U+{:04X}", *ch as u32))
                .collect::<Vec<_>>()
                .join("  ");
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!("{} missing  ·  {examples}", result.missing.len()),
            );
        }
        clicked
    }
}
