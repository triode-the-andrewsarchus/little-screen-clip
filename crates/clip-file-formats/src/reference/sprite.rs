//! Aseprite decompression only runs in the disposable Files helper.
use super::*;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};

#[derive(Serialize, Deserialize)]
pub struct Animation {
    pub columns: usize,
    pub durations: Vec<u32>,
    pub tags: Vec<(String, u32, u32)>,
    pub width: u32,
    pub height: u32,
}
impl Animation {
    pub fn heap_bytes(&self) -> usize {
        self.tags.capacity() * size_of::<(String, u32, u32)>()
            + self.tags.iter().map(|t| t.0.capacity()).sum::<usize>()
            + self.durations.capacity() * 4
    }
    pub fn frame(&self, elapsed: u64) -> (usize, u64) {
        let mut time = elapsed
            % self
                .durations
                .iter()
                .map(|d| u64::from(*d))
                .sum::<u64>()
                .max(1);
        for (i, &ms) in self.durations.iter().enumerate() {
            if time < u64::from(ms) {
                return (i, u64::from(ms) - time);
            }
            time -= u64::from(ms);
        }
        (0, 100)
    }
}
pub fn worker() -> Result<(), String> {
    little_clip_core::process::restrict_decoder()?;
    let file = ah_asefile::AsepriteFile::read(std::io::stdin().lock().take(32 << 20))
        .map_err(|e| e.to_string())?;
    let count = file.num_frames().min(64);
    let (w, h) = file.size();
    if count == 0 || w == 0 || h == 0 || w.saturating_mul(h) > 16_777_216 {
        return Err("Invalid sprite dimensions".into());
    }
    let columns = count.isqrt().next_power_of_two();
    let rows = count.div_ceil(columns);
    let edge = 1024 / columns.max(rows);
    let scale = (edge as f32 / w.max(h) as f32).min(1.);
    let width = ((w as f32 * scale) as u32).max(1);
    let height = ((h as f32 * scale) as u32).max(1);
    let mut atlas = image::RgbaImage::new(columns * width, rows * height);
    let mut durations = Vec::new();
    for i in 0..count {
        let frame = file.frame(i);
        let cell = image::imageops::resize(
            &frame.image(),
            width,
            height,
            image::imageops::FilterType::Nearest,
        );
        image::imageops::replace(
            &mut atlas,
            &cell,
            i64::from(i % columns * width),
            i64::from(i / columns * height),
        );
        durations.push(frame.duration().clamp(16, 60000));
    }
    let tags = (0..file.num_tags().min(32))
        .map(|i| file.tag(i))
        .map(|t| {
            (
                t.name().chars().take(64).collect(),
                t.from_frame(),
                t.to_frame(),
            )
        })
        .collect();
    let metadata = Animation {
        columns: columns as usize,
        durations,
        tags,
        width: atlas.width(),
        height: atlas.height(),
    };
    let mut out = std::io::stdout().lock();
    serde_json::to_writer(&mut out, &metadata).map_err(|e| e.to_string())?;
    out.write_all(b"\n")
        .and_then(|_| out.write_all(atlas.as_raw()))
        .map_err(|e| e.to_string())
}
pub fn decode(output: &[u8]) -> Option<Preview> {
    let end = output.iter().position(|&b| b == b'\n')?;
    let info: Animation = serde_json::from_slice(&output[..end]).ok()?;
    if info.columns == 0
        || info.columns > 8
        || info.durations.is_empty()
        || info.durations.len() > 64
        || info.width > 1024
        || info.height > 1024
    {
        return None;
    }
    let atlas = image::RgbaImage::from_raw(info.width, info.height, output[end + 1..].to_vec())?;
    let tags = info
        .tags
        .iter()
        .map(|(name, _, _)| name.as_str())
        .collect::<Vec<_>>()
        .join(" · ");
    Some(Preview {
        title: format!("Aseprite · {} preview frames  {tags}", info.durations.len()),
        content: Content::Sprite(info),
        image: Some(ImageThumbnail::from_rgba(atlas)),
    })
}
