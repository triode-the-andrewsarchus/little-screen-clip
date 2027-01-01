//! Read the selected archive only. Compose the active costumes in layer order
//! before spending the remaining asset budget on alternatives and waveforms.
use super::*;
use little_clip_core::zip_content::{archive_file, entry};
use resvg::tiny_skia::{Color, FilterQuality, Pixmap, PixmapPaint, PixmapRef, Rect, Transform};

pub(super) fn open(file: &File) -> Result<(zip::ZipArchive<File>, Value), String> {
    let mut zip = archive_file(file.try_clone().map_err(|e| e.to_string())?, 256 << 20)?;
    let doc = json(&entry(&mut zip, "project.json", 8 << 20)?)?;
    Ok((zip, doc))
}

pub(super) fn actors(doc: &Value) -> Result<Vec<&Value>, String> {
    let actors: Vec<_> = doc["targets"]
        .as_array()
        .ok_or("Missing Scratch targets")?
        .iter()
        .collect();
    if actors.len() > 256 || actors.iter().filter(|a| a["isStage"] == true).count() != 1 {
        return Err("Expected one stage and at most 255 sprites".into());
    }
    Ok(actors)
}

pub(super) fn read(file: &File, cancel: &AtomicBool) -> Result<Inspection, String> {
    let (zip, doc) = open(file)?;
    let mut actors = actors(&doc)?;
    actors.sort_by_key(|a| {
        (
            a["isStage"] != true,
            a["layerOrder"].as_u64().unwrap_or_default(),
        )
    });
    let mut project = Project::new("Scratch", cancel);
    let mut stage = Pixmap::new(480, 360).ok_or("Invalid stage")?;
    stage.fill(Color::WHITE);
    let mut assets = Assets {
        zip,
        bytes: 32 << 20,
        pixels: 16 << 20,
        left: 128,
    };
    let mut media = Catalog::default();
    for actor in actors {
        media.add(&mut project, actor)?;
    }
    media.decode(&mut project, &mut assets, &mut stage)?;
    project.blocks.stage = Some(ImageThumbnail {
        width: 480,
        height: 360,
        premultiplied_rgba: stage.take(),
    });
    project.finish()
}

#[derive(Default)]
struct Catalog<'a> {
    costumes: Vec<(usize, &'a Value, &'a Value, bool)>,
    sounds: Vec<&'a Value>,
}

impl<'a> Catalog<'a> {
    fn add(&mut self, p: &mut Project, actor: &'a Value) -> Result<(), String> {
        let role = if actor["isStage"] == true {
            "Stage"
        } else {
            "Sprite"
        };
        let row = p.row(
            actor["name"].as_str().unwrap_or("Unnamed sprite"),
            role,
            &describe(actor),
        )?;
        let name = p.report.rows[row].name.clone();
        let index = p.blocks.actors.len();
        p.blocks.actors.push(Actor { row, bounds: None });
        let current = actor["currentCostume"].as_u64().unwrap_or_default();
        for (i, item) in array(&actor["costumes"]).enumerate() {
            let active = i as u64 == current;
            let status = if active { "Current costume" } else { "Costume" };
            let id = asset_row(p, item, status, &name)?;
            p.blocks.costumes.push(Costume {
                row: id,
                image: None,
            });
            self.costumes.push((index, actor, item, active));
        }
        layout::scripts(p, actor)?;
        for item in array(&actor["sounds"]) {
            let id = asset_row(p, item, "Sound", &name)?;
            p.blocks.sounds.push(Sound {
                row: id,
                peaks: Vec::new(),
            });
            self.sounds.push(item);
        }
        Ok(())
    }

    fn decode(
        self,
        p: &mut Project,
        assets: &mut Assets,
        stage: &mut Pixmap,
    ) -> Result<(), String> {
        for active in [true, false] {
            for (costume, &(index, actor, item, current)) in
                p.blocks.costumes.iter_mut().zip(&self.costumes)
            {
                if current != active {
                    continue;
                }
                if p.cancel.load(Ordering::Relaxed) {
                    return Err("Costume preview cancelled".into());
                }
                let art = assets
                    .data(item)
                    .and_then(|data| assets.picture(&data, p.cancel));
                if let Some(art) = art {
                    if active {
                        p.blocks.actors[index].bounds = draw(stage, actor, item, &art);
                    }
                    costume.image = Some(art.image);
                } else {
                    p.report.limited = true;
                    p.report.rows[costume.row].detail += "\nArtwork unavailable";
                }
            }
        }
        for (sound, item) in p.blocks.sounds.iter_mut().zip(self.sounds) {
            if p.cancel.load(Ordering::Relaxed) {
                return Err("Sound preview cancelled".into());
            }
            sound.peaks = assets
                .data(item)
                .and_then(|data| waveform(&data, p.cancel))
                .unwrap_or_default();
            if sound.peaks.is_empty() {
                p.report.rows[sound.row].detail += "\nWaveform unavailable";
            }
        }
        Ok(())
    }
}

