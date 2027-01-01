//! Aseprite decompression only runs in a disposable preview helper.
use super::*;
use little_clip_core::process::{CommandRequest, bundled_worker};
use rustix::process::Resource;
use serde::{Deserialize, Serialize};
use std::{
    io::{Read, Write},
    sync::atomic::AtomicBool,
    time::Duration,
};

/// Adobe Swatch Exchange shares the `.ase` suffix with Aseprite.
pub fn recognizes(bytes: &[u8]) -> bool {
    bytes.len() >= 128 && !bytes.starts_with(b"ASEF") && bytes.get(4..6) == Some(b"\xe0\xa5")
}

mod inventory;
pub use inventory::{Inventory, inventory};

/// Decode an admitted snapshot in the packaged worker. Only hosts that
/// implement the internal sprite mode can supply a fallback request.
pub fn render(
    bytes: Vec<u8>,
    fallback: Option<CommandRequest>,
    token: &AtomicBool,
) -> Result<Preview, String> {
    if !recognizes(&bytes) {
        return Err("Invalid Aseprite header".into());
    }
    let request = std::env::current_exe()
        .ok()
        .and_then(|host| bundled_worker(&host, "clip-sprite-worker"))
        .map(|worker| CommandRequest::helper(worker).preview_worker())
        .or(fallback)
        .ok_or("Aseprite preview worker unavailable")?;
    let output = request
        .stdin_bytes(bytes)
        .resource_limit(Resource::As, 1024 * 1024 * 1024)
        .resource_limit(Resource::Cpu, 6)
        .timeout(Duration::from_secs(9))
        .max_output_bytes(5 * 1024 * 1024)
        .run_cancellable(token)
        .map_err(|e| e.to_string())?;
    if !output.status.success() || output.stdout_truncated {
        return Err("Sprite decoder failed or exceeded its preview limit".into());
    }
    decode(&output.stdout).ok_or_else(|| "Invalid sprite preview".into())
}

#[derive(Serialize, Deserialize)]
pub struct Tag {
    pub name: String,
    pub first: usize,
    pub last: usize,
    direction: Direction,
}

#[derive(Serialize, Deserialize)]
enum Direction {
    Forward,
    Reverse,
    PingPong,
}

#[derive(Serialize, Deserialize)]
pub struct Animation {
    pub columns: usize,
    pub durations: Vec<u32>,
    pub tags: Vec<Tag>,
    pub width: u32,
    pub height: u32,
}
impl Animation {
    pub fn heap_bytes(&self) -> usize {
        self.tags.capacity() * size_of::<Tag>()
            + self.tags.iter().map(|t| t.name.capacity()).sum::<usize>()
            + self.durations.capacity() * 4
    }
    pub fn frame(&self, elapsed: u64, selection: Option<usize>) -> (usize, u64) {
        let tag = selection
            .and_then(|i| self.tags.get(i))
            .filter(|t| t.first <= t.last && t.last < self.durations.len());
        let (first, last, direction) = tag
            .map_or((0, self.durations.len() - 1, &Direction::Forward), |t| {
                (t.first, t.last, &t.direction)
            });
        let count = last - first + 1;
        let frames = match direction {
            Direction::PingPong if count > 1 => count * 2 - 2,
            _ => count,
        };
        let order = (0..frames).map(|n| match direction {
            Direction::Reverse => last - n,
            Direction::PingPong if n >= count => first + frames - n,
            _ => first + n,
        });
        let mut time = elapsed
            % order
                .clone()
                .map(|i| u64::from(self.durations[i]))
                .sum::<u64>()
                .max(1);
        for i in order {
            let duration = u64::from(self.durations[i]);
            if time < duration {
                return (i, duration - time);
            }
            time -= duration;
        }
        (first, 100)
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
        .map(|t| Tag {
            name: t.name().chars().take(64).collect(),
            first: t.from_frame() as usize,
            last: t.to_frame() as usize,
            direction: match t.animation_direction() {
                ah_asefile::AnimationDirection::Forward => Direction::Forward,
                ah_asefile::AnimationDirection::Reverse => Direction::Reverse,
                ah_asefile::AnimationDirection::PingPong => Direction::PingPong,
            },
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
        .map(|tag| tag.name.as_str())
        .collect::<Vec<_>>()
        .join(" · ");
    Some(Preview {
        title: format!("Aseprite · {} preview frames  {tags}", info.durations.len()),
        content: Content::Sprite(info),
        image: Some(ImageThumbnail::from_rgba(atlas)),
    })
}

#[test]
fn tag_loops_respect_frame_durations_and_do_not_double_endpoints() {
    let mut a = Animation {
        columns: 2,
        width: 2,
        height: 2,
        durations: vec![15, 20, 40, 30],
        tags: vec![Tag {
            name: "wave".into(),
            first: 1,
            last: 3,
            direction: Direction::PingPong,
        }],
    };
    let frames = |a: &Animation| [0, 20, 60, 90, 130].map(|t| a.frame(t, Some(0)).0);
    assert_eq!(frames(&a), [1, 2, 3, 2, 1]);
    a.tags[0].direction = Direction::Reverse;
    assert_eq!(frames(&a), [3, 3, 2, 3, 2]);
    assert_eq!(a.frame(15, None), (1, 20));
}
