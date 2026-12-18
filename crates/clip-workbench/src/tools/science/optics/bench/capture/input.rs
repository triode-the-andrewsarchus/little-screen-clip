use super::super::plate::Progress;
use super::{
    raster::{self, Frame, Native, Preview},
    solve::{self, Map, Options, Registration, View},
};
use crate::tools::file_input::choose_file;
use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use image::{Rgb32FImage, RgbaImage};
use little_clip_core::file_source::read_file_snapshot;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub const ANGLES: [&str; 4] = ["0°", "45°", "90°", "135°"];
const SAMPLE: [&[u8]; 4] = [
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/optics/0.webp")),
    include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/assets/optics/45.webp"
    )),
    include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/assets/optics/90.webp"
    )),
    include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/assets/optics/135.webp"
    )),
];
pub(super) enum Recording {
    Camera,
    Sample,
    /// A freshly simulated trial retains its known incident field. A
    /// reopened archive contains only the simulated sensor readings.
    Virtual(Option<Arc<[solve::Pixel]>>),
}

pub struct Shot {
    pub name: String,
    pub preview: [TextureHandle; 2],
    pub(super) recording: Recording,
    rgb: Arc<Preview>,
    srgb: Arc<Preview>,
    pub native: Native,
    pub size: [u32; 2],
}
impl Shot {
    pub(super) fn is_example(&self) -> bool {
        !matches!(self.recording, Recording::Camera)
    }
    pub fn is_float(&self) -> bool {
        matches!(self.native, Native::Float(_))
    }
    fn levels(&self, linear: bool) -> &Preview {
        if linear { &self.rgb } else { &self.srgb }
    }
    pub fn light(&self, linear: bool) -> &Rgb32FImage {
        &self.levels(linear).mean
    }
    pub(super) fn frame(&self, linear: bool, full: bool) -> Frame<'_> {
        if full {
            Frame::Original(&self.native, linear)
        } else {
            Frame::Preview(self.levels(linear))
        }
    }
}
pub type Shots = Vec<Option<Arc<Shot>>>;

#[derive(Clone)]
pub struct ResultImage {
    pub map: Arc<Map>,
    pub angular: Option<Arc<clip_optics::lightfield::Stack>>,
    pub preview: Arc<Map>,
    pub total: Arc<RgbaImage>,
    pub small: Arc<RgbaImage>,
    pub texture: TextureHandle,
}

impl ResultImage {
    pub fn from_map(ctx: &Context, map: Map, preview: Option<Map>) -> Self {
        let size = raster::preview_size(map.size);
        let map = Arc::new(map);
        let preview = if let Some(small) = preview {
            Arc::new(small)
        } else if size != map.size {
            Arc::new(Map::new(size, map.reduced(size[0], size[1]), map.origin))
        } else {
            map.clone()
        };
        let small = Arc::new(preview.image(View::Total, 0.));
        let total = if Arc::ptr_eq(&map, &preview) {
            small.clone()
        } else {
            Arc::new(map.image(View::Total, 0.))
        };
        Self {
            texture: texture(ctx, &small),
            angular: None,
            map,
            preview,
            total,
            small,
        }
    }
}

pub enum Request {
    Demo,
    Trial(Box<super::trial::Trial>),
    File(usize, Option<PathBuf>),
    Process,
    Original,
    Map(Option<PathBuf>),
    Clipboard,
    Session(Option<PathBuf>),
    PasteSession,
}
pub struct Batch {
    pub shots: Shots,
    pub result: Option<ResultImage>,
    pub options: Options,
    pub error: Option<String>,
}

pub fn texture(ctx: &Context, image: &RgbaImage) -> TextureHandle {
    ctx.load_texture(
        "Polarization capture",
        ColorImage::from_rgba_unmultiplied(
            [image.width() as usize, image.height() as usize],
            image,
        ),
        TextureOptions::LINEAR,
    )
}

fn thumb(ctx: &Context, img: &Rgb32FImage) -> TextureHandle {
    let image = image::imageops::thumbnail(img, 152.min(img.width()), 96.min(img.height()));
    let pixels = RgbaImage::from_fn(image.width(), image.height(), |x, y| {
        let [r, g, b] = image[(x, y)].0.map(egui::ecolor::gamma_u8_from_linear_f32);
        image::Rgba([r, g, b, 255])
    });
    texture(ctx, &pixels)
}

pub(in super::super) fn decode(
    ctx: &Context,
    name: String,
    bytes: &[u8],
    demo: bool,
    cancel: &AtomicBool,
) -> Result<Arc<Shot>, String> {
    let native = Native::decode(&name, bytes)?;
    Shot::prepare(
        ctx,
        name,
        native,
        if demo {
            Recording::Sample
        } else {
            Recording::Camera
        },
        cancel,
    )
}

impl Shot {
    pub fn from_detector(
        ctx: &Context,
        name: String,
        image: Arc<Rgb32FImage>,
        cancel: &AtomicBool,
    ) -> Result<Arc<Self>, String> {
        Self::prepare(
            ctx,
            name,
            Native::Float(image),
            Recording::Virtual(None),
            cancel,
        )
    }
    pub(super) fn prepare(
        ctx: &Context,
        name: String,
        native: Native,
        recording: Recording,
        cancel: &AtomicBool,
    ) -> Result<Arc<Self>, String> {
        let (w, h) = native.dimensions();
        raster::check_dimensions((w, h))?;
        let rgb = native.preview(true, cancel)?;
        let srgb = if matches!(native, Native::Float(_)) {
            rgb.clone()
        } else {
            native.preview(false, cancel)?
        };
        Ok(Arc::new(Shot {
            name,
            preview: [thumb(ctx, &srgb.mean), thumb(ctx, &rgb.mean)],
            recording,
            rgb,
            srgb,
            native,
            size: [w, h],
        }))
    }
}