fn array(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

fn number(v: &Value, name: &str, default: f32) -> f32 {
    v[name]
        .as_f64()
        .map_or(default, |n| n.clamp(-1e5, 1e5) as f32)
}

fn describe(a: &Value) -> String {
    let visible = if a["visible"] == false {
        "Hidden"
    } else {
        "Visible"
    };
    format!(
        "{visible} · position {}, {} · size {}% · direction {}°\n{} costumes · {} sounds",
        number(a, "x", 0.),
        number(a, "y", 0.),
        number(a, "size", 100.),
        number(a, "direction", 90.),
        array(&a["costumes"]).count(),
        array(&a["sounds"]).count()
    )
}

fn asset_row(p: &mut Project, item: &Value, kind: &str, owner: &str) -> Result<usize, String> {
    let format = item["dataFormat"].as_str().unwrap_or("unknown");
    let mut detail = format!("{owner} · {kind} · {format}");
    if let (Some(rate), Some(samples)) = (
        item["rate"].as_u64().filter(|r| *r > 0),
        item["sampleCount"].as_u64(),
    ) {
        detail += &format!(
            "\n{rate} Hz · {samples} samples · {:.3} seconds",
            samples as f64 / rate as f64
        );
    }
    p.row(
        item["name"].as_str().unwrap_or(kind),
        &format!("{kind} · {owner}"),
        &detail,
    )
}

struct Assets {
    zip: zip::ZipArchive<File>,
    bytes: usize,
    pixels: usize,
    left: usize,
}

struct Art {
    image: ImageThumbnail,
    original: [f32; 2],
}

impl Assets {
    fn data(&mut self, item: &Value) -> Option<Vec<u8>> {
        self.left = self.left.checked_sub(1)?;
        let name = if let Some(name) = item["md5ext"].as_str() {
            name.to_owned()
        } else {
            format!(
                "{}.{}",
                item["assetId"].as_str()?,
                item["dataFormat"].as_str()?
            )
        };
        if name.len() > 128 || name.contains(['/', '\\']) {
            return None;
        }
        let data = entry(&mut self.zip, &name, self.bytes.min(6 << 20)).ok()?;
        self.bytes -= data.len();
        Some(data)
    }

    fn picture(&mut self, data: &[u8], cancel: &AtomicBool) -> Option<Art> {
        use image::{ImageFormat, ImageReader};
        let vector = little_clip_core::svg_image::is_markup(data);
        let [w, h] = if vector {
            let (w, h) = little_clip_core::svg_image::dimensions(data)?;
            [w, h]
        } else {
            let format = image::guess_format(data).ok()?;
            if !matches!(format, ImageFormat::Jpeg | ImageFormat::Png) {
                return None;
            }
            let (w, h) = ImageReader::with_format(std::io::Cursor::new(data), format)
                .into_dimensions()
                .ok()?;
            [w, h]
        };
        if w == 0 || h == 0 || w > 4096 || h > 4096 {
            return None;
        }
        self.pixels = self.pixels.checked_sub((w * h) as usize)?;
        let bounds = (w.min(512), h.min(512));
        let image = if vector {
            little_clip_core::svg_image::render_rgba(data, Some(bounds), cancel).ok()?
        } else {
            let mut reader = ImageReader::new(std::io::Cursor::new(data))
                .with_guessed_format()
                .ok()?;
            let mut limits = image::Limits::default();
            limits.max_alloc = Some(64 << 20);
            reader.limits(limits);
            reader
                .decode()
                .ok()?
                .thumbnail(bounds.0, bounds.1)
                .into_rgba8()
        };
        Some(Art {
            image: ImageThumbnail::from_rgba(image),
            original: [w as f32, h as f32],
        })
    }
}

fn draw(stage: &mut Pixmap, actor: &Value, item: &Value, art: &Art) -> Option<[f32; 4]> {
    if actor["visible"] == false {
        return None;
    }
    let image = &art.image;
    let pixels = PixmapRef::from_bytes(&image.premultiplied_rgba, image.width, image.height)?;
    let [w, h] = art.original;
    let x = number(item, "rotationCenterX", w / 2.);
    let y = number(item, "rotationCenterY", h / 2.);
    let scale = number(actor, "size", 100.).clamp(0., 5000.)
        / 100.
        / number(item, "bitmapResolution", 1.).max(1.);
    let direction = number(actor, "direction", 90.);
    let mut ts = Transform::from_scale(w / image.width as f32, h / image.height as f32)
        .post_translate(-x, -y)
        .post_scale(scale, scale);
    ts = match actor["rotationStyle"].as_str() {
        Some("left-right") if direction < 0. => ts.post_scale(-1., 1.),
        Some("left-right" | "don't rotate") => ts,
        _ => ts.post_rotate(direction - 90.),
    };
    ts = ts.post_translate(240. + number(actor, "x", 0.), 180. - number(actor, "y", 0.));
    let bounds = Rect::from_xywh(0., 0., image.width as f32, image.height as f32)?.transform(ts)?;
    let paint = PixmapPaint {
        quality: FilterQuality::Bilinear,
        ..Default::default()
    };
    stage.draw_pixmap(0, 0, pixels, &paint, ts, None);
    Some([bounds.left(), bounds.top(), bounds.right(), bounds.bottom()])
}

fn waveform(data: &[u8], cancel: &AtomicBool) -> Option<Vec<f32>> {
    let mut reader = hound::WavReader::new(data).ok()?;
    let spec = reader.spec();
    let n = reader.len() as usize;
    if n == 0 || n > data.len() || !(1..=32).contains(&spec.bits_per_sample) {
        return None;
    }
    let mut peaks = vec![0f32; 256];
    let full = (1u32 << (spec.bits_per_sample - 1)) as f32;
    for (i, value) in reader.samples::<i32>().enumerate() {
        if i % 4096 == 0 && cancel.load(Ordering::Relaxed) {
            return None;
        }
        let bin = i * peaks.len() / n;
        peaks[bin] = peaks[bin].max((value.ok()? as f32).abs() / full);
    }
    Some(peaks)
}
