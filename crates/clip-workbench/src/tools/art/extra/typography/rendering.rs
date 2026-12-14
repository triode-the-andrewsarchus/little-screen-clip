//! Shape at the selected face's design size, rasterize at the monitor scale.
//! Keep substitutions, kerning and missing-glyph coverage specific to that face.
use super::*;
use crate::tools::layout::wrap;
use egui::{ColorImage, TextureOptions};
use rustybuzz::{Feature, UnicodeBuffer, ttf_parser::Tag};
use unicode_bidi::ParagraphBidiInfo;

struct Glyph {
    id: u16,
    x: f32,
    y: f32,
}
struct Line {
    glyphs: Vec<Glyph>,
    length: f32,
}
struct Shaper<'a> {
    face: rustybuzz::Face<'a>,
    scale: f32,
    features: [Feature; 2],
    tracking: f32,
}

impl<'a> Shaper<'a> {
    fn new(sample: &'a Sample) -> Result<Self, String> {
        let font = &sample.font;
        let face =
            rustybuzz::Face::from_slice(&font.data, font.index).ok_or("Unsupported font format")?;
        let style = &sample.style;
        Ok(Self {
            scale: f32::from(style.size) * sample.scale / face.units_per_em() as f32,
            face,
            features: [
                Feature::new(Tag::from_bytes(b"kern"), style.kerning.into(), ..),
                Feature::new(Tag::from_bytes(b"liga"), style.ligatures.into(), ..),
            ],
            tracking: style.tracking as f32 * sample.scale,
        })
    }
    fn shape(&self, text: &str) -> Line {
        let mut glyphs = Vec::new();
        let mut length = 0.;
        if !text.is_empty() {
            let bidi = ParagraphBidiInfo::new(text, None);
            for run in bidi.visual_runs(0..text.len()).1 {
                let mut buffer = UnicodeBuffer::new();
                buffer.push_str(&text[run]);
                buffer.guess_segment_properties();
                let shaped = rustybuzz::shape(&self.face, &self.features, buffer);
                let mut cluster = None;
                for (info, p) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
                    if !glyphs.is_empty() && cluster != Some(info.cluster) {
                        length += self.tracking;
                    }
                    glyphs.push(Glyph {
                        id: info.glyph_id as u16,
                        x: length + p.x_offset as f32 * self.scale,
                        y: p.y_offset as f32 * self.scale,
                    });
                    length += p.x_advance as f32 * self.scale;
                    cluster = Some(info.cluster);
                }
            }
        }
        Line { glyphs, length }
    }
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
fn draw(
    image: &mut ColorImage,
    line: &Line,
    font: &Font,
    px: f32,
    baseline: f32,
) -> Result<(), String> {
    for glyph in &line.glyphs {
        if glyph.id >= font.glyph_count() {
            return Err("Unsupported glyph index".into());
        }
        let m = font.metrics_indexed(glyph.id, px);
        if m.width > 1024 || m.height > 1024 {
            return Err("Oversized glyph bounds".into());
        }
        if m.width == 0 || m.height == 0 {
            continue;
        }
        let (_, mask) = font.rasterize_indexed(glyph.id, px);
        let x = 5 + glyph.x.round() as i64 + i64::from(m.xmin);
        let y = (baseline - glyph.y).round() as i64 - i64::from(m.ymin) - m.height as i64;
        place_glyph(image, &mask, m.width, x, y);
    }
    Ok(())
}

pub(super) fn render(sample: Sample, cancel: &AtomicBool) -> Result<Preview, String> {
    let shaper = Shaper::new(&sample)?;
    let font = &sample.font.raster;
    let px = f32::from(sample.style.size) * sample.scale;
    let width = sample.width;
    let metrics = font.horizontal_line_metrics(px);
    let spacing = metrics
        .map_or(px * 1.4, |m| m.new_line_size.max(px * 1.16))
        .ceil()
        .clamp(1., 768.) as usize;
    let ascent = metrics.map_or(px, |m| m.ascent).clamp(0., spacing as f32);
    let max_lines = ((720. * sample.scale) as usize / spacing).clamp(1, 6);
    let mut image = ColorImage::filled([width, max_lines * spacing], Color32::TRANSPARENT);
    let mut missing: Vec<_> = sample
        .text
        .chars()
        .filter(|c| !c.is_control() && font.lookup_glyph_index(*c) == 0)
        .collect();
    missing.sort();
    missing.dedup();
    let rows = wrap(&sample.text, width as f32 - 12., |s| {
        shaper.shape(s).length.max(0.)
    });
    let lines = rows.len().min(max_lines);
    let mut longest = 0f32;
    for (i, text) in rows.iter().take(lines).enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let line = shaper.shape(text.trim_end());
        draw(&mut image, &line, font, px, (i * spacing) as f32 + ascent)?;
        longest = longest.max(line.length);
    }
    image.size[1] = spacing * lines;
    image.pixels.truncate(width * image.size[1]);
    image.source_size.y = image.size[1] as f32;
    Ok(Preview {
        texture: sample
            .ctx
            .load_texture("font specimen", image, TextureOptions::LINEAR),
        missing,
        length: longest / sample.scale,
        lines,
        clipped: rows.len() > lines,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn font_measurement_uses_real_kerning_and_keeps_words_together() {
        let cancel = AtomicBool::new(false);
        let font = load(
            Face {
                name: "Tinos".to_owned(),
                path: None,
                index: 9,
            },
            &cancel,
        )
        .unwrap();
        let mut sample = Sample {
            font,
            style: Style::default(),
            text: "AV AV".into(),
            width: 100,
            scale: 1.,
            ctx: Context::default(),
        };
        let kerned = Shaper::new(&sample).unwrap().shape("AV").length;
        sample.style.kerning = false;
        let unkerned = Shaper::new(&sample).unwrap().shape("AV").length;
        assert!(kerned < unkerned);
        let p = render(sample, &cancel).unwrap();
        assert_eq!(p.lines, 2);
        assert!((p.length - unkerned).abs() < 0.1);
        assert!(p.missing.is_empty());
    }
}