fn build(
    ctx: &Context,
    shots: &Shots,
    o: &Options,
    original: bool,
    cancel: &AtomicBool,
    progress: &Progress,
) -> Result<Option<ResultImage>, String> {
    let Some(shots) = shots
        .iter()
        .take(o.count)
        .map(Option::as_deref)
        .collect::<Option<Vec<_>>>()
    else {
        return Ok(None);
    };
    if shots.len() != o.count || shots.is_empty() {
        return Ok(None);
    }
    let size = shots[0].size;
    if shots.iter().any(|s| s.size != size) {
        return Err("Use matching original image dimensions in all active slots.".into());
    }
    let previews = shots.iter().map(|s| s.levels(o.linear)).collect::<Vec<_>>();
    progress.begin("Registering exposures", 0);
    let mut registration = Registration::new(&previews, size, o, cancel)?;
    let solve = |reg: Registration, full: bool| {
        let images = shots
            .iter()
            .map(|s| s.frame(o.linear, full))
            .collect::<Vec<_>>();
        let mut map = solve::solve(&images, reg, o, cancel, progress)?;
        if let Some(reference) = shots.iter().find_map(|s| match &s.recording {
            Recording::Virtual(known) => Some(known.clone()),
            _ => None,
        }) {
            map.mark_virtual(o.full_stokes, reference);
        }
        Ok::<Map, String>(map)
    };
    let preview = solve(registration.clone(), false)?;
    if !original || size == registration.working {
        return Ok(Some(ResultImage::from_map(ctx, preview, None)));
    }
    registration.set_grid(size)?;
    let map = solve(registration, true)?;
    progress.begin("Preparing photo", 0);
    Ok(Some(ResultImage::from_map(ctx, map, Some(preview))))
}

fn open(
    path: Option<PathBuf>,
    title: &str,
    cancel: &AtomicBool,
) -> Result<Option<PathBuf>, String> {
    if path.is_some() {
        return Ok(path);
    }
    choose_file(&[&format!("--title={title}")], cancel)
}

impl Batch {
    fn map(ctx: &Context, bytes: Vec<u8>) -> Result<Self, String> {
        let map = Map::decode(&bytes)?;
        drop(bytes);
        Ok(Self {
            result: Some(ResultImage::from_map(ctx, map, None)),
            shots: vec![None; 4],
            options: Default::default(),
            error: None,
        })
    }
}

// Preserve the supplied common grid and linear encoding.
fn sample(ctx: &Context, cancel: &AtomicBool) -> Result<(Shots, Options), String> {
    let options = Options {
        linear: true,
        align: false,
        ..Default::default()
    };
    let mut shots = Vec::with_capacity(SAMPLE.len());
    for (name, bytes) in ANGLES.into_iter().zip(SAMPLE) {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        shots.push(Some(decode(
            ctx,
            format!("Car window · {name}"),
            bytes,
            true,
            cancel,
        )?));
    }
    Ok((shots, options))
}

pub fn run(
    ctx: &Context,
    mut shots: Shots,
    mut options: Options,
    request: Request,
    cancel: &AtomicBool,
    progress: &Progress,
) -> Result<Option<Batch>, String> {
    let original = matches!(request, Request::Original);
    if shots.len() < options.count {
        shots.resize(options.count, None);
    }
    match request {
        Request::Trial(trial) => {
            (shots, options) = trial.run(ctx, cancel, progress)?;
        }
        Request::Demo => {
            (shots, options) = sample(ctx, cancel)?;
        }
        Request::File(i, path) => {
            let Some(path) = open(path, &format!("Open analyzer exposure {}", i + 1), cancel)?
            else {
                return Ok(None);
            };
            if i >= shots.len() {
                return Err("Select a valid exposure slot.".into());
            }
            let bytes = read_file_snapshot(&path, 768 * 1024 * 1024).map_err(|e| e.to_string())?;
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            shots[i] = Some(decode(ctx, name, &bytes, false, cancel)?);
        }
        Request::Map(path) => {
            let Some(path) = open(path, "Open RGB Stokes map", cancel)? else {
                return Ok(None);
            };
            let bytes =
                read_file_snapshot(&path, 48_000_000 * 48 + 16396).map_err(|e| e.to_string())?;
            return Batch::map(ctx, bytes).map(Some);
        }
        Request::Clipboard => {
            use super::super::data::media::{Exchange, Media};
            return Batch::map(ctx, Media::Stokes.read()?).map(Some);
        }
        Request::Session(path) => {
            let Some(path) = open(path, "Open analyzer stack or calibration", cancel)? else {
                return Ok(None);
            };
            (shots, options) = super::session::Session::file(ctx, &path, cancel)?.apply(shots);
        }
        Request::PasteSession => {
            (shots, options) = super::session::Session::paste(ctx, cancel)?.apply(shots);
        }
        Request::Process | Request::Original => {}
    }
    let (result, error) = match build(ctx, &shots, &options, original, cancel, progress) {
        Ok(result) => (result, None),
        Err(e) if !original => (None, Some(e)),
        Err(e) => return Err(e),
    };
    Ok(Some(Batch {
        shots,
        options,
        result,
        error,
    }))
}
