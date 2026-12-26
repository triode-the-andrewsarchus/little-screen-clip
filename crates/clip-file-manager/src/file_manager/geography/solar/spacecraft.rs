//! Decoded model and mission data for one selected spacecraft.
use super::missions;
use crate::file_manager::geography::sky::Texture;
use little_clip_core::file_source::read_file_snapshot;
use little_clip_core::jobs::task::Task;
use std::{path::Path, sync::Arc, time::Duration};

/// Only the small position table is needed for chart labels. The Moon map
/// requests its mesh separately, once the landing gear is resolvable.
#[derive(Default)]
pub(in crate::file_manager::geography) struct Library {
    pub tracks: Option<Arc<missions::Tracks>>,
    positions: Option<Task<Option<missions::Tracks>>>,
    pub model: ModelSlot,
}

/// Keep just one resolved symbol resident. Far-away probes need only a marker.
#[derive(Default)]
pub(in crate::file_manager::geography) struct ModelSlot {
    key: &'static str,
    loaded: Option<Arc<Model>>,
    geometry: Option<Task<Option<Arc<Model>>>>,
    unavailable: bool,
}

impl Library {
    pub fn poll(&mut self, ctx: &egui::Context, root: &Path) {
        if self.tracks.is_some() {
            return;
        }
        let task = self.positions.get_or_insert_with(|| {
            let file = root.join(missions::DIRECTORY).join("missions.json");
            Task::start(
                &super::view::STAR_JOBS,
                Duration::from_secs(30),
                move |_| missions::parse(&read_file_snapshot(&file, 12_000_000).ok()?),
            )
        });
        if let Some(result) = task.poll() {
            self.tracks = Some(Arc::new(result.ok().flatten().unwrap_or_default()));
            self.positions = None;
        } else {
            ctx.request_repaint_after(Duration::from_millis(30));
        }
    }
}

impl ModelSlot {
    pub fn get(
        &mut self,
        ctx: &egui::Context,
        root: &Path,
        key: &'static str,
    ) -> Option<Arc<Model>> {
        if self.key != key {
            *self = Self {
                key,
                ..Default::default()
            };
        }
        if self.loaded.is_none() && !self.unavailable {
            let task = self.geometry.get_or_insert_with(|| {
                let file = root.join(missions::DIRECTORY).join(format!("{key}.craft"));
                Task::start(
                    &super::view::STAR_JOBS,
                    Duration::from_secs(30),
                    move |_| {
                        Model::decode(&read_file_snapshot(&file, 12_000_000).ok()?).map(Arc::new)
                    },
                )
            });
            match task.poll() {
                None => ctx.request_repaint_after(Duration::from_millis(30)),
                Some(result) => {
                    self.loaded = result.ok().flatten();
                    self.unavailable = self.loaded.is_none();
                    self.geometry = None;
                }
            }
        }
        self.loaded.clone()
    }
}

pub(in crate::file_manager) struct Model {
    pub vertices: Vec<f32>,
    pub atlas: Option<Texture>,
    pub columns: u32,
    pub floor: f32,
}

fn jpeg(bytes: &[u8], side: [u32; 2]) -> Option<image::RgbImage> {
    let reader =
        || image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Jpeg);
    if reader().into_dimensions().ok()? != side.into() {
        return None;
    }
    Some(reader().decode().ok()?.into_rgb8())
}

pub(in crate::file_manager) fn record(bytes: &[u8]) -> Option<egui::ColorImage> {
    let image = jpeg(bytes, [1975, 1971])?;
    Some(egui::ColorImage::from_rgb([1975, 1971], image.as_raw()))
}

fn decode_atlas(bytes: &[u8], side: u32) -> Option<Texture> {
    let image = jpeg(bytes, [side; 2])?;
    Some(Texture {
        size: [side as i32; 2],
        pixels: image.into_raw().into(),
    })
}

impl Model {
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let raw = zstd::bulk::decompress(bytes, 32_000_000).ok()?;
        let (count, rest) = raw.strip_prefix(b"LCcraft1")?.split_first_chunk::<4>()?;
        let (columns, payload) = rest.split_first_chunk::<4>()?;
        let count = u32::from_le_bytes(*count) as usize;
        let columns = u32::from_le_bytes(*columns);
        if !(3..=450000).contains(&count) || !count.is_multiple_of(3) || columns > 4 {
            return None;
        }
        let (points, texture) = payload.split_at_checked(count * 48)?;
        let vertices: Vec<_> = points
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        if vertices.iter().any(|v| !v.is_finite() || v.abs() > 1e4) {
            return None;
        }
        let atlas = match (columns, texture) {
            (0, []) => None,
            (0, _) => return None,
            _ => Some(decode_atlas(texture, columns * 768)?),
        };
        // The converter centers and normalizes each Y-up mesh independently.
        let floor = vertices
            .as_chunks::<12>()
            .0
            .iter()
            .map(|v| v[1])
            .fold(f32::INFINITY, f32::min);
        Some(Self {
            floor,
            vertices,
            atlas,
            columns,
        })
    }
}

pub(super) struct Assets {
    pub model: Arc<Model>,
    pub photo: Option<egui::ColorImage>,
    pub track: Vec<[f64; 4]>,
}

impl Assets {
    pub fn load(root: &Path, mission: &missions::Mission) -> Result<Self, String> {
        let dir = root.join(missions::DIRECTORY);
        let read = |name: &str| read_file_snapshot(&dir.join(name), 12_000_000);
        let model = Model::decode(&read(&format!("{}.craft", mission.model))?)
            .ok_or("Invalid spacecraft geometry")?;
        let photo = if mission.model == "voyager" {
            Some(record(&read("golden-record.jpg")?).ok_or("Invalid Golden Record photo")?)
        } else {
            None
        };
        let track = missions::parse(&read("missions.json")?)
            .ok_or("Invalid mission tracks")?
            .remove(&mission.code)
            .unwrap_or_default();
        Ok(Self {
            model: Arc::new(model),
            photo,
            track,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn untextured_model_requires_a_complete_header_and_triangle() {
        let mut raw = b"LCcraft1".to_vec();
        raw.extend(3_u32.to_le_bytes());
        raw.extend(0_u32.to_le_bytes());
        for y in [2.0, -1.5, 0.0] {
            let mut vertex = [0.0_f32; 12];
            vertex[1] = y;
            raw.extend(vertex.into_iter().flat_map(f32::to_le_bytes));
        }
        let decode = |bytes: &[u8]| Model::decode(&zstd::bulk::compress(bytes, 1).unwrap());
        for end in [8, 11, 15, raw.len() - 1] {
            assert!(decode(&raw[..end]).is_none());
        }
        let model = decode(&raw).unwrap();
        assert_eq!(model.floor, -1.5);
        assert!(model.atlas.is_none());
    }

    #[test]
    #[ignore = "requires the installed Spacecraft and telescopes pack"]
    fn installed_spacecraft() {
        let root = std::path::PathBuf::from(std::env::var_os("LITTLE_CLIP_STAR_FIXTURE").unwrap());
        for mission in missions::MISSIONS {
            let data = Assets::load(&root, mission).unwrap();
            assert_eq!(data.photo.is_some(), mission.model == "voyager");
            assert_eq!(data.model.columns > 0, data.model.atlas.is_some());
            assert!(!data.model.vertices.is_empty());
            let position = mission.position(&data.track, 9849.5).unwrap();
            assert!(position.iter().all(|x| x.is_finite()), "{}", mission.name);
            assert!(mission.position(&data.track, -12000.).is_none());
        }
    }
}
